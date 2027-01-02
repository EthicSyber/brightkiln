"""Large matrices that are nearly all 0 (0.40), as `num.sparse`: only the other numbers are kept, so that a million equations fit where a full matrix would take terabytes
(Rust's ``num::sparse``).

    from brightkiln import num

    # a hundred springs in a row, each pulled by its neighbours
    a = num.sparse.diags([-1.0, 2.0, -1.0], [-1, 0, 1], shape=(100, 100))
    x = num.sparse.solve(a, num.ones(100))          # at once
    x = num.sparse.cg(a, num.ones(100)).x           # or step by step, for very large ones
    a @ x                                           # nearly all ones

The names are SciPy's where it has the same thing: `kron`, `block_array`, `cg`, `gmres`, `bicgstab`, `lsqr`, `save_npz` and `load_npz`, and ``indptr``, ``indices``, ``data`` and ``nnz``
of a matrix. A solver that does not get there is a `num.NumError` and never an answer that is not one. Matrices are of ``float32``, ``float64``, ``complex64`` or ``complex128``; whole numbers
become ``float64``.
"""
import ctypes
from collections import namedtuple as _namedtuple
from ctypes import POINTER, Structure, c_char_p, c_double, c_int32, c_int64, c_size_t, c_uint8, c_uint32, c_uint64, c_void_p

from ._num_autodiff import Var as _Var
from ._paths import fspath as _fspath
from .num import _A, _DTYPES, _L, _P, _PP, Array, _all, _check, _dtype, _index, _int64s, _new, _operand, _several, _sign, _take, arange, array as _array, searchsorted as _searchsorted

_PD, _PS = POINTER(c_double), POINTER(c_size_t)


class _CInfo(Structure):
    _fields_ = [("dtype", c_uint32), ("rows", c_size_t), ("columns", c_size_t), ("stored", c_size_t)]


class _CSteps(Structure):
    _fields_ = [("tolerance", c_double), ("most", c_size_t), ("help", c_uint32), ("restart", c_size_t)]


class _CSolved(Structure):
    _fields_ = [("steps", c_size_t), ("residual", c_double)]


class _M:
    """A `Sparse`, or the factors of one, as an argument, as `_A` is an array."""

    @staticmethod
    def from_param(a):
        return c_void_p(a._h.value)


_SOLVER = [_M, _A, _P, POINTER(_CSteps), _PP, POINTER(_CSolved)]
_sign({
    "bk_sparse_from_triplets": [c_size_t, c_size_t, _A, _A, _A, _PP],
    "bk_sparse_from_parts": [c_size_t, c_size_t, _A, _A, _A, _PP],
    "bk_sparse_from_diagonals": [c_size_t, c_size_t, POINTER(c_int64), _PP, c_size_t, _PP],
    "bk_sparse_from_blocks": [_PP, c_size_t, c_size_t, _PP],
    "bk_sparse_from_array": [_A, _PP],
    "bk_sparse_to_array": [_M, _PP],
    "bk_sparse_free": [_P],
    "bk_sparse_info": [_M, POINTER(_CInfo)],
    "bk_sparse_parts": [_M, _PP, _PP, _PP],
    "bk_sparse_get": [_M, c_size_t, c_size_t, _PD, _PD],
    "bk_sparse_diagonal": [_M, _PP],
    "bk_sparse_cast": [_M, c_uint32, _PP],
    "bk_sparse_prune": [_M, _PP],
    "bk_sparse_transpose": [_M, _PP],
    "bk_sparse_add": [_M, _M, _PP],
    "bk_sparse_sub": [_M, _M, _PP],
    "bk_sparse_mul": [_M, _M, _PP],
    "bk_sparse_scale": [_M, _A, c_int32, _PP],
    "bk_sparse_matmul": [_M, _A, _PP],
    "bk_sparse_matmul_sparse": [_M, _M, _PP],
    "bk_sparse_kronecker": [_M, _M, _PP],
    "bk_sparse_select": [_M, _P, _P, _PP],
    "bk_sparse_read": [c_char_p, c_size_t, c_uint64, _PP],
    "bk_sparse_load": [c_char_p, c_size_t, c_uint64, _PP],
    "bk_sparse_write": [_M, c_int32, POINTER(POINTER(c_uint8)), _PS],
    "bk_sparse_save": [_M, c_char_p, c_size_t, c_int32],
    "bk_sparse_conjugate_gradients": _SOLVER,
    "bk_sparse_gmres": _SOLVER,
    "bk_sparse_bicgstab": _SOLVER,
    "bk_sparse_least_squares": [_M, _A, c_double, *_SOLVER[2:]],
    "bk_sparse_solve": [_M, _A, _PP],
    "bk_sparse_cholesky": [_M, _PP],
    "bk_sparse_lu": [_M, _PP],
    "bk_sparse_factors_solve": [_M, _A, _PP],
    "bk_sparse_factors_parts": [_M, _PP, _PP, _PP, _PP],
    "bk_sparse_factors_ln_det": [_M, _PP, _PD, _PS],
    "bk_sparse_factors_free": [_P],
})
_L.bk_sparse_live_handles.restype, _L.bk_sparse_live_handles.argtypes = c_size_t, []

Solved = _namedtuple("Solved", "x steps residual")
Solved.__doc__ = """What a solver found: the unknowns, how many steps it took, and how long ``b - a @ x`` is as a part of the length of `b`, worked out from `x` at the end."""


def _made(fn, *args):
    """The matrix that a C call makes."""
    h = c_void_p()
    _check(fn(*args, ctypes.byref(h)))
    return Sparse._of(h)


def _shape(shape):
    try:
        m, n = shape
    except (TypeError, ValueError):
        raise ValueError(f"a matrix has two lengths, rows and columns, not {shape!r}") from None
    m, n = _index(m, "a length"), _index(n, "a length")
    if m < 0 or n < 0:
        raise ValueError(f"a length is negative: {(m, n)}")
    return m, n


def _places(key, n, what):
    """The places that an index, a slice, a list or a mask takes of `n`; None for all of them."""
    if isinstance(key, slice):
        r = range(*key.indices(n))
        return None if r == range(n) else arange(r.start, r.stop, r.step, dtype="int64")
    a = _operand(key)
    if a.ndim != 1:
        raise IndexError(f"{what} are taken by a number, a slice, a list of places or a mask, not {key!r}")
    places = a.tolist()
    if a.dtype == "bool":
        if len(places) != n:
            raise IndexError(f"a mask of {len(places)} for {n} {what}")
        places = [i for i, yes in enumerate(places) if yes]
    return _array([_at(i, n, what) for i in places], dtype="int64")


def _at(i, n, what):
    k = _index(i, "a place")
    if not -n <= k < n:
        raise IndexError(f"there is no place {k} among {n} {what}")
    return k + n if k < 0 else k


def _optional(a):
    return None if a is None else c_void_p(a._h.value)


class Sparse:
    """A matrix that is nearly all 0, of which only the other numbers are kept, made by `num.sparse.array`, `num.sparse.triplets`, `num.sparse.diags` and the others there. It does not
    change once it is made.

    ``a @ b`` is the matrix product, with a list, a full matrix or another sparse one. ``+`` and ``-`` take two sparse matrices, ``*`` too (place by place) or a number, and ``/`` a number.
    ``a[i, j]`` is a number, ``a[i]`` and ``a[:, j]`` a row and a column in full as a `num.Array`, and ``a[2:5]``, ``a[:, [3, 1]]`` and ``a[mask]`` are sparse matrices again."""

    __slots__ = ("_h", "__weakref__")
    __array_ufunc__ = None  # (so that `ndarray @ Sparse` asks `Sparse`)

    def __init__(self):
        raise TypeError("sparse matrices are made with num.sparse.array, num.sparse.triplets and the like")

    @classmethod
    def _of(cls, h):
        a = object.__new__(cls)
        a._h = h
        return a

    def __del__(self, _free=_L.bk_sparse_free):
        h = getattr(self, "_h", None)
        if h:
            self._h = None
            _free(h)

    @staticmethod
    def live_handles():
        """How many sparse matrices and factors are alive, for finding leaks."""
        return _L.bk_sparse_live_handles()

    def _info(self):
        i = _CInfo()
        _check(_L.bk_sparse_info(self, ctypes.byref(i)))
        return i

    @property
    def shape(self):
        """How many rows and columns there are."""
        i = self._info()
        return i.rows, i.columns

    @property
    def dtype(self):
        """The type of the numbers, such as ``"float64"``."""
        return _DTYPES[self._info().dtype][0]

    @property
    def nnz(self):
        """How many numbers are stored."""
        return self._info().stored

    def _part(self, k):
        h = [c_void_p() if i == k else None for i in range(3)]
        _check(_L.bk_sparse_parts(self, *(None if v is None else ctypes.byref(v) for v in h)))
        return Array._of(h[k])

    @property
    def indptr(self):
        """Where each row begins in `indices` and `data`, and where the last one ends."""
        return self._part(0)

    @property
    def indices(self):
        """The column of each stored number, from left to right in each row."""
        return self._part(1)

    @property
    def data(self):
        """The stored numbers, row by row."""
        return self._part(2)

    def triplets(self):
        """The stored numbers with their places: three arrays, the values, the rows and the columns, as `num.sparse.triplets` takes them."""
        starts, columns, values = _several(3, _L.bk_sparse_parts, self)
        return values, _searchsorted(starts[1:], arange(columns.size), side="right"), columns

    def toarray(self):
        """The matrix in full."""
        return _new(_L.bk_sparse_to_array, self)

    def diagonal(self):
        """The numbers from the top left down to the right, zeros too."""
        return _new(_L.bk_sparse_diagonal, self)

    def astype(self, dtype):
        """The matrix in another type."""
        return _made(_L.bk_sparse_cast, self, _dtype(dtype))

    def prune(self):
        """The matrix without the zeros that are stored in it, such as where a sum came to 0."""
        return _made(_L.bk_sparse_prune, self)

    @property
    def T(self):
        """Rows and columns changed over."""
        return _made(_L.bk_sparse_transpose, self)

    def conj(self):
        """The matrix with its complex numbers conjugated."""
        return self._with(Array.conj) if self.dtype.startswith("complex") else self

    def _with(self, f):
        starts, columns, values = _several(3, _L.bk_sparse_parts, self)
        return from_parts(starts, columns, f(values), self.shape)

    def scale_rows(self, by):
        """Each row times its own number."""
        return self._scaled(by, 0, self.shape[0])

    def scale_columns(self, by):
        """Each column times its own number."""
        return self._scaled(by, 1, self.shape[1])

    def _scaled(self, by, columns, n):
        by = _operand(by)
        if by.shape != (n,):
            raise ValueError(f"{n} numbers are needed, not an array of shape {by.shape}")
        return _made(_L.bk_sparse_scale, self, by, columns)

    def __getitem__(self, key):
        m, n = self.shape
        if not isinstance(key, tuple):
            key = (key, slice(None))
        if len(key) != 2:
            raise IndexError(f"a matrix has two axes, and this names {len(key)}")
        row, column = key
        if hasattr(row, "__index__") and hasattr(column, "__index__"):
            re, im = c_double(), c_double()
            _check(_L.bk_sparse_get(self, _at(row, m, "rows"), _at(column, n, "columns"), ctypes.byref(re), ctypes.byref(im)))
            return complex(re.value, im.value) if self.dtype.startswith("complex") else re.value
        one = hasattr(row, "__index__") or hasattr(column, "__index__")
        rows = _places([row] if hasattr(row, "__index__") else row, m, "rows")
        columns = _places([column] if hasattr(column, "__index__") else column, n, "columns")
        part = _made(_L.bk_sparse_select, self, _optional(rows), _optional(columns))
        return part.toarray().reshape(-1) if one else part

    def _other(self, other, fn):
        return _made(fn, self, other) if isinstance(other, Sparse) else NotImplemented

    def __add__(self, other):
        return self._other(other, _L.bk_sparse_add)

    def __sub__(self, other):
        return self._other(other, _L.bk_sparse_sub)

    def __mul__(self, other):
        if isinstance(other, Sparse):
            return self._other(other, _L.bk_sparse_mul)
        by = _number(other, self.dtype)
        return NotImplemented if by is None else _made(_L.bk_sparse_scale, self, by, 0)

    __rmul__ = __mul__

    def __truediv__(self, other):
        by = None if isinstance(other, Sparse) else _number(other, self.dtype)
        return NotImplemented if by is None else self._with(lambda v: v / by)

    def __neg__(self):
        return self * -1

    def __matmul__(self, other):
        if isinstance(other, Sparse):
            return self._other(other, _L.bk_sparse_matmul_sparse)
        if isinstance(other, _Var):
            return NotImplemented
        return _new(_L.bk_sparse_matmul, self, _operand(other))

    def __rmatmul__(self, other):
        # (on its side: the matrix has its rows at hand, and not its columns)
        return _new(_L.bk_sparse_matmul, self.T, _operand(other).T).T

    def __repr__(self):
        i = self._info()
        return f"<sparse matrix of {i.rows} x {i.columns}, {i.stored} numbers stored, {self.dtype}>"


def _number(v, dtype):
    """One number as an array of the matrix's type, or complex if it is; None if it is none."""
    if isinstance(v, Array):
        return v if v.ndim == 0 else None
    if isinstance(v, (bool, int, float, complex)) or getattr(v, "shape", None) == ():
        v = v if isinstance(v, (bool, int, float, complex)) else v.item()
        if isinstance(v, complex) and not dtype.startswith("complex"):
            dtype = "complex64" if dtype == "float32" else "complex128"
        return _array(v, dtype=dtype)
    return None


# ------------------------------------------------------------------ making them

def array(a):
    """A sparse matrix from a full one (an array, lists, anything that `num.array` takes), or from one of SciPy's in any layout: the numbers that are not 0."""
    if isinstance(a, Sparse):
        return a
    if hasattr(a, "tocsr"):
        a = a.tocsr()
        return from_parts(a.indptr, a.indices, a.data, a.shape)
    return _made(_L.bk_sparse_from_array, _operand(a))


def triplets(values, rows, columns, shape):
    """A matrix from numbers and the row and column of each, in any order. Numbers for the same place are added up."""
    return _made(_L.bk_sparse_from_triplets, *_shape(shape), _operand(rows), _operand(columns), _operand(values))


def from_parts(indptr, indices, data, shape):
    """A matrix from its parts: row ``i`` is what lies from ``indptr[i]`` to ``indptr[i + 1]`` in `indices`, the columns, and `data`, the numbers ("compressed sparse rows")."""
    return _made(_L.bk_sparse_from_parts, *_shape(shape), _operand(indptr), _operand(indices), _operand(data))


def eye(n, dtype="float64"):
    """Ones from the top left to the bottom right of a square, and zeros."""
    return diags([_array(1, dtype=dtype)], [0], (n, n))


def diags(diagonals, offsets=(0,), shape=None):
    """A matrix from diagonals: number 0 of `offsets` begins at the top left, 1 a column to the right of that, -1 a row below it. Each has as many numbers as that diagonal has places, or is one
    number for all of them. Without a `shape`, it is the square that the first diagonal fits."""
    offsets = [_index(k, "an offset") for k in offsets]
    diagonals = [_operand(d) for d in diagonals]
    if len(offsets) != len(diagonals) or not offsets:
        raise ValueError(f"{len(diagonals)} diagonals with {len(offsets)} offsets")
    if shape is None:
        if diagonals[0].ndim == 0:
            raise ValueError("a shape is needed if the first diagonal is one number")
        shape = (diagonals[0].size + abs(offsets[0]),) * 2
    (places, n), (keep, all_, _) = _int64s(offsets, "an offset"), _all(diagonals)
    return _made(_L.bk_sparse_from_diagonals, *_shape(shape), places, all_, n)


def block_array(blocks):
    """A matrix put together from others, given as rows of blocks. ``None`` is a block of zeros; each row and column of blocks needs one that is there, to know its size."""
    rows = [[None if b is None else array(b) for b in row] for row in blocks]
    wide = len(rows[0]) if rows else 0
    if not wide or any(len(r) != wide for r in rows):
        raise ValueError("the blocks are needed as rows of one length")
    flat = [None if b is None else b._h.value for r in rows for b in r]
    return _made(_L.bk_sparse_from_blocks, (c_void_p * len(flat))(*flat), len(rows), wide)


def kron(a, b):
    """Kronecker's product: each number of `a` becomes a block, `b` times that number. With the matrix of a line and `eye` it makes those of grids:
    ``kron(line, eye(n)) + kron(eye(n), line)``."""
    return _made(_L.bk_sparse_kronecker, array(a), array(b))


def load_npz(file, max_bytes=None):
    """Reads a file that SciPy's `save_npz` or this one made, in any of SciPy's layouts; `file` is a path or the file's ``bytes``. `max_bytes` is the most that one array in it may have (1 GiB)."""
    most = 0 if max_bytes is None else _index(max_bytes, "max_bytes")
    if most < 0 or max_bytes == 0:
        raise ValueError("max_bytes must be more than 0")
    if isinstance(file, (bytes, bytearray, memoryview)):
        return _made(_L.bk_sparse_read, bytes(file), len(file), most)
    p = _fspath(file)
    return _made(_L.bk_sparse_load, p, len(p), most)


def save_npz(path, a, compressed=True):
    """Writes an ``.npz`` file that SciPy's `load_npz` reads, over any that is there. The name is taken as it is."""
    p = _fspath(path)
    _check(_L.bk_sparse_save(array(a), p, len(p), bool(compressed)))


def npz_bytes(a, compressed=True):
    """The bytes of such a file."""
    return _take(_L.bk_sparse_write, array(a), bool(compressed))


# ------------------------------------------------------------------ equations

_HELP = {"diagonal": 0, None: 1, "incomplete": 2}


def _solver(fn, a, b, *more, x0, rtol, maxiter, help, restart=None):
    if help not in _HELP:
        raise ValueError(f"help must be 'diagonal', 'incomplete' or None, not {help!r}")
    if not rtol > 0:
        raise ValueError(f"rtol must be more than 0, not {rtol}")
    counts = []
    for name, v in ("maxiter", maxiter), ("restart", restart):
        v = 0 if v is None else _index(v, name)
        if v < 0 or v == 0 and (maxiter if name == "maxiter" else restart) is not None:
            raise ValueError(f"{name} must be more than 0")
        counts.append(v)
    how, solved = _CSteps(rtol, counts[0], _HELP[help], counts[1]), _CSolved()
    x0 = None if x0 is None else _operand(x0)
    h = c_void_p()
    _check(fn(array(a), _operand(b), *more, _optional(x0), ctypes.byref(how), ctypes.byref(h), ctypes.byref(solved)))
    return Solved(Array._of(h), solved.steps, solved.residual)


def cg(a, b, x0=None, rtol=1e-10, maxiter=None, help="diagonal"):
    """Solves ``a @ x == b`` step by step for a symmetric matrix (Hermitian, if complex) whose eigenvalues are above 0, such as those of grids, springs and heat ("conjugate gradients"): the quickest
    for these, and the one that needs least memory.

    `x0` is where to begin, if there is a guess. It ends when ``b - a @ x`` is no longer than the part `rtol` of `b`, and gives up after `maxiter` steps (ten for each unknown, and at least 1,000).
    `help` makes the way shorter: ``"diagonal"`` costs next to nothing, ``"incomplete"`` takes about twice as long a step and often a third as many of them."""
    return _solver(_L.bk_sparse_conjugate_gradients, a, b, x0=x0, rtol=rtol, maxiter=maxiter, help=help)


def gmres(a, b, x0=None, rtol=1e-10, maxiter=None, help="diagonal", restart=None):
    """Solves ``a @ x == b`` step by step for any square matrix, as `cg` does for symmetric ones. It keeps a vector for each step, and begins anew after `restart` of them (50). `maxiter` counts steps,
    not rounds of `restart` as SciPy's does."""
    return _solver(_L.bk_sparse_gmres, a, b, x0=x0, rtol=rtol, maxiter=maxiter, help=help, restart=restart)


def bicgstab(a, b, x0=None, rtol=1e-10, maxiter=None, help="diagonal"):
    """Solves ``a @ x == b`` step by step for any square matrix with little memory. `gmres` is steadier."""
    return _solver(_L.bk_sparse_bicgstab, a, b, x0=x0, rtol=rtol, maxiter=maxiter, help=help)


def lsqr(a, b, damp=0.0, x0=None, rtol=1e-10, maxiter=None, help="diagonal"):
    """The `x` for which ``a @ x`` comes nearest to `b`, for a matrix of any shape. `damp` above 0 keeps the unknowns small. It ends when
    changing any one unknown could bring what is left down by no more than the part `rtol` of `b`. Where many `x` are equally good, as with fewer equations than unknowns, ``help=None`` gives the
    shortest."""
    return _solver(_L.bk_sparse_least_squares, a, b, damp, x0=x0, rtol=rtol, maxiter=maxiter, help=help)


def solve(a, b):
    """Solves ``a @ x == b`` at once, for a list `b` or for each column of a matrix (SciPy's `spsolve`). A matrix so nearly singular that its solution means nothing is an error. For one right side
    after another, keep what `lu` or `cholesky` gives."""
    return _new(_L.bk_sparse_solve, array(a), _operand(b))


class Factors:
    """What `num.sparse.lu` and `num.sparse.cholesky` give: triangles that solve the equations of their matrix for one right side after another.

    ``lower @ upper`` is the matrix with its rows in the order `rows` and its columns in the order `columns`: ``a[f.rows][:, f.columns]``."""

    __slots__ = ("_h", "__weakref__")

    def __init__(self):
        raise TypeError("factors are made with num.sparse.lu and num.sparse.cholesky")

    @classmethod
    def _made(cls, fn, a):
        h = c_void_p()
        _check(fn(array(a), ctypes.byref(h)))
        f = object.__new__(cls)
        f._h = h
        return f

    def __del__(self, _free=_L.bk_sparse_factors_free):
        h = getattr(self, "_h", None)
        if h:
            self._h = None
            _free(h)

    def solve(self, b):
        """The solution of ``a @ x == b``, for a list `b` or for each column of a matrix."""
        return _new(_L.bk_sparse_factors_solve, self, _operand(b))

    def _part(self, k):
        h = [c_void_p() if i == k else None for i in range(4)]
        _check(_L.bk_sparse_factors_parts(self, *(None if v is None else ctypes.byref(v) for v in h)))
        return (Sparse if k < 2 else Array)._of(h[k])

    @property
    def lower(self):
        """The lower triangle."""
        return self._part(0)

    @property
    def upper(self):
        """The upper triangle; after `cholesky`, the lower one on its side (conjugated)."""
        return self._part(1)

    @property
    def rows(self):
        """Which row of the matrix each row of the triangles is."""
        return self._part(2)

    @property
    def columns(self):
        """Which column of the matrix each column of the triangles is."""
        return self._part(3)

    @property
    def nnz(self):
        """How many numbers the triangles have."""
        stored = c_size_t()
        _check(_L.bk_sparse_factors_ln_det(self, None, None, ctypes.byref(stored)))
        return stored.value

    def slogdet(self):
        """The sign of the determinant (for complex matrices, a number at distance 1 from 0) and the natural logarithm of its size, which stay in range for matrices of any size."""
        sign, ln = c_void_p(), c_double()
        _check(_L.bk_sparse_factors_ln_det(self, ctypes.byref(sign), ctypes.byref(ln), None))
        return Array._of(sign).item(), ln.value

    def __repr__(self):
        return f"<factors of a sparse matrix, {self.nnz} numbers stored>"


def lu(a):
    """The two triangles of a square matrix, as `Factors` (SciPy's `splu`). Rows and columns are put in an order that keeps them sparse."""
    return Factors._made(_L.bk_sparse_lu, a)


def cholesky(a):
    """The triangle of a symmetric matrix (Hermitian, if complex) whose eigenvalues are above 0, as `Factors`, for half the work and memory of `lu`. The numbers above the diagonal are not looked at. Any
    other matrix is an error, which is also a way to find out."""
    return Factors._made(_L.bk_sparse_cholesky, a)

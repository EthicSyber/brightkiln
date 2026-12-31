"""Linear algebra (0.39), as `num.linalg`: equations, inverses, decompositions, eigenvalues and least squares, by the names of `numpy.linalg`
(Rust's ``num::linalg``). Whole numbers and booleans count as ``float64``; ``float32`` and complex numbers stay what they are.

    from brightkiln import num

    a = num.array([[2.0, 1.0], [1.0, 3.0]])
    x = num.linalg.solve(a, [3.0, 5.0])         # a @ x is [3, 5]
    values, vectors = num.linalg.eigh(a)

Matrices only: stacks of them go through ``@`` but not through this. A matrix that is singular, or so nearly that its last digits decide what the solution
is, is a `num.NumError` (NumPy gives numbers for the second kind, and they mean nothing).
"""
import ctypes
from collections import namedtuple as _namedtuple
from ctypes import POINTER, c_double, c_int32, c_size_t, c_uint32

from .num import _A, _L, _PP, _check, _index, _new, _operand, _several, _sign

_PD = POINTER(c_double)
_sign({
    "bk_array_matrix_power": [_A, c_uint32, _PP],
    "bk_linalg_solve": [_A, _A, _PP],
    "bk_linalg_inv": [_A, _PP],
    "bk_linalg_det": [_A, _PP],
    "bk_linalg_ln_det": [_A, _PP, _PD],
    "bk_linalg_lu": [_A, _PP, _PP, _PP],
    "bk_linalg_cholesky": [_A, _PP],
    "bk_linalg_qr": [_A, c_int32, _PP, _PP],
    "bk_linalg_svd": [_A, c_int32, _PP, _PP, _PP],
    "bk_linalg_svdvals": [_A, _PP],
    "bk_linalg_rank": [_A, _PD, POINTER(c_size_t)],
    "bk_linalg_cond": [_A, _PD],
    "bk_linalg_lstsq": [_A, _A, _PD, _PP, _PP, _PP, POINTER(c_size_t)],
    "bk_linalg_pinv": [_A, _PD, _PP],
    "bk_linalg_eigh": [_A, _PP, _PP],
    "bk_linalg_eigvalsh": [_A, _PP],
    "bk_linalg_eig": [_A, _PP, _PP],
    "bk_linalg_eigvals": [_A, _PP],
    "bk_linalg_norm": [_A, c_uint32, _PD],
})

Lu = _namedtuple("Lu", "order lower upper")
Lu.__doc__ = "What `linalg.lu` gives: row `i` of ``lower @ upper`` is row ``order[i]`` of the matrix."
Svd = _namedtuple("Svd", "U S Vh")
Svd.__doc__ = "What `linalg.svd` gives: columns, the singular values, and rows."
Lstsq = _namedtuple("Lstsq", "x residuals rank S")
Lstsq.__doc__ = "What `linalg.lstsq` gives: the solution, the sum of the squares of what is left for each column of the right side, the rank, and the singular values."


def _cut(rcond):
    return None if rcond is None else ctypes.byref(c_double(rcond))


def solve(a, b):
    """The solution of ``a @ x == b``, for a list `b` or for each column of a matrix."""
    return _new(_L.bk_linalg_solve, _operand(a), _operand(b))


def inv(a):
    """The inverse of a square matrix. For ``inv(a) @ b``, `solve` is quicker and more exact."""
    return _new(_L.bk_linalg_inv, _operand(a))


def det(a):
    """The determinant of a square matrix: infinite if it is too large for the type, and 0 if it is too small."""
    return _new(_L.bk_linalg_det, _operand(a)).item()


def slogdet(a):
    """The determinant as its sign and the natural logarithm of its size, which stay in range for matrices of any size."""
    ln = c_double()
    sign, = _several(1, _L.bk_linalg_ln_det, _operand(a), after=(ctypes.byref(ln),))
    return sign.item(), ln.value


def lu(a):
    """Takes a square matrix apart into triangles: ``(order, lower, upper)``. Singular ones too."""
    return Lu(*_several(3, _L.bk_linalg_lu, _operand(a)))


def cholesky(a):
    """The lower triangle `L` with ``L @ L.T == a``, for a symmetric matrix (or a Hermitian one, with ``L.T.conj()``) whose eigenvalues are all above 0; a `num.NumError` if
    they are not. Reads only the lower triangle."""
    return _new(_L.bk_linalg_cholesky, _operand(a))


def qr(a, mode="reduced"):
    """``(q, r)`` with ``q @ r == a``: `q` with columns of length 1 at right angles to each other, and `r` an upper triangle. With ``mode="complete"`` `q` is square."""
    if mode not in ("reduced", "complete"):
        raise ValueError(f"mode must be 'reduced' or 'complete', not {mode!r}")
    return tuple(_several(2, _L.bk_linalg_qr, _operand(a), mode == "complete"))


def svd(a, full_matrices=True):
    """The singular value decomposition: ``(U, S, Vh)``, with the singular values, largest first, in the list `S`. With ``full_matrices=False``, `U` and `Vh` have only a
    column and a row for each of them, and ``(U * S) @ Vh`` is the matrix."""
    return Svd(*_several(3, _L.bk_linalg_svd, _operand(a), bool(full_matrices)))


def svdvals(a):
    """The singular values alone, largest first, which takes less time."""
    return _new(_L.bk_linalg_svdvals, _operand(a))


def matrix_rank(a, rcond=None):
    """How many rows (or columns) are independent of each other: how many singular values are above `rcond` times the largest. None is NumPy's choice, the type's
    precision times the longer side."""
    n = c_size_t()
    _check(_L.bk_linalg_rank(_operand(a), _cut(rcond), ctypes.byref(n)))
    return n.value


def cond(a):
    """The condition number: the largest singular value divided by the smallest, infinite for a singular matrix."""
    v = c_double()
    _check(_L.bk_linalg_cond(_operand(a), ctypes.byref(v)))
    return v.value


def lstsq(a, b, rcond=None):
    """The `x` for which ``a @ x`` is nearest to `b` (least squares), and if more than one is, the shortest: ``(x, residuals, rank, S)``. Unlike NumPy's, `residuals` is there
    whatever the rank is."""
    rank = c_size_t()
    x, residuals, s = _several(3, _L.bk_linalg_lstsq, _operand(a), _operand(b), _cut(rcond), after=(ctypes.byref(rank),))
    return Lstsq(x, residuals, rank.value, s)


def pinv(a, rcond=None):
    """The pseudo-inverse of any matrix (Moore and Penrose's)."""
    return _new(_L.bk_linalg_pinv, _operand(a), _cut(rcond))


def eigh(a):
    """The eigenvalues of a symmetric (or Hermitian) matrix, smallest first, and an array with a column for each. Reads only the lower triangle."""
    return tuple(_several(2, _L.bk_linalg_eigh, _operand(a)))


def eigvalsh(a):
    """The eigenvalues alone of a symmetric (or Hermitian) matrix, smallest first."""
    return _new(_L.bk_linalg_eigvalsh, _operand(a))


def eig(a):
    """The eigenvalues of any square matrix, in no order, and an array with a column for each. Always complex numbers, where NumPy gives real ones if all are."""
    return tuple(_several(2, _L.bk_linalg_eig, _operand(a)))


def eigvals(a):
    """The eigenvalues alone of any square matrix, in no order, as complex numbers."""
    return _new(_L.bk_linalg_eigvals, _operand(a))


def matrix_power(a, n):
    """A square matrix times itself, `n` times over; for a negative `n`, its inverse."""
    a, n = _operand(a), _index(n, "n")
    if n < 0:
        a, n = inv(a), -n
    if n >= 2**32:
        raise ValueError(f"n is too large: {n}")
    return _new(_L.bk_array_matrix_power, a, n)


def norm(a, ord=None):
    """The size of an array: the square root of the sum of all squares, or by `ord` (for lists and matrices): 1, the largest sum of a column; ``inf``, the largest of a row;
    2, the largest singular value. For a list these are the sum of the sizes, the largest size, and its length."""
    a = _operand(a)
    if ord in (None, "fro"):
        which = 0
    elif ord in (1, 2, float("inf")):
        if a.ndim == 1 and ord != 2:
            sizes = abs(a if a.dtype != "bool" else a.astype("int64"))
            return float((sizes.sum() if ord == 1 else sizes.max()) if sizes.size else 0.0)
        which = 0 if a.ndim == 1 else {1: 1, 2: 3}.get(ord, 2)
    else:
        raise ValueError(f"ord must be None, 'fro', 1, 2 or inf, not {ord!r}")
    v = c_double()
    _check(_L.bk_linalg_norm(a, which, ctypes.byref(v)))
    return v.value

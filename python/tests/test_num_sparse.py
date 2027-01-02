"""`num.sparse` (0.40): against SciPy, where it is there, and the rest by hand: errors, and that nothing leaks. How exact the numbers are is tested in Rust; here it is that each argument and result
goes where it belongs."""
import gc
import math

import pytest
from brightkiln import _L, num

s = num.sparse


@pytest.fixture(autouse=True)
def nothing_left():
    def count():
        gc.collect()
        return num.Array.live_handles(), s.Sparse.live_handles(), _L.bk_buffer_live_handles()

    before = count()
    yield
    assert count() == before


@pytest.fixture
def np():
    return pytest.importorskip("numpy")


@pytest.fixture
def sci(np):
    pytest.importorskip("scipy")
    import scipy.sparse
    import scipy.sparse.linalg

    return scipy.sparse


def small():
    return s.triplets([4.0, 1.0, 1.0, 3.0, 2.0], [0, 0, 1, 1, 2], [0, 1, 0, 1, 2], (3, 3))


def line(n):
    return s.diags([-1.0, 2.0, -1.0], [-1, 0, 1], shape=(n, n))


def near(a, b, tol=1e-9):
    a, b = (v.tolist() if hasattr(v, "tolist") else v for v in (a, b))
    if isinstance(a, list):
        assert len(a) == len(b)
        for x, y in zip(a, b):
            near(x, y, tol)
    else:
        assert abs(a - b) <= tol * (1 + abs(b)), (a, b)


def test_made_and_taken_apart():
    a = small()
    assert (a.shape, a.nnz, a.dtype) == ((3, 3), 5, "float64")
    assert a.toarray().tolist() == [[4, 1, 0], [1, 3, 0], [0, 0, 2]]
    assert a.indptr.tolist() == [0, 2, 4, 5] and a.indices.tolist() == [0, 1, 0, 1, 2] and a.data.tolist() == [4, 1, 1, 3, 2]
    assert a.diagonal().tolist() == [4, 3, 2]
    for b in s.from_parts(a.indptr, a.indices, a.data, a.shape), s.triplets(*a.triplets(), a.shape), s.array(a.toarray()), s.array([[4.0, 1, 0], [1, 3, 0], [0, 0, 2]]):
        assert b.toarray().tolist() == a.toarray().tolist() and b.nnz == 5
    assert repr(a) == "<sparse matrix of 3 x 3, 5 numbers stored, float64>"
    assert s.array(a) is a
    # the same place twice, and whole numbers
    b = s.triplets([1, 2, 5], [0, 0, 1], [1, 1, 0], (2, 2))
    assert b.toarray().tolist() == [[0, 3], [5, 0]] and b.dtype == "float64"
    assert s.triplets([], [], [], (2, 4)).toarray().tolist() == [[0] * 4] * 2
    rows = s.triplets([1.0, 1.0, 1.0], [3, 0, 3], [0, 1, 2], (5, 3)).triplets()
    assert [v.tolist() for v in rows] == [[1, 1, 1], [0, 3, 3], [1, 0, 2]]
    assert [v.tolist() for v in s.triplets([], [], [], (2, 4)).triplets()] == [[], [], []]
    assert s.eye(3, "complex64").dtype == "complex64" and s.eye(2).toarray().tolist() == [[1, 0], [0, 1]]
    assert s.diags([[1, 2, 3], [4, 5]], [0, 1]).toarray().tolist() == [[1, 4, 0], [0, 2, 5], [0, 0, 3]]
    assert s.diags([7], [-1], (3, 2)).toarray().tolist() == [[0, 0], [7, 0], [0, 7]]
    assert s.block_array([[s.eye(2), [[0], [5]]], [[[0, 5]], None]]).toarray().tolist() == [[1, 0, 0], [0, 1, 5], [0, 5, 0]]
    assert s.kron([[1, 2]], [[1, 0], [0, 3]]).toarray().tolist() == [[1, 0, 2, 0], [0, 3, 0, 6]]
    with pytest.raises(TypeError, match="made with"):
        s.Sparse()


def test_arithmetic():
    a, full = small(), small().toarray()
    b = s.triplets([1.0, -1.0], [2, 0], [0, 1], (3, 3))
    fb = b.toarray()
    for got, want in [(a + b, full + fb), (a - b, full - fb), (a * b, full * fb), (a * 2, full * 2), (0.5 * a, full * 0.5), (a / 3, full / 3), (-a, -full), (a.T, full.T)]:
        assert isinstance(got, s.Sparse) and got.toarray().tolist() == want.tolist()
    assert (a + b).nnz == 6 and (a + b).prune().nnz == 5
    assert (a @ b).toarray().tolist() == (full @ fb).tolist()
    x = num.array([1.0, 2.0, 3.0])
    assert (a @ x).tolist() == (a @ [1, 2, 3]).tolist() == (full @ x).tolist()
    assert (x @ a).tolist() == (x @ full).tolist() and ([1, 2, 3] @ b).tolist() == (x @ fb).tolist()
    m = num.array([[1.0, 2.0], [3.0, 4.0], [5.0, 6.0]])
    assert (a @ m).tolist() == (full @ m).tolist() and (m.T @ b).tolist() == (m.T @ fb).tolist()
    assert a.scale_rows([1, 2, 3]).toarray().tolist() == [[4, 1, 0], [2, 6, 0], [0, 0, 6]]
    assert a.scale_columns([1, 2, 3]).toarray().tolist() == [[4, 2, 0], [1, 6, 0], [0, 0, 6]]
    c = a * 1j
    assert c.dtype == "complex128" and c.conj()[0, 0] == -4j and a.conj() is a
    f = a.astype("float32")
    assert (f * 2).dtype == "float32" and (f * 2j).dtype == "complex64" and (f + a).dtype == "float64" and (f @ num.ones(3, "float32")).dtype == "float32"
    for bad in (lambda: a * "x", lambda: a + 1, lambda: a + full, lambda: 1 / a, lambda: a / a, lambda: full * a):
        with pytest.raises(TypeError):
            bad()
    for bad in (lambda: a + s.eye(4), lambda: a @ s.eye(4), lambda: a @ [1.0], lambda: a.scale_rows([1.0]), lambda: a.scale_rows(2), lambda: a.astype("int32")):
        with pytest.raises(ValueError):
            bad()


def test_parts():
    a, full = small(), small().toarray()
    assert a[0, 1] == 1 and type(a[0, 2]) is float and a[-1, -1] == 2 and (a * 1j)[1, 1] == 3j
    assert a[1].tolist() == a[1, :].tolist() == [1, 3, 0] and a[:, 0].tolist() == [4, 1, 0] and a[-1].shape == (3,)
    for key in (slice(1, None), slice(None, None, -1), slice(0, 0), [2, 0, 2], [True, False, True], num.array([2, 1]), num.array([False, True, True])):
        places = range(3)[key] if isinstance(key, slice) else list(key) if isinstance(key, list) else key.tolist()
        places = [i for i, yes in enumerate(places) if yes] if True in [p is True for p in places] else places
        assert a[key].toarray().tolist() == [full[i].tolist() for i in places]
        assert a[:, key].toarray().tolist() == a.T[key].T.toarray().tolist()
    assert a[1:, [0, 2]].toarray().tolist() == [[1, 0], [0, 2]]
    for bad in ((3, 0), (0, -4), 3, [5], [True], (0, 0, 0), [[1]], "x"):
        with pytest.raises((IndexError, TypeError)):
            a[bad]
    with pytest.raises(TypeError):
        a[0, 0] = 1


def test_solvers():
    n = 200
    a, b = line(n), num.arange(n, dtype="float64")
    want = num.linalg.solve(a.toarray(), b)
    near(s.solve(a, b), want, 1e-9)
    for f in s.cg, s.gmres, s.bicgstab, s.lsqr:
        for help in ("diagonal", None, "incomplete"):
            if f is s.lsqr and help == "incomplete":
                with pytest.raises(num.NumError):
                    f(a, b, help=help)
                continue
            r = f(a, b, help=help, maxiter=5000)
            near(r.x, want, 1e-5)
            assert r.residual <= (1e-8 if f is s.lsqr else 1e-10) and 0 < r.steps <= 5000
        assert f(a, b, x0=want, rtol=1e-6).steps <= 1
    assert s.cg(a, b, help="incomplete").steps < 5 < s.cg(a, b).steps
    with pytest.raises(num.NumError) as e:
        s.cg(a, b, maxiter=5)
    assert e.value.kind == "limit"
    firm = a + s.eye(n) * 0.1
    assert s.gmres(firm, b, restart=5).steps > s.gmres(firm, b, restart=200).steps
    # more equations than unknowns, and damp
    tall = [[1.0, 0], [1, 1], [1, 2], [1, 3]]
    near(s.lsqr(tall, [1, 3, 5, 7.5]).x, num.linalg.lstsq(tall, [1, 3, 5, 7.5]).x)
    near(s.lsqr([[2.0]], [1.0], damp=1).x, [0.4])
    for bad in (dict(help="x"), dict(rtol=0), dict(rtol=-1), dict(maxiter=0), dict(maxiter=-1)):
        with pytest.raises(ValueError):
            s.cg(a, b, **bad)
    with pytest.raises(ValueError):
        s.gmres(a, b, restart=0)
    with pytest.raises(num.NumError):
        s.solve([[1.0, 1], [1, 1]], [1, 2])


def test_factors():
    a = s.triplets([4.0, 1.0, 2.0, 3.0, 2.0], [0, 0, 1, 1, 2], [2, 1, 0, 1, 2], (3, 3))
    f = s.lu(a)
    near(a @ f.solve([1, 2, 3]), [1, 2, 3])
    assert f.solve(num.eye(3)).shape == (3, 3)
    near((f.lower @ f.upper).toarray(), a[f.rows][:, f.columns].toarray())
    sign, ln = f.slogdet()
    near(sign * math.exp(ln), num.linalg.det(a.toarray()))
    assert f.nnz == f.lower.nnz + f.upper.nnz - 3 and repr(f).startswith("<factors")
    c = s.cholesky(small())
    near((c.lower @ c.upper).toarray(), small()[c.rows][:, c.columns].toarray())
    sign, ln = c.slogdet()
    assert sign == 1 and abs(math.exp(ln) - 22) < 1e-12 and c.nnz == 4
    # Hermitian
    h = s.array([[2, 1j], [-1j, 3]])
    c = s.cholesky(h)
    near((c.lower @ c.upper).toarray(), h[c.rows][:, c.columns].toarray())
    near(h @ c.solve([1, 2]), [1, 2])
    with pytest.raises(num.NumError):
        s.cholesky(-small())
    with pytest.raises(num.NumError, match="complex"):
        f.solve([1j, 2, 3])
    with pytest.raises(TypeError):
        s.Factors()


def test_files(tmp_path):
    a = small()
    p = tmp_path / "ä.npz"
    for compressed in (True, False):
        s.save_npz(p, a, compressed)
        for b in s.load_npz(p), s.load_npz(str(p)), s.load_npz(p.read_bytes()), s.load_npz(s.npz_bytes(a, compressed)):
            assert b.toarray().tolist() == a.toarray().tolist()
    for t in "float32", "complex64", "complex128":
        assert s.load_npz(s.npz_bytes(a.astype(t))).dtype == t
    with pytest.raises(OSError):
        s.load_npz(tmp_path / "none.npz")
    with pytest.raises(num.NumError) as e:
        s.load_npz(b"PK")
    assert e.value.kind == "decode"
    with pytest.raises(num.NumError) as e:
        s.load_npz(s.npz_bytes(s.eye(1000)), max_bytes=100)
    assert e.value.kind == "limit"
    with pytest.raises(ValueError):
        s.load_npz(p, max_bytes=0)


def test_wrong():
    for bad in (
        lambda: s.triplets([1.0], [5], [0], (2, 2)),
        lambda: s.triplets([1.0], [-1], [0], (2, 2)),
        lambda: s.triplets([1.0], [0.5], [0], (2, 2)),
        lambda: s.triplets([1.0, 2], [0], [0], (2, 2)),
        lambda: s.triplets([1.0], [0], [0], (2, -2)),
        lambda: s.triplets([1.0], [0], [0], 4),
        lambda: s.from_parts([0, 1], [5], [1.0], (1, 2)),
        lambda: s.from_parts([0, 2], [0], [1.0], (1, 2)),
        lambda: s.diags([1.0], [0]),
        lambda: s.diags([1.0], [0, 1], (2, 2)),
        lambda: s.block_array([]),
        lambda: s.block_array([[None]]),
        lambda: s.block_array([[s.eye(1)], [s.eye(1), s.eye(1)]]),
        lambda: s.array([1.0, 2.0]),
        lambda: s.triplets([1.0], [0], [0], (2**62, 2**62)),
    ):
        with pytest.raises(ValueError):
            bad()


def test_beside_scipy(np, sci, tmp_path):
    rng = np.random.default_rng(3)
    for dtype in np.float32, np.float64, np.complex128:
        full = np.where(rng.random((40, 30)) < 0.1, rng.normal(size=(40, 30)), 0).astype(dtype)
        if dtype is np.complex128:
            full = full * (1 + 2j)
        want, a = sci.csr_array(full), s.array(full)
        for other in want, sci.coo_matrix(full), sci.csc_array(full):
            assert np.array_equal(np.asarray(s.array(other).toarray()), full)
        assert np.array_equal(np.asarray(a.indptr), want.indptr) and np.array_equal(np.asarray(a.indices), want.indices)
        assert a.dtype == want.dtype.name and np.array_equal(np.asarray(a.data), want.data)
        back = sci.csr_array((np.asarray(a.data), np.asarray(a.indices), np.asarray(a.indptr)), shape=a.shape)
        assert (back != want).nnz == 0
        x = rng.normal(size=30).astype(dtype)
        assert np.allclose(np.asarray(a @ x), want @ x, rtol=1e-5) and np.allclose(np.asarray((full[:, 0] @ a)), full[:, 0] @ want, rtol=1e-5)
        assert np.allclose(np.asarray((a.T @ a).toarray()), (want.T @ want).toarray(), rtol=1e-4, atol=1e-6)
        for layout in "csr", "csc", "coo":
            sci.save_npz(tmp_path / "a.npz", want.asformat(layout))
            assert np.array_equal(np.asarray(s.load_npz(tmp_path / "a.npz").toarray()), full)
        s.save_npz(tmp_path / "b.npz", a)
        assert (sci.load_npz(tmp_path / "b.npz") != want).nnz == 0
    n = 300
    # not sci.random_array: its argument for the generator has another name before SciPy 1.15 (Python 3.9 has 1.13)
    a = sci.csr_array(np.where(rng.random((n, n)) < 0.02, rng.random((n, n)), 0) + np.eye(n) * 3)
    b = rng.normal(size=n)
    want = sci.linalg.spsolve(a.tocsc(), b)
    for x in s.solve(a, b), s.lu(a).solve(b), s.gmres(a, b).x, s.bicgstab(a, b).x:
        assert np.allclose(np.asarray(x), want, rtol=1e-6, atol=1e-7)

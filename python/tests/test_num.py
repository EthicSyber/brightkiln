"""`brightkiln.num` (0.39): arrays against NumPy, where it is there (types, values, slices, files byte for byte), and the rest by hand: errors,
what differs from NumPy, and that nothing leaks. The functions themselves are tested in Rust."""
import copy
import gc
import math
import pickle
import random
import zipfile

import pytest
from brightkiln import _L, num

DTYPES = ["bool", "int8", "int16", "int32", "int64", "uint8", "uint16", "uint32", "uint64", "float32", "float64", "complex64", "complex128"]


@pytest.fixture(autouse=True)
def nothing_left():
    def count():
        gc.collect()
        return num.Array.live_handles(), num.Npz.live_handles(), _L.bk_buffer_live_handles()

    before = count()
    yield
    assert count() == before


@pytest.fixture
def np():
    return pytest.importorskip("numpy")


def same(np, a, b):
    """An `Array` (or a number) is what NumPy has."""
    got = np.asarray(a)
    b = np.asarray(b)
    if isinstance(a, num.Array):
        assert (a.dtype, a.shape) == (b.dtype.name, b.shape)
        assert (a.size, a.ndim) == (b.size, b.ndim)
    np.testing.assert_array_equal(got, b)


def some(np, rng, dtype, shape):
    """Small numbers of a type, in an order of memory that differs."""
    n = rng.integers(-3 if dtype[0] in "ifc" else 0, 2 if dtype == "bool" else 5, shape)
    a = n.astype(dtype)
    if dtype[0] in "fc":
        a = a + np.asarray(0.5, dtype)
    if dtype[0] == "c":
        a = (a + 1j * rng.integers(-2, 3, shape)).astype(dtype)
    return a


def test_numbers_in_and_out(np):
    rng = np.random.default_rng(1)
    for d in DTYPES:
        for shape in [(), (3,), (2, 3), (2, 1, 4), (0,), (2, 0, 3), (0, 2)]:
            a = some(np, rng, d, shape)
            b = num.array(a)
            same(np, b, a)
            assert (b.tolist(), b.tobytes()) == (a.tolist(), a.tobytes())
            same(np, num.array(b.tolist(), d) if a.size else b, a)
            assert (num.npy_bytes(b), num.load(num.npy_bytes(b)).same(b)) == (npy(np, a), True)
            if a.ndim > 1:  # another order in memory
                same(np, num.array(a.T), a.T)
                same(np, num.array(a[::-1, ..., ::-1]), a[::-1, ..., ::-1])
    back = np.asarray(num.array([1, 2]))
    back[0] = 5  # (its own copy)
    assert back.tolist() == [5, 2]
    with pytest.raises(ValueError, match="other order"):
        num.array(np.arange(3, dtype=">i4"))
    with pytest.raises(TypeError, match="not read here"):
        num.array(np.zeros(2, "float16"))


def npy(np, a):
    import io

    f = io.BytesIO()
    np.save(f, a)
    return f.getvalue()


def test_every_operation_in_every_pair_of_types(np):
    rng = np.random.default_rng(2)
    import operator as o

    ops = [o.add, o.sub, o.mul, o.truediv, o.floordiv, o.mod, o.pow, o.and_, o.or_, o.xor, o.eq, o.ne, o.lt, o.le, o.gt, o.ge]
    done = 0
    for d in DTYPES:
        for e in DTYPES:
            a, b = some(np, rng, d, (3, 1, 4)), some(np, rng, e, (2, 4))
            x, y = num.array(a), num.array(b)
            for op in [*ops, "minimum", "maximum"]:
                f, g = (op, op) if callable(op) else (getattr(num, op), getattr(np, op))
                try:
                    with np.errstate(all="ignore"):
                        want = g(a, b)
                except (TypeError, ValueError):
                    with pytest.raises((num.NumError, TypeError)):
                        f(x, y)
                    continue
                try:
                    got = f(x, y)
                except num.NumError as err:
                    text = str(err)
                    allowed = "divided by 0" in text or "not fit" in text or "not numbers" in text or "complex" in text or "negative" in text
                    assert allowed, (d, e, op, text)
                    continue
                if want.dtype == "float16" or op is o.truediv and want.dtype != got.dtype:
                    assert got.dtype == "float64"  # (whole numbers divided; NumPy has smaller types for small ones)
                    want = a.astype("f8") / b.astype("f8")
                assert got.dtype == want.dtype.name, (d, e, op)
                if op is o.pow or got.dtype[0] == "c":  # (the last digits of the system's functions, and of complex quotients)
                    np.testing.assert_allclose(np.asarray(got), want, rtol=1e-5)
                else:
                    np.testing.assert_array_equal(np.asarray(got), want)
                done += 1
    assert done > 1800


def test_plain_numbers_take_the_arrays_type(np):
    for d in DTYPES[1:]:
        a = np.ones(3, d)
        for v in (True, 2, 1.5, 1 + 2j):
            same(np, num.array(a) + v, a + v)
            same(np, v * num.array(a), v * a)
    for v in (np.complex64(1 + 2j), np.complex128(1 + 2j)):  # (they have a `__float__` too)
        assert num.array([v, 1.5]).tolist() == [1 + 2j, 1.5 + 0j] and (num.array([1.0]) + v).tolist() == [2 + 2j]
    assert num.array([np.float32(1.5), 2]).dtype == "float64"
    assert (num.array([5], "uint8") < 300).tolist() == [True]
    assert (num.array([5], "uint8") == -1).tolist() == [False]
    assert (num.array([2**63 - 1]) < 2.0**80).tolist() == [True]
    big = num.array([2**63], "uint64")
    assert (big > num.array([-1])).tolist() == [True] and (num.array([2**63 - 1]) < big).tolist() == [True]
    with pytest.raises(OverflowError):
        num.array([5], "uint8") + 300
    a = np.arange(3)
    same(np, a + num.array([1, 2, 3]), [1, 3, 5])  # (NumPy's array first)
    same(np, num.array([1, 2, 3]) - a, [1, 1, 1])
    same(np, 2 - num.array([1, 2]), [1, 0])
    same(np, num.array([1, 2]) + [10, 20], [11, 22])


def test_random_slices(np):
    rng = random.Random(3)
    a0 = np.arange(120).reshape(4, 1, 5, 6)
    parts = 0
    for _ in range(4000):
        a = a0[tuple(slice(rng.randrange(5)) for _ in range(rng.randrange(3)))]
        if rng.random() < 0.3:
            a = a.transpose(rng.sample(range(4), 4))
        x = num.array(a)
        place = lambda: rng.choice([None, None, *range(-7, 8), 2**70, -(2**70)])  # noqa: E731
        key = tuple(
            rng.choice([rng.randrange(-4, 4), slice(place(), place(), rng.choice([None, 1, 2, -1, -3, 2**65])), slice(None), None, ...])
            for _ in range(rng.randrange(1, 5))
        )
        key = key[0] if len(key) == 1 else key
        try:
            want = a[key]
        except IndexError:
            with pytest.raises(IndexError):
                x[key]
            with pytest.raises(num.NumError):
                x[key] = 1
            continue
        got = x[key]
        same(np, got, want)
        parts += isinstance(got, num.Array)
        # and a change to it
        b = a.copy()
        v = np.arange(want.size).reshape(want.shape) - 7 if rng.random() < 0.5 else 9
        b[key], before = v, x.copy()
        x[key] = num.array(v) if rng.random() < 0.5 else v
        same(np, x, b)
        same(np, before, a)
    assert parts > 1000
    assert (num.array(a0)[1, 0, 2, -1], type(num.array(a0)[1, 0, 2, -1])) == (int(a0[1, 0, 2, -1]), int)


def test_a_change_never_shows_in_another_array():
    a = num.array([[1, 2], [3, 4]])
    b, t, c = a[0], a.T, copy.deepcopy(a)
    b[:] = 9
    a[1, 1] = 7
    assert (a.tolist(), b.tolist(), t.tolist(), c.tolist()) == ([[1, 2], [3, 7]], [9, 9], [[1, 3], [2, 4]], [[1, 2], [3, 4]])
    a[:] = a.T  # (itself, turned)
    assert a.tolist() == [[1, 3], [2, 7]]
    a += 1
    assert a.tolist() == [[2, 4], [3, 8]]


def test_masks_and_places(np):
    a = np.arange(-6, 6).reshape(3, 4)
    x = num.array(a)
    same(np, x[x > 0], a[a > 0])
    same(np, x[a > 0], a[a > 0])
    same(np, x[[2, 0, -1]], a[[2, 0, -1]])
    same(np, x[num.array([1])], a[[1]])
    same(np, x[[]], a[[]])
    same(np, x.take([3, 0], axis=-1), a.take([3, 0], axis=-1))
    same(np, num.where(x < 0, 0, x), np.where(a < 0, 0, a))
    same(np, num.where(x < 0, 0.5, x), np.where(a < 0, 0.5, a))
    same(np, num.nonzero(x), np.argwhere(a))
    x[x < 0] = -1
    a[a < 0] = -1
    same(np, x, a)
    assert 5 in x and 50 not in x
    for bad in ([5], [[9]]):
        with pytest.raises(IndexError):
            x[bad]
    with pytest.raises(TypeError):
        x[[0, 1], 2]
    with pytest.raises(TypeError):
        x[[0, 1]] = 2
    with pytest.raises(num.NumError, match="cast it first"):
        x[0] = 1.5
    with pytest.raises(num.NumError, match="does not fit"):
        num.zeros(2, "int8")[:] = num.array([300, 1])


def test_reductions(np):
    rng = np.random.default_rng(4)
    names = ["sum", "prod", "mean", "var", "std", "min", "max", "argmin", "argmax", "any", "all", "cumsum", "cumprod"]
    for d in DTYPES:
        a = some(np, rng, d, (3, 2, 4))
        x = num.array(a)
        for name in names:
            for axis in (None, 0, 1, -1):
                try:
                    got = getattr(x, name)(axis)
                except num.NumError as e:
                    assert d[0] == "c" and "complex" in str(e)
                    continue
                want = getattr(a, name)(axis)
                if name in ("mean", "var", "std"):  # (f64 here, whatever the type)
                    want = getattr(a.astype("c16" if d[0] == "c" else "f8"), name)(axis)
                np.testing.assert_allclose(np.asarray(got), want, rtol=1e-6)
                if axis is None and not name.startswith("cum"):
                    assert type(got) in (bool, int, float, complex)
                elif name not in ("mean", "var", "std"):
                    assert got.dtype == want.dtype.name, (d, name)
        if d[0] != "c":
            same(np, num.sort(x, 0), np.sort(a, 0))
            same(np, num.argsort(x), np.argsort(a, kind="stable"))
            v, n = num.unique(x, counts=True)
            wv, wn = np.unique(a, return_counts=True)
            same(np, v, wv)
            same(np, n, wn)
            for side in ("left", "right"):
                same(np, num.searchsorted(v, x[0], side), np.searchsorted(wv, a[0], side))
        same(np, num.count_nonzero(x, 1), np.count_nonzero(a, 1))
    assert num.array([1.0, 2.0, 3.0, 4.0]).var(ddof=1) == 5 / 3
    with pytest.raises(num.NumError):
        num.zeros(0).max()


def test_making_and_shaping(np):
    same(np, num.arange(5), np.arange(5))
    same(np, num.arange(5, 0, -2), np.arange(5, 0, -2))
    same(np, num.arange(0, 1, 0.25), np.arange(0, 1, 0.25))
    same(np, num.arange(3, dtype="uint8"), np.arange(3, dtype="uint8"))
    same(np, num.linspace(0, 2, 5), np.linspace(0, 2, 5))
    same(np, num.full((2, 3), 7), np.full((2, 3), 7))
    same(np, num.full(2, 1j), np.full(2, 1j))
    same(np, num.zeros((2, 0)), np.zeros((2, 0)))
    same(np, num.ones(3, "bool"), np.ones(3, "bool"))
    same(np, num.eye(3, "int32"), np.eye(3, dtype="int32"))
    a = np.arange(24).reshape(2, 3, 4)
    x = num.array(a)
    same(np, x.reshape(4, -1), a.reshape(4, -1))
    same(np, x.reshape((6, 4)), a.reshape(6, 4))
    same(np, x.transpose(1, 2, 0), a.transpose(1, 2, 0))
    same(np, x.T, a.T)
    same(np, x.swapaxes(0, -1), a.swapaxes(0, -1))
    same(np, x.flatten(), a.flatten())
    same(np, x[0].diagonal(1), a[0].diagonal(1))
    same(np, num.flip(x, 1), np.flip(a, 1))
    same(np, num.roll(x, -5, 2), np.roll(a, -5, 2))
    same(np, num.expand_dims(x, -1).squeeze(3), a)
    same(np, num.array([[[1]]]).squeeze(), 1)
    same(np, num.broadcast_to(x[0, 0], (2, 4)), np.broadcast_to(a[0, 0], (2, 4)))
    same(np, num.concat([x, x[:1]]), np.concatenate([a, a[:1]]))
    same(np, num.concat([num.ones(1, "int8"), num.ones(1, "uint8")]), np.concatenate([np.ones(1, "i1"), np.ones(1, "u1")]))
    same(np, num.stack([x, x], 1), np.stack([a, a], 1))
    same(np, num.array([x[0], x[1]]), a)
    same(np, x.clip(3, 9), a.clip(3, 9))
    same(np, x.astype("float32"), a.astype("float32"))
    same(np, x.astype(np.float64), a.astype(float))
    assert num.array([300.0, math.nan]).astype("uint8", clamp=True).tolist() == [255, 0]
    with pytest.raises(num.NumError):
        num.array([300]).astype("uint8")
    assert num.allclose(x, x + 1e-9) and not num.allclose(x, x + 1)


def test_functions(np):
    assert num.sin(1.0) == math.sin(1.0) and isinstance(num.exp(1), float)
    assert (num.log(0), num.gamma(5), num.hypot(3, 4), num.beta_inc(1, 1, 0.25)) == (-math.inf, 24.0, 5.0, 0.25)
    x = np.linspace(0.1, 0.9, 7)
    names = "sqrt exp exp2 expm1 log log2 log10 log1p cbrt sin cos tan asin acos atan sinh cosh tanh floor ceil trunc isnan isfinite"
    for name in names.split():
        f = getattr(np, name, None) or getattr(np, name.replace("a", "arc", 1))
        got = getattr(num, name)(num.array(x))
        np.testing.assert_allclose(np.asarray(got), f(x), rtol=1e-14)
        assert type(getattr(num, name)(0.5)) in (float, bool)
    assert num.sqrt(num.array([4], "int8")).dtype == "float64" and num.sin(num.ones(1, "float32")).dtype == "float32"
    assert num.floor(num.array([4], "int8")).dtype == "int8"
    np.testing.assert_allclose(np.asarray(num.exp(num.array([1j, 2]))), np.exp([1j, 2]), rtol=1e-15)
    assert num.sqrt(-4 + 0j) == 2j and num.angle(1j) == math.pi / 2
    with pytest.raises(num.NumError, match="complex"):
        num.sin(1j)
    same(np, num.atan2(num.array([1.0, 0.0]), -1.0) > 3, [False, True])
    assert num.wrapping_add(num.array([250], "uint8"), 10).tolist() == [4]
    assert abs(num.array([3 + 4j])).tolist() == [5.0]
    z = num.array([1 + 2j])
    assert (z.real.tolist(), z.imag.tolist(), z.conj().tolist()) == ([1.0], [2.0], [1 - 2j])
    assert num.array([0.5, 1.5]).round().tolist() == [0.0, 2.0]


def test_files(np, tmp_path):
    a = np.arange(6, dtype="<i4").reshape(2, 3)
    cases = [a, a.T.copy("F"), a.astype(">i4"), a.astype(">c16"), np.float64(3), np.zeros((0, 3)), a[::2, ::-1], np.array(True)]
    for i, c in enumerate(cases):
        p = tmp_path / f"é{i}.npy"
        np.save(p, c)
        same(np, num.load(p), c)
        num.save(p, num.array(np.ascontiguousarray(c).astype(c.dtype.newbyteorder("="))) if np.ndim(c) else num.array(c.item()))
        np.testing.assert_array_equal(np.load(p), c)
    for bad in (np.array(["x"]), np.array([None]), np.zeros(1, [("x", "f4")]), np.zeros(1, "M8[s]"), np.zeros(1, "f2")):
        np.save(tmp_path / "bad.npy", bad, allow_pickle=True)
        with pytest.raises(num.NumError) as e:
            num.load(tmp_path / "bad.npy")
        assert e.value.kind == "unsupported"
    arrays = {"a": num.array(a), "β/x": num.array(1.5)}
    for compressed in (False, True):
        p = tmp_path / "x.npz"
        num.save_npz(p, arrays, compressed)
        assert zipfile.ZipFile(p).testzip() is None and p.read_bytes() == num.npz_bytes(arrays, compressed)
        with np.load(p) as f:
            assert f.files == list(arrays)
            same(np, arrays["a"], f["a"])
        (np.savez_compressed if compressed else np.savez)(p, a, b=a > 2)
        with num.load(p) as f:
            assert (list(f), len(f), "b" in f, repr(f)) == (["b", "arr_0"], 2, True, "Npz(b, arr_0)")
            same(np, f["b"], a > 2)
            with pytest.raises(KeyError):
                f["c"]
    big = num.npz_bytes({"z": num.zeros(100_000)}, True)
    with num.load(big, max_bytes=1000) as f, pytest.raises(num.NumError) as e:
        f["z"]
    assert e.value.kind == "limit"
    assert num.load(big)["z"].size == 100_000
    with pytest.raises(OSError):
        num.load(tmp_path / "none.npy")
    with pytest.raises(OSError):
        num.save(tmp_path / "no" / "x.npy", a)
    good = num.npy_bytes(num.arange(4))
    for cut in range(len(good)):
        with pytest.raises(num.NumError):
            num.load(good[:cut])


def test_as_python_objects():
    a = num.array([[1, 2], [3, 4]])
    assert repr(a) == "Array([[1 2]\n       [3 4]], dtype=int64)" and str(num.array(1.5)) == "1.5"
    assert pickle.loads(pickle.dumps(a)).same(a) and copy.copy(a).same(a)
    assert [r.tolist() for r in a] == a.tolist() and len(a) == 2 and list(a[0]) == [1, 2]
    assert (int(a[1, 1]), float(num.array([2])), bool(num.array(0)), complex(num.array(1))) == (4, 2.0, False, 1)
    for wrong in (lambda: bool(a), lambda: a.item(), lambda: num.array([[1], [1, 2]]), lambda: num.array([1, [2]]), lambda: num.array(1, "text"),
                  lambda: a.reshape(3), lambda: a + num.zeros(3), lambda: a.sum(5), lambda: num.zeros(-1), lambda: num.load(b"nothing"),
                  lambda: num.npz_bytes({"a\0": a}), lambda: num.concat([]), lambda: num.load(b"PK", max_bytes=0)):
        with pytest.raises(ValueError):
            wrong()
    for wrong in (lambda: num.Array(), lambda: num.array("abc"), lambda: num.array([1.5], "int8"), lambda: a + "x", lambda: hash(a),
                  lambda: a["x"], lambda: a.sum(1.5), lambda: len(num.array(1)), lambda: num.array([None]), lambda: a[True]):
        with pytest.raises(TypeError):
            wrong()
    with pytest.raises(OverflowError):
        num.array([2**64])
    with pytest.raises(num.NumError) as e:
        num.array([2**62]) * 4
    assert e.value.kind == "limit"
    with pytest.raises(num.NumError, match="divided by 0"):
        num.array([1]) // 0
    assert num.array([2**63]).dtype == "uint64" and num.array([]).dtype == "float64" and num.array(b"ab").tolist() == [97, 98]
    with pytest.raises(num.NumError) as e:
        num.zeros((2**40, 2**40))
    assert e.value.kind == "limit"

"""`num.linalg`, `fft`, `random`, `stats`, `optimize`, `integrate` and `interpolate` (0.39): against NumPy and SciPy, where they are there, and the rest by hand: errors, functions
that raise, and that nothing leaks. How exact the numbers are is tested in Rust; here it is that each argument and result goes where it belongs."""
import copy
import gc
import inspect
import math
import pickle
import sys
import threading

import pytest
from brightkiln import _L, num

INF, NAN = math.inf, math.nan


@pytest.fixture(autouse=True)
def nothing_left():
    def count():
        gc.collect()
        return num.Array.live_handles(), num.random.live_handles(), num.interpolate.live_handles(), _L.bk_buffer_live_handles()

    before = count()
    yield
    assert count() == before


@pytest.fixture
def np():
    return pytest.importorskip("numpy")


@pytest.fixture
def sp(np):
    return pytest.importorskip("scipy")


def near(a, b, tol=1e-9):
    if hasattr(b, "tolist"):
        a = a.tolist() if hasattr(a, "tolist") else a
        b = b.tolist()
    if isinstance(b, (list, tuple)):
        assert len(a) == len(b)
        for x, y in zip(a, b):
            near(x, y, tol)
    else:
        assert a == b or a != a and b != b or abs(a - b) <= tol * max(1.0, abs(b)), (a, b)


def table(np, m, n, seed=1, dtype="float64"):
    r = np.random.default_rng(seed)
    a = r.normal(size=(m, n))
    if dtype.startswith("complex"):
        a = a + 1j * r.normal(size=(m, n))
    return a.astype(dtype)


# ------------------------------------------------------------------ products and linear algebra

def test_products(np):
    a, b = np.arange(6).reshape(2, 3), np.arange(12, dtype="float32").reshape(3, 4)
    x, y = num.array(a), num.array(b)
    r = x @ y
    assert (r.dtype, r.shape) == ("float64", (2, 4))
    near(r, a @ b)
    near(a.tolist() @ y, a @ b)
    near(x @ b, a @ b)
    assert (x[0] @ [1, 1, 1], num.matmul([1, 2], [3, 4]), type(num.matmul([1, 2], [3, 4]))) == (3, 11, int)
    near(num.outer([1, 2], [3, 4, 5]), np.outer([1, 2], [3, 4, 5]))
    assert num.trace([[1, 2], [3, 4]]) == 5
    near(num.array(np.ones((5, 2, 3))) @ np.ones((3, 2)), np.ones((5, 2, 3)) @ np.ones((3, 2)))
    with pytest.raises(num.NumError):
        x @ x
    with pytest.raises(num.NumError):
        num.array([[True]]) @ num.array([[True]])
    with pytest.raises(num.NumError) as e:
        num.array([200], "uint8") @ num.array([2], "uint8") if False else num.linalg.matrix_power([[10**6]], 5)
    assert e.value.kind == "limit"


@pytest.mark.parametrize("dtype", ["float32", "float64", "complex64", "complex128"])
def test_linear_algebra(np, dtype):
    a, tol = table(np, 5, 5, dtype=dtype), 1e-3 if dtype in ("float32", "complex64") else 1e-9
    b, la, x = table(np, 5, 2, 2, dtype), num.linalg, num.array(a)
    real = {"complex64": "float32", "complex128": "float64"}.get(dtype, dtype)
    s = la.solve(a, b)
    assert s.dtype == dtype
    near(s, np.linalg.solve(a, b), tol)
    near(la.solve(a, b[:, 0]), np.linalg.solve(a, b[:, 0]), tol)
    near(la.inv(a), np.linalg.inv(a), tol)
    near(la.det(a), complex(np.linalg.det(a)) if dtype[0] == "c" else float(np.linalg.det(a)), tol)
    sign, ln = la.slogdet(a)
    near([sign, ln], [v.item() for v in np.linalg.slogdet(a)], tol)
    order, low, up = la.lu(a)
    near(low @ up, a[np.asarray(order)], tol)
    assert order.dtype == "int64"
    h = a @ a.conj().T + np.eye(5, dtype=dtype)
    near(la.cholesky(h), np.linalg.cholesky(h), tol)
    tall = table(np, 6, 3, 3, dtype)
    q, r = la.qr(tall)
    assert (q.shape, r.shape) == ((6, 3), (3, 3))
    near(q @ r, tall, tol)
    q, r = la.qr(tall, "complete")
    assert (q.shape, r.shape) == ((6, 6), (6, 3))
    near(q @ r, tall, tol)
    u, w, v = la.svd(tall)
    assert (u.shape, w.shape, v.shape, w.dtype) == ((6, 6), (3,), (3, 3), real)
    near(w, np.linalg.svd(tall)[1], tol)
    near(la.svdvals(tall), np.linalg.svd(tall)[1], tol)
    u, w, v = la.svd(tall, full_matrices=False)
    near((u * w) @ v, tall, tol)
    assert la.matrix_rank(tall) == 3 and la.matrix_rank(tall, rcond=0.999999) == 1
    near(la.cond(a), float(np.linalg.cond(a)), max(tol, 1e-2 if real == "float32" else 0))
    got, want = la.lstsq(tall, table(np, 6, 2, 4, dtype)), np.linalg.lstsq(tall, table(np, 6, 2, 4, dtype), rcond=None)
    near(got.x, want[0], tol)
    near(got.residuals, want[1], tol)
    assert got.rank == want[2] == 3
    near(got.S, want[3], tol)
    near(la.pinv(tall), np.linalg.pinv(tall), tol)
    w, v = la.eigh(h)
    near(w, np.linalg.eigvalsh(h), tol)
    near(num.array(h) @ v, v * w, tol * 10)
    near(la.eigvalsh(h), np.linalg.eigvalsh(h), tol)
    w, v = la.eig(a)
    assert w.dtype == ("complex64" if real == "float32" else "complex128")
    near(x.astype(w.dtype) @ v, v * w, tol * 10)

    def key(z):
        return round(z.real, 2), round(z.imag, 2)

    near(sorted(la.eigvals(a).tolist(), key=key), sorted(np.linalg.eigvals(a).tolist(), key=key), tol * 10)
    for ord in (None, "fro", 1, 2, INF):
        near(la.norm(tall, ord), float(np.linalg.norm(tall, ord)), tol)
        if ord != "fro":
            near(la.norm(tall[:, 0], ord), float(np.linalg.norm(tall[:, 0], ord)), tol)


def test_linear_algebra_of_whole_numbers_and_errors(np):
    la = num.linalg
    near(la.solve([[2, 0], [0, 4]], [2, 2]), [1.0, 0.5])
    assert la.matrix_power([[1, 1], [1, 0]], 10).tolist() == [[89, 55], [55, 34]]
    near(la.matrix_power([[2.0]], -2), [[0.25]])
    assert la.norm([], 1) == 0.0 and la.slogdet([[0.0]]) == (0.0, -INF)
    for bad in (lambda: la.solve([[1, 2], [2, 4]], [1, 1]), lambda: la.inv([[1, 2, 3], [4, 5, 6]]), lambda: la.cholesky([[-1.0]]), lambda: la.det([1.0])):
        with pytest.raises(num.NumError):
            bad()
    for bad in (lambda: la.qr([[1.0]], "raw"), lambda: la.norm([1.0], 3), lambda: la.matrix_power([[1]], 2**40)):
        with pytest.raises(ValueError):
            bad()


# ------------------------------------------------------------------ transforms

def test_transforms(np):
    a, z = table(np, 6, 8), table(np, 6, 8, 2, "complex128")
    f = num.fft
    for name in ("fft", "ifft", "irfft"):
        for args in ({}, {"n": 5}, {"n": 12, "axis": 0}, {"axis": -2}):
            near(getattr(f, name)(z, **args), getattr(np.fft, name)(z, **args))
    near(f.rfft(a, 7, 0), np.fft.rfft(a, 7, 0))
    for name in ("fftn", "ifftn", "irfftn", "fft2", "ifft2"):
        for args in ({}, {"s": (4, 9), "axes": (0, 1)}, {"axes": (1, 0)}):
            near(getattr(f, name)(z, **args), getattr(np.fft, name)(z, **args))
    near(f.fftn(z, axes=1), np.fft.fft(z, axis=1))
    near(f.rfftn(a, (4, 6), (1, 0)), np.fft.rfftn(a, (4, 6), (1, 0)))
    near(f.fft([1, 2, 3]), np.fft.fft([1, 2, 3]))
    assert f.fft(num.ones(4, "float32")).dtype == "complex64"
    near(f.fftfreq(5, 0.1), np.fft.fftfreq(5, 0.1))
    near(f.rfftfreq(6), np.fft.rfftfreq(6))
    k = np.arange(15).reshape(3, 5)
    for axes in (None, 0, (1,), (0, 1)):
        assert f.fftshift(k, axes).tolist() == np.fft.fftshift(k, axes).tolist()
        assert f.ifftshift(k, axes).tolist() == np.fft.ifftshift(k, axes).tolist()
    assert f.fast_length(1000) >= 1000 and f.fftshift([True, False]).dtype == "bool"
    for bad in (lambda: f.fft([1.0], 0), lambda: f.fftn(z, (3,), (0, 1)), lambda: f.rfft(z), lambda: f.fft(z, axis=2)):
        with pytest.raises(ValueError):
            bad()


def test_convolutions(np):
    a, b = [1, 2, 3, 4, 5], [1, 0, -2]
    for mode in ("full", "same", "valid"):
        r = num.convolve(a, b, mode)
        assert r.dtype == "int64" and r.tolist() == np.convolve(a, b, mode).tolist()
        assert num.correlate(a, b, mode).tolist() == np.correlate(a, b, mode).tolist()
    near(num.convolve(num.ones((3, 3)), num.ones((2, 2)), "valid"), num.full((2, 2), 4.0))
    with pytest.raises(ValueError):
        num.convolve(a, b, "wrap")


# ------------------------------------------------------------------ random numbers and noise

def test_generators(np):
    ours, theirs = num.random.default_rng(42), np.random.default_rng(42)
    assert [ours.bits() for _ in range(5)] == [int(v) for v in theirs.bit_generator.random_raw(5)]
    assert ours.random(4).tolist() == theirs.random(4).tolist()
    assert ours.random() == theirs.random()
    spawned = np.random.Generator(np.random.PCG64(np.random.SeedSequence(42).spawn(3)[2]))
    assert num.random.Generator(42, stream=2).random(3).tolist() == spawned.random(3).tolist()


def test_a_generator_goes_on_from_its_state():
    g = num.random.Generator(7)
    g.normal(size=10)
    for h in (num.random.Generator.from_state(g.state), pickle.loads(pickle.dumps(g)), copy.copy(g), copy.deepcopy(g)):
        assert h.state == g.state and h.bits() == copy.copy(g).bits()
    assert num.random.Generator().bits() != num.random.Generator().bits()


def test_draws():
    g = num.random.Generator(3)
    dice = g.integers(1, 7, size=(100, 6))
    assert (dice.dtype, dice.shape, dice.min(), dice.max()) == ("int64", (100, 6), 1, 6)
    assert isinstance(g.integers(5), int) and 0 <= g.integers(5) < 5
    n = 20000
    for draw, mean, std in ((g.normal(5, 2, n), 5, 2), (g.uniform(1, 3, n), 2, 1 / 3**0.5), (g.exponential(4, n), 4, 4), (g.gamma(3, 2, n), 6, 12**0.5),
                            (g.beta(2, 2, n), 0.5, 0.05**0.5), (g.binomial(10, 0.3, n), 3, 2.1**0.5), (g.poisson(7, n), 7, 7**0.5),
                            (g.draw(num.stats.chi_squared(4), n), 4, 8**0.5)):
        assert draw.shape == (n,) and abs(draw.mean() - mean) < 5 * std / n**0.5 and abs(draw.std() / std - 1) < 0.05
    assert g.binomial(10, 0.5, 3).dtype == g.draw(num.stats.poisson(2), 2).dtype == "int64"
    assert isinstance(g.poisson(3.0), int) and isinstance(g.normal(), float) and isinstance(g.draw(num.stats.binomial(3, 0.5)), int)
    assert sorted(g.permutation(10)) == list(range(10))
    rows = g.permutation(num.arange(12).reshape(4, 3))
    assert sorted(rows.tolist()) == [[0, 1, 2], [3, 4, 5], [6, 7, 8], [9, 10, 11]]
    assert len(set(g.choice(50, 50, replace=False))) == 50
    assert set(g.choice([10, 20, 30], 200, p=[1, 0, 3])) == {10, 30}
    assert g.choice([5]) == 5 and g.choice(3) in (0, 1, 2) and g.choice([[1, 2]]).tolist() == [1, 2] and g.choice(4, 0).size == 0
    for bad in (lambda: g.normal(0, -1), lambda: g.integers(3, 3), lambda: g.choice(3, 4, replace=False), lambda: g.choice(3, 2, p=[1, 2]), lambda: g.choice(0),
                lambda: g.choice(3, 2, False, [1, 1, 1]), lambda: num.random.Generator(-1), lambda: num.random.Generator(1, 2**32), lambda: g.binomial(2.5, 0.5),
                lambda: num.random.Generator.from_state([1, 2])):
        with pytest.raises(ValueError):
            bad()


def test_noise():
    n = num.random.Noise(7)
    assert n(3.0) == 0.0 and n(2.0, 5.0) == 0.0 and n(1.0, 2.0, 3.0) == 0.0 and -1 <= n(0.5, 0.25) <= 1
    n = num.random.Noise(7, layers=4, finer=3.0, weaker=0.6)
    g = n.grid((3, 4), (2.0, 5.0), 0.3)
    near(g[1, 2], n(5.0 + 0.6, 2.0 + 0.3), 1e-15)
    near(n.grid(5, 1.5, 0.5)[3], n(3.0), 1e-15)
    assert n.grid((2, 2, 2)).shape == (2, 2, 2)
    for bad in (lambda: num.random.Noise(1, 0), lambda: num.random.Noise(1, 33), lambda: num.random.Noise(1, 2, 0.5), lambda: num.random.Noise(1, 2, 2, 0), lambda: n(),
                lambda: n(1, 2, 3, 4), lambda: n.grid((2, 2), (1.0,)), lambda: n.grid((1, 1, 1, 1)), lambda: num.random.Noise(-1)):
        with pytest.raises(ValueError):
            bad()


# ------------------------------------------------------------------ statistics

def test_distributions(sp):
    from scipy import stats

    s = num.stats
    for ours, theirs, xs in ((s.normal(2, 3), stats.norm(2, 3), (-4.0, 2.5, 30.0)), (s.uniform(1, 4), stats.uniform(1, 3), (0.0, 2.0, 5.0)),
                             (s.exponential(2), stats.expon(scale=2), (0.5, 9.0)), (s.gamma(2.5, 3), stats.gamma(2.5, scale=3), (1.0, 40.0)),
                             (s.beta(2, 5), stats.beta(2, 5), (0.1, 0.9)), (s.student_t(4), stats.t(4), (-3.0, 0.5)), (s.chi_squared(3), stats.chi2(3), (0.3, 20.0)),
                             (s.f(3, 8), stats.f(3, 8), (0.5, 6.0)), (s.binomial(12, 0.3), stats.binom(12, 0.3), (0.0, 3.0, 12.0)),
                             (s.poisson(4.5), stats.poisson(4.5), (0.0, 5.0, 20.0))):
        pdf = theirs.pmf if ours.discrete else theirs.pdf
        near(ours.pdf(num.array(xs)), [float(pdf(x)) for x in xs])
        for x in xs:
            near((ours.pdf(x), ours.cdf(x), ours.sf(x)), tuple(float(f(x)) for f in (pdf, theirs.cdf, theirs.sf)))
        for p in (0.01, 0.4, 0.99):
            near((ours.quantile(p), ours.quantile_above(p)), (float(theirs.ppf(p)), float(theirs.isf(p))))
        near((ours.mean, ours.var, ours.std), (float(theirs.mean()), float(theirs.var()), float(theirs.std())))
        assert ours.support == tuple(map(float, theirs.support()))
    assert repr(s.gamma(2.5, 3)) == "stats.gamma(2.5, 3)" and repr(s.poisson(4)) == "stats.poisson(4)"
    assert s.normal().cdf([0.0]).tolist() == [0.5] and s.normal().cdf(num.array(0.0)).shape == ()
    for bad in (lambda: s.normal(0, 0), lambda: s.binomial(3.5, 0.5), lambda: s.binomial(3, 2), lambda: s.normal(NAN)):
        with pytest.raises(ValueError):
            bad()


def test_quantiles_and_histograms(np):
    a = table(np, 7, 5)
    for q in (0.0, 0.3, 1, [0.1, 0.9], [[0.5, 0.2]]):
        for axis in (None, 0, -1):
            near(num.quantile(a, q, axis), np.quantile(a, q, axis))
    assert num.median([3, 1, 2]) == 2.0
    near(num.median(a, 1), np.median(a, 1))
    for args in ({}, {"bins": 4}, {"bins": 3, "range": (-1, 1)}, {"bins": [-1.0, 0.0, 0.5, 3.0]}, {"bins": 5, "density": True}, {"bins": [-3.0, 0.0, 4.0], "density": True}):
        got, want = num.histogram(a, **args), np.histogram(a, **args)
        near(got[0], want[0])
        near(got[1], want[1])
        assert got[0].dtype == ("float64" if args.get("density") else "int64")
    near(num.histogram(a, "auto")[1], np.histogram(a, "auto")[1])
    for bad in (lambda: num.quantile([], 0.5), lambda: num.quantile([1], 2.0), lambda: num.quantile([1], []), lambda: num.histogram([1], 0), lambda: num.histogram([1], "fd"),
                lambda: num.histogram([1], "auto", (0, 1)), lambda: num.histogram([1], [2, 1]), lambda: num.quantile([1j], 0.5)):
        with pytest.raises(ValueError):
            bad()


def test_summaries_and_lines(np, sp):
    from scipy import stats

    s, a = num.stats, table(np, 30, 3)
    x, y = a[:, 0], a[:, 0] * 0.5 + a[:, 1]
    d, t = s.describe(x), stats.describe(x)
    near((d.count, d.mean, d.std, d.min, d.max, d.skew, d.kurtosis), (30, float(t.mean), float(t.variance) ** 0.5, float(x.min()), float(x.max()), float(t.skewness), float(t.kurtosis)))
    near((d.quarter, d.median, d.three_quarters), tuple(map(float, np.quantile(x, [0.25, 0.5, 0.75]))))
    near(s.covariance(a), np.cov(a))
    near(s.covariance(a, ddof=0), np.cov(a, ddof=0))
    near(s.correlations(a), np.corrcoef(a))
    near(tuple(s.pearsonr(x, y)), tuple(map(float, stats.pearsonr(x, y))))
    near(tuple(s.spearmanr(x, y)), tuple(map(float, stats.spearmanr(x, y))))
    ours, theirs = s.linregress(x, y), stats.linregress(x, y)
    for n in ("slope", "intercept", "rvalue", "pvalue", "stderr", "intercept_stderr"):
        near(getattr(ours, n), float(getattr(theirs, n)))
    r = s.regression(x.reshape(30, 1), y)
    near(r.coefficients, [ours.intercept, ours.slope])
    near(r.errors, [ours.intercept_stderr, ours.stderr])
    near((r.t[1], r.p[1], r.r_squared, r.f_p, r.df), (ours.slope / ours.stderr, ours.pvalue, ours.rvalue**2, ours.pvalue, 28))
    near(r.residuals, y - ours.intercept - ours.slope * x)
    near(r.residual_std, float(np.sqrt((np.asarray(r.residuals) ** 2).sum() / 28)))
    assert s.regression(a[:, :2], y, constant=False).coefficients.shape == (2,)
    with pytest.raises(num.NumError):
        s.regression(num.ones((30, 2)), y)


def test_tests(np, sp):
    from scipy import stats

    s, r = num.stats, np.random.default_rng(5)
    a, b = r.normal(size=12), r.normal(0.8, 2.0, size=15)
    for side in ("two-sided", "less", "greater"):
        for ours, theirs in ((s.ttest_1samp(a, 0.3, side), stats.ttest_1samp(a, 0.3, alternative=side)),
                             (s.ttest_ind(a, b, alternative=side), stats.ttest_ind(a, b, alternative=side)),
                             (s.ttest_ind(a, b, False, side), stats.ttest_ind(a, b, equal_var=False, alternative=side)),
                             (s.ttest_rel(a, b[:12], side), stats.ttest_rel(a, b[:12], alternative=side)),
                             (s.mannwhitneyu(a, b, side), stats.mannwhitneyu(a, b, alternative=side))):
            near((ours.statistic, ours.pvalue), (float(theirs.statistic), float(theirs.pvalue)))
            if hasattr(theirs, "df"):
                near(ours.df, float(theirs.df))
        near(s.wilcoxon(a, side).pvalue, float(stats.wilcoxon(a, alternative=side).pvalue))
    near(s.mean_interval(a, 0.9), tuple(map(float, stats.ttest_1samp(a, 0).confidence_interval(0.9))))
    near(tuple(s.chisquare([10, 20, 15]))[:2], tuple(map(float, stats.chisquare([10, 20, 15]))))
    near(tuple(s.chisquare([10, 20], [12, 18]))[:2], tuple(map(float, stats.chisquare([10, 20], [12, 18]))))
    for correction in (True, False):
        ours, theirs = s.chi2_contingency([[10, 20], [15, 5]], correction), stats.chi2_contingency([[10, 20], [15, 5]], correction=correction)
        near(tuple(ours)[:3], tuple(map(float, theirs[:3])))
        near(ours.expected, theirs[3])
    near(tuple(s.f_oneway(a, b, a + 1))[:2], tuple(map(float, stats.f_oneway(a, b, a + 1))))
    near(tuple(s.kstest(a, s.normal()))[:2], tuple(map(float, stats.kstest(a, "norm")))[:2])
    near(tuple(s.kstest(a, b))[:2], tuple(map(float, stats.ks_2samp(a, b)))[:2])
    for bad in (lambda: s.ttest_1samp([1.0], 0), lambda: s.ttest_ind(a, b, alternative="more"), lambda: s.f_oneway(), lambda: s.chisquare([1, 2], [1, 2, 3])):
        with pytest.raises(ValueError):
            bad()


def test_running(np):
    a = table(np, 500, 1).ravel()
    r, q = num.stats.Running(a[:100]), num.stats.RunningQuantiles(size=500)
    other = num.stats.Running()
    for v in a[100:200]:
        other.push(float(v))
    other.push(num.array(a[200:]))
    r.merge(other)
    d = num.stats.describe(a)
    near((r.count, r.mean, r.std(1), r.min, r.max, r.skew, r.kurtosis), (500, d.mean, d.std, d.min, d.max, d.skew, d.kurtosis))
    near(r.var(), float(a.var()))
    q.push(a[:250])
    q.merge(num.stats.RunningQuantiles(a[250:].tolist()))
    assert q.count == 500 and abs(q.quantile(0.5) - d.median) < 0.1 and abs(q.part_under(d.median) - 0.5) < 0.05
    q.merge(q)
    r.merge(r)
    assert q.count == r.count == 1000
    empty = num.stats.Running()
    assert empty.count == 0 and math.isnan(empty.mean) and empty.min == INF and math.isnan(num.stats.RunningQuantiles().quantile(0.5))
    r.push(3)
    r.push(True)
    assert r.count == 1002
    with pytest.raises(TypeError):
        r.merge(q)
    for bad in (lambda: num.stats.RunningQuantiles(size=5), lambda: q.quantile(2), lambda: r.push([1j])):
        with pytest.raises((ValueError, TypeError)):
            bad()


# ------------------------------------------------------------------ functions of the program's own

def test_roots_and_least_values():
    o = num.optimize
    assert o.root(lambda x: math.cos(x) - x, 0, 1).x == 0.7390851332151607
    calls = []
    r = o.root_near(lambda x: calls.append(x) or x**3 - 8, 0.5)
    assert abs(r.x - 2) < 1e-14 and r.calls == len(calls) and abs(r.value) < 1e-13
    assert abs(o.root_newton(lambda x: x * x - 2, lambda x: 2 * x, 1).x - 2**0.5) < 1e-15
    r = o.root_system(lambda p: [p[0] + p[1] - 3, p[0] * p[1] - 2], (0, 5))
    assert all(abs(v - w) < 1e-9 for v, w in zip(r.x, (1, 2))) and len(r.value) == 2 and isinstance(r.x, list)
    near(o.minimize_between(lambda x: (x - 2) ** 2 + 1, 0, 5)[:2], (2.0, 1.0), 1e-6)
    near(o.minimize_near(lambda x: (x - 20) ** 2, 1).x, 20.0, 1e-6)

    def valley(p):
        return (1 - p[0]) ** 2 + 100 * (p[1] - p[0] ** 2) ** 2

    def slope(p):
        return [-2 * (1 - p[0]) - 400 * p[0] * (p[1] - p[0] ** 2), 200 * (p[1] - p[0] ** 2)]

    for args in ({}, {"slope": slope}, {"method": "simplex"}, {"tolerance": 1e-10}):
        r = o.minimize(valley, [-1.2, 1.0], **args)
        near(r.x, [1.0, 1.0], 1e-4)
        assert r.value == valley(r.x)
    near(sorted(num.roots([1, -6, 11, -6]).real), [1.0, 2.0, 3.0], 1e-9)
    near(num.roots([1, 0, 1]), [-1j, 1j])
    for bad in (lambda: o.root(lambda x: x * x + 1, 0, 1), lambda: o.minimize_near(lambda x: x, 0), lambda: o.minimize(valley, [-1.2, 1], max_calls=3),
                lambda: o.minimize(valley, [1, 1], method="best"), lambda: o.minimize(valley, [1, 1], slope, "simplex"), lambda: o.minimize(valley, [1, 1], tolerance=0),
                lambda: o.minimize(valley, [1, 1], max_calls=0), lambda: o.root(lambda x: NAN, 0, 1), lambda: o.root_system(lambda p: [1.0], [0, 0]),
                lambda: o.minimize(valley, [1, 1], lambda p: [1.0]), lambda: num.roots([0, 0])):
        with pytest.raises(ValueError):
            bad()
    with pytest.raises(TypeError):
        o.root(3, 0, 1)


class Stop(BaseException):
    pass


def test_a_function_that_raises_ends_the_call():
    o, i = num.optimize, num.integrate
    seen = [0]

    def after(n, value):
        seen[0] = 0

        def f(*args):
            seen[0] += 1
            if seen[0] > n:
                raise Stop(seen[0])
            return value(*args)

        return f

    for call in (lambda: o.root(after(3, lambda x: x - 0.3), 0, 1.1), lambda: o.root_near(after(3, lambda x: x - 9.7), 0),
                 lambda: o.root_newton(after(2, lambda x: x * x - 2), lambda x: 2 * x, 9), lambda: o.root_newton(lambda x: x * x - 2, after(2, lambda x: 2 * x), 9),
                 lambda: o.root_system(after(4, lambda p: [p[0] ** 3 - 2]), [9]), lambda: o.minimize_between(after(4, lambda x: x * x), -1, 3),
                 lambda: o.minimize_near(after(4, lambda x: x * x), 30), lambda: o.minimize(after(5, lambda p: p[0] ** 4), [3]),
                 lambda: o.minimize(after(5, lambda p: p[0] ** 4), [3], method="simplex"), lambda: o.minimize(lambda p: p[0] ** 4, [3], after(2, lambda p: [4 * p[0] ** 3])),
                 lambda: i.quad(after(5, lambda x: x), 0, 1), lambda: i.quad_2(after(5, lambda x, y: x), 0, 1, lambda x: (0, x)),
                 lambda: i.quad_2(lambda x, y: x, 0, 1, after(5, lambda x: (0, x)))):
        with pytest.raises(Stop) as e:
            call()
        # raised once, and the function is not asked again
        assert seen[0] == e.value.args[0]
    with pytest.raises(TypeError):
        i.quad(lambda x: None, 0, 1)
    with pytest.raises(ZeroDivisionError):
        o.root(lambda x: i.quad(lambda y: y / 0, 0, 1).value, 0, 1)
    with pytest.raises(num.NumError):  # (the next call has nothing of it)
        o.root(lambda x: 1.0, 0, 1)


def test_searches_inside_each_other_and_in_threads():
    # where the area under x * x from 0 is 9
    want = num.optimize.root(lambda b: num.integrate.quad(lambda x: x * x, 0, b).value - 9, 0, 10).x
    assert abs(want - 3) < 1e-10
    got = []
    threads = [threading.Thread(target=lambda k=k: got.append((k, num.optimize.root(lambda x: x**3 - k, 0, 10).x))) for k in range(1, 9)]
    for t in threads:
        t.start()
    for t in threads:
        t.join()
    assert len(got) == 8 and all(abs(x**3 - k) < 1e-12 * k for k, x in got)


def test_integrals(np, sp):
    from scipy import integrate

    i = num.integrate
    r = i.quad(lambda x: math.exp(-x * x), -INF, INF)
    assert abs(r.value - math.pi**0.5) < 1e-12 and r.error < 1e-9 and r.calls > 10
    near(i.quad(lambda x: x**-0.5, 0, 1).value, 2.0, 1e-10)
    assert i.quad(math.sin, 0, 3, within=1e-3).calls <= i.quad(math.sin, 0, 3).calls
    near(i.quad_2(lambda x, y: 1.0, -1, 1, lambda x: (-((1 - x * x) ** 0.5), (1 - x * x) ** 0.5)).value, math.pi, 1e-9)
    near(i.quad_2(lambda x, y: x * y * y, 0, 2, (0, 3)).value, 18.0)
    y, x = table(np, 4, 7), np.cumsum(np.abs(table(np, 1, 7))[0])
    near(i.trapezoid(y, x), np.trapezoid(y, x))
    near(i.trapezoid(y, dx=0.5, axis=0), np.trapezoid(y, dx=0.5, axis=0))
    near(i.simpson(y, x), integrate.simpson(y, x=x))
    near(i.simpson(y, dx=2.0, axis=0), integrate.simpson(y, dx=2.0, axis=0))
    assert i.trapezoid([1, 2, 3]) == 4.0
    near(i.running_trapezoid([1, 2, 3], [0, 1, 3]), [0.0, 1.5, 6.5])
    for bad in (lambda: i.quad(lambda x: 1 / x, 0, 1), lambda: i.quad(math.sin, 0, 1, within=1.0), lambda: i.quad(math.sin, 0, 1, within=0), lambda: i.trapezoid(y, x[:3]),
                lambda: i.trapezoid(y, axis=2), lambda: i.trapezoid(3.0)):
        with pytest.raises(ValueError):
            bad()


# ------------------------------------------------------------------ curves

def test_splines(np, sp):
    from scipy import interpolate

    x, y = [0.0, 1.0, 2.5, 3.0, 5.0], [1.0, 3.0, 2.0, 2.5, 1.0]
    at = np.linspace(0.0, 5.0, 23)
    S = num.interpolate.Spline
    for ends, theirs in (("smooth", "not-a-knot"), ("natural", "natural"), ("periodic", "periodic"), ((0.5, -1.0), ((1, 0.5), (1, -1.0)))):
        s, t = S.cubic(x, y, ends), interpolate.CubicSpline(x, y, bc_type=theirs)
        near(s(at), t(at))
        near(s.slope(at), t(at, 1))
        near(s.bend(at), t(at, 2), 1e-8)
        near(s.area(0.3, 4.4), float(t.integrate(0.3, 4.4)))
        near((s(1.3), s.slope(1.3), s.bend(1.3)), (float(t(1.3)), float(t(1.3, 1)), float(t(1.3, 2))))
    near(S.monotone(x, y)(at), interpolate.PchipInterpolator(x, y)(at))
    near(num.interp(at, x, y), np.interp(at, x, y))
    assert num.interp(0.5, x, y) == 2.0 and num.interp(num.array(0.5), x, y).shape == ()
    for bad in (lambda: S.cubic([0, 0], [1, 2]), lambda: S.cubic(x, y, "flat"), lambda: S.cubic(x, [1.0, 2, 3, 4, 5], "periodic"), lambda: num.interp(1, [1, 0], [1, 2])):
        with pytest.raises(ValueError):
            bad()
    with pytest.raises(TypeError):
        S()


def test_bezier_curves():
    Bezier, Path = num.interpolate.Bezier, num.interpolate.BezierPath
    c = Bezier([(0, 0), (0, 1), (1, 1), (1, 0)])
    assert c(0) == (0.0, 0.0) and c(1) == (1.0, 0.0) and c(0.5) == (0.5, 0.75)
    assert c.velocity(0) == (0.0, 3.0) and c.acceleration(0) == (6.0, -6.0) and c.length == 2.0
    a, b = c.split(0.25)
    near(a(1.0), c(0.25))
    near(b(0.5), c(0.625))
    near(c.part(0.8, 0.2)(0.0), c(0.8))
    assert c.reversed().points == c.points[::-1] and c == Bezier(c.points) and len({c, Bezier(c.points)}) == 1 and eval(repr(c)) == c
    assert c.bounds() == ((0.0, 0.0), (1.0, 0.75))
    n = c.nearest((0.5, 2.0))
    near((n.t, n.distance), (0.5, 1.25))
    near(n.point, (0.5, 0.75))
    near(c.t_at(1.0), 0.5)
    assert c.even(5).shape == (5, 2) and c.flat(0.01).shape[1] == 2
    q = Bezier.quadratic([(0, 0), (1, 2), (2, 0)])
    near(q(0.5), (1.0, 1.0))
    near(Bezier.line((0, 0, 0), (3, 6, 9))(1 / 3), (1.0, 2.0, 3.0))

    p = Path([c, Bezier.line((1, 0), (3, 0))])
    near((p.length, *p(0.75)), (4.0, 2.0, 0.0))
    near(p.velocity(0.75), (4.0, 0.0))
    assert p.curves[0] == c and len(p.curves) == 2
    ring = Path.through([(0, 0, 0), (1, 0, 1), (1, 1, 0)], closed=True)
    near(ring(0.0), ring(1.0))
    assert ring.even(9).shape == (9, 3) and len(ring.curves) == 3 and len(ring.nearest((0, 0, 0)).point) == 3
    near([p.t_at(0), p.t_at(99)], [0.0, 1.0])
    for bad in (lambda: Bezier([(0, 0)]), lambda: Bezier([(0,)] * 4), lambda: Path([]), lambda: Path([c, c]), lambda: Path([[(0, 0)]]), lambda: Path.through([(1, 1)]),
                lambda: p.nearest((1, 2, 3)), lambda: p.even(-1), lambda: Path.through([(0, 0), (1, 1, 1)])):
        with pytest.raises(ValueError):
            bad()


def test_every_public_name_says_what_it_is():
    for part in ("linalg", "fft", "random", "stats", "optimize", "integrate", "interpolate"):
        module = getattr(num, part)
        for name, thing in vars(module).items():
            if name.startswith("_") or getattr(thing, "__module__", None) != module.__name__:
                continue
            assert inspect.getdoc(thing), f"num.{part}.{name}"
            for n, m in vars(thing).items() if isinstance(thing, type) and not issubclass(thing, tuple) else ():
                assert n.startswith("_") or not callable(getattr(m, "__func__", m)) or inspect.getdoc(m), f"num.{part}.{name}.{n}"


def test_nothing_of_an_exception_stays():
    class Big:
        alive = 0

        def __init__(self):
            Big.alive += 1

        def __del__(self):
            Big.alive -= 1

    def f(x):
        big = Big()
        raise ValueError("no", big.alive)

    for _ in range(3):
        with pytest.raises(ValueError):
            num.optimize.root(f, 0, 1)
    gc.collect()
    assert Big.alive == 0 or sys.implementation.name != "cpython"

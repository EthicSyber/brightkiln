"""Statistics (0.39), as `num.stats`: distributions, summaries, correlation, regression, tests, and statistics of numbers that come one at a time (Rust's
``num::stats``). The tests go by SciPy's names, and give ``(statistic, pvalue, df)``.

    from brightkiln import num

    heights = num.stats.normal(178.0, 7.0)
    heights.sf(190.0)                                   # the part that is taller: 0.043
    num.stats.ttest_ind(before, after).pvalue
    num.stats.linregress(x, y).slope

Quantiles, medians and histograms go by NumPy's names: `num.quantile`, `num.median` and `num.histogram`.
"""
import ctypes
from collections import namedtuple as _namedtuple
from ctypes import POINTER, Structure, c_double, c_int32, c_size_t, c_uint32, c_uint64

from ._num_random import _Dist
from .num import _A, _L, _P, _PP, Array, _check, _index, _lengths, _new, _operand, _pack, _sign

_PD, _DIST = POINTER(c_double), POINTER(_Dist)


class _CDistInfo(Structure):
    _fields_ = [("mean", c_double), ("var", c_double), ("low", c_double), ("high", c_double), ("discrete", c_int32)]


class _CSummary(Structure):
    _fields_ = [("count", c_size_t)] + [(n, c_double) for n in
                                        ("mean", "std", "min", "quarter", "median", "three_quarters", "max", "skew", "kurtosis")]


class _CTest(Structure):
    _fields_ = [(n, c_double) for n in ("statistic", "p", "df")]


class _CCorrelation(Structure):
    _fields_ = [("r", c_double), ("p", c_double)]


class _CLinearFit(Structure):
    _fields_ = [(n, c_double) for n in ("slope", "intercept", "r", "p", "slope_error", "intercept_error")]


class _CRegression(Structure):
    _fields_ = [(n, _P) for n in ("coefficients", "errors", "t", "p", "residuals")] + [
        (n, c_double) for n in ("residual_std", "r_squared", "adjusted_r_squared", "f", "f_p")] + [("df", c_size_t)]


class _CRunning(Structure):
    _fields_ = [("count", c_uint64)] + [(n, c_double) for n in ("mean", "var", "min", "max", "skew", "kurtosis")]


_TEST = POINTER(_CTest)
_sign({
    "bk_dist_at": [_DIST, c_uint32, c_double, _PD],
    "bk_dist_array": [_DIST, c_uint32, _A, _PP],
    "bk_dist_info": [_DIST, POINTER(_CDistInfo)],
    "bk_stats_describe": [_A, POINTER(_CSummary)],
    "bk_stats_covariance": [_A, c_size_t, _PP],
    "bk_stats_correlations": [_A, _PP],
    "bk_stats_pearson": [_A, _A, POINTER(_CCorrelation)],
    "bk_stats_spearman": [_A, _A, POINTER(_CCorrelation)],
    "bk_stats_linear_fit": [_A, _A, POINTER(_CLinearFit)],
    "bk_stats_regression": [_A, _A, c_int32, POINTER(_CRegression)],
    "bk_stats_t_test": [_A, c_double, c_uint32, _TEST],
    "bk_stats_t_test_two": [_A, _A, c_int32, c_uint32, _TEST],
    "bk_stats_t_test_pairs": [_A, _A, c_uint32, _TEST],
    "bk_stats_mean_interval": [_A, c_double, _PD, _PD],
    "bk_stats_chi_squared_test": [_A, _P, _TEST],
    "bk_stats_chi_squared_table": [_A, c_int32, _TEST, _PP],
    "bk_stats_anova": [_PP, c_size_t, _TEST],
    "bk_stats_mann_whitney": [_A, _A, c_uint32, _TEST],
    "bk_stats_wilcoxon": [_A, c_uint32, _TEST],
    "bk_stats_ks_test": [_A, _DIST, _TEST],
    "bk_stats_ks_test_two": [_A, _A, _TEST],
    "bk_running_new": [_PP],
    "bk_running_push": [_P, _P, c_size_t],
    "bk_running_merge": [_P, _P],
    "bk_running_info": [_P, c_uint64, POINTER(_CRunning)],
    "bk_running_free": [_P],
    "bk_running_quantiles_new": [c_size_t, _PP],
    "bk_running_quantiles_push": [_P, _P, c_size_t],
    "bk_running_quantiles_merge": [_P, _P],
    "bk_running_quantiles_at": [_P, c_double, _PD, POINTER(c_uint64)],
    "bk_running_quantiles_part_under": [_P, c_double, _PD],
    "bk_running_quantiles_free": [_P],
})

Test = _namedtuple("Test", "statistic pvalue df")
Test.__doc__ = """The result of a test: the number that it is about, the chance of such a number or one further out if there were no difference, and the degrees of freedom (NaN for a test
that has none; the first of two)."""
TableTest = _namedtuple("TableTest", "statistic pvalue df expected")
TableTest.__doc__ = "The result of `stats.chi2_contingency`: `expected` is how many would be in each place if rows and columns had nothing to do with each other."
Correlation = _namedtuple("Correlation", "statistic pvalue")
Correlation.__doc__ = "How two lists go together, from -1 over 0 to 1, and the chance of one as far from 0 if they had nothing to do with one another."
Summary = _namedtuple("Summary", [n for n, _ in _CSummary._fields_])
Summary.__doc__ = """A summary of numbers (`stats.describe`): how many, their mean, the standard deviation of what they are a sample of, the smallest, what a quarter, half and three quarters of them are under,
the largest, how much further they reach to the right than to the left (`skew`), and how much of the spread comes from few far out (`kurtosis`, 0 for a normal distribution)."""
LinearFit = _namedtuple("LinearFit", "slope intercept rvalue pvalue stderr intercept_stderr")
LinearFit.__doc__ = "A straight line through points (`stats.linregress`), Pearson's correlation, the chance of so steep a slope by chance alone, and the standard errors."
Regression = _namedtuple("Regression", [n for n, _ in _CRegression._fields_])
Regression.__doc__ = """A linear regression (`stats.regression`): how much of each column makes up `y`, the constant first; their standard errors, each over its error (`t`), and the chance of that (`p`); what is
left of each `y`, and its standard deviation; the part of the variance that is explained, and the same corrected for the number of columns; the F statistic with its chance; and the degrees
of freedom."""


class Distribution:
    """A distribution of random numbers, made by `stats.normal` and the others there. The functions take a number or an array."""

    __slots__ = ("_d", "_name", "_i")

    def __init__(self):
        raise TypeError("distributions are made with stats.normal, stats.uniform and the like")

    @classmethod
    def _of(cls, name, kind, a, b=0.0):
        d = object.__new__(cls)
        d._d, d._name, d._i = _Dist(kind, a, b), name, _CDistInfo()
        _check(_L.bk_dist_info(d._d, ctypes.byref(d._i)))
        return d

    def __repr__(self):
        numbers = [self._d.a, self._d.b][: 1 if self._d.kind in (2, 5, 6, 9) else 2]
        return f"stats.{self._name}({', '.join(f'{v:g}' for v in numbers)})"

    def _at(self, what, x):
        if isinstance(x, (int, float)):
            v = c_double()
            _check(_L.bk_dist_at(self._d, what, x, ctypes.byref(v)))
            return v.value
        a = _operand(x)
        r = _new(_L.bk_dist_array, self._d, what, a)
        return r if isinstance(x, Array) or r.shape else r.item()

    def pdf(self, x):
        """The density at `x`, or for whole numbers only the chance of `x` itself."""
        return self._at(0, x)

    def cdf(self, x):
        """The chance of a number that is `x` or less."""
        return self._at(1, x)

    def sf(self, x):
        """The chance of a number over `x`: ``1 - cdf(x)``, with its digits when that is small."""
        return self._at(2, x)

    def quantile(self, p):
        """The number that `cdf` gives `p` for, or the smallest whole number that it gives `p` or more for (SciPy's ``ppf``)."""
        return self._at(3, p)

    def quantile_above(self, p):
        """The number that `sf` gives `p` for (SciPy's ``isf``): the way to the far end, where ``1 - p`` would have no digits left."""
        return self._at(4, p)

    @property
    def mean(self):
        """The mean; NaN if it has none."""
        return self._i.mean

    @property
    def var(self):
        """The variance; infinite or NaN if it has none."""
        return self._i.var

    @property
    def std(self):
        """The standard deviation."""
        return self._i.var ** 0.5

    @property
    def support(self):
        """The smallest and the largest number it can have."""
        return self._i.low, self._i.high

    @property
    def discrete(self):
        """Whether it has whole numbers only."""
        return bool(self._i.discrete)


def normal(mean=0.0, std=1.0):
    """The normal distribution."""
    return Distribution._of("normal", 0, mean, std)


def uniform(low=0.0, high=1.0):
    """Every number from `low` to `high`, each as likely as the others."""
    return Distribution._of("uniform", 1, low, high)


def exponential(mean=1.0):
    """The time until something happens that can happen at any moment, `mean` on average."""
    return Distribution._of("exponential", 2, mean)


def gamma(shape, scale=1.0):
    """The gamma distribution: for a whole `shape`, the sum of so many exponential ones, each with the mean `scale`."""
    return Distribution._of("gamma", 3, shape, scale)


def beta(a, b):
    """The beta distribution, of numbers from 0 to 1."""
    return Distribution._of("beta", 4, a, b)


def student_t(df):
    """Student's t distribution with `df` degrees of freedom."""
    return Distribution._of("student_t", 5, df)


def chi_squared(df):
    """The chi-squared distribution: the sum of the squares of `df` normal numbers."""
    return Distribution._of("chi_squared", 6, df)


def f(df1, df2):
    """The F distribution: the ratio of two chi-squared numbers, each divided by its degrees of freedom."""
    return Distribution._of("f", 7, df1, df2)


def binomial(n, p):
    """How many of `n` tries succeed if each does with the chance `p`."""
    return Distribution._of("binomial", 8, n, p)


def poisson(mean):
    """How often something happens in a time in which it does so `mean` times on average."""
    return Distribution._of("poisson", 9, mean)


# ------------------------------------------------------------------ summaries

def _filled(struct, fn, *args):
    r = struct()
    _check(fn(*args, ctypes.byref(r)))
    return tuple(getattr(r, n) for n, _ in struct._fields_)


def describe(a):
    """A `Summary` of an array's elements."""
    return Summary(*_filled(_CSummary, _L.bk_stats_describe, _operand(a)))


def covariance(a, ddof=1):
    """The covariances of the rows of a table, which has a row for each thing measured and a column for each time (``numpy.cov``)."""
    return _new(_L.bk_stats_covariance, _operand(a), *_lengths(ddof))


def correlations(a):
    """Pearson's correlations of the rows of such a table (``numpy.corrcoef``)."""
    return _new(_L.bk_stats_correlations, _operand(a))


def pearsonr(x, y):
    """Pearson's correlation: how near the points (x, y) are to a straight line."""
    return Correlation(*_filled(_CCorrelation, _L.bk_stats_pearson, _operand(x), _operand(y)))


def spearmanr(x, y):
    """Spearman's correlation, of the ranks: how surely one grows as the other does, on a line or not."""
    return Correlation(*_filled(_CCorrelation, _L.bk_stats_spearman, _operand(x), _operand(y)))


def linregress(x, y):
    """The straight line that is nearest to points, by the squares of the distances up and down."""
    return LinearFit(*_filled(_CLinearFit, _L.bk_stats_linear_fit, _operand(x), _operand(y)))


def regression(x, y, constant=True):
    """How much each column of the table `x` makes up of the list `y`, which has a number for each row; and a constant, unless there is to be none."""
    r = _filled(_CRegression, _L.bk_stats_regression, _operand(x), _operand(y), bool(constant))
    return Regression(*(Array._of(ctypes.c_void_p(h)) for h in r[:5]), *r[5:])


# ------------------------------------------------------------------ tests

_SIDES = ("two-sided", "less", "greater")


def _side(alternative):
    if alternative not in _SIDES:
        raise ValueError(f"alternative must be one of {', '.join(_SIDES)}, not {alternative!r}")
    return _SIDES.index(alternative)


def ttest_1samp(a, mean, alternative="two-sided"):
    """Student's t test of whether numbers are a sample of something with this mean. ``alternative="less"`` or ``"greater"`` counts only differences to that side, here and
    below."""
    return Test(*_filled(_CTest, _L.bk_stats_t_test, _operand(a), mean, _side(alternative)))


def ttest_ind(a, b, equal_var=True, alternative="two-sided"):
    """Whether two samples are of things with the same mean: Student's test, or, with ``equal_var=False``, Welch's, for things that do not spread alike."""
    return Test(*_filled(_CTest, _L.bk_stats_t_test_two, _operand(a), _operand(b), bool(equal_var), _side(alternative)))


def ttest_rel(a, b, alternative="two-sided"):
    """Whether pairs of numbers, such as before and after, differ on average."""
    return Test(*_filled(_CTest, _L.bk_stats_t_test_pairs, _operand(a), _operand(b), _side(alternative)))


def mean_interval(a, confidence=0.95):
    """``(low, high)``: the interval that has the mean of what numbers are a sample of with this chance."""
    low, high = c_double(), c_double()
    _check(_L.bk_stats_mean_interval(_operand(a), confidence, ctypes.byref(low), ctypes.byref(high)))
    return low.value, high.value


def chisquare(observed, expected=None):
    """Whether counts are as expected (None: all the same), by chi squared."""
    expected = None if expected is None else _operand(expected)
    return Test(*_filled(_CTest, _L.bk_stats_chi_squared_test, _operand(observed), None if expected is None else expected._h))


def chi2_contingency(counts, correction=True):
    """Whether the rows and columns of a table of counts have to do with each other, by chi squared, with Yates' correction for a table of 2 by 2."""
    t, h = _CTest(), ctypes.c_void_p()
    _check(_L.bk_stats_chi_squared_table(_operand(counts), bool(correction), ctypes.byref(t), ctypes.byref(h)))
    return TableTest(t.statistic, t.p, t.df, Array._of(h))


def f_oneway(*samples):
    """Whether two samples or more are of things with the same mean (the one-way analysis of variance)."""
    samples = [_operand(a) for a in samples]
    p = (ctypes.c_void_p * max(len(samples), 1))(*(a._h for a in samples))
    return Test(*_filled(_CTest, _L.bk_stats_anova, p, len(samples)))


def mannwhitneyu(a, b, alternative="two-sided"):
    """Whether numbers of one sample are mostly larger than those of another, by their ranks."""
    return Test(*_filled(_CTest, _L.bk_stats_mann_whitney, _operand(a), _operand(b), _side(alternative)))


def wilcoxon(differences, alternative="two-sided"):
    """Whether the differences of pairs are mostly on one side of 0, by their ranks."""
    return Test(*_filled(_CTest, _L.bk_stats_wilcoxon, _operand(differences), _side(alternative)))


def kstest(a, b):
    """Whether numbers are of a `Distribution`, or of the same as another sample (Kolmogorov and Smirnov's test)."""
    if isinstance(b, Distribution):
        return Test(*_filled(_CTest, _L.bk_stats_ks_test, _operand(a), b._d))
    return Test(*_filled(_CTest, _L.bk_stats_ks_test_two, _operand(a), _operand(b)))


# ------------------------------------------------------------------ numbers that come one at a time

class _Pushed:
    __slots__ = ("_h", "__weakref__")

    def __del__(self):
        h = getattr(self, "_h", None)
        if h:
            self._h = None
            self._free(h)

    def push(self, numbers):
        """Takes one more number, or all those of a list or an array."""
        if isinstance(numbers, (int, float)):
            data = _pack([numbers], 10)
        else:
            data = _operand(numbers)
            data = data.astype("float64").tobytes() if data.size else b""
        _check(self._push(self._h, data, len(data) // 8))

    def merge(self, other):
        """Takes all the numbers that `other` has had, as from another thread."""
        if type(other) is not type(self):
            raise TypeError(f"{type(self).__name__} merges with its like, not with {type(other).__name__}")
        _check(self._merge(self._h, other._h))


class Running(_Pushed):
    """The count, the mean, the spread and the extremes of numbers that come one at a time, in little memory however many come."""

    __slots__ = ()
    _free, _push, _merge = _L.bk_running_free, _L.bk_running_push, _L.bk_running_merge

    def __init__(self, numbers=()):
        self._h = ctypes.c_void_p()
        _check(_L.bk_running_new(ctypes.byref(self._h)))
        self.push(numbers)

    def _info(self, ddof=0):
        i = _CRunning()
        _check(_L.bk_running_info(self._h, ddof, ctypes.byref(i)))
        return i

    @property
    def count(self):
        """How many numbers there were."""
        return self._info().count

    @property
    def mean(self):
        """Their mean; NaN for none."""
        return self._info().mean

    def var(self, ddof=0):
        """Their variance: the sum of the squared distances from the mean is divided by the count less `ddof`."""
        return self._info(*_lengths(ddof)).var

    def std(self, ddof=0):
        """The standard deviation, the root of `var`."""
        return self.var(ddof) ** 0.5

    @property
    def min(self):
        """The smallest; infinite for none."""
        return self._info().min

    @property
    def max(self):
        """The largest; minus infinite for none."""
        return self._info().max

    @property
    def skew(self):
        """How much further they reach to the right of the mean than to the left; NaN if all are the same."""
        return self._info().skew

    @property
    def kurtosis(self):
        """How much of the spread comes from few numbers far out: 0 for a normal distribution."""
        return self._info().kurtosis


class RunningQuantiles(_Pushed):
    """About the quantiles of numbers that come one at a time, in little memory however many come. `size`, from 20 to 10,000, says how exact: twice as large is twice as exact or
    more."""

    __slots__ = ()
    _free, _push, _merge = _L.bk_running_quantiles_free, _L.bk_running_quantiles_push, _L.bk_running_quantiles_merge

    def __init__(self, numbers=(), size=200):
        size = _index(size, "size")
        if not 20 <= size <= 10000:
            raise ValueError(f"size must be from 20 to 10000, not {size}")
        self._h = ctypes.c_void_p()
        _check(_L.bk_running_quantiles_new(size, ctypes.byref(self._h)))
        self.push(numbers)

    def _at(self, q):
        v, n = c_double(), c_uint64()
        _check(_L.bk_running_quantiles_at(self._h, q, ctypes.byref(v), ctypes.byref(n)))
        return v.value, n.value

    @property
    def count(self):
        """How many numbers there were."""
        return self._at(0.5)[1]

    def quantile(self, q):
        """About the number that the part `q` of them, from 0 to 1, is under."""
        if not 0 <= q <= 1:
            raise ValueError(f"a quantile is from 0 to 1, not {q}")
        return self._at(q)[0]

    def part_under(self, x):
        """About which part of the numbers is at `x` or less."""
        v = c_double()
        _check(_L.bk_running_quantiles_part_under(self._h, x, ctypes.byref(v)))
        return v.value

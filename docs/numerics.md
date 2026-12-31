# Numerics

brightkiln counts too: **arrays** of numbers in any number of dimensions, **linear algebra**, **Fourier transforms**,
**random numbers**, **statistics**, **roots, least values and integrals** of your functions, smooth **curves**, NumPy's
**files**, and **charts** of it all. It is written in brightkiln from the sine up, with nothing to install, and gives the same
bits on every system. It is the same library from every language: Rust (`brightkiln::num`), C (`bk_array_*`, `bk_stats_*`,
`bk_chart_*` and more: [C API](c-api.md#numerics)) and Python (`brightkiln.num`: [reference](reference.md#num)). Python goes by
NumPy's and SciPy's names where they have the same thing.

The firing_lab demo ([Rust](../demos/num/firing_lab.rs), [C](../demos/num/firing_lab.c), [Python](../demos/num/firing_lab.py))
does a whole job with it: from the readings of three thermometers in a kiln it finds the one that is off, how the temperature
swings, when the kiln may be opened and how much heat the pots had, and draws five charts.

Every example below is run by the test suite.

## The shape of it

| Idea | Rust | C | Python |
|---|---|---|---|
| functions of one number | `num::math::sin`, `num::special::erf` | `bk_num_sin`, `bk_num_erf` | `num.sin`, `num.erf` |
| an array | `Array<f64>`, or `AnyArray` of any type | `BkArray *` | `num.Array` |
| element by element | `&a + &b`, `a.add(&b)`, `a.exp()` | `bk_array_binary`, `bk_array_unary` | `a + b`, `num.exp(a)` |
| sums, means, extremes | `sum`, `mean_axis` | `bk_array_reduce` | `a.sum()`, `a.mean(axis=0)` |
| a part of one | `slice(&[at(0), ..])` | `bk_array_slice` with `BkSlice`s | `a[0, 2:5]` |
| linear algebra | `num::linalg` | `bk_linalg_*` | `num.linalg` |
| Fourier transforms | `num::fft` | `bk_fft_*` | `num.fft` |
| random numbers | `num::random::Generator` | `BkGenerator *` | `num.random.default_rng` |
| smooth noise | `num::noise::Noise` | `BkNoise` | `num.random.Noise` |
| distributions | `num::stats::Distribution` | `BkDistribution` | `num.stats.normal(...)` and others |
| statistics and tests | `num::stats` | `bk_stats_*` | `num.stats` |
| statistics of a stream | `Running`, `RunningQuantiles` | `BkRunning *`, `BkRunningQuantiles *` | `num.stats.Running`, `RunningQuantiles` |
| roots and least values | `num::optimize` | `bk_root`, `bk_minimize` | `num.optimize` |
| integrals | `num::integrate` | `bk_quad`, `bk_integrate_*` | `num.integrate` |
| curves | `num::interpolate` | `BkSpline *`, `BkBezierPath *` | `num.interpolate` |
| `.npy` and `.npz` files | `num::npy` | `bk_npy_*`, `bk_npz_*` | `num.load`, `num.save` |
| charts | `num::chart` | `BkChart *` | `num.Chart` |

## Functions

`sin`, `exp`, `ln`, `pow` and their relatives give the same bits on Linux, macOS and Windows, on x86 and ARM, in every
language. The systems' own differ in the last digit, so that a result, a saved file or a game's replay made with them does
too. The error is under one unit in the last place, for angles of any size. `erf`, `gamma`, `beta` and their
incomplete forms are for statistics. Angles are in radians; `sin_pi` and `cos_pi` take half turns and are exact at whole
numbers.

```rust
use brightkiln::num::{math, special};

assert_eq!(math::sin_pi(1.0), 0.0);                 // math::sin(PI) is 1.2e-16, as PI is rounded
assert_eq!(math::exp(1.0), std::f64::consts::E);
assert!((special::erf(0.5) - 0.5204998778130465).abs() < 1e-15);
```

```python
from brightkiln import num

assert num.sin_pi(1.0) == 0.0                       # num.sin(math.pi) is 1.2e-16, as pi is rounded
assert num.exp(1.0) == 2.718281828459045
assert abs(num.erf(0.5) - 0.5204998778130465) < 1e-15
```

```c
#include "brightkiln.h"

int main(void) {
  if (bk_num_sin_pi(1.0) != 0.0) return 1;           /* bk_num_sin of pi is 1.2e-16, as pi is rounded */
  if (bk_num_exp(1.0) != 2.718281828459045) return 2;
  double off = bk_num_erf(0.5) - 0.5204998778130465;
  return off < 1e-15 && off > -1e-15 ? 0 : 3;
}
```

## Arrays

An array has a type and a shape: the length of each axis. Counting goes element by element, and shapes are matched as NumPy
does, from the last axis: one of length 1, or one that is not there, is repeated. So a table less a row takes that row from
each of its rows.

```rust
use brightkiln::num::{Array, Slice};

let table = Array::new(&[2, 3], vec![1.0, 2.0, 3.0, 4.0, 5.0, 9.0]).unwrap();
let mut off = table.sub(&table.mean_axis(0).unwrap()).unwrap();   // each row less the mean of the columns
let last = off.slice(&[Slice::All, Slice::At(-1)]).unwrap();
assert_eq!(last.to_vec(), [-3.0, 3.0]);
let under = off.less(0.0).unwrap();                               // an array of true and false
off.assign_where(&under, 0.0).unwrap();
assert_eq!(off.sum().unwrap(), 6.0);
assert_eq!(last.to_vec(), [-3.0, 3.0]);                           // the part is as it was
```

```python
from brightkiln import num

table = num.array([[1.0, 2.0, 3.0], [4.0, 5.0, 9.0]])
off = table - table.mean(axis=0)                   # each row less the mean of the columns
last = off[:, -1]
assert last.tolist() == [-3.0, 3.0]
off[off < 0] = 0                                   # off < 0 is an array of true and false
assert off.sum() == 6.0
assert last.tolist() == [-3.0, 3.0]                # the part is as it was
```

```c
#include "brightkiln.h"

int main(void) {
  const double numbers[6] = {1, 2, 3, 4, 5, 9}, zero = 0;
  const size_t shape[2] = {2, 3};
  const int64_t down = 0;
  BkArray *table = NULL, *means = NULL, *off = NULL, *none = NULL, *under = NULL, *sum = NULL;
  int32_t ok = bk_array_new(BK_DTYPE_F64, shape, 2, numbers, &table);
  if (ok >= 0) ok = bk_array_reduce(BK_ARRAY_MEAN, table, &down, 0, &means);
  if (ok >= 0) ok = bk_array_binary(BK_ARRAY_SUB, table, means, &off); /* each row less the mean of the columns */
  if (ok >= 0) ok = bk_array_new(BK_DTYPE_F64, NULL, 0, &zero, &none); /* no axes: one number */
  if (ok >= 0) ok = bk_array_binary(BK_ARRAY_LESS, off, none, &under); /* an array of true and false */
  if (ok >= 0) ok = bk_array_assign_where(off, under, none);
  if (ok >= 0) ok = bk_array_reduce(BK_ARRAY_SUM, off, NULL, 0, &sum);
  double total = 0;
  if (ok >= 0) ok = bk_array_read(sum, &total, sizeof total);
  BkArray *all[] = {table, means, off, none, under, sum};
  for (int i = 0; i < 6; i++) bk_array_free(all[i]);
  return ok >= 0 && total == 6 ? 0 : 1;
}
```

- **An array is a value.** Taking a part copies no numbers, but a change to one array never shows in another. To change a
  part, assign to it: `a[0] = b`, `a.assign(..)`, `bk_array_assign`.
- **Whole numbers never go wrong quietly.** A sum that does not fit its type, or a division by 0, is an error. Where
  wrapping around is what you want, there are `wrapping_add` and its like.
- In Rust `&a + &b` is there for short formulas, and panics where `a.add(&b)` gives an error, as when shapes do not match.
- One of each two numbers can be an array and the other a plain number, except in C, where a number is an array with no axes.

## Files

An `.npy` file holds one array, and an `.npz` file several by name. NumPy reads what brightkiln writes, and the other way round;
so do most tools that work with numbers. Nothing in a file is ever run: one with Python objects in it is an error.

```rust
use brightkiln::num::{npy, Array};

let a = Array::linspace(0.0, 1.0, 5).unwrap();
let bytes = npy::write(a.clone()).unwrap();              // npy::save("a.npy", a) writes a file
let back: Array<f64> = npy::read(&bytes).unwrap().cast().unwrap();
assert_eq!(back.to_vec(), a.to_vec());
```

```python
from brightkiln import num

a = num.linspace(0, 1, 5)
num.save("a.npy", a)                                      # numpy.load reads it
assert num.load("a.npy").same(a)
num.save_npz("both.npz", {"a": a, "squares": a * a})
with num.load("both.npz") as npz:
    assert npz["squares"][-1] == 1.0
```

```c
#include "brightkiln.h"

int main(void) {
  BkArray *a = NULL, *back = NULL;
  uint8_t *bytes = NULL;
  size_t len = 0;
  int32_t ok = bk_array_linspace(BK_DTYPE_F64, 0, 1, 5, &a);
  if (ok >= 0) ok = bk_npy_write(a, &bytes, &len);        /* bk_npy_save(a, "a.npy", 5) writes a file */
  if (ok >= 0) ok = bk_npy_read(bytes, len, &back);
  int32_t same = ok >= 0 ? bk_array_same(a, back) : 0;
  bk_buffer_free(bytes, len);
  bk_array_free(a);
  bk_array_free(back);
  return same == 1 ? 0 : 1;
}
```

## Linear algebra

Products, solutions, determinants, least squares, and the decompositions: LU, Cholesky, QR, singular values and eigenvalues, for
real and complex matrices. To solve `a x = b`, use `solve` and not the inverse: it is quicker and more exact. A matrix so
nearly singular that no digit of the answer would be right is an error, where NumPy gives numbers.

```rust
use brightkiln::num::{linalg, Array};

let a = Array::new(&[2, 2], vec![2.0, 1.0, 1.0, 3.0]).unwrap();
let b = Array::new(&[2], vec![3.0, 5.0]).unwrap();
let x = linalg::solve(&a, &b).unwrap();
assert!(a.matmul(&x).unwrap().close(&b, 1e-15, 0.0).unwrap().all());
let (values, _vectors): (Array<f64>, _) = linalg::eigh(&a).unwrap(); // of a symmetric matrix, the smallest first
assert!((values.sum().unwrap() - 5.0).abs() < 1e-14);     // together what the diagonal has
```

```python
from brightkiln import num

a = num.array([[2.0, 1.0], [1.0, 3.0]])
x = num.linalg.solve(a, [3.0, 5.0])
assert num.allclose(a @ x, [3.0, 5.0], rtol=1e-15)
values, vectors = num.linalg.eigh(a)                      # of a symmetric matrix, the smallest first
assert abs(values.sum() - 5.0) < 1e-14                    # together what the diagonal has
```

```c
#include <math.h>
#include "brightkiln.h"

int main(void) {
  const double m[4] = {2, 1, 1, 3}, v[2] = {3, 5};
  const size_t shape[2] = {2, 2};
  BkArray *a = NULL, *b = NULL, *x = NULL;
  int32_t ok = bk_array_new(BK_DTYPE_F64, shape, 2, m, &a);
  if (ok >= 0) ok = bk_array_new(BK_DTYPE_F64, shape, 1, v, &b);
  if (ok >= 0) ok = bk_linalg_solve(a, b, &x);
  double got[2] = {0, 0};
  if (ok >= 0) ok = bk_array_read(x, got, sizeof got);
  bk_array_free(a);
  bk_array_free(b);
  bk_array_free(x);
  return ok >= 0 && fabs(got[0] - 0.8) < 1e-15 && fabs(got[1] - 1.4) < 1e-15 ? 0 : 1;
}
```

## Fourier transforms

A transform tells how strong each frequency is in numbers measured at equal steps. Any length works; those that are products of small
primes are quickest, and `fast_length` gives the next one. For real numbers use `rfft`, which leaves out the half that
mirrors the other. Convolutions of large arrays go through transforms by themselves.

```rust
use brightkiln::num::{fft, math, Array};

// one second of a wave that swings 5 times a second, measured 64 times
let wave = Array::from_fn(&[64], |at| math::sin_pi(2.0 * 5.0 * at[0] as f64 / 64.0)).unwrap();
let strength = fft::rfft(&wave, None, 0).unwrap().magnitude().unwrap();
let often = fft::rfftfreq(64, 1.0 / 64.0).unwrap();
assert_eq!(often.get(&[strength.argmax().unwrap()]), Some(5.0));
```

```python
from brightkiln import num

# one second of a wave that swings 5 times a second, measured 64 times
wave = num.sin_pi(2 * 5 * num.arange(64.0) / 64)
strength = abs(num.fft.rfft(wave))
often = num.fft.rfftfreq(64, d=1 / 64)
assert often[strength.argmax()] == 5.0
```

```c
#include "brightkiln.h"

int main(void) {
  /* one second of a wave that swings 5 times a second, measured 64 times */
  double wave[64], strongest = 0;
  for (int i = 0; i < 64; i++) wave[i] = bk_num_sin_pi(2.0 * 5.0 * i / 64.0);
  const size_t n = 64;
  BkArray *a = NULL, *waves = NULL, *strength = NULL, *place = NULL;
  int32_t ok = bk_array_new(BK_DTYPE_F64, &n, 1, wave, &a);
  if (ok >= 0) ok = bk_fft_axis(BK_FFT_REAL, a, 0, 0, &waves); /* 0: as long as it is */
  if (ok >= 0) ok = bk_array_unary(BK_ARRAY_ABS, waves, &strength);
  int64_t at = 0;
  if (ok >= 0) ok = bk_array_reduce(BK_ARRAY_ARGMAX, strength, NULL, 0, &place);
  if (ok >= 0) ok = bk_array_read(place, &at, sizeof at);
  strongest = (double)at; /* over one second, the place is the frequency; bk_fft_freq has them for any other time */
  BkArray *all[] = {a, waves, strength, place};
  for (int i = 0; i < 4; i++) bk_array_free(all[i]);
  return ok >= 0 && strongest == 5 ? 0 : 1;
}
```

## Random numbers

A generator gives the same numbers for the same seed, on every system and in every language. It is NumPy's own, PCG64, so its raw draws
and its fractions are NumPy's for that seed; the normal and other draws are made in another way and differ from NumPy's. For
several threads, give each a `stream` of its own with the same seed. It is not for secrets: passwords and keys need the
system's random numbers. `Noise` makes smooth hills for landscapes and textures.

```rust
use brightkiln::num::noise::Noise;
use brightkiln::num::random::Generator;
use brightkiln::num::stats::Distribution;

let mut rng = Generator::new(42);
let heights = rng.array(&[1000], &Distribution::normal(178.0, 7.0).unwrap()).unwrap();
assert!((heights.mean().unwrap() - 178.0).abs() < 1.0);
let dice = rng.integers(&[6], 1, 7).unwrap();             // from 1 up to but not including 7
assert!(dice.iter().all(|d| (1..7).contains(&d)));
let hills = Noise::new(7).layered(4).unwrap().grid(&[32, 32], &[0.0, 0.0], 0.1).unwrap();
assert!(hills.max().unwrap() <= 1.0);
```

```python
from brightkiln import num

rng = num.random.default_rng(42)
heights = rng.normal(178.0, 7.0, size=1000)
assert abs(heights.mean() - 178.0) < 1.0
dice = rng.integers(1, 7, size=6)                         # from 1 up to but not including 7
assert all(1 <= d < 7 for d in dice)
hills = num.random.Noise(7, layers=4).grid((32, 32), step=0.1)
assert hills.max() <= 1.0
```

```c
#include <math.h>
#include "brightkiln.h"

int main(void) {
  BkGenerator *rng = NULL;
  BkArray *heights = NULL, *mean = NULL;
  const BkDistribution normal = {BK_DIST_NORMAL, 178, 7};
  const size_t many = 1000;
  double got = 0;
  int32_t ok = bk_random_new(42, &rng);
  if (ok >= 0) ok = bk_random_array(rng, &many, 1, &normal, &heights);
  if (ok >= 0) ok = bk_array_reduce(BK_ARRAY_MEAN, heights, NULL, 0, &mean);
  if (ok >= 0) ok = bk_array_read(mean, &got, sizeof got);
  uint64_t die = 0;
  if (ok >= 0) ok = bk_random_below(rng, 6, &die); /* 0 to 5 */
  bk_array_free(mean);
  bk_array_free(heights);
  bk_random_free(rng);
  return ok >= 0 && fabs(got - 178) < 1 && die < 6 ? 0 : 1;
}
```

## Statistics

Summaries, histograms, correlations, regressions, and the usual tests. A test gives `p`: how often chance alone would show at least
this much. A small one speaks against chance; a large one proves nothing. `mean_interval` says more than a test does: how
large the difference may be.

```rust
use brightkiln::num::{stats, Array};

let hours = Array::new(&[5], vec![1.0, 2.0, 3.0, 4.0, 5.0]).unwrap();
let grown = Array::new(&[5], vec![2.1, 3.9, 6.2, 7.8, 10.1]).unwrap();
let fit = stats::linear_fit(&hours, &grown).unwrap();
assert!((fit.slope - 1.99).abs() < 1e-12 && fit.p < 0.001);
let (low, high) = stats::mean_interval(&grown, 0.95).unwrap();
assert!(low < 6.02 && 6.02 < high);

let mut so_far = stats::Running::default();               // for numbers that come one at a time
grown.iter().for_each(|x| so_far.push(x));
assert!((so_far.mean() - 6.02).abs() < 1e-12);
```

```python
from brightkiln import num

hours = [1, 2, 3, 4, 5]
grown = [2.1, 3.9, 6.2, 7.8, 10.1]
fit = num.stats.linregress(hours, grown)
assert abs(fit.slope - 1.99) < 1e-12 and fit.pvalue < 0.001
low, high = num.stats.mean_interval(grown, 0.95)
assert low < 6.02 < high

so_far = num.stats.Running()                              # for numbers that come one at a time
for x in grown:
    so_far.push(x)
assert abs(so_far.mean - 6.02) < 1e-12
```

```c
#include <math.h>
#include "brightkiln.h"

int main(void) {
  const double hours[5] = {1, 2, 3, 4, 5}, grown[5] = {2.1, 3.9, 6.2, 7.8, 10.1};
  const size_t n = 5;
  BkArray *x = NULL, *y = NULL;
  BkLinearFit fit = {0};
  double low = 0, high = 0;
  int32_t ok = bk_array_new(BK_DTYPE_F64, &n, 1, hours, &x);
  if (ok >= 0) ok = bk_array_new(BK_DTYPE_F64, &n, 1, grown, &y);
  if (ok >= 0) ok = bk_stats_linear_fit(x, y, &fit);
  if (ok >= 0) ok = bk_stats_mean_interval(y, 0.95, &low, &high);
  bk_array_free(x);
  bk_array_free(y);
  if (ok < 0 || fabs(fit.slope - 1.99) > 1e-12 || fit.p > 0.001) return 1;
  return low < 6.02 && 6.02 < high ? 0 : 2;
}
```

A distribution (`normal`, `student_t`, `poisson` and seven more) tells its density, the chance of a number or less (`cdf`), that of more
(`sf`, exact also when it is tiny), and the way back (`quantile`).

## Roots, least values and integrals

These call a function of yours. `root` finds where it is 0 between two places at which its signs differ, and always finds
one. `minimize` finds a least value of a function of several numbers, the nearest one downhill, which need not be the least of all.
`quad` gives an integral to about 11 digits with how far off it may be, over infinite ranges too.

```rust
use brightkiln::num::{integrate, math, optimize};

let found = optimize::root(|x| math::cos(x) - x, 0.0, 1.0).unwrap();
assert!((found.x - 0.7390851332151607).abs() < 1e-15);

let bowl = |p: &[f64]| (p[0] - 3.0).powi(2) + (p[1] + 1.0).powi(2);
let low = optimize::minimize(bowl, &[0.0, 0.0], &optimize::Search::default()).unwrap();
assert!((low.x[0] - 3.0).abs() < 1e-6 && (low.x[1] + 1.0).abs() < 1e-6);

let bell = integrate::quad(|x| math::exp(-x * x), f64::NEG_INFINITY, f64::INFINITY).unwrap();
assert!((bell.value - std::f64::consts::PI.sqrt()).abs() < 1e-10);
```

```python
import math

from brightkiln import num

found = num.optimize.root(lambda x: num.cos(x) - x, 0, 1)
assert abs(found.x - 0.7390851332151607) < 1e-15

low = num.optimize.minimize(lambda p: (p[0] - 3) ** 2 + (p[1] + 1) ** 2, [0, 0])
assert num.allclose(low.x, [3, -1])

bell = num.integrate.quad(lambda x: num.exp(-x * x), -math.inf, math.inf)
assert abs(bell.value - math.sqrt(math.pi)) < 1e-10
```

```c
#include <math.h>
#include "brightkiln.h"

static double meet(double x, void *user) { (void)user; return bk_num_cos(x) - x; }
static double bell(double x, void *user) { (void)user; return bk_num_exp(-x * x); }

int main(void) {
  BkFound found;
  if (bk_root(meet, NULL, 0, 1, &found) < 0) return 1;
  if (fabs(found.x - 0.7390851332151607) > 1e-15) return 2;
  BkIntegral area;
  if (bk_quad(bell, NULL, -HUGE_VAL, HUGE_VAL, 0, &area) < 0) return 3;
  return fabs(area.value - 1.7724538509055159) < 1e-10 ? 0 : 4;
}
```

For values that were measured, and no function, there are `trapezoid` and `simpson`.

## Curves

A `Spline` is a smooth curve through points, one `y` for each `x`. The cubic one is the smoothest; the monotone one never goes beyond
neighbouring points, which a temperature or a volume should not. A Bézier curve goes anywhere, in two or three dimensions; it knows its
length and the place that is nearest to a point, and spaces things evenly along itself.

```rust
use brightkiln::num::interpolate::{BezierPath, Spline};
use brightkiln::num::Array;

let hours = Array::new(&[4], vec![0.0, 2.0, 4.0, 7.0]).unwrap();
let degrees = Array::new(&[4], vec![20.0, 120.0, 600.0, 1040.0]).unwrap();
let plan = Spline::monotone(&hours, &degrees).unwrap();
assert!(plan.at(2.0) == 120.0 && plan.slope(3.0) > 0.0);

let path = BezierPath::through(&[[0.0, 0.0], [100.0, 50.0], [200.0, 0.0]], false).unwrap();
let half = path.at(path.t_at(path.length() / 2.0));       // half of the way along
assert!((half[0] - 100.0).abs() < 1e-6 && path.even(20).unwrap().len() == 20);
```

```python
from brightkiln import num

plan = num.interpolate.Spline.monotone([0, 2, 4, 7], [20, 120, 600, 1040])
assert plan(2) == 120.0 and plan.slope(3) > 0

path = num.interpolate.BezierPath.through([(0, 0), (100, 50), (200, 0)])
half = path(path.t_at(path.length / 2))                   # half of the way along
assert abs(half[0] - 100) < 1e-6 and len(path.even(20)) == 20
```

```c
#include "brightkiln.h"

int main(void) {
  const double hours[4] = {0, 2, 4, 7}, degrees[4] = {20, 120, 600, 1040};
  const size_t n = 4;
  BkArray *x = NULL, *y = NULL;
  BkSpline *plan = NULL;
  double at = 0, slope = 0;
  int32_t ok = bk_array_new(BK_DTYPE_F64, &n, 1, hours, &x);
  if (ok >= 0) ok = bk_array_new(BK_DTYPE_F64, &n, 1, degrees, &y);
  if (ok >= 0) ok = bk_spline_monotone(x, y, &plan);
  if (ok >= 0) ok = bk_spline_at(plan, 0, 2, &at);        /* 0: the value */
  if (ok >= 0) ok = bk_spline_at(plan, 1, 3, &slope);     /* 1: the slope */
  bk_spline_free(plan);
  bk_array_free(x);
  bk_array_free(y);
  return ok >= 0 && at == 120 && slope > 0 ? 0 : 1;
}
```

## Charts

Lines, markers, bars, histograms and heat maps, alone or together, with error bars, logarithmic axes, a legend, and a light and a
dark theme. A chart becomes an SVG or PNG file, is drawn on a surface or a GPU canvas, or stands in a [UI](tutorial.md#16-user-interface), where it
says which numbers are under the pointer. Its colours are ones that people who are colour-blind can tell apart.

```rust
use brightkiln::num::chart::{Axis, Chart, Marker, Scale, Series};

let (hours, cells) = ([0.0, 1.0, 2.0, 3.0], [10.0, 41.0, 160.0, 655.0]);
let mut chart = Chart::new();
chart.set_title("Growth").set_label(Axis::X, "hours").set_label(Axis::Y, "cells").set_scale(Axis::Y, Scale::Log);
let off = [2.0, 6.0, 20.0, 80.0];
chart.add(Series::line(&hours, &cells).label("measured").marker(Marker::Circle).y_error(&off)).unwrap();
assert!(chart.to_svg().starts_with("<svg"));              // chart.save("growth.svg") writes a file, and .png a picture
```

```python
from brightkiln import num

hours, cells = [0, 1, 2, 3], [10, 41, 160, 655]
chart = num.Chart("Growth", xlabel="hours", ylabel="cells", yscale="log")
chart.line(hours, cells, label="measured", marker="circle", yerr=[2, 6, 20, 80])
chart.save("growth.svg")                                  # and growth.png a picture
assert chart.to_svg().startswith("<svg")
```

```c
#include <string.h>
#include "brightkiln.h"

int main(void) {
  const double hours[] = {0, 1, 2, 3}, cells[] = {10, 41, 160, 655}, off[] = {2, 6, 20, 80};
  BkChart *chart = NULL;
  if (bk_chart_new(&chart) < 0) return 1;
  bk_chart_set_title(chart, "Growth", 6);
  bk_chart_set_scale(chart, BK_CHART_AXIS_Y, BK_CHART_SCALE_LOG);
  BkChartSeries s;
  bk_chart_series_defaults(&s);
  s.x = hours, s.y = cells, s.n = 4, s.y_error = off;
  s.marker = BK_CHART_MARKER_CIRCLE;
  uint8_t *svg = NULL;
  size_t len = 0;
  int32_t ok = bk_chart_add(chart, &s);
  if (ok >= 0) ok = bk_chart_to_svg(chart, &svg, &len); /* bk_chart_save writes a file, .svg or .png */
  int good = ok >= 0 && len > 4 && !memcmp(svg, "<svg", 4);
  bk_buffer_free(svg, len);
  bk_chart_free(chart);
  return good ? 0 : 2;
}
```

## Speed and limits

- Products of large matrices use every core, and AVX2 where the processor has it, with the same bits as without. All else runs on the
  thread that calls it.
- NumPy is quicker at large linear algebra, two to five times, as it comes with libraries made for each processor; `tests/num_bench.rs`
  times brightkiln's, and `scripts/report.py bench` makes charts of what it prints.
- An array too large for memory is an error and not a crash, and so is any shape, number or file that makes no sense.
- Whole numbers in arrays have up to 64 bits, floats 32 or 64. Dates, texts and tables with named columns are not here.
- Fitting curves of any form, differential equations, sparse matrices and derivatives worked out by the library are planned for 0.40: see the [roadmap](../ROADMAP.md).

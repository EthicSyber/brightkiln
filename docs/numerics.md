# Numerics

brightkiln counts too: **arrays** of numbers in any number of dimensions, **linear algebra**, **Fourier transforms**,
**random numbers**, **statistics**, **roots, least values and integrals** of your functions, smooth **curves**, NumPy's
**files**, and **charts** of it all. Since 0.40 also **sparse matrices**, **exact slopes**, **fitting**, **differential
equations**, **points and shapes**, **surfaces**, and **signals**. It is written in brightkiln from the sine up, with nothing to install, and gives the same
bits on every system. It is the same library from every language: Rust (`brightkiln::num`), C (`bk_array_*`, `bk_stats_*`,
`bk_chart_*` and more: [C API](c-api.md#numerics)) and Python (`brightkiln.num`: [reference](reference.md#num)). Python goes by
NumPy's and SciPy's names where they have the same thing.

The firing_lab demo ([Rust](../demos/num/firing_lab.rs), [C](../demos/num/firing_lab.c), [Python](../demos/num/firing_lab.py))
does a whole job with it: from the readings of three thermometers in a kiln it finds the one that is off, how the temperature
swings, when the kiln may be opened and how much heat the pots had, and draws five charts.
The kiln_design demo ([Rust](../demos/num/kiln_design.rs), [C](../demos/num/kiln_design.c), [Python](../demos/num/kiln_design.py))
does the other way round: it draws the wall of a kiln as shapes, works out how the heat goes through it, follows a firing, and
finds the cheapest wall that is good enough.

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
| sparse matrices | `num::sparse::Sparse` | `BkSparse *` | `num.sparse` |
| Fourier transforms | `num::fft` | `bk_fft_*` | `num.fft` |
| filters, spectra, peaks, tracking | `num::signal` | `BkFilter *`, `bk_signal_*`, `BkKalman *` | `num.signal` |
| random numbers | `num::random::Generator` | `BkGenerator *` | `num.random.default_rng` |
| smooth noise | `num::noise::Noise` | `BkNoise` | `num.random.Noise` |
| distributions | `num::stats::Distribution` | `BkDistribution` | `num.stats.normal(...)` and others |
| statistics and tests | `num::stats` | `bk_stats_*` | `num.stats` |
| statistics of a stream | `Running`, `RunningQuantiles` | `BkRunning *`, `BkRunningQuantiles *` | `num.stats.Running`, `RunningQuantiles` |
| roots and least values | `num::optimize` | `bk_root`, `bk_minimize` | `num.optimize` |
| exact slopes | `num::autodiff` | `BkTape *` | `num.autodiff` |
| fitting, least values within limits | `optimize::fit`, `minimize_within` | `bk_fit`, `bk_minimize_within` | `num.optimize.fit`, `minimize_within` |
| differential equations | `num::ode` | `bk_ode_solve`, `bk_motion` | `num.ode` |
| integrals | `num::integrate` | `bk_quad`, `bk_integrate_*` | `num.integrate` |
| curves | `num::interpolate` | `BkSpline *`, `BkBezierPath *` | `num.interpolate` |
| points and shapes | `num::geometry` | `bk_geometry_*`, `BkNeighbours *`, `BkTriangulation *` | `num.geometry` |
| surfaces through scattered values | `interpolate::Surface` | `BkScattered *` | `num.interpolate.Surface` |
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

## Sparse matrices

The equations of a grid, a net of springs or a mesh have a few numbers in each row and 0 everywhere else. A sparse matrix keeps only those
few: 90,000 equations take 7 MB and half a second, where a full matrix would take 65 GB. The usual source of such equations is a
quantity that evens out, such as heat. Where nothing heats or cools, each place has the mean of its neighbours,

$$t_{i,j} = \frac{t_{i-1,j} + t_{i+1,j} + t_{i,j-1} + t_{i,j+1}}{4}$$

and that is one row of $A t = b$ for each place, with five numbers in it.

```rust
use brightkiln::num::sparse::{self, Sparse, Steps};
use brightkiln::num::Array;

// a rod of 1,000 pieces, at 0 degrees at one end and at 100 at the other: each piece has the mean of its neighbours
let n = 1000;
let (side, middle) = (Array::scalar(-1.0_f64), Array::scalar(2.0));
let a = Sparse::from_diagonals([n, n], &[(-1, &side), (0, &middle), (1, &side)]).unwrap();
let mut ends = vec![0.0; n];
ends[n - 1] = 100.0;
let b = Array::from(ends);
let t = sparse::solve(&a, &b).unwrap();
assert!((t.get(&[499]).unwrap() - 100.0 * 500.0 / 1001.0).abs() < 1e-9);

// for one right side after another, and for very large ones step by step
let factors = sparse::cholesky(&a).unwrap();
assert!(factors.solve(&b).unwrap().sub(&t).unwrap().to_vec().iter().all(|off| off.abs() < 1e-9));
let stepwise = sparse::conjugate_gradients(&a, &b, None, &Steps::default()).unwrap();
assert!(stepwise.residual <= 1e-10);
```

```python
from brightkiln import num

n = 1000                                                  # a rod of 1,000 pieces, 0 degrees at one end and 100 at the other
a = num.sparse.diags([-1.0, 2.0, -1.0], [-1, 0, 1], shape=(n, n))
b = num.zeros(n)
b[-1] = 100
t = num.sparse.solve(a, b)
assert abs(t[499] - 100 * 500 / 1001) < 1e-9

factors = num.sparse.cholesky(a)                          # for one right side after another
assert num.allclose(factors.solve(b), t)
assert num.sparse.cg(a, b).residual <= 1e-10              # for very large ones, step by step
```

```c
#include <math.h>
#include "brightkiln.h"

int main(void) {
  const size_t n = 1000;
  const double side = -1, middle = 2;
  double ends[1000] = {0}, t[1000];
  ends[999] = 100;
  const int64_t which[3] = {-1, 0, 1};
  BkArray *s = NULL, *m = NULL, *b = NULL, *x = NULL;
  BkSparse *a = NULL;
  int32_t ok = bk_array_full(BK_DTYPE_F64, NULL, 0, &side, &s);
  if (ok >= 0) ok = bk_array_full(BK_DTYPE_F64, NULL, 0, &middle, &m);
  if (ok >= 0) ok = bk_array_new(BK_DTYPE_F64, &n, 1, ends, &b);
  const BkArray *diagonals[3] = {s, m, s};
  if (ok >= 0) ok = bk_sparse_from_diagonals(n, n, which, diagonals, 3, &a);
  if (ok >= 0) ok = bk_sparse_solve(a, b, &x);
  if (ok >= 0) ok = bk_array_read(x, t, sizeof t);
  bk_sparse_free(a);
  bk_array_free(s);
  bk_array_free(m);
  bk_array_free(b);
  bk_array_free(x);
  return ok >= 0 && fabs(t[499] - 100 * 500.0 / 1001) < 1e-9 ? 0 : 1;
}
```

Matrices are also made from a list of places and numbers (`from_triplets`, `num.sparse.triplets`), where numbers for the same place add up: that is
how the triangles of a mesh are put together. `solve` takes the matrix apart into triangles, in an order that keeps them sparse,
and is the surest way. In space and with millions of unknowns those triangles get large; then take a solver that goes step by step:

| The matrix | Rust | C | Python |
|---|---|---|---|
| any, at once | `solve`, `lu` | `bk_sparse_solve`, `bk_sparse_lu` | `solve`, `lu` |
| symmetric, all eigenvalues above 0 | `cholesky`, `conjugate_gradients` | `bk_sparse_cholesky`, `bk_sparse_conjugate_gradients` | `cholesky`, `cg` |
| any square one, step by step | `gmres`, `bicgstab` | `bk_sparse_gmres`, `bk_sparse_bicgstab` | `gmres`, `bicgstab` |
| more rows than columns, or fewer | `least_squares` | `bk_sparse_least_squares` | `lsqr` |

An answer that is not as near as it was asked for is an error. The files are SciPy's (`save_npz`).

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

## Signals

Numbers taken at regular times: the readings of a sensor, a heartbeat, sound. A filter lets some frequencies through and holds back others;
Butterworth's of order $n$ lets through

$$\lvert H(f) \rvert = \frac{1}{\sqrt{1 + (f / f_c)^{2n}}}$$

of a frequency $f$, so nearly all of what is below $f_c$ and little of what is above. Forwards and backwards, it is squared, and nothing comes late.

```rust
use brightkiln::num::signal::{self, Band, Filter, Peaks, Pieces};
use brightkiln::num::{math, Array};

// a heart that beats 72 times a minute, with the hum of the mains, 250 numbers a second for 10 seconds
let wave = |t: f64, f: f64| math::sin_pi(2.0 * f * t);
let x = Array::from((0..2500).map(|i| f64::from(i) / 250.0).map(|t| wave(t, 1.2) + 0.5 * wave(t, 50.0)).collect::<Vec<_>>());
let clean = Filter::butterworth(4, Band::Low(10.0), 250.0).unwrap().apply_both(&x).unwrap();
assert_eq!(Peaks::new().height(0.5).find(&clean).unwrap().len(), 12);

let s = signal::power_spectrum(&x, 250.0, &Pieces::new(500)).unwrap();
let (frequencies, power) = (s.frequencies.to_vec(), s.power.to_vec());
let hum = (0..power.len()).filter(|i| frequencies[*i] > 10.0).max_by(|a, b| power[*a].total_cmp(&power[*b]));
assert_eq!(frequencies[hum.unwrap()], 50.0);
```

```python
from brightkiln import num

t = num.arange(2500) / 250                                # 250 numbers a second for 10 seconds
x = num.sin_pi(2.4 * t) + 0.5 * num.sin_pi(100 * t)       # a heart that beats 72 times a minute, with the hum of the mains
clean = num.signal.Filter.butterworth(4, below=10, rate=250).apply_both(x)
assert len(num.signal.peaks(clean, height=0.5).index) == 12

s = num.signal.power_spectrum(x, 250, 500)
fast = s.frequencies > 10
assert s.frequencies[fast][s.power[fast].argmax()] == 50
```

```c
#include <math.h>
#include "brightkiln.h"

int main(void) {
  double x[2500];
  for (int i = 0; i < 2500; i++) x[i] = bk_num_sin_pi(2.4 * i / 250) + 0.5 * bk_num_sin_pi(100.0 * i / 250);
  const size_t n = 2500;
  BkArray *a = NULL, *clean = NULL, *beats = NULL;
  BkFilter *f = NULL;
  BkArrayInfo info = {0};
  int32_t ok = bk_array_new(BK_DTYPE_F64, &n, 1, x, &a);
  if (ok >= 0) ok = bk_filter_new(BK_DESIGN_BUTTERWORTH, 4, 0, BK_BAND_LOW, 10, 0, 250, &f);
  if (ok >= 0) ok = bk_filter_apply(f, a, 1, &clean);               /* 1: both ways */
  if (ok >= 0) ok = bk_signal_peaks(clean, 0.5, NAN, NAN, 0, &beats, NULL);
  if (ok >= 0) ok = bk_array_info(beats, &info);
  bk_filter_free(f);
  bk_array_free(a);
  bk_array_free(clean);
  bk_array_free(beats);
  return ok >= 0 && info.len == 12 ? 0 : 1;
}
```

Live, a filter runs number by number (`Filter::run`, `bk_running_filter_*`, `Filter.run`); then it cannot look ahead, and is a little late. A `spectrogram` says which
frequencies there are when, and a heat map shows it. `smooth` evens out noise and leaves peaks as high as they are (Savitzky and
Golay's way), and `smooth_derivative` gives the slope of noisy numbers.

`Kalman` follows something that moves, by measurements that are off. It weighs what it expects, $\hat x$, against what was measured, $z$, by how sure
each of them is:

$$\hat x' = \hat x + K (z - H \hat x), \qquad K = P H^T (H P H^T + R)^{-1}$$

`follow` goes along with the measurements, and `smooth` uses the later ones too. A measurement that is missing is a NaN.

```rust
use brightkiln::num::{signal::Kalman, Array};

let k = Kalman::motion(1, 1.0, 0.1, 0.5).unwrap();                 // along a line, seen once a second, to half a unit
let seen = Array::new(&[6, 1], vec![0.1, 2.3, 3.8, 6.2, f64::NAN, 9.9]).unwrap();
let track = k.smooth(&seen).unwrap();
let state = track.states.to_vec();                                 // two numbers for each time
assert_eq!((state[8].round(), state[9].round()), (8.0, 2.0));      // where it was unseen, and how fast
```

```python
from brightkiln import num

k = num.signal.Kalman.motion(1, 1.0, 0.1, 0.5)            # along a line, seen once a second, to half a unit
track = k.smooth([0.1, 2.3, 3.8, 6.2, float("nan"), 9.9])
assert track.states[4].round().tolist() == [8, 2]         # where it was unseen, and how fast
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

## Exact slopes

Searches are quicker and surer when they know how the function changes. `autodiff` works that out from the function's own code, step by step, by the chain rule:

$$\frac{\partial f}{\partial x} = \sum_i \frac{\partial f}{\partial u_i} \frac{\partial u_i}{\partial x}$$

It is no estimate: the slopes are right to about as many digits as the function. A gradient takes the time of a few calls, for two unknowns
or for thousands. In Rust the function is written for any `Scalar`; in Python it is an ordinary one made of operators and `num`'s functions,
of whole arrays too; in C its steps are written down on a `BkTape`.

```rust
use brightkiln::num::autodiff::{gradient, Scalar};
use brightkiln::num::optimize::{self, Search};

/// How far three points are from a line, squared.
fn far<T: Scalar>(p: &[T]) -> T {
    let points = [(0.0, 1.0), (1.0, 3.0), (2.0, 4.0)];
    points.iter().fold(T::from(0.0), |sum, (x, y)| {
        let off = p[0] + p[1] * *x - *y;
        sum + off * off
    })
}
let (value, slopes) = gradient(|p| far(p), &[1.0, 1.0]).unwrap();
assert_eq!((value, slopes), (2.0, vec![-4.0, -6.0]));
let best = optimize::minimize_exact(|p| far(p), &[0.0, 0.0], &Search::default()).unwrap();
assert!((best.x[1] - 1.5).abs() < 1e-9);
```

```python
from brightkiln import num

def far(p):                                               # how far three points are from a line, squared
    return sum((p[0] + p[1] * x - y) ** 2 for x, y in [(0, 1), (1, 3), (2, 4)])

value, slopes = num.autodiff.gradient(far, [1.0, 1.0])
assert value == 2 and slopes == [-4, -6]
best = num.optimize.minimize(far, [0.0, 0.0], exact=True)
assert abs(best.x[1] - 1.5) < 1e-9
```

```c
#include "brightkiln.h"

int main(void) {
  /* x * sin(x) at 2, and its slope */
  BkTape *tape = NULL;
  if (bk_tape_new(&tape) < 0) return 1;
  BkVar x, y;
  double slope = 0;
  bk_tape_variable(tape, 2, &x);
  bk_tape_unary(tape, BK_ARRAY_SIN, x, &y);
  bk_tape_binary(tape, BK_ARRAY_MUL, x, y, &y);
  int32_t ok = bk_tape_slopes(tape, y, &x, 1, &slope);              /* a mistake on the way shows here */
  bk_tape_free(tape);
  double want = bk_num_sin(2) + 2 * bk_num_cos(2), off = slope - want;
  return ok >= 0 && off < 1e-15 && off > -1e-15 ? 0 : 2;
}
```

`jacobian` is for functions that give several numbers, and `hessian` says how the slopes change themselves.

## Fitting, and least values within limits

`fit` finds the parameters for which a model of yours comes nearest to measured values: those with the least sum

$$S(p) = \sum_{i=1}^m \left( \frac{y_i - f(x_i, p)}{\sigma_i} \right)^2$$

where $\sigma_i$ is how uncertain each value is, if that is known. It also says how sure each parameter is.

```rust
use brightkiln::num::{math, optimize::{self, Fitting, Outliers}};

let times = [0.0, 5.0, 10.0, 15.0, 20.0, 25.0, 30.0];
let mut heat = [902.0, 548.0, 331.0, 200.0, 123.0, 73.0, 46.0];    // a part that cools down
let model = |t: f64, p: &[f64]| p[0] * math::exp(-p[1] * t);
let found = optimize::fit(model, &times, &heat, &[500.0, 0.05], &Fitting::default()).unwrap();
assert!((found.x[0] - 902.3).abs() < 0.1 && (found.errors[0] - 1.0).abs() < 0.1);

heat[3] = 700.0;                                                   // one reading goes wrong
let how = Fitting { outliers: Outliers::Ignore(0.0), ..Default::default() };
let again = optimize::fit(model, &times, &heat, &[500.0, 0.05], &how).unwrap();
assert!(again.weights[3] == 0.0 && (again.x[0] - 902.3).abs() < 0.5);
```

```python
from brightkiln import num

times = [0, 5, 10, 15, 20, 25, 30]
heat = [902, 548, 331, 200, 123, 73, 46]                  # a part that cools down
model = lambda t, a, k: a * num.exp(-k * t)
fit = num.optimize.fit(model, times, heat, start=[500, 0.05])
assert abs(fit.x[0] - 902.3) < 0.1 and abs(fit.errors[0] - 1) < 0.1

heat[3] = 700                                             # one reading goes wrong
again = num.optimize.fit(model, times, heat, start=[500, 0.05], outliers="ignore")
assert again.weights[3] == 0 and abs(again.x[0] - 902.3) < 0.5
```

```c
#include <math.h>
#include "brightkiln.h"

static double model(double t, const double *p, size_t n, double *slope, void *user) {
  (void)n, (void)slope, (void)user;
  return p[0] * bk_num_exp(-p[1] * t);
}

int main(void) {
  const double times[7] = {0, 5, 10, 15, 20, 25, 30}, heat[7] = {902, 548, 331, 200, 123, 73, 46};
  double p[2] = {500, 0.05};                                        /* where to begin, and then what was found */
  BkFit fit;
  if (bk_fit(model, NULL, 0, times, heat, 7, p, 2, NULL, &fit) < 0) return 1;
  bk_fit_free(&fit);                                                /* (errors, weights and the rest) */
  return fabs(p[0] - 902.3) < 0.1 ? 0 : 2;
}
```

A search for a bent model begins at the numbers you give, so give some of the right size. `least_squares` does the same for what is no curve: a camera, or the joints of an
arm that is to reach something.

`minimize_within` finds the least value of a function among the places that are allowed: between a least and a most for each unknown, and
where conditions hold. The largest box with sides $a$, $a$ and $h$ from 12 of sheet metal, open at the top and at most half as high as wide, has the
greatest $a^2 h$ with $a^2 + 4 a h \le 12$ and $h \le a / 2$:

```rust
use brightkiln::num::optimize::{self, Limits, Search};

let limits = Limits::new()
    .between(&[0.0, 0.0], &[f64::INFINITY, f64::INFINITY])
    .linear(&[0.5, -1.0], 0.0, f64::INFINITY)                      // h is at most a / 2
    .condition(|b| b[0] * b[0] + 4.0 * b[0] * b[1], f64::NEG_INFINITY, 12.0);
let box_ = optimize::minimize_within(|b| -b[0] * b[0] * b[1], &[1.0, 0.5], &limits, &Search::default()).unwrap();
assert!((box_.x[0] - 2.0).abs() < 1e-6 && (box_.x[1] - 1.0).abs() < 1e-6);
```

```python
from brightkiln import num

inf = float("inf")
box = num.optimize.minimize_within(
    lambda b: -b[0] * b[0] * b[1], [1, 0.5], low=0,
    linear=[([0.5, -1], 0, inf)],                         # h is at most a / 2
    conditions=[(lambda b: b[0] * b[0] + 4 * b[0] * b[1], -inf, 12)])
assert num.allclose(box.x, [2, 1])
```

Limits that leave no place at all are an error that says which ones are against each other. In C they are a `BkLimits`, whose `conditions` are functions.

## Differential equations

When it is known how quickly things change, and not where that leads, there is `ode`. It follows any number of values $y$ from one time to another:

$$\frac{dy}{dt} = f(t, y), \qquad y(t_0) = y_0$$

A ball in the air has a height and a speed. The height changes by the speed, and the speed by gravity and by the drag of the air, $-9.81 - 0.01\, v \lvert v \rvert$. An
event is when something goes through 0, such as the height:

```rust
use brightkiln::num::ode::{self, Event, Solving};

let fly = |_: f64, y: &[f64], change: &mut [f64]| {
    change[0] = y[1];
    change[1] = -9.81 - 0.01 * y[1] * y[1].abs();
};
let lands = Event::new(|_, y| y[0]).falling().stops();
let ball = ode::solve(fly, 0.0, 60.0, &[0.0, 20.0], &Solving { events: vec![lands], ..Default::default() }).unwrap();
assert!(ball.stopped && (ball.events[0].time - 3.735).abs() < 1e-3);
assert!(ball.at(1.0).unwrap()[0] > 13.0);                          // the height at any time between
```

```python
from brightkiln import num

def fly(t, y):
    return [y[1], -9.81 - 0.01 * y[1] * abs(y[1])]

lands = num.ode.Event(lambda t, y: y[0], "falling", stops=True)
ball = num.ode.solve(fly, 0, 60, [0, 20], events=[lands])
assert ball.stopped and abs(ball.end_time - 3.735) < 1e-3
assert ball.at(1)[0] > 13                                 # the height at any time between
```

```c
#include <math.h>
#include "brightkiln.h"

static void fly(double t, const double *y, size_t n, double *change, void *user) {
  (void)t, (void)n, (void)user;
  change[0] = y[1];
  change[1] = -9.81 - 0.01 * y[1] * fabs(y[1]);
}

static double height(double t, const double *y, size_t n, void *user) {
  (void)t, (void)n, (void)user;
  return y[0];
}

int main(void) {
  const BkEvent lands = {height, NULL, BK_EVENT_FALLING, 1};        /* 1: it ends there */
  const BkSolving how = {.events = &lands, .n_events = 1};
  const double start[2] = {0, 20};
  BkSolution *ball = NULL;
  BkSolutionInfo info = {0};
  double y[2] = {0};
  int32_t ok = bk_ode_solve(fly, NULL, 0, 60, start, 2, &how, &ball);
  if (ok >= 0) ok = bk_solution_info(ball, &info);
  if (ok >= 0) ok = bk_solution_at(ball, 1, y);
  bk_solution_free(ball);
  return ok >= 0 && info.stopped && fabs(info.end - 3.735) < 1e-3 && y[0] > 13 ? 0 : 1;
}
```

The steps are as long as the exactness asked for allows (`within`, a part of each value, is $10^{-8}$). Some equations hold something that would settle in an instant beside what is of interest;
these are called stiff, and another method takes over by itself. `motion` is for planets, pendulums and whatever else moves
without friction: it keeps the energy $\frac{1}{2} v^2 + U(x)$ over millions of rounds, where others lose or gain a little in each.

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

## Points and shapes

`geometry` is for points on a plane and in space. What it says about which way three points turn is never wrong by rounding, and everything else stands on that: hulls, triangles and
combined shapes come out whole for any points, also for those in a line or on a circle.

```rust
use brightkiln::num::geometry::{self, Combine, Corners, Neighbours};
use brightkiln::num::random::Generator;

// stars that are nowhere nearer than 20 to each other, the one nearest to the middle, and all of them joined to triangles
let stars = geometry::scatter(&mut Generator::new(1), [0.0, 0.0], [640.0, 480.0], 20.0).unwrap();
let near = Neighbours::new(&stars).unwrap().nearest([320.0, 240.0]).unwrap();
assert!(near.distance < 20.0);
let net = geometry::triangulate(&stars).unwrap();
assert!(net.triangles.len() > stars.len());

// a wall with a window cut out, 0.1 thicker all around, and in triangles for drawing
let wall = vec![[0.0, 0.0], [6.0, 0.0], [6.0, 3.0], [0.0, 3.0]];
let window = vec![[1.0, 1.0], [2.0, 1.0], [2.0, 2.0], [1.0, 2.0]];
let left = geometry::combine(&[wall], &[window], Combine::Subtract).unwrap();
assert_eq!(geometry::area(&left), 17.0);
let thicker = geometry::grow(&left, 0.1, Corners::Sharp).unwrap();
assert!((geometry::area(&thicker) - (6.2 * 3.2 - 0.8 * 0.8)).abs() < 1e-9);
assert_eq!(geometry::triangulate_outlines(&left).unwrap().len(), 8);
```

```python
from brightkiln import num

# stars that are nowhere nearer than 20 to each other, the one nearest to the middle, and all of them joined to triangles
stars = num.geometry.scatter(num.random.Generator(1), (0, 0), (640, 480), 20)
which, far = num.geometry.Neighbours(stars).nearest((320, 240))
assert far < 20
net = num.geometry.triangulate(stars)
assert len(net.triangles) > len(stars)

# a wall with a window cut out, 0.1 thicker all around, and in triangles for drawing
wall = [(0, 0), (6, 0), (6, 3), (0, 3)]
window = [(1, 1), (2, 1), (2, 2), (1, 2)]
left = num.geometry.combine([wall], [window], "subtract")
assert num.geometry.area(left) == 17
thicker = num.geometry.grow(left, 0.1, "sharp")
assert abs(num.geometry.area(thicker) - (6.2 * 3.2 - 0.8 * 0.8)) < 1e-9
assert len(num.geometry.triangulate_outlines(left)) == 8
```

```c
#include "brightkiln.h"

int main(void) {
  /* shapes are all their corners one after the other, and how many each outline has */
  const double wall[8] = {0, 0, 6, 0, 6, 3, 0, 3}, window[8] = {1, 1, 2, 1, 2, 2, 1, 2};
  const size_t corners[2] = {4, 2}, one = 1;
  const int64_t four = 4;
  BkArray *a = NULL, *b = NULL, *n = NULL, *left = NULL, *counts = NULL;
  double area = 0;
  int32_t ok = bk_array_new(BK_DTYPE_F64, corners, 2, wall, &a);
  if (ok >= 0) ok = bk_array_new(BK_DTYPE_F64, corners, 2, window, &b);
  if (ok >= 0) ok = bk_array_new(BK_DTYPE_I64, &one, 1, &four, &n);
  if (ok >= 0) ok = bk_geometry_combine(a, n, b, n, BK_COMBINE_SUBTRACT, &left, &counts);
  if (ok >= 0) ok = bk_geometry_area(left, counts, &area);
  bk_array_free(a);
  bk_array_free(b);
  bk_array_free(n);
  bk_array_free(left);
  bk_array_free(counts);
  return ok >= 0 && area == 17 ? 0 : 1;
}
```

| For | Call |
|---|---|
| the outline of points, on a plane and in space | `hull`, `hull_3` |
| what is near to what | `Neighbours`: `nearest`, `within`, `pairs` |
| triangles between points, and in any outline with holes | `triangulate`, `triangulate_with`, `triangulate_outlines` |
| the part of a field that is nearest to each point | `voronoi` |
| shapes joined, overlapped, subtracted; crossings taken out | `combine`, `untangle` |
| larger or smaller by a distance, with round, sharp or cut corners | `grow` |
| how large, and whether a place is inside | `area`, `inside` |

An outline is a list of corners, and a shape a list of outlines: one in another is a hole. The area of an outline is $\frac{1}{2} \sum_i (x_i y_{i+1} - x_{i+1} y_i)$, which
is below 0 for a hole, so the areas of a shape's outlines add up.

## Surfaces and contour lines

Measured at a few scattered places, what is it like between them? A `Surface` goes through the values, `flat` in triangles or `smooth`, and `grid` gives a table of it, which a
chart shows as a heat map with lines of equal height.

```rust
use brightkiln::num::chart::{Chart, Series};
use brightkiln::num::interpolate::Surface;

// how hot a shelf is at five places, over its width and depth
let places = [[0.0, 0.0], [60.0, 0.0], [60.0, 40.0], [0.0, 40.0], [30.0, 20.0]];
let shelf = Surface::smooth(&places, &[1030.0, 1034.0, 1046.0, 1044.0, 1040.0]).unwrap();
assert!((shelf.at([30.0, 20.0]).unwrap() - 1040.0).abs() < 1e-9 && shelf.at([70.0, 0.0]).is_none());

let (x, y): (Vec<f64>, Vec<f64>) = ((0..=60).map(f64::from).collect(), (0..=40).map(f64::from).collect());
let table = shelf.grid(&x, &y).unwrap();
let mut chart = Chart::new();
chart.add(Series::heat_map(&table).extent(-0.5, 60.5, -0.5, 40.5)).unwrap();
chart.add(Series::contours(&table, &[1035.0, 1040.0, 1045.0]).extent(-0.5, 60.5, -0.5, 40.5)).unwrap();
assert!(chart.to_svg().starts_with("<svg"));
```

```python
from brightkiln import num

# how hot a shelf is at five places, over its width and depth
places = [(0, 0), (60, 0), (60, 40), (0, 40), (30, 20)]
shelf = num.interpolate.Surface(places, [1030, 1034, 1046, 1044, 1040], smooth=True)
assert abs(shelf(30, 20) - 1040) < 1e-9

table = shelf.grid(num.arange(61.0), num.arange(41.0))
chart = num.Chart("The shelf", xlabel="width", ylabel="depth")
chart.heat_map(table, extent=(-0.5, 60.5, -0.5, 40.5)).contours(table, [1035, 1040, 1045], extent=(-0.5, 60.5, -0.5, 40.5))
assert chart.to_svg().startswith("<svg")
```

```c
#include <math.h>
#include "brightkiln.h"

int main(void) {
  const double places[10] = {0, 0, 60, 0, 60, 40, 0, 40, 30, 20}, heat[5] = {1030, 1034, 1046, 1044, 1040}, middle[2] = {30, 20};
  const size_t table[2] = {5, 2}, five = 5, one[2] = {1, 2};
  BkArray *p = NULL, *v = NULL, *at = NULL, *got = NULL;
  BkScattered *shelf = NULL;
  double t = 0;
  int32_t ok = bk_array_new(BK_DTYPE_F64, table, 2, places, &p);
  if (ok >= 0) ok = bk_array_new(BK_DTYPE_F64, &five, 1, heat, &v);
  if (ok >= 0) ok = bk_array_new(BK_DTYPE_F64, one, 2, middle, &at);
  if (ok >= 0) ok = bk_scattered_new(p, v, 1, &shelf);              /* 1: smooth */
  if (ok >= 0) ok = bk_scattered_at(shelf, at, &got);
  if (ok >= 0) ok = bk_array_read(got, &t, sizeof t);
  bk_scattered_free(shelf);
  bk_array_free(p);
  bk_array_free(v);
  bk_array_free(at);
  bk_array_free(got);
  return ok >= 0 && fabs(t - 1040) < 1e-9 ? 0 : 1;
}
```

`geometry::contours` gives the lines themselves, as points to draw or count with.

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
- The steps of a sparse solver, a search and a differential equation end where the exactness that was asked for is reached, or with an error; none gives a number that only looks like a result.
- Triangles are for a plane: there are none in space (tetrahedra) yet. Linear programming, a search for the least of all valleys, and clustering are planned too: see the [roadmap](../ROADMAP.md).

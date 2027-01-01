//! Solvers that go towards the answer step by step. They need the matrix only to multiply with it.

use super::super::linalg::{exponent, shift, Linear, Work};
use super::super::{Array, NumError};
use super::incomplete::{not_positive, Rough};
use super::{filled, room, Sparse};
use crate::ErrorKind;

/// What helps a solver to need fewer steps: a rough solution of the equations, worked out once and used in every step.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Default)]
pub enum Help {
    /// None.
    Nothing,
    /// The diagonal of the matrix: costs next to nothing, and evens out rows of different sizes.
    #[default]
    Diagonal,
    /// Triangular factors that are stored only where the matrix is ("incomplete LU"): each step takes about twice as long, and there are often a third as many. Not for [`least_squares`].
    Incomplete,
}

/// How far a solver goes, and how.
///
/// ```
/// use brightkiln::num::sparse::{Help, Steps};
/// let steps = Steps { tolerance: 1e-6, help: Help::Incomplete, ..Steps::default() };
/// # assert_eq!(steps.restart, 50);
/// ```
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Steps {
    /// It ends when `b - A x` is no longer than this part of `b` (1e-10 at first), as lengths of vectors.
    pub tolerance: f64,
    /// After so many steps it gives up, with an error. 0, as at first, is ten for each unknown, and at least 1,000.
    pub most: usize,
    /// What makes the way shorter.
    pub help: Help,
    /// For [`gmres`] only: it keeps a vector for each step, and begins anew from where it is after so many (50 at first). More can need fewer steps, and take more memory.
    pub restart: usize,
}

impl Default for Steps {
    fn default() -> Steps {
        Steps { tolerance: 1e-10, most: 0, help: Help::default(), restart: 50 }
    }
}

/// What a solver found.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Solved<T: Linear> {
    /// The unknowns.
    pub x: Array<T>,
    /// How many steps it took.
    pub steps: usize,
    /// How long `b - A x` is, as a part of the length of `b`, worked out from `x` at the end.
    pub residual: f64,
}

/// Two vectors, the first conjugated, multiplied and summed up; in lanes, which the compiler puts side by side.
fn dot<W: Work>(a: &[W], b: &[W]) -> W {
    let (a4, a_rest) = a.as_chunks::<4>();
    let (b4, b_rest) = b.as_chunks::<4>();
    let mut s = [W::default(); 4];
    for (a, b) in a4.iter().zip(b4) {
        for ((s, a), &b) in s.iter_mut().zip(a).zip(b) {
            *s = *s + a.conj() * b;
        }
    }
    a_rest.iter().zip(b_rest).fold((s[0] + s[1]) + (s[2] + s[3]), |s, (a, &b)| s + a.conj() * b)
}

fn length<W: Work>(a: &[W]) -> f64 {
    dot(a, a).re().sqrt()
}

/// `y += k x`.
fn add<W: Work>(y: &mut [W], k: W, x: &[W]) {
    y.iter_mut().zip(x).for_each(|(y, &x)| *y = *y + k * x);
}

/// The equations with numbers near 1, so that no square in between is too large or too small.
struct Equations<W: Work> {
    a: Sparse<W>,
    b: Vec<W>,
    x: Vec<W>,
    /// The power of 2 that was taken out of the unknowns.
    e: i32,
    most: usize,
    /// How long `b` is.
    size: f64,
}

/// The largest part of a number in the list, as a power of 2. An error if one is infinite or NaN.
fn top<W: Work>(v: &[W], what: &str) -> Result<i32, NumError> {
    let top = v.iter().fold(0.0f64, |t, x| t.max(x.re().abs()).max(x.im().abs()));
    // (`max` passes over NaN)
    if !top.is_finite() || v.iter().any(|x| x.re().is_nan() || x.im().is_nan()) {
        return Err(NumError::invalid(format!("a number in {what} is infinite or NaN")));
    }
    Ok(if top > 0.0 { exponent(top) } else { 0 })
}

fn scaled<W: Work>(v: &mut [W], e: i32) {
    if e != 0 {
        let (a, b) = (shift(1.0, e / 2), shift(1.0, e - e / 2));
        v.iter_mut().for_each(|x| *x = x.times(a).times(b));
    }
}

fn up<T: Linear>(a: &Array<T>) -> Result<Vec<T::Work>, NumError> {
    let mut v = room(a.len())?;
    v.extend(a.iter().map(T::up));
    Ok(v)
}

impl<W: Work> Equations<W> {
    fn new<T: Linear<Work = W>>(
        a: &Sparse<T>,
        b: &Array<T>,
        start: Option<&Array<T>>,
        steps: &Steps,
    ) -> Result<Equations<W>, NumError> {
        let [m, n] = a.shape;
        if b.shape() != [m] || start.is_some_and(|x| x.shape() != [n]) {
            return Err(NumError::invalid(format!(
                "equations with a matrix of shape {:?}, {:?} on the right{}",
                a.shape,
                b.shape(),
                start.map_or(String::new(), |x| format!(" and a start of {:?}", x.shape()))
            )));
        }
        if !(steps.tolerance > 0.0 && steps.tolerance < 1.0) || steps.restart == 0 {
            return Err(NumError::invalid(format!("a search with {steps:?}")));
        }
        let mut a = a.map(T::up)?;
        let (mut b, mut x) = (up(b)?, start.map_or_else(|| filled(n, W::default()), up)?);
        let (ea, eb) = (top(&a.values, "the matrix")?, top(&b, "b")?);
        top(&x, "the start")?;
        let e = eb - ea;
        scaled(&mut a.values, -ea);
        scaled(&mut b, -eb);
        scaled(&mut x, -e);
        // (a start so far away that it does not fit is worth nothing)
        if !length(&x).is_finite() {
            x.fill(W::default());
        }
        let most = if steps.most == 0 { n.saturating_mul(10).max(1000) } else { steps.most };
        let size = length(&b);
        Ok(Equations { a, b, x, e, most, size })
    }

    /// `b - A x` into `r`, and how long it is.
    fn off(&self, r: &mut [W]) -> f64 {
        self.a.multiply(&self.x, r, 1, 0);
        r.iter_mut().zip(&self.b).for_each(|(r, &b)| *r = b - *r);
        length(r)
    }

    fn solved<T: Linear<Work = W>>(mut self, steps: usize, off: f64) -> Result<Solved<T>, NumError> {
        scaled(&mut self.x, self.e);
        let mut x = room(self.x.len())?;
        x.extend(self.x.iter().map(|&x| T::down(x)));
        if x.iter().any(|&x: &T| !x.parts().square().is_finite() && !Work::abs(x.parts()).is_finite()) {
            return Err(NumError::new(ErrorKind::Limit, format!("the solution does not fit in {}", T::dtype())));
        }
        Ok(Solved { x: x.into(), steps, residual: if self.size > 0.0 { off / self.size } else { 0.0 } })
    }

    /// Lets `round` go on from where `x` is until what is left is short enough. It gets `x`, what is left, how long that may be and how many steps there are still, and gives
    /// how many it took. What is left is worked out anew after each round; rounds that get no nearer are the end.
    fn rounds<T: Linear<Work = W>>(
        mut self,
        steps: &Steps,
        mut round: impl FnMut(&Sparse<W>, &mut [W], &mut [W], f64, usize) -> Result<usize, NumError>,
    ) -> Result<Solved<T>, NumError> {
        if self.size == 0.0 {
            self.x.fill(W::default());
            return self.solved(0, 0.0);
        }
        let goal = steps.tolerance * self.size;
        let mut r = filled(self.b.len(), W::default())?;
        let mut off = self.off(&mut r);
        if off > self.size {
            // (worse than beginning at 0)
            self.x.fill(W::default());
            r.copy_from_slice(&self.b);
            off = self.size;
        }
        let (mut taken, mut idle) = (0, 0);
        while off > goal {
            if taken >= self.most || idle == 3 {
                let why = if idle == 3 { "and comes no nearer" } else { "the most allowed" };
                return Err(NumError::new(
                    ErrorKind::Limit,
                    format!(
                        "after {taken} steps, {why}, what is left is {:.1e} of b, not {:.1e}",
                        off / self.size,
                        steps.tolerance
                    ),
                ));
            }
            let mut x = std::mem::take(&mut self.x);
            let mut try_x = room(x.len())?;
            try_x.extend_from_slice(&x);
            taken += round(&self.a, &mut try_x, &mut r, goal, self.most - taken)?;
            std::mem::swap(&mut x, &mut try_x);
            self.x = x;
            let now = self.off(&mut r);
            if now < off {
                idle = if now > 0.99 * off { idle + 1 } else { 0 };
                off = now;
            } else {
                // (back to where it was; NaN comes here too)
                idle += 1;
                self.x = try_x;
                off = self.off(&mut r);
            }
        }
        self.solved(taken, off)
    }
}

fn square<T: Linear>(a: &Sparse<T>) -> Result<(), NumError> {
    if a.shape[0] == a.shape[1] {
        return Ok(());
    }
    Err(NumError::invalid(format!("a matrix of shape {:?} is not square: use least_squares", a.shape)))
}

/// Solves `A x = b` for a symmetric (or Hermitian) matrix that has only positive eigenvalues, such as those of springs, heat and smoothing: the quickest way
/// for these, and the one that needs least memory.
///
/// `start` is where to begin, if there is a guess (such as the last frame's answer). That the matrix is symmetric is not looked at; an answer that is wrong because it is not is not
/// given, but an error.
///
/// ```
/// use brightkiln::num::{sparse::{self, Help, Sparse, Steps}, Array};
/// let a: Sparse<f64> = Sparse::from_triplets([2, 2], [(0, 0, 4.0), (0, 1, 1.0), (1, 0, 1.0), (1, 1, 3.0)])?;
/// let s = sparse::conjugate_gradients(&a, &Array::from(vec![1.0, 2.0]), None, &Steps::default())?;
/// assert!((s.x.get(&[0]).unwrap() - 1.0 / 11.0).abs() < 1e-12 && s.steps == 2);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn conjugate_gradients<T: Linear>(
    a: &Sparse<T>,
    b: &Array<T>,
    start: Option<&Array<T>>,
    steps: &Steps,
) -> Result<Solved<T>, NumError> {
    square(a)?;
    let all = Equations::new(a, b, start, steps)?;
    let rough = Rough::new(&all.a, steps.help, true)?;
    let n = all.b.len();
    let (mut z, mut p, mut q) =
        (filled(n, T::Work::default())?, filled(n, T::Work::default())?, filled(n, T::Work::default())?);
    all.rounds(steps, |a, x, r, goal, most| {
        rough.solve(r, &mut z);
        p.copy_from_slice(&z);
        let mut rz = dot(r, &z).re();
        for step in 0..most {
            a.multiply(&p, &mut q, 1, 0);
            let pq = dot(&p, &q).re();
            // (a little below 0 can be rounding)
            if pq < -1e-10 * length(&p) * length(&q) {
                return Err(not_positive(format!("found in step {}", step + 1)));
            }
            if !(pq > 0.0 && rz > 0.0) {
                return Ok(step + 1);
            }
            let by = T::Work::of(rz / pq);
            add(x, by, &p);
            add(r, -by, &q);
            if length(r) <= goal {
                return Ok(step + 1);
            }
            rough.solve(r, &mut z);
            let new = dot(r, &z).re();
            let by = new / rz;
            p.iter_mut().zip(&z).for_each(|(p, &z)| *p = z + p.times(by));
            rz = new;
        }
        Ok(most)
    })
}

/// Solves `A x = b` for any square matrix ("generalized minimal residuals"). What is left never grows from step to step, but it keeps a vector for each step until it begins anew:
/// see [`Steps::restart`].
///
/// ```
/// use brightkiln::num::{sparse::{self, Sparse, Steps}, Array};
/// let a: Sparse<f64> = Sparse::from_triplets([2, 2], [(0, 1, 2.0), (1, 0, -1.0)])?;
/// let s = sparse::gmres(&a, &Array::from(vec![6.0, 5.0]), None, &Steps::default())?;
/// assert!((s.x.get(&[0]).unwrap() + 5.0).abs() < 1e-9 && (s.x.get(&[1]).unwrap() - 3.0).abs() < 1e-9);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn gmres<T: Linear>(
    a: &Sparse<T>,
    b: &Array<T>,
    start: Option<&Array<T>>,
    steps: &Steps,
) -> Result<Solved<T>, NumError> {
    square(a)?;
    let all = Equations::new(a, b, start, steps)?;
    let rough = Rough::new(&all.a, steps.help, false)?;
    let n = all.b.len();
    let (zero, one) = (T::Work::default(), T::Work::of(1.0));
    let (mut z, mut w) = (filled(n, zero)?, filled(n, zero)?);
    // vectors of length 1 at right angles, kept from round to round for their memory
    let mut v: Vec<Vec<T::Work>> = Vec::new();
    all.rounds(steps, |a, x, r, goal, most| {
        let most = most.min(steps.restart).min(n);
        let size = length(r);
        let mut keep = |k: usize, from: &[T::Work], size: f64| -> Result<(), NumError> {
            if v.len() == k {
                v.push(filled(n, zero)?);
            }
            v[k].iter_mut().zip(from).for_each(|(v, &x)| *v = x.times(1.0 / size));
            Ok(())
        };
        keep(0, r, size)?;
        // the columns of an upper triangle, and the turns that made it one
        let mut h: Vec<Vec<T::Work>> = Vec::new();
        let mut turns: Vec<(f64, T::Work)> = Vec::new();
        let mut g = vec![T::Work::of(size)];
        for j in 0..most {
            rough.solve(&v[j], &mut z);
            a.multiply(&z, &mut w, 1, 0);
            let before = length(&w);
            let mut col = vec![zero; j + 1];
            // twice, as the first leaves rounding errors
            for _ in 0..2 {
                for (c, v) in col.iter_mut().zip(&v) {
                    let k = dot(v, &w);
                    *c = *c + k;
                    add(&mut w, -k, v);
                }
            }
            let mut rest = length(&w);
            if rest <= 1e-14 * before {
                rest = 0.0;
            }
            for (i, &(c, s)) in turns.iter().enumerate() {
                let (p, q) = (col[i], col[i + 1]);
                (col[i], col[i + 1]) = (p.times(c) + s * q, q.times(c) - s.conj() * p);
            }
            let p = col[j];
            let all = (p.square() + rest * rest).sqrt();
            let size = p.square().sqrt();
            let (c, s) = if size > 0.0 && all > 0.0 { (size / all, p.times(rest / size / all)) } else { (0.0, one) };
            col[j] = p.times(c) + s.times(rest);
            let last = g[j];
            g[j] = last.times(c);
            g.push(-(s.conj() * last));
            turns.push((c, s));
            h.push(col);
            if rest == 0.0 || g[j + 1].square().sqrt() <= goal {
                break;
            }
            if j + 1 < most {
                if v.len() == j + 1 {
                    v.push(filled(n, zero)?);
                }
                v[j + 1].iter_mut().zip(&w).for_each(|(v, &x)| *v = x.times(1.0 / rest));
            }
        }
        // the combination of the vectors
        let k = h.len();
        let mut y = vec![zero; k];
        for i in (0..k).rev() {
            let s = (i + 1..k).fold(g[i], |s, j| s - h[j][i] * y[j]);
            // (0 only if the matrix is singular)
            y[i] = if h[i][i] == zero { zero } else { s / h[i][i] };
        }
        w.fill(zero);
        for (&y, v) in y.iter().zip(&v) {
            add(&mut w, y, v);
        }
        rough.solve(&w, &mut z);
        add(x, one, &z);
        Ok(k)
    })
}

/// Solves `A x = b` for any square matrix with a few vectors of memory ("stabilized biconjugate gradients"). Each step has two products, and what is left jumps up and
/// down on the way. Where it does not get there, [`gmres`] may.
pub fn bicgstab<T: Linear>(
    a: &Sparse<T>,
    b: &Array<T>,
    start: Option<&Array<T>>,
    steps: &Steps,
) -> Result<Solved<T>, NumError> {
    square(a)?;
    let all = Equations::new(a, b, start, steps)?;
    let rough = Rough::new(&all.a, steps.help, false)?;
    let n = all.b.len();
    let new = || filled(n, T::Work::default());
    let (mut r0, mut p, mut v, mut t, mut y, mut z) = (new()?, new()?, new()?, new()?, new()?, new()?);
    let mut best = new()?;
    all.rounds(steps, |a, x, r, goal, most| {
        r0.copy_from_slice(r);
        p.copy_from_slice(r);
        let (mut rho, mut size) = (dot(&r0, r), length(r));
        // what is left jumps, so the nearest place is kept
        let (mut nearest, mut now) = (size, size);
        best.copy_from_slice(x);
        let mut taken = 0;
        loop {
            if now < 0.5 * nearest {
                nearest = now;
                best.copy_from_slice(x);
            }
            if taken == most {
                break;
            }
            taken += 1;
            rough.solve(&p, &mut y);
            a.multiply(&y, &mut v, 1, 0);
            let rv = dot(&r0, &v);
            // what would divide by nothing ends the round, and the next begins with other vectors
            if rv.square().sqrt() <= 1e-30 * size * length(&v) {
                break;
            }
            let alpha = rho / rv;
            add(r, -alpha, &v);
            add(x, alpha, &y);
            now = length(r);
            if now <= goal {
                return Ok(taken);
            }
            rough.solve(r, &mut z);
            a.multiply(&z, &mut t, 1, 0);
            let tt = dot(&t, &t).re();
            let omega = dot(&t, r).times(1.0 / tt);
            if !(tt > 0.0 && omega.square() > 0.0) {
                break;
            }
            add(x, omega, &z);
            add(r, -omega, &t);
            now = length(r);
            if now <= goal {
                return Ok(taken);
            }
            if !now.is_finite() {
                break;
            }
            let next = dot(&r0, r);
            if next.square().sqrt() <= 1e-12 * size * now {
                // nearly nothing is left of where it began: as if it began here (much earlier or later than this takes
                // up to five times the steps on grids)
                r0.copy_from_slice(r);
                p.copy_from_slice(r);
                (rho, size) = (dot(&r0, r), now);
                continue;
            }
            let beta = (next / rho) * (alpha / omega);
            rho = next;
            for ((p, &v), &r) in p.iter_mut().zip(&v).zip(r.iter()) {
                *p = r + beta * (*p - omega * v);
            }
        }
        if now.is_nan() || now > nearest {
            x.copy_from_slice(&best);
        }
        Ok(taken)
    })
}

/// The `x` for which `A x` is nearest to `b`: the least sum of the squares of `b - A x`, for a matrix of any shape.
///
/// `damp` adds the square of `damp` times the length of `x` to what is made least; 0 is none. It keeps the unknowns small where the equations say little about them.
///
/// It ends when changing any one unknown could bring `b - A x` down by no more than [`Steps::tolerance`] of the length of `b`. The `residual` it gives is what is left, which
/// is large where the equations contradict each other. Where many `x` are equally good and there is no `start`, [`Help::Nothing`] gives the shortest, and [`Help::Diagonal`] one of the others.
///
/// ```
/// use brightkiln::num::{sparse::{self, Sparse, Steps}, Array};
/// // a line through (0, 1), (1, 2) and (2, 4)
/// let a: Sparse<f64> = Sparse::from_triplets([3, 2], [(0, 0, 1.0), (1, 0, 1.0), (2, 0, 1.0), (1, 1, 1.0), (2, 1, 2.0)])?;
/// let s = sparse::least_squares(&a, &Array::from(vec![1.0, 2.0, 4.0]), 0.0, None, &Steps::default())?;
/// assert!((s.x.get(&[0]).unwrap() - 5.0 / 6.0).abs() < 1e-9 && (s.x.get(&[1]).unwrap() - 1.5).abs() < 1e-9);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn least_squares<T: Linear>(
    a: &Sparse<T>,
    b: &Array<T>,
    damp: f64,
    start: Option<&Array<T>>,
    steps: &Steps,
) -> Result<Solved<T>, NumError> {
    if !(damp >= 0.0 && damp.is_finite()) || steps.help == Help::Incomplete {
        return Err(NumError::invalid(format!("least squares with damp {damp} and {:?}", steps.help)));
    }
    let ea = top(&a.map(T::up)?.values, "the matrix")?;
    let mut all = Equations::new(a, b, start, steps)?;
    // (the matrix was divided by this power of 2, and so is the damping)
    let damp = shift(damp, -ea);
    let more = damp * damp;
    if !more.is_finite() {
        return Err(NumError::invalid("the damping is far too large for the matrix"));
    }
    let [m, n] = all.a.shape;
    let zero = T::Work::default();
    // the conjugate transpose, and the square of each column's length
    let mut t = all.a.transpose()?;
    t.values.iter_mut().for_each(|x| *x = x.conj());
    let mut long = room(n)?;
    long.extend((0..n).map(|j| t.row(j).1.iter().fold(more, |s, x| s + x.square())));
    let help = |j: usize| match steps.help {
        Help::Nothing => 1.0,
        _ if long[j] > 0.0 => 1.0 / long[j],
        _ => 0.0,
    };
    let goal = steps.tolerance * all.size;
    let (mut r, mut s, mut p, mut q) = (filled(m, zero)?, filled(n, zero)?, filled(n, zero)?, filled(m, zero)?);
    // which way is down, and how far one unknown alone could go
    let slope = |x: &[T::Work], r: &[T::Work], s: &mut [T::Work]| {
        t.multiply(r, s, 1, 0);
        s.iter_mut().zip(x).for_each(|(s, &x)| *s = *s - x.times(more));
        s.iter().zip(&long).filter(|(_, &l)| l > 0.0).fold(0.0f64, |t, (s, &l)| t.max(s.square() / l)).sqrt()
    };
    let (mut taken, mut idle, mut best) = (0, 0, f64::INFINITY);
    loop {
        // (a round begins from what is really left)
        let off = all.off(&mut r);
        let down = slope(&all.x, &r, &mut s);
        if down <= goal {
            return all.solved(taken, off);
        }
        idle = if down < 0.5 * best { 0 } else { idle + 1 };
        best = best.min(down);
        if taken >= all.most || idle == 4 || !down.is_finite() {
            return Err(NumError::new(
                ErrorKind::Limit,
                format!(
                    "after {taken} steps, one unknown alone could still bring b - A x down by {:.1e} of b, not {:.1e}",
                    down / all.size,
                    steps.tolerance
                ),
            ));
        }
        p.iter_mut().zip(&s).enumerate().for_each(|(j, (p, &s))| *p = s.times(help(j)));
        let mut sz = dot(&s, &p).re();
        while taken < all.most {
            taken += 1;
            all.a.multiply(&p, &mut q, 1, 0);
            let all_q = dot(&q, &q).re() + more * dot(&p, &p).re();
            if !(all_q > 0.0 && sz > 0.0) {
                break;
            }
            let by = T::Work::of(sz / all_q);
            add(&mut all.x, by, &p);
            add(&mut r, -by, &q);
            // (a little under the goal, as the round's own sums drift)
            if slope(&all.x, &r, &mut s) <= 0.5 * goal {
                break;
            }
            let new = s.iter().enumerate().fold(0.0, |t, (j, s)| t + s.square() * help(j));
            let by = new / sz;
            p.iter_mut().zip(&s).enumerate().for_each(|(j, (p, &s))| *p = s.times(help(j)) + p.times(by));
            sz = new;
        }
    }
}

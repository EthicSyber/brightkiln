//! What makes the solvers' way shorter: a rough solution of the equations that costs little, used in every step.

use super::super::linalg::Work;
use super::super::NumError;
use super::{filled, room, Help, Sparse};
use crate::ErrorKind;

/// A rough inverse of a matrix.
pub(super) enum Rough<W: Work> {
    Nothing,
    /// One over the numbers on the diagonal.
    Diagonal(Vec<W>),
    /// A lower triangle with ones on its diagonal, which are not stored, and an upper one, in one matrix; and where the diagonal is in each row.
    Triangles(Sparse<W>, Vec<usize>),
}

impl<W: Work> Rough<W> {
    /// `positive`: for a matrix that has only positive eigenvalues, and so a positive diagonal.
    pub fn new(a: &Sparse<W>, help: Help, positive: bool) -> Result<Rough<W>, NumError> {
        match help {
            Help::Nothing => Ok(Rough::Nothing),
            Help::Diagonal => {
                let mut d = room(a.shape[0])?;
                for i in 0..a.shape[0] {
                    let x = a.get(i, i).unwrap_or_default();
                    if positive && x.re() <= 0.0 {
                        return Err(not_positive(format!("number {i} on the diagonal is {x}")));
                    }
                    let inverse = W::one() / x;
                    // (none for a 0, or for a number so small that one over it is infinite)
                    d.push(if inverse.square().is_finite() { inverse } else { W::one() });
                }
                Ok(Rough::Diagonal(d))
            }
            Help::Incomplete => {
                // the diagonal has to be stored
                let full = a.add(&Sparse::eye(a.shape[0])?.scale(W::default())?)?;
                // a factor that cannot be made or is of no use: once more with a heavier diagonal
                for more in [0.0, 1e-3, 1e-2, 0.1, 1.0, 10.0] {
                    if let Some(r) = triangles(&full, more, positive)? {
                        return Ok(r);
                    }
                }
                if positive {
                    return Err(not_positive("its rough factors have a diagonal that is not".into()));
                }
                Err(NumError::new(ErrorKind::Invalid, "the matrix has no rough factors: take another help"))
            }
        }
    }

    /// `y` is roughly the solution of `A y = x`.
    pub fn solve(&self, x: &[W], y: &mut [W]) {
        match self {
            Rough::Nothing => y.copy_from_slice(x),
            Rough::Diagonal(d) => y.iter_mut().zip(x).zip(d).for_each(|((y, &x), &d)| *y = x * d),
            Rough::Triangles(lu, middle) => {
                for (i, &x) in x.iter().enumerate() {
                    let r = lu.starts[i]..middle[i];
                    let below = lu.columns[r.clone()].iter().zip(&lu.values[r]);
                    y[i] = below.fold(x, |s, (&j, &l)| s - l * y[j as usize]);
                }
                for i in (0..x.len()).rev() {
                    let r = middle[i] + 1..lu.starts[i + 1];
                    let above = lu.columns[r.clone()].iter().zip(&lu.values[r]);
                    y[i] = above.fold(y[i], |s, (&j, &u)| s - u * y[j as usize]) / lu.values[middle[i]];
                }
            }
        }
    }
}

pub(super) fn not_positive(why: String) -> NumError {
    NumError::invalid(format!("the matrix does not have only positive eigenvalues ({why}): use gmres or lu"))
}

/// Gauss's elimination that forgets what falls on places where nothing is stored, with the diagonal made heavier by `more` of each row's largest number.
/// `None` if that comes to a 0 (or, if it has to be `positive`, below).
fn triangles<W: Work>(a: &Sparse<W>, more: f64, positive: bool) -> Result<Option<Rough<W>>, NumError> {
    let n = a.shape[0];
    let mut lu = a.with(a.values.clone())?;
    let mut middle = filled(n, 0)?;
    // where each column is in the row at hand, one more than that; 0 for nowhere
    let mut at = filled(n, 0usize)?;
    for i in 0..n {
        let r = lu.starts[i]..lu.starts[i + 1];
        for k in r.clone() {
            at[lu.columns[k] as usize] = k + 1;
        }
        let d = at[i] - 1;
        middle[i] = d;
        let top = lu.values[r.clone()].iter().fold(0.0f64, |t, x| t.max(x.square())).sqrt();
        let x = lu.values[d];
        lu.values[d] = x + W::of(if x.re() < 0.0 { -top } else { top } * more);
        for k in r.start..d {
            let j = lu.columns[k] as usize;
            let l = lu.values[k] / lu.values[middle[j]];
            lu.values[k] = l;
            for p in middle[j] + 1..lu.starts[j + 1] {
                let to = at[lu.columns[p] as usize];
                if to > 0 {
                    lu.values[to - 1] = lu.values[to - 1] - l * lu.values[p];
                }
            }
        }
        for k in r {
            at[lu.columns[k] as usize] = 0;
        }
        let x = lu.values[d];
        let small = x.square().sqrt() <= 1e-10 * top;
        if small || !x.square().is_finite() || positive && x.re() <= 0.0 {
            return Ok(None);
        }
    }
    Ok(Some(Rough::Triangles(lu, middle)))
}

//! Curves and surfaces through points (since 0.39).
//!
//! - [`interp`]: straight lines between values.
//! - [`Spline`]: a smooth curve through values, one for each place: cubic, or one that never goes beyond its neighbours.
//! - [`Surface`]: through values at any points of a plane, smooth or of flat triangles (since 0.40).
//! - [`Bezier`] and [`BezierPath`]: curves in the plane, in space, or with any number of coordinates, as drawing programs, fonts and animations have them.
//!
//! ```
//! use brightkiln::num::{interpolate::{Ends, Spline}, Array};
//!
//! let hours = Array::from(vec![0.0, 6.0, 12.0, 18.0, 24.0]);
//! let degrees = Array::from(vec![11.0, 9.0, 19.0, 17.0, 11.0]);
//! let day = Spline::cubic(&hours, &degrees, Ends::Periodic)?;
//! assert_eq!(day.at(12.0), 19.0);
//! assert!((day.at(14.0) - 19.6).abs() < 0.5);
//! assert_eq!(day.at(30.0), day.at(6.0)); // and so on, day after day
//! # Ok::<(), brightkiln::num::NumError>(())
//! ```

mod bezier;
mod spline;
mod surface;

pub use bezier::{Bezier, BezierPath, Nearest};
pub use spline::{Ends, Spline};
pub use surface::Surface;

use super::array::room;
use super::{Array, NumError, Real};

/// Numbers as `f64`s, which have to be finite.
fn finite<T: Real>(a: &Array<T>, what: &str) -> Result<Vec<f64>, NumError> {
    if a.ndim() != 1 {
        return Err(NumError::invalid(format!("the {what} have to be a list, not of shape {:?}", a.shape())));
    }
    let mut v = room(a.len())?;
    v.extend(a.iter().map(T::to_f64));
    match v.iter().find(|x| !x.is_finite()) {
        Some(x) => Err(NumError::invalid(format!("there is {x} among the {what}"))),
        None => Ok(v),
    }
}

/// Places that grow, and as many values.
fn points<X: Real, Y: Real>(x: &Array<X>, y: &Array<Y>, least: usize) -> Result<(Vec<f64>, Vec<f64>), NumError> {
    let (x, y) = (finite(x, "places")?, finite(y, "values")?);
    if x.len() != y.len() || x.len() < least {
        return Err(NumError::invalid(format!(
            "{} places and {} values, where as many of both are needed, and {least} or more",
            x.len(),
            y.len()
        )));
    }
    if let Some(i) = x.windows(2).position(|w| w[0] >= w[1]) {
        return Err(NumError::invalid(format!("places have to grow, but after {} there is {}", x[i], x[i + 1])));
    }
    Ok((x, y))
}

/// Values at the places `at`, on straight lines between the values `y` at the places `x`, which have to grow. Before the first place and after the last it is the value there, as with NumPy's `interp`. NaN where a place is NaN.
///
/// ```
/// use brightkiln::num::{interpolate::interp, Array};
/// let (x, y) = (Array::from(vec![0, 10, 20]), Array::from(vec![1.0, 2.0, 5.0]));
/// assert_eq!(interp(&Array::from(vec![5.0, 12.0, 99.0]), &x, &y)?.to_vec(), [1.5, 2.6, 5.0]);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn interp<T: Real, X: Real, Y: Real>(at: &Array<T>, x: &Array<X>, y: &Array<Y>) -> Result<Array<f64>, NumError> {
    let (x, y) = points(x, y, 1)?;
    at.map(|t| {
        let t = t.to_f64();
        if t.is_nan() {
            return t;
        }
        let i = x.partition_point(|&x| x <= t);
        if i == 0 {
            y[0]
        } else if i == x.len() || x[i - 1] == t {
            y[i - 1]
        } else {
            let part = (t * 0.5 - x[i - 1] * 0.5) / (x[i] * 0.5 - x[i - 1] * 0.5);
            // (from the nearer end)
            if part < 0.5 {
                y[i - 1] + (y[i] - y[i - 1]) * part
            } else {
                y[i] - (y[i] - y[i - 1]) * (1.0 - part)
            }
        }
    })
}

//! Where a function is 0, and where it is least (since 0.39).
//!
//! | | |
//! |---|---|
//! | one unknown, between two places where the signs differ | [`root`] |
//! | one unknown, near a place | [`root_near`], or [`root_newton`] with the slope |
//! | all the roots of a polynomial | [`polynomial_roots`] |
//! | as many equations as unknowns | [`root_system`] |
//! | the least value between two places, or near one | [`minimize_between`], [`minimize_near`] |
//! | the least value of a function of several numbers | [`minimize`], or [`minimize_with_slope`] |
//! | the same within limits, or where conditions hold | [`minimize_within`] |
//! | a curve through measured values, and how sure its parameters are | [`fit`] |
//! | the least sum of squares of any numbers | [`least_squares`] |
//! | the functions of several numbers with slopes that are exact and work themselves out | [`root_system_exact`], [`minimize_exact`], [`minimize_within_exact`], [`fit_exact`], [`least_squares_exact`] |
//!
//! ```
//! use brightkiln::num::{math, optimize};
//!
//! // where the cosine of x is x
//! let r = optimize::root(|x| math::cos(x) - x, 0.0, 1.0)?;
//! assert_eq!(r.x, 0.7390851332151607);
//! // the bottom of a valley
//! let m = optimize::minimize(|p| (p[0] - 3.0).powi(2) + 10.0 * (p[1] + 1.0).powi(2), &[0.0, 0.0], &Default::default())?;
//! assert!((m.x[0] - 3.0).abs() < 1e-6 && (m.x[1] + 1.0).abs() < 1e-6);
//! # Ok::<(), brightkiln::num::NumError>(())
//! ```
//!
//! A search that finds nothing is an error with the reason, not a number that looks like a result. The kind is [`Limit`](crate::ErrorKind::Limit) if it had to give up, and
//! [`Invalid`](crate::ErrorKind::Invalid) if what it was given cannot work. A function that gives NaN where it is asked ends the search with an error, which is also the way to break one off;
//! only fitting and the search within limits take a NaN as a step too far, and give up when there is nothing else.
//! The searches use additions, multiplications, divisions and square roots only, so a function that gives the same bits everywhere (such as one made of [`math`](super::math)) has the same
//! result everywhere.

mod fit;
mod minimize;
mod quadratic;
mod root;
mod within;

pub(crate) use fit::least_squares_given;
pub use fit::{fit, fit_exact, least_squares, least_squares_exact, Fit, Fitting, Outliers};
pub use minimize::{
    minimize, minimize_between, minimize_exact, minimize_near, minimize_with_slope, How, LeastAt, Minimum, Search,
};
pub(crate) use root::root_system_given;
pub use root::{polynomial_roots, root, root_near, root_newton, root_system, root_system_exact, Root, SystemRoot};
pub(crate) use within::minimize_within_given;
pub use within::{minimize_within, minimize_within_exact, Limits};

use super::NumError;
use crate::ErrorKind;

/// What a search that did not come to an end says.
fn gave_up(message: impl Into<String>) -> NumError {
    NumError::new(ErrorKind::Limit, message)
}

fn nan_at(x: impl std::fmt::Debug) -> NumError {
    NumError::invalid(format!("the function gives NaN at {x:?}"))
}

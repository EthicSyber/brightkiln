//! Numbers that write down where they come from.

use super::super::array::room;
use super::super::NumError;
use super::Scalar;
use crate::ErrorKind;
use std::cell::{Cell, RefCell};
use std::fmt;
use std::ops::{Add, Div, Mul, Neg, Sub};

const NONE: u32 = u32::MAX;

/// A step: the one or two numbers it was made from, and how much it changes with each.
#[derive(Clone, Copy)]
struct Step {
    from: [u32; 2],
    by: [f64; 2],
}

/// What went wrong with a tape.
#[derive(Clone, Copy, PartialEq)]
enum Fault {
    Full,
    Mixed,
}

/// The steps of a calculation with [`Var`]s, to be read backwards for the slopes.
///
/// [`gradient`](super::gradient) does all of this in one call. A tape of one's own is for when the function is not one call, or to use its memory again and again.
///
/// ```
/// use brightkiln::num::autodiff::{Scalar, Tape};
/// let tape = Tape::new();
/// let (x, y) = (tape.variable(2.0), tape.variable(5.0));
/// let z = x * y + x.ln();
/// let slopes = tape.slopes(z)?;
/// assert_eq!((slopes.of(x), slopes.of(y)), (5.5, 2.0));
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
#[derive(Default)]
pub struct Tape {
    steps: RefCell<Vec<Step>>,
    fault: Cell<Option<Fault>>,
}

/// A number whose every step is written down on a [`Tape`].
///
/// Numbers made from an `f64` are on no tape: nothing is written down for what depends on no unknown.
#[derive(Clone, Copy)]
pub struct Var<'t> {
    tape: Option<&'t Tape>,
    at: u32,
    value: f64,
}

/// How much one result changes with every number before it, from [`Tape::slopes`].
#[derive(Clone, Debug)]
pub struct Slopes(Vec<f64>);

impl Slopes {
    /// The slope for a number. 0 for one that the result does not depend on.
    pub fn of(&self, x: Var) -> f64 {
        if x.tape.is_none() {
            return 0.0;
        }
        self.0.get(x.at as usize).copied().unwrap_or(0.0)
    }
}

impl Tape {
    /// An empty one.
    pub fn new() -> Tape {
        Tape::default()
    }

    /// An unknown.
    pub fn variable(&self, x: f64) -> Var<'_> {
        self.put(x, [NONE; 2], [0.0; 2])
    }

    /// How many steps there are.
    pub fn len(&self) -> usize {
        self.steps.borrow().len()
    }

    /// Is nothing written down?
    pub fn is_empty(&self) -> bool {
        self.len() == 0
    }

    /// Takes away all steps, and keeps the memory for the next ones.
    pub fn clear(&mut self) {
        self.steps.get_mut().clear();
        self.fault.set(None);
    }

    /// The number that was step `at`, for those who cannot keep a [`Var`] (C). `None` if there is no such step; [`Var::place`] says what `at` is.
    pub(crate) fn number(&self, at: u32, value: f64) -> Option<Var<'_>> {
        match at {
            NONE => Some(Var::constant(value)),
            _ if (at as usize) < self.len() => Some(Var { tape: Some(self), at, value }),
            _ => None,
        }
    }

    #[inline(always)]
    fn put(&self, value: f64, from: [u32; 2], by: [f64; 2]) -> Var<'_> {
        let mut steps = self.steps.borrow_mut();
        let at = steps.len();
        if at == steps.capacity() && !self.more(&mut steps) {
            return Var { tape: Some(self), at: 0, value: f64::NAN };
        }
        steps.push(Step { from, by });
        Var { tape: Some(self), at: at as u32, value }
    }

    /// Makes room for more steps, if it can.
    #[cold]
    fn more(&self, steps: &mut Vec<Step>) -> bool {
        let n = steps.len();
        let good = n < NONE as usize && steps.try_reserve(n.clamp(64, NONE as usize - n)).is_ok();
        if !good {
            self.fault.set(Some(Fault::Full));
        }
        good
    }

    fn check(&self) -> Result<(), NumError> {
        match self.fault.get() {
            None => Ok(()),
            Some(Fault::Full) => {
                Err(NumError::new(ErrorKind::Limit, format!("there is no memory for more than {} steps", self.len())))
            }
            Some(Fault::Mixed) => Err(NumError::invalid("numbers from two tapes were used together")),
        }
    }

    /// How much `y` changes with each number it was made from. An error if there was no memory for a step, or if numbers of another tape came in.
    pub fn slopes(&self, y: Var) -> Result<Slopes, NumError> {
        let mut out = Vec::new();
        self.back(y, &mut out)?;
        Ok(Slopes(out))
    }

    fn back(&self, y: Var, out: &mut Vec<f64>) -> Result<(), NumError> {
        self.check()?;
        out.clear();
        let Some(tape) = y.tape else { return Ok(()) };
        tape.check()?;
        if !std::ptr::eq(tape, self) {
            return Err(NumError::invalid("the number is on another tape"));
        }
        let steps = self.steps.borrow();
        let last = y.at as usize;
        if last >= steps.len() {
            return Err(NumError::invalid("the number is not on the tape any more"));
        }
        if out.try_reserve(last + 1).is_err() {
            return Err(NumError::new(ErrorKind::Limit, format!("there is no memory for {} slopes", last + 1)));
        }
        out.resize(last + 1, 0.0);
        out[last] = 1.0;
        for (i, step) in steps[..=last].iter().enumerate().rev() {
            let s = out[i];
            if s == 0.0 {
                continue;
            }
            for (&from, &by) in step.from.iter().zip(&step.by) {
                if from != NONE {
                    out[from as usize] += s.times(by);
                }
            }
        }
        Ok(())
    }

    /// The value of a function at `x`, with its slopes written into `slopes`. What was on the tape is taken away first, and the memory is used again: for a function that is asked many times.
    ///
    /// ```
    /// use brightkiln::num::autodiff::{Scalar, Tape};
    /// let (mut tape, mut slopes) = (Tape::new(), [0.0; 2]);
    /// for x in [1.0, 2.0] {
    ///     let y = tape.gradient(|p| p[0] * p[0] * p[1], &[x, 3.0], &mut slopes)?;
    ///     assert_eq!((y, slopes), (3.0 * x * x, [6.0 * x, x * x]));
    /// }
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn gradient(
        &mut self,
        f: impl for<'t> Fn(&[Var<'t>]) -> Var<'t>,
        x: &[f64],
        slopes: &mut [f64],
    ) -> Result<f64, NumError> {
        if x.len() != slopes.len() {
            return Err(NumError::invalid(format!("{} unknowns and room for {} slopes", x.len(), slopes.len())));
        }
        self.clear();
        let mut p = room(x.len())?;
        p.extend(x.iter().map(|&x| self.variable(x)));
        let y = f(&p);
        let mut all = Vec::new();
        self.back(y, &mut all)?;
        // (the unknowns are the first steps)
        slopes.iter_mut().enumerate().for_each(|(i, s)| *s = all.get(i).copied().unwrap_or(0.0));
        Ok(y.value)
    }
}

/// How many steps there are; not the steps.
impl fmt::Debug for Tape {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Tape({} steps)", self.len())
    }
}

/// The value alone.
impl fmt::Debug for Var<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Var({:?})", self.value)
    }
}

impl<'t> Var<'t> {
    #[inline(always)]
    pub(super) fn constant(value: f64) -> Var<'t> {
        Var { tape: None, at: NONE, value }
    }

    /// Which step it is; the largest `u32` for one that is on no tape.
    pub(crate) fn place(self) -> u32 {
        self.at
    }

    #[inline(always)]
    pub(super) fn number(self) -> f64 {
        self.value
    }

    #[inline(always)]
    pub(super) fn is_constant(self) -> bool {
        self.tape.is_none()
    }

    /// The result of a function of your own, whose value and slope at this number you know.
    pub fn known(self, value: f64, slope: f64) -> Var<'t> {
        self.one(value, slope)
    }

    #[inline(always)]
    pub(super) fn one(self, value: f64, by: f64) -> Var<'t> {
        match self.tape {
            Some(t) => t.put(value, [self.at, NONE], [by, 0.0]),
            None => Var::constant(value),
        }
    }

    #[inline(always)]
    pub(super) fn two(self, o: Var<'t>, value: f64, (a, b): (f64, f64)) -> Var<'t> {
        match (self.tape, o.tape) {
            (Some(t), Some(u)) => {
                if !std::ptr::eq(t, u) {
                    t.fault.set(Some(Fault::Mixed));
                    u.fault.set(Some(Fault::Mixed));
                }
                t.put(value, [self.at, o.at], [a, b])
            }
            (Some(_), None) => self.one(value, a),
            (None, _) => o.one(value, b),
        }
    }
}

impl<'t> Neg for Var<'t> {
    type Output = Var<'t>;
    #[inline(always)]
    fn neg(self) -> Var<'t> {
        self.one(-self.value, -1.0)
    }
}

macro_rules! operators {
    ($($op:ident $f:ident |$a:ident, $b:ident| $value:expr, ($by_a:expr, $by_b:expr);)*) => {$(
        impl<'t> $op for Var<'t> {
            type Output = Var<'t>;
            #[inline(always)]
            fn $f(self, o: Var<'t>) -> Var<'t> {
                let ($a, $b) = (self.value, o.value);
                self.two(o, $value, ($by_a, $by_b))
            }
        }
        impl<'t> $op<f64> for Var<'t> {
            type Output = Var<'t>;
            #[inline(always)]
            fn $f(self, o: f64) -> Var<'t> {
                let ($a, $b) = (self.value, o);
                let _ = ($a, $b);
                self.one($value, $by_a)
            }
        }
        impl<'t> $op<Var<'t>> for f64 {
            type Output = Var<'t>;
            #[inline(always)]
            fn $f(self, o: Var<'t>) -> Var<'t> {
                let ($a, $b) = (self, o.value);
                o.one($value, $by_b)
            }
        }
    )*};
}
operators! {
    Add add |a, b| a + b, (1.0, 1.0);
    Sub sub |a, b| a - b, (1.0, -1.0);
    Mul mul |a, b| a * b, (b, a);
    Div div |a, b| a / b, (1.0 / b, -(a / b) / b);
}

//! Arrays as text.

use super::super::element::Element;
use super::Array;
use std::fmt;

/// With more elements than this, only the ends of each axis are shown.
const MOST: usize = 1000;
/// How many at each end.
const EDGE: usize = 3;

impl<T: Element> Array<T> {
    /// The text of each element shown, in order, and `None` where some are left out.
    fn shown(&self, axis: usize, at: usize, all: bool, out: &mut Vec<Option<String>>) {
        if axis == self.shape.len() {
            out.push(Some(self.data[at].text()));
            return;
        }
        let n = self.shape[axis];
        for i in 0..n {
            if !all && n > 2 * EDGE && i == EDGE {
                out.push(None);
            }
            if all || n <= 2 * EDGE || !(EDGE..n - EDGE).contains(&i) {
                self.shown(axis + 1, super::nth(at, self.strides[axis], i), all, out);
            }
        }
    }

    fn layer(
        &self,
        f: &mut fmt::Formatter<'_>,
        axis: usize,
        all: bool,
        width: usize,
        texts: &mut std::vec::IntoIter<Option<String>>,
    ) -> fmt::Result {
        if axis == self.shape.len() {
            return write!(f, "{:>width$}", texts.next().flatten().unwrap_or_default());
        }
        let n = self.shape[axis];
        let last = axis + 1 == self.shape.len();
        let gap = |f: &mut fmt::Formatter<'_>| {
            if last {
                return f.write_str(" ");
            }
            // a new line for each row, and an empty one between tables
            f.write_str(&"\n".repeat(self.shape.len() - axis - 1))?;
            f.write_str(&" ".repeat(axis + 1))
        };
        f.write_str("[")?;
        let short = !all && n > 2 * EDGE;
        for k in 0..if short { 2 * EDGE + 1 } else { n } {
            if k > 0 {
                gap(f)?;
            }
            if short && k == EDGE {
                texts.next();
                f.write_str("...")?;
            } else {
                self.layer(f, axis + 1, all, width, texts)?;
            }
        }
        f.write_str("]")
    }
}

/// As NumPy shows arrays: rows in brackets, columns lined up, each number with as many digits as it takes to tell it from others. Of more than 1,000 elements only the first and last three along each axis are there.
///
/// ```
/// use brightkiln::num::Array;
/// let a = Array::new(&[2, 2], vec![1.5, 2.0, -3.0, 10.0])?;
/// assert_eq!(a.to_string(), "[[ 1.5  2.0]\n [-3.0 10.0]]");
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
impl<T: Element> fmt::Display for Array<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        if self.is_empty() {
            return write!(f, "[] (shape {:?})", self.shape);
        }
        let all = self.len() <= MOST;
        let mut texts = Vec::new();
        self.shown(0, self.offset, all, &mut texts);
        let width = texts.iter().flatten().map(|t| t.chars().count()).max().unwrap_or(0);
        self.layer(f, 0, all, width, &mut texts.into_iter())
    }
}

/// The type, the shape and what `Display` shows.
impl<T: Element> fmt::Debug for Array<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "Array<{}> {:?}\n{self}", T::dtype(), self.shape)
    }
}

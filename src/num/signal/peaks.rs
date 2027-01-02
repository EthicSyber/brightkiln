//! Peaks of a signal.

use super::super::{Array, NumError, Real};
use super::one_line;

/// A peak, from [`Peaks::find`].
#[derive(Clone, Copy, Debug, PartialEq)]
#[non_exhaustive]
pub struct Peak {
    /// Its place in the signal; the middle of one with a flat top.
    pub index: usize,
    /// The number there.
    pub height: f64,
    /// How far it stands out: the way down that leads from it to anything higher, or to the end.
    pub prominence: f64,
    /// How wide it is half of the prominence below its top, and where that begins and ends, between the numbers of the signal.
    pub width: f64,
    /// Where the width begins.
    pub left: f64,
    /// Where it ends.
    pub right: f64,
}

/// Finds peaks: numbers that are larger than those on both sides, and as large as is asked for (`find_peaks` in SciPy).
///
/// ```
/// use brightkiln::num::{signal::Peaks, Array};
/// let x = Array::from(vec![0.0, 3.0, 1.0, 1.5, 1.0, 7.0, 7.0, 7.0, 2.0, 4.0]);
/// let all: Vec<usize> = Peaks::new().find(&x)?.iter().map(|p| p.index).collect();
/// assert_eq!(all, [1, 3, 6]); // the last number has nothing behind it
/// let high = Peaks::new().prominence(2.0).find(&x)?;
/// assert_eq!((high.len(), high[0].height, high[0].prominence), (2, 3.0, 2.0));
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
///
/// Peaks of a noisy signal are found by their prominence rather than by their height; or [`smooth`](super::smooth) it first. For hollows turn the signal round (`-x`).
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub struct Peaks {
    height: Option<f64>,
    prominence: Option<f64>,
    width: Option<f64>,
    distance: usize,
}

impl Peaks {
    /// All of them.
    pub fn new() -> Peaks {
        Peaks::default()
    }

    /// Only those at least as high.
    pub fn height(mut self, least: f64) -> Peaks {
        self.height = Some(least);
        self
    }

    /// Only those that stand out at least as far.
    pub fn prominence(mut self, least: f64) -> Peaks {
        self.prominence = Some(least);
        self
    }

    /// Only those at least as wide.
    pub fn width(mut self, least: f64) -> Peaks {
        self.width = Some(least);
        self
    }

    /// No two nearer than so many numbers to each other: of those that are, the highest stays.
    pub fn distance(mut self, least: usize) -> Peaks {
        self.distance = least;
        self
    }

    /// The peaks of one signal, in order. An error if there is a NaN in it.
    pub fn find<T: Real>(&self, x: &Array<T>) -> Result<Vec<Peak>, NumError> {
        let x = one_line(x)?;
        if let Some(i) = x.iter().position(|x| x.is_nan()) {
            return Err(NumError::invalid(format!("number {i} of the signal is NaN")));
        }
        if [self.height, self.prominence, self.width].iter().flatten().any(|l| l.is_nan()) {
            return Err(NumError::invalid("peaks of at least NaN"));
        }
        // the middle of each top that goes down on both sides
        let mut all: Vec<usize> = Vec::new();
        let mut i = 1;
        while i < x.len() {
            if x[i - 1] < x[i] {
                let end = (i..x.len()).find(|j| x[*j] != x[i]).unwrap_or(x.len());
                if end < x.len() && x[end] < x[i] {
                    all.push((i + end - 1) / 2);
                }
                i = end;
            } else {
                i += 1;
            }
        }
        if let Some(least) = self.height {
            all.retain(|i| x[*i] >= least);
        }
        if self.distance > 1 {
            // the highest first (of two as high, the later), each of which sends away its neighbours
            let mut order: Vec<usize> = (0..all.len()).collect();
            order.sort_by(|a, b| x[all[*b]].total_cmp(&x[all[*a]]).then(b.cmp(a)));
            let mut stays = vec![true; all.len()];
            for &k in &order {
                if stays[k] {
                    (0..k).rev().take_while(|j| all[k] - all[*j] < self.distance).for_each(|j| stays[j] = false);
                    (k + 1..all.len()).take_while(|j| all[*j] - all[k] < self.distance).for_each(|j| stays[j] = false);
                }
            }
            let mut keep = stays.iter();
            all.retain(|_| keep.next() == Some(&true));
        }
        let (left, right) = (lowest(&x, &all, false), lowest(&x, &all, true));
        let mut peaks = Vec::new();
        for (k, &index) in all.iter().enumerate() {
            let height = x[index];
            let prominence = height - left[k].max(right[k]);
            if self.prominence.is_some_and(|least| prominence < least) {
                continue;
            }
            let at = height - prominence * 0.5;
            // down to there on both sides, and between the two numbers around it
            let mut i = index;
            while i > 0 && x[i] > at && x[i - 1] <= height {
                i -= 1;
            }
            let from = if x[i] < at { i as f64 + (at - x[i]) / (x[i + 1] - x[i]) } else { i as f64 };
            let mut i = index;
            while i + 1 < x.len() && x[i] > at && x[i + 1] <= height {
                i += 1;
            }
            let to = if x[i] < at { i as f64 - (at - x[i]) / (x[i - 1] - x[i]) } else { i as f64 };
            if self.width.is_none_or(|least| to - from >= least) {
                peaks.push(Peak { index, height, prominence, width: to - from, left: from, right: to });
            }
        }
        Ok(peaks)
    }
}

/// The lowest number on the way from each peak to anything higher, or to the end: to the left, or if `back` to the right.
fn lowest(x: &[f64], peaks: &[usize], back: bool) -> Vec<f64> {
    let n = x.len();
    let at = |i: usize| if back { n - 1 - i } else { i };
    let mut all = vec![0.0; peaks.len()];
    let mut next = 0;
    // the numbers so far that nothing later was higher than, each with the lowest one since the one before it
    let mut open: Vec<(f64, f64)> = Vec::new();
    for i in 0..n {
        let v = x[at(i)];
        let mut low = v;
        while let Some(&(_, l)) = open.last().filter(|o| o.0 <= v) {
            low = low.min(l);
            open.pop();
        }
        open.push((v, low));
        let k = if back { peaks.len().wrapping_sub(1 + next) } else { next };
        if peaks.get(k) == Some(&at(i)) {
            all[k] = low;
            next += 1;
        }
    }
    all
}

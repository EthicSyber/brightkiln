//! Random points that keep their distance (Bridson's way: new ones around those that are there, until there is no room).

use super::super::array::room;
use super::super::random::Generator;
use super::super::NumError;
use crate::ErrorKind;

/// So many places around a point are tried before it counts as surrounded.
const TRIES: usize = 30;
/// The square of the least distance, in units of `apart`: a hair more than 1, so that whoever measures it again does not find less.
const LEAST: f64 = 1.0 + 1e-14;

/// Random points between two corners, no two of them nearer than `apart`, until hardly anything more fits: trees, stars, freckles, places to measure at. Points that are only random lie in clumps and leave
/// holes; these do not, and still have no pattern.
///
/// Each point has the others at `apart` or a little more, and no gap is much wider than that. In two dimensions there are about 0.7 points for each square of the size `apart`.
///
/// ```
/// use brightkiln::num::{geometry::scatter, random::Generator};
/// let stars = scatter(&mut Generator::new(1), [0.0, 0.0], [640.0, 480.0], 20.0)?;
/// assert!(stars.len() > 450 && stars.len() < 650);
/// // the same seed, the same sky
/// assert_eq!(scatter(&mut Generator::new(1), [0.0, 0.0], [640.0, 480.0], 20.0)?, stars);
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
///
/// It is for one to three dimensions. An error if there is no memory for the points.
pub fn scatter<const N: usize>(
    random: &mut Generator,
    low: [f64; N],
    high: [f64; N],
    apart: f64,
) -> Result<Vec<[f64; N]>, NumError> {
    if !(1..=3).contains(&N) {
        return Err(NumError::invalid(format!("points are scattered in one to three dimensions, not in {N}")));
    }
    let wide: [f64; N] = std::array::from_fn(|i| high[i] - low[i]);
    if wide.iter().any(|w| !(*w >= 0.0 && w.is_finite())) || !(apart > 0.0 && apart.is_finite()) {
        return Err(NumError::invalid(format!("points from {low:?} to {high:?} that are {apart} apart")));
    }
    // a grid whose cells are so small that no two points fit in one
    let cell = apart / (N as f64).sqrt() * (1.0 - 1e-9);
    let too_many =
        || NumError::new(ErrorKind::Limit, format!("too many points that are {apart} apart from {low:?} to {high:?}"));
    let mut counts = [0usize; N];
    let mut all = 1usize;
    for (count, w) in counts.iter_mut().zip(&wide) {
        let n = (w / cell).floor() + 1.0;
        if n > 1e12 {
            return Err(too_many());
        }
        *count = n as usize;
        all = all.checked_mul(*count).ok_or_else(too_many)?;
    }
    let mut grid: Vec<u32> = room(all)?;
    grid.resize(all, u32::MAX);
    let cell_of = |p: &[f64; N]| -> [usize; N] {
        std::array::from_fn(|i| (((p[i] - low[i]) / cell) as usize).min(counts[i] - 1))
    };
    let index = |c: &[usize; N]| c.iter().zip(&counts).fold(0, |s, (c, n)| s * n + c);
    let mut points: Vec<[f64; N]> = Vec::new();
    let mut open: Vec<u32> = Vec::new();
    let put = |p: [f64; N], grid: &mut [u32], points: &mut Vec<[f64; N]>, open: &mut Vec<u32>| {
        let n = u32::try_from(points.len()).ok().filter(|n| *n != u32::MAX).ok_or_else(too_many)?;
        points.try_reserve(1).and_then(|()| open.try_reserve(1)).map_err(|_| too_many())?;
        grid[index(&cell_of(&p))] = n;
        points.push(p);
        open.push(n);
        Ok::<(), NumError>(())
    };
    let begin = std::array::from_fn(|i| (low[i] + random.fraction() * wide[i]).min(high[i]));
    put(begin, &mut grid, &mut points, &mut open)?;
    let square =
        |a: &[f64; N], b: &[f64; N]| a.iter().zip(b).map(|(a, b)| ((a - b) / apart) * ((a - b) / apart)).sum::<f64>();
    while !open.is_empty() {
        let which = random.below(open.len() as u64) as usize;
        let from = points[open[which] as usize];
        let mut found = false;
        for _ in 0..TRIES {
            // a place between once and twice the distance away
            let p = loop {
                let step: [f64; N] = std::array::from_fn(|_| random.fraction() * 4.0 - 2.0);
                if (1.0..=4.0).contains(&step.iter().map(|x| x * x).sum::<f64>()) {
                    break std::array::from_fn(|i| from[i] + step[i] * apart);
                }
            };
            if (0..N).any(|i| !(low[i]..=high[i]).contains(&p[i])) {
                continue;
            }
            let c = cell_of(&p);
            // (two cells to each side are as far as `apart` reaches)
            let mut free = true;
            let reach = (0..N).map(|_| 5usize).product::<usize>();
            for k in 0..reach {
                let mut rest = k;
                let mut at = [0usize; N];
                let mut inside = true;
                for i in 0..N {
                    let c = (c[i] + rest % 5).wrapping_sub(2);
                    rest /= 5;
                    inside &= c < counts[i];
                    at[i] = c;
                }
                if inside {
                    let other = grid[index(&at)];
                    if other != u32::MAX && square(&p, &points[other as usize]) < LEAST {
                        free = false;
                        break;
                    }
                }
            }
            if free {
                put(p, &mut grid, &mut points, &mut open)?;
                found = true;
                break;
            }
        }
        if !found {
            open.swap_remove(which);
        }
    }
    Ok(points)
}

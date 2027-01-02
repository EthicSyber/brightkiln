//! Motion that keeps its energy: steps of one length, each the same backward as forward and of a kind that loses nothing (symplectic).

use super::super::array::count;
use super::super::{Array, NumError};
use super::{gave_up, room};

/// What [`motion`] found: where things were and how quickly they moved, a row for each time.
#[derive(Clone, Debug, PartialEq)]
#[non_exhaustive]
pub struct Motion {
    /// The times.
    pub times: Vec<f64>,
    /// The places.
    pub places: Array<f64>,
    /// The speeds.
    pub speeds: Array<f64>,
}

/// The lengths of the nine parts of a step, the last one being the middle (Kahan and Li's method of order 6).
const PARTS: [f64; 5] = [
    0.392_161_444_007_314_1,
    0.332_599_136_789_359_4,
    -0.706_246_172_557_639_4,
    0.082_213_596_293_550_8,
    0.798_543_990_934_829_9,
];

/// A sum that remembers what rounding took from it.
struct Sum {
    now: Vec<f64>,
    lost: Vec<f64>,
}

impl Sum {
    fn add(&mut self, by: f64, v: &[f64]) {
        for ((now, lost), v) in self.now.iter_mut().zip(&mut self.lost).zip(v) {
            let more = by * v - *lost;
            let next = *now + more;
            *lost = (next - *now) - more;
            *now = next;
        }
    }
}

/// Follows things that are pushed about by forces that depend on where they are, and on the time if they like, but not on how quickly they move: planets, springs, a pendulum without friction. `force(time,
/// places, push)` writes the push on each place (its acceleration).
///
/// Such things keep their energy, and so does this: over a million rounds of a planet it is off by as little as over one, where the small mistakes of [`solve`](super::solve) would add up. For that the
/// steps are all of one length, `steps` of them, with nine calls each; some 30 for the quickest round or swing are enough for five digits, and twice as many for 64 times less off. `keep` says how many
/// steps lie between two rows of the result; the end is always there.
///
/// ```
/// use brightkiln::num::ode::motion;
/// // a planet on a long path around a star, for a thousand rounds
/// let pull = |_: f64, p: &[f64], push: &mut [f64]| {
///     let far = (p[0] * p[0] + p[1] * p[1]).sqrt();
///     (push[0], push[1]) = (-p[0] / (far * far * far), -p[1] / (far * far * far));
/// };
/// let round = std::f64::consts::TAU;
/// let path = motion(pull, 0.0, 1000.0 * round, &[0.5, 0.0], &[0.0, 3f64.sqrt()], 100_000, 1000)?;
/// let (places, speeds) = (path.places.to_vec(), path.speeds.to_vec());
/// for (p, v) in places.chunks(2).zip(speeds.chunks(2)) {
///     let energy = (v[0] * v[0] + v[1] * v[1]) / 2.0 - 1.0 / (p[0] * p[0] + p[1] * p[1]).sqrt();
///     assert!((energy + 0.5).abs() < 1e-5);
/// }
/// # Ok::<(), brightkiln::num::NumError>(())
/// ```
pub fn motion(
    mut force: impl FnMut(f64, &[f64], &mut [f64]),
    from: f64,
    to: f64,
    places: &[f64],
    speeds: &[f64],
    steps: usize,
    keep: usize,
) -> Result<Motion, NumError> {
    let n = places.len();
    if n != speeds.len() || n == 0 {
        return Err(NumError::invalid(format!("{n} places with {} speeds", speeds.len())));
    }
    if steps == 0 || keep == 0 || !(to - from).is_finite() {
        return Err(NumError::invalid(format!(
            "a motion from {from} to {to} in {steps} steps, of which every {keep}th is kept"
        )));
    }
    if places.iter().chain(speeds).any(|x| !x.is_finite()) {
        return Err(NumError::invalid(format!("a motion that begins at {places:?} with {speeds:?}")));
    }
    let rows = steps.div_ceil(keep).saturating_add(1);
    let all = count(&[rows, n], size_of::<f64>())?;
    let (mut times, mut at, mut quick) = (room(rows)?, room(all)?, room(all)?);
    let h = (to - from) / steps as f64;
    let mut x = Sum { now: places.to_vec(), lost: vec![0.0; n] };
    let mut v = Sum { now: speeds.to_vec(), lost: vec![0.0; n] };
    let mut push = vec![0.0; n];
    times.push(from);
    at.extend(places);
    quick.extend(speeds);
    for step in 0..steps {
        let begin = from + step as f64 * h;
        let mut gone = 0.0;
        let mut before = 0.0;
        for k in 0..9 {
            let part = PARTS[if k < 5 { k } else { 8 - k }];
            let by = 0.5 * (before + part);
            x.add(by * h, &v.now);
            gone += by;
            push.fill(0.0);
            force(begin + gone * h, &x.now, &mut push);
            v.add(part * h, &push);
            before = part;
        }
        x.add(0.5 * before * h, &v.now);
        if x.now.iter().chain(&v.now).any(|x| !x.is_finite()) {
            return Err(gave_up(format!("the places or speeds are not finite after {begin}")));
        }
        if (step + 1) % keep == 0 || step + 1 == steps {
            times.push(if step + 1 == steps { to } else { from + (step + 1) as f64 * h });
            at.extend(&x.now);
            quick.extend(&v.now);
        }
    }
    Ok(Motion { places: Array::new(&[times.len(), n], at)?, speeds: Array::new(&[times.len(), n], quick)?, times })
}

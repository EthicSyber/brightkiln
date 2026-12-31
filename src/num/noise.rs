//! Seeded noise: numbers that vary smoothly from place to place, without a pattern (since 0.39). For landscapes, clouds, textures, a camera that shakes a little.
//!
//! It is gradient noise, as Perlin's: at each whole place it is 0, with a slope of its own, and between them it is smooth. [`Noise::layered`] adds finer and finer noise, which
//! looks like nature's. The same seed gives the same noise, to the last bit, on every system.
//!
//! ```
//! use brightkiln::num::noise::Noise;
//!
//! let hills = Noise::new(7).layered(5)?;
//! let height = hills.at_2(12.5, 3.25);
//! assert!((-1.0..=1.0).contains(&height));
//! // a map of 64 by 128 places, 16 of them to a hill
//! let map = hills.grid(&[64, 128], &[0.0, 0.0], 1.0 / 16.0)?;
//! assert_eq!(map.shape(), [64, 128]);
//! # Ok::<(), brightkiln::num::NumError>(())
//! ```

use super::{Array, NumError};

/// Noise of one seed.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Noise {
    seed: u64,
    layers: u32,
    finer: f64,
    weaker: f64,
}

/// The most layers there can be: the last would be 2^31 times as fine as the first.
const MOST_LAYERS: u32 = 32;

impl Noise {
    /// One layer of noise.
    pub const fn new(seed: u64) -> Noise {
        Noise { seed, layers: 1, finer: 2.0, weaker: 0.5 }
    }

    /// `layers` of noise, 1 to 32, each twice as fine as the one before and half as strong.
    pub fn layered(self, layers: u32) -> Result<Noise, NumError> {
        self.layered_by(layers, 2.0, 0.5)
    }

    /// Layers of which each is `finer` times as fine as the one before (from 1 to 16), and `weaker` times as strong (from 0 to 1): 0.7 is rough, 0.3 nearly smooth.
    pub fn layered_by(self, layers: u32, finer: f64, weaker: f64) -> Result<Noise, NumError> {
        if !(1..=MOST_LAYERS).contains(&layers) || !(1.0..=16.0).contains(&finer) || !(0.0..=1.0).contains(&weaker) {
            return Err(NumError::invalid(format!(
                "{layers} layers of noise, {finer} times as fine and {weaker} times as strong"
            )));
        }
        Ok(Noise { layers, finer, weaker, ..self })
    }

    /// The noise at a place on a line, from -1 to 1; NaN where the place is infinite or NaN.
    ///
    /// ```
    /// use brightkiln::num::noise::Noise;
    /// let noise = Noise::new(1);
    /// assert_eq!(noise.at(5.0), 0.0); // at whole places
    /// assert!(noise.at(5.5) != 0.0 && (noise.at(5.5) - noise.at(5.501)).abs() < 0.01);
    /// ```
    pub fn at(&self, x: f64) -> f64 {
        self.sum([x], |seed, [x]| {
            let slope = |i| 2.0 * part(hash(seed, [i, 0, 0])) - 1.0;
            let (i, x) = split(x);
            2.0 * mix(slope(i) * x, slope(i.wrapping_add(1)) * (x - 1.0), fade(x))
        })
    }

    /// The noise at a place on a plane, from -1 to 1.
    pub fn at_2(&self, x: f64, y: f64) -> f64 {
        self.sum([x, y], |seed, [x, y]| {
            let ((i, x), (j, y)) = (split(x), split(y));
            let corner = |a: i64, b: i64| {
                let h = hash(seed, [i.wrapping_add(a), j.wrapping_add(b), 0]);
                let (dx, dy) = DIRECTIONS[(h >> 61) as usize];
                let turn = |v: f64, bit: u64| if h >> bit & 1 == 0 { v } else { -v };
                turn(dx, 60) * (x - a as f64) + turn(dy, 59) * (y - b as f64)
            };
            let (u, v) = (fade(x), fade(y));
            std::f64::consts::SQRT_2 * mix(mix(corner(0, 0), corner(1, 0), u), mix(corner(0, 1), corner(1, 1), u), v)
        })
    }

    /// The noise at a place in space, from -1 to 1. With the time as the third number, a plane's noise that changes.
    pub fn at_3(&self, x: f64, y: f64, z: f64) -> f64 {
        self.sum([x, y, z], |seed, [x, y, z]| {
            let ((i, x), (j, y), (k, z)) = (split(x), split(y), split(z));
            let corner = |a: i64, b: i64, c: i64| {
                let h = hash(seed, [i.wrapping_add(a), j.wrapping_add(b), k.wrapping_add(c)]);
                let (x, y, z) = (x - a as f64, y - b as f64, z - c as f64);
                // towards the middle of one of a cube's 12 edges
                let (p, q) = match ((h >> 32) * 3) >> 32 {
                    0 => (x, y),
                    1 => (y, z),
                    _ => (z, x),
                };
                (if h & 1 == 0 { p } else { -p }) + (if h & 2 == 0 { q } else { -q })
            };
            let (u, v, w) = (fade(x), fade(y), fade(z));
            let side = |c| mix(mix(corner(0, 0, c), corner(1, 0, c), u), mix(corner(0, 1, c), corner(1, 1, c), u), v);
            // (the most that these slopes can give is a little under 1.0364)
            mix(side(0), side(1), w) / 1.0364
        })
    }

    /// An array of noise in one to three dimensions. The element at `[0, 0]` is at the place `from`, and each next one `step` further along its axis: so 1 / 16 gives sixteen elements to each whole
    /// place. The last axis is the `x` of [`at_2`](Noise::at_2) and [`at_3`](Noise::at_3), the one before it `y`, and `from` has the axes' order.
    ///
    /// ```
    /// use brightkiln::num::noise::Noise;
    /// let noise = Noise::new(3);
    /// let a = noise.grid(&[4, 6], &[10.0, 20.0], 0.25)?;
    /// assert_eq!(a.get(&[1, 2]), Some(noise.at_2(20.5, 10.25)));
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn grid(&self, shape: &[usize], from: &[f64], step: f64) -> Result<Array<f64>, NumError> {
        if from.len() != shape.len() || !(1..=3).contains(&shape.len()) {
            return Err(NumError::invalid(format!(
                "noise is in 1 to 3 dimensions, not of shape {shape:?} from {from:?}"
            )));
        }
        Array::from_fn(shape, |i| {
            let at = |axis: usize| from[axis] + i[axis] as f64 * step;
            match shape.len() {
                1 => self.at(at(0)),
                2 => self.at_2(at(1), at(0)),
                _ => self.at_3(at(2), at(1), at(0)),
            }
        })
    }

    fn sum<const N: usize>(&self, place: [f64; N], one: impl Fn(u64, [f64; N]) -> f64) -> f64 {
        if place.iter().any(|x| !x.is_finite()) {
            return f64::NAN;
        }
        let (mut sum, mut all, mut strong, mut fine) = (0.0, 0.0, 1.0, 1.0);
        for layer in 0..self.layers {
            // each layer has slopes of its own, and is moved, or they would all be 0 at the whole places
            let seed = mixed(self.seed.wrapping_add(u64::from(layer).wrapping_mul(STEPS[3])));
            let shift = f64::from(layer) * 0.317_211;
            sum += strong * one(seed, place.map(|x| x * fine + shift)).clamp(-1.0, 1.0);
            all += strong;
            strong *= self.weaker;
            fine *= self.finer;
        }
        sum / all
    }
}

/// Eight directions in a quarter turn; with their signs, 32 all around.
const DIRECTIONS: [(f64, f64); 8] = [
    (0.9951847266721969, 0.0980171403295606),
    (0.9569403357322088, 0.29028467725446233),
    (0.881921264348355, 0.47139673682599764),
    (0.773010453362737, 0.6343932841636455),
    (0.6343932841636455, 0.773010453362737),
    (0.4713967368259978, 0.8819212643483549),
    (0.29028467725446233, 0.9569403357322089),
    (0.09801714032956077, 0.9951847266721968),
];

/// Large odd numbers without a pattern (from the golden ratio, and the roots of 2, 3 and 5).
const STEPS: [u64; 4] = [0x9e37_79b9_7f4a_7c15, 0x6a09_e667_f3bc_c909, 0xbb67_ae85_84ca_a73b, 0x3c6e_f372_fe94_f82b];

/// Stirs all bits into each other (the last step of SplitMix64).
fn mixed(h: u64) -> u64 {
    let h = (h ^ h >> 30).wrapping_mul(0xbf58_476d_1ce4_e5b9);
    let h = (h ^ h >> 27).wrapping_mul(0x94d0_49bb_1331_11eb);
    h ^ h >> 31
}

fn hash(seed: u64, place: [i64; 3]) -> u64 {
    mixed(place.iter().zip(STEPS).fold(seed, |h, (&p, step)| h.wrapping_add((p as u64).wrapping_mul(step))))
}

/// From 0 to 1.
fn part(h: u64) -> f64 {
    (h >> 11) as f64 / (1u64 << 53) as f64
}

/// The whole place at or before `x`, and how far `x` is from it. (Places too large for an `i64` have no fraction, so there the noise is 0.)
fn split(x: f64) -> (i64, f64) {
    let whole = x.floor();
    let rest = x - whole;
    (whole as i64, if rest.is_finite() { rest } else { 0.0 })
}

/// From 0 to 1, with a slope and a bend of 0 at both ends.
fn fade(t: f64) -> f64 {
    t * t * t * (t * (t * 6.0 - 15.0) + 10.0)
}

fn mix(a: f64, b: f64, t: f64) -> f64 {
    a + (b - a) * t
}

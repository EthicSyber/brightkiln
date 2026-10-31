//! Seeded random numbers for game code: the same seed gives the same numbers, on every platform.
//!
//! [`Rng`] is a small counter-based generator: each draw steps a 32-bit counter by a fixed odd number and scrambles
//! it with an integer hash, so it repeats only after 2^32 draws and any seed (0 included) is fine. It is fast and
//! good enough for effects and gameplay; it is **not** for cryptography.
//!
//! ```
//! use brightkiln::rng::Rng;
//!
//! let mut a = Rng::new(42);
//! let mut b = Rng::new(42);
//! let x = a.range(10.0, 20.0);
//! assert!((10.0..20.0).contains(&x));
//! assert_eq!(x, b.range(10.0, 20.0)); // same seed, same numbers
//! assert!(a.below(6) < 6); // a die roll from 0 to 5
//! ```

/// A seeded random number generator. Copy it to replay the same numbers from that point.
///
/// ```
/// use brightkiln::rng::Rng;
///
/// let mut r = Rng::new(3);
/// let mut replay = r; // a copy carries on from here with the same numbers
/// assert_eq!(r.next_u32(), replay.next_u32());
/// ```
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct Rng {
    state: u32,
}

/// Scramble a 32-bit number (an integer hash with good mixing).
fn mix(mut x: u32) -> u32 {
    x ^= x >> 16;
    x = x.wrapping_mul(0x7FEB_352D);
    x ^= x >> 15;
    x = x.wrapping_mul(0x846C_A68B);
    x ^ (x >> 16)
}

impl Rng {
    /// A generator starting from `seed`. Every seed works, 0 included.
    ///
    /// ```
    /// # use brightkiln::rng::Rng;
    /// assert_eq!(Rng::new(0).next_u32(), Rng::new(0).next_u32());
    /// assert_ne!(Rng::new(0).next_u32(), Rng::new(1).next_u32());
    /// ```
    pub const fn new(seed: u32) -> Rng {
        Rng { state: seed }
    }

    /// Where the generator is now; [`Rng::set_state`] with it replays the numbers from here.
    ///
    /// ```
    /// # use brightkiln::rng::Rng;
    /// let mut r = Rng::new(7);
    /// let saved = r.state();
    /// let first = r.next_u32();
    /// r.set_state(saved);
    /// assert_eq!(r.next_u32(), first);
    /// ```
    pub fn state(&self) -> u32 {
        self.state
    }

    /// Put the generator back to a state from [`Rng::state`].
    ///
    /// ```
    /// # use brightkiln::rng::Rng;
    /// let mut r = Rng::new(9);
    /// r.next_u32();
    /// let at = r.state();
    /// let a = r.next_f32();
    /// r.set_state(at);
    /// assert_eq!(r.next_f32(), a);
    /// ```
    pub fn set_state(&mut self, state: u32) {
        self.state = state;
    }

    /// The next number, any `u32`.
    ///
    /// ```
    /// # use brightkiln::rng::Rng;
    /// let mut r = Rng::new(4);
    /// let (a, b) = (r.next_u32(), r.next_u32());
    /// assert_ne!(a, b);
    /// ```
    pub fn next_u32(&mut self) -> u32 {
        self.state = self.state.wrapping_add(0x9E37_79B9);
        mix(self.state)
    }

    /// The next number from 0 up to but not including 1, in steps of 2^-24 (every step equally likely).
    ///
    /// ```
    /// # use brightkiln::rng::Rng;
    /// let mut r = Rng::new(4);
    /// assert!((0..1000).all(|_| (0.0..1.0).contains(&r.next_f32())));
    /// ```
    pub fn next_f32(&mut self) -> f32 {
        (self.next_u32() >> 8) as f32 * (1.0 / 16_777_216.0)
    }

    /// A number from `a` towards `b`: `a + (b - a) * next_f32()`. It never reaches `b` unless rounding does, and is
    /// `a` when `a == b` (one number is drawn either way, so later numbers do not depend on whether `a == b`).
    ///
    /// ```
    /// # use brightkiln::rng::Rng;
    /// let mut r = Rng::new(1);
    /// assert_eq!(r.range(3.0, 3.0), 3.0);
    /// let x = r.range(-1.0, 1.0);
    /// assert!(x >= -1.0 && x < 1.0);
    /// ```
    pub fn range(&mut self, a: f32, b: f32) -> f32 {
        a + (b - a) * self.next_f32()
    }

    /// A whole number from 0 up to but not including `n` (0 when `n` is 0), without modulo bias worth noticing.
    ///
    /// ```
    /// # use brightkiln::rng::Rng;
    /// let mut r = Rng::new(4);
    /// assert!((0..1000).all(|_| r.below(6) < 6)); // a die from 0 to 5
    /// assert_eq!(r.below(0), 0);
    /// ```
    pub fn below(&mut self, n: u32) -> u32 {
        ((self.next_u32() as u64 * n as u64) >> 32) as u32
    }

    /// `true` with probability `p` (0 never, 1 always).
    ///
    /// ```
    /// # use brightkiln::rng::Rng;
    /// let mut r = Rng::new(4);
    /// assert!(!r.chance(0.0) && r.chance(1.0));
    /// let heads = (0..1000).filter(|_| r.chance(0.5)).count();
    /// assert!((400..600).contains(&heads));
    /// ```
    pub fn chance(&mut self, p: f32) -> bool {
        self.next_f32() < p
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn same_seed_same_numbers() {
        let (mut a, mut b) = (Rng::new(5), Rng::new(5));
        for _ in 0..100 {
            assert_eq!(a.next_u32(), b.next_u32());
        }
        assert_ne!(Rng::new(5).next_u32(), Rng::new(6).next_u32());
    }

    #[test]
    fn ranges_hold() {
        let mut r = Rng::new(0);
        let mut seen = [0u32; 6];
        for _ in 0..6000 {
            let f = r.next_f32();
            assert!((0.0..1.0).contains(&f));
            seen[r.below(6) as usize] += 1;
        }
        assert!(seen.iter().all(|&n| n > 800 && n < 1200), "{seen:?}");
        assert_eq!(r.below(0), 0);
        assert!(!r.chance(0.0) && r.chance(1.0));
    }

    #[test]
    fn mean_is_near_half() {
        let mut r = Rng::new(123);
        let sum: f64 = (0..100_000).map(|_| r.next_f32() as f64).sum();
        assert!((sum / 100_000.0 - 0.5).abs() < 0.01);
    }
}

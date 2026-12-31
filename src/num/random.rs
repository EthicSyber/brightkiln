//! Random numbers from a seed: the same seed gives the same numbers on every system (since 0.39).
//!
//! A [`Generator`] makes whole numbers, fractions, numbers of any [`Distribution`], shuffles and samples. It is PCG64, NumPy's default: `Generator::new(7)` has the
//! same 64-bit numbers as `numpy.random.default_rng(7)`, and the same fractions from [`fraction`](Generator::fraction). What is made of them, such as normal numbers, is brightkiln's
//! own way, with its own functions, and differs from NumPy's.
//!
//! ```
//! use brightkiln::num::random::Generator;
//! use brightkiln::num::stats::Distribution;
//!
//! let mut r = Generator::new(7);
//! assert_eq!(r.fraction(), 0.625095466604667); // as in NumPy
//! let heights = r.array(&[1000], &Distribution::normal(170.0, 8.0)?)?;
//! assert!((heights.mean()? - 170.0).abs() < 1.0);
//! let die = r.integers(&[10], 1, 7)?; // 7 is not among them
//! assert!(die.min()? >= 1 && die.max()? <= 6);
//! # Ok::<(), brightkiln::num::NumError>(())
//! ```
//!
//! It is good for simulations and games, and **not** for secrets: who has seen some of the numbers can work out the rest. For effects in games there is the smaller
//! [`rng::Rng`](crate::rng::Rng), with 32 bits.

use super::array::{count, room};
use super::math::{exp, ln};
use super::stats::Distribution;
use super::{Array, NumError, Real};
use std::sync::OnceLock;

/// Mixes numbers into a seed's 128 bits, and makes a generator's state of them: NumPy's `SeedSequence`.
fn seeds(words: &[u32]) -> [u64; 4] {
    let mut by = 0x43B0_D7E5u32;
    let mut hashed = |v: u32| {
        let v = v ^ by;
        by = by.wrapping_mul(0x931E_8875);
        let v = v.wrapping_mul(by);
        v ^ v >> 16
    };
    let mix = |x: u32, y: u32| {
        let v = x.wrapping_mul(0xCA01_F9DD).wrapping_sub(y.wrapping_mul(0x4973_F715));
        v ^ v >> 16
    };
    let mut pool = [0u32; 4];
    for (i, p) in pool.iter_mut().enumerate() {
        *p = hashed(words.get(i).copied().unwrap_or(0));
    }
    for from in 0..4 {
        for to in 0..4 {
            if from != to {
                pool[to] = mix(pool[to], hashed(pool[from]));
            }
        }
    }
    for &w in words.iter().skip(4) {
        for p in &mut pool {
            *p = mix(*p, hashed(w));
        }
    }
    let mut by = 0x8B51_F9DDu32;
    let mut word = |i: usize| {
        let v = pool[i % 4] ^ by;
        by = by.wrapping_mul(0x58F3_8DED);
        let v = v.wrapping_mul(by);
        u64::from(v ^ v >> 16)
    };
    std::array::from_fn(|i| word(2 * i) | word(2 * i + 1) << 32)
}

/// A source of random numbers. A copy of it goes on with the same numbers.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Generator {
    state: u128,
    step: u128,
}

impl Generator {
    /// A generator from a seed. Every seed is as good as another, and near ones have nothing in common.
    pub fn new(seed: u64) -> Generator {
        // (NumPy leaves out leading zeros)
        let words = [seed as u32, (seed >> 32) as u32];
        Generator::seeded(&words[..if words[1] == 0 { 1 } else { 2 }])
    }

    /// One of many generators from one seed, each with numbers of its own: one for each thread, say, or each level of a game.
    /// It is what `SeedSequence(seed).spawn(n)[index]` makes in NumPy.
    ///
    /// ```
    /// use brightkiln::num::random::Generator;
    /// assert_ne!(Generator::stream(7, 0).next_u64(), Generator::stream(7, 1).next_u64());
    /// ```
    pub fn stream(seed: u64, index: u32) -> Generator {
        Generator::seeded(&[seed as u32, (seed >> 32) as u32, 0, 0, index])
    }

    fn seeded(words: &[u32]) -> Generator {
        let s = seeds(words);
        let two = |high: u64, low: u64| u128::from(high) << 64 | u128::from(low);
        let mut r = Generator { state: 0, step: two(s[2], s[3]) << 1 | 1 };
        r.next_u64();
        r.state = r.state.wrapping_add(two(s[0], s[1]));
        r.next_u64();
        r
    }

    /// Where the generator is, to be saved; [`from_state`](Generator::from_state) goes on from there.
    pub fn state(&self) -> [u64; 4] {
        [(self.state >> 64) as u64, self.state as u64, (self.step >> 64) as u64, self.step as u64]
    }

    /// The generator that [`state`](Generator::state) was taken from.
    pub fn from_state(state: [u64; 4]) -> Generator {
        let two = |high: u64, low: u64| u128::from(high) << 64 | u128::from(low);
        Generator { state: two(state[0], state[1]), step: two(state[2], state[3]) | 1 }
    }

    /// The next 64 random bits.
    #[inline]
    pub fn next_u64(&mut self) -> u64 {
        self.state = self.state.wrapping_mul(0x2360_ED05_1FC6_5DA4_4385_DF64_9FCC_F645).wrapping_add(self.step);
        ((self.state >> 64) as u64 ^ self.state as u64).rotate_right((self.state >> 122) as u32)
    }

    /// A number from 0 up to but not including 1, a multiple of 2⁻⁵³.
    #[inline]
    pub fn fraction(&mut self) -> f64 {
        (self.next_u64() >> 11) as f64 * (1.0 / 9_007_199_254_740_992.0)
    }

    /// Between 0 and 1, and neither.
    #[inline]
    fn inside(&mut self) -> f64 {
        ((self.next_u64() >> 12) as f64 + 0.5) * (1.0 / 4_503_599_627_370_496.0)
    }

    /// A whole number under `n`, each as likely as the others; 0 for an `n` of 0.
    ///
    /// ```
    /// use brightkiln::num::random::Generator;
    /// assert!(Generator::new(1).below(6) < 6);
    /// ```
    #[inline]
    pub fn below(&mut self, n: u64) -> u64 {
        // (Lemire's way: the high half of a product, without the few that would make some numbers likelier)
        let mut m = u128::from(self.next_u64()) * u128::from(n);
        if (m as u64) < n {
            let few = n.wrapping_neg() % n;
            while (m as u64) < few {
                m = u128::from(self.next_u64()) * u128::from(n);
            }
        }
        (m >> 64) as u64
    }

    /// A number of the normal distribution with mean 0 and standard deviation 1, by the ziggurat of Marsaglia and Tsang.
    #[inline]
    pub fn normal(&mut self) -> f64 {
        /// Where the lowest of the 128 boxes ends, and the area of each.
        const LAST: f64 = 3.442_619_855_896_652;
        const AREA: f64 = 0.009_912_563_035_336_46;
        static BOXES: OnceLock<[f64; 129]> = OnceLock::new();
        let height = |x: f64| exp(-0.5 * x * x);
        let boxes = BOXES.get_or_init(|| {
            let mut x = [0.0; 129];
            (x[0], x[1]) = (AREA / height(LAST), LAST);
            for i in 2..128 {
                x[i] = (-2.0 * ln(AREA / x[i - 1] + height(x[i - 1]))).sqrt();
            }
            x
        });
        loop {
            let bits = self.next_u64();
            let i = (bits & 127) as usize;
            let u = ((bits >> 11) as f64 + 0.5) * (1.0 / 4_503_599_627_370_496.0) - 1.0;
            let x = u * boxes[i];
            if x.abs() < boxes[i + 1] {
                return x;
            }
            if i == 0 {
                // the tail beyond the boxes
                loop {
                    let x = -ln(self.inside()) / LAST;
                    if -2.0 * ln(self.inside()) > x * x {
                        return (LAST + x).copysign(u);
                    }
                }
            }
            let (low, high) = (height(boxes[i]), height(boxes[i + 1]));
            if low + self.fraction() * (high - low) < height(x) {
                return x;
            }
        }
    }

    /// A number of the exponential distribution with mean 1.
    #[inline]
    pub fn exponential(&mut self) -> f64 {
        -ln(self.inside())
    }

    /// Of the gamma distribution with scale 1.
    fn gamma(&mut self, shape: f64) -> f64 {
        if shape < 1.0 {
            return exp(self.ln_gamma(shape));
        }
        // Marsaglia and Tsang's way
        let d = shape - 1.0 / 3.0;
        let c = 1.0 / (9.0 * d).sqrt();
        loop {
            let x = self.normal();
            let v = 1.0 + c * x;
            if v > 0.0 {
                let v = v * v * v;
                let u = self.inside();
                if u < 1.0 - 0.0331 * (x * x) * (x * x) || ln(u) < 0.5 * x * x + d * (1.0 - v + ln(v)) {
                    return d * v;
                }
            }
        }
    }

    /// The logarithm of such a number, which for a small shape can itself be too small for an `f64`.
    fn ln_gamma(&mut self, shape: f64) -> f64 {
        if shape < 1.0 {
            ln(self.gamma(shape + 1.0)) + ln(self.inside()) / shape
        } else {
            ln(self.gamma(shape))
        }
    }

    /// `(x, 1 - x)` of the beta distribution.
    fn beta(&mut self, a: f64, b: f64) -> (f64, f64) {
        if a.min(b) < 1.0 {
            let d = self.ln_gamma(b) - self.ln_gamma(a);
            // 1 / (1 + e^d), from the side where that is no more than 1
            return if d > 0.0 {
                let e = exp(-d);
                (e / (1.0 + e), 1.0 / (1.0 + e))
            } else {
                let e = exp(d);
                (1.0 / (1.0 + e), e / (1.0 + e))
            };
        }
        let (x, y) = (self.gamma(a), self.gamma(b));
        (x / (x + y), y / (x + y))
    }

    /// How many of `n` tries with the chance `p` succeed.
    fn binomial(&mut self, mut n: u64, mut p: f64) -> u64 {
        let mut k = 0;
        // Many tries are halved: the middle one of `n` fractions, in order, has a beta distribution. If that is under `p`, so are all before it, and the ones
        // after it go on; else the ones before it do.
        while n > 24 {
            let i = n / 2 + 1;
            let (x, rest) = self.beta(i as f64, (n + 1 - i) as f64);
            if x <= p {
                k += i;
                n -= i;
                p = ((p - x) / rest).min(1.0);
            } else {
                n = i - 1;
                p = (p / x).min(1.0);
            }
        }
        k + (0..n).filter(|_| self.fraction() < p).count() as u64
    }

    /// How many of something that happens `mean` times on average.
    fn poisson(&mut self, mut mean: f64) -> u64 {
        let mut k = 0;
        // Many are taken in parts: the time until the `m`th happens has a gamma distribution.
        while mean > 16.0 {
            let m = (mean * 0.875).floor();
            let time = self.gamma(m);
            if time > mean {
                return k + self.binomial(m as u64 - 1, mean / time);
            }
            k += m as u64;
            mean -= time;
        }
        let (stop, mut p) = (exp(-mean), self.inside());
        while p > stop {
            p *= self.inside();
            k += 1;
        }
        k
    }

    /// A number of a distribution.
    ///
    /// ```
    /// use brightkiln::num::{random::Generator, stats::Distribution};
    /// let calls = Distribution::poisson(3.5)?;
    /// let n = Generator::new(1).draw(&calls);
    /// assert!(n >= 0.0 && n.fract() == 0.0);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn draw(&mut self, from: &Distribution) -> f64 {
        use super::stats::Kind;
        match from.kind() {
            Kind::Normal(mean, sd) => mean + sd * self.normal(),
            Kind::Uniform(low, high) => {
                // (halves, so that the width cannot be too large; rounding must not reach the end)
                let x = low + (high * 0.5 - low * 0.5) * self.fraction() * 2.0;
                if x < high {
                    x
                } else {
                    high.next_down().max(low)
                }
            }
            Kind::Exponential(mean) => mean * self.exponential(),
            Kind::Gamma(shape, scale) => self.gamma(shape) * scale,
            Kind::Beta(a, b) => self.beta(a, b).0,
            Kind::StudentT(df) => {
                let x = self.normal();
                // (by the logarithm for the few degrees of freedom that give very small gamma numbers)
                if df < 2.0 {
                    x * exp(0.5 * (ln(df * 0.5) - self.ln_gamma(df * 0.5)))
                } else {
                    x * (df * 0.5 / self.gamma(df * 0.5)).sqrt()
                }
            }
            Kind::ChiSquared(df) => 2.0 * self.gamma(df * 0.5),
            Kind::F(d1, d2) => {
                let (x, y) = (self.ln_gamma(d1 * 0.5) - ln(d1), self.ln_gamma(d2 * 0.5) - ln(d2));
                exp(x - y)
            }
            Kind::Binomial(n, p) => self.binomial(n, p) as f64,
            Kind::Poisson(mean) => self.poisson(mean) as f64,
        }
    }

    /// An array of numbers of a distribution.
    pub fn array(&mut self, shape: &[usize], from: &Distribution) -> Result<Array<f64>, NumError> {
        self.fill(shape, |r| r.draw(from))
    }

    /// An array of whole numbers from `low` up to but not including `high`; an error if there are none.
    pub fn integers(&mut self, shape: &[usize], low: i64, high: i64) -> Result<Array<i64>, NumError> {
        if low >= high {
            return Err(NumError::invalid(format!("there are no whole numbers from {low} to under {high}")));
        }
        let width = high.wrapping_sub(low) as u64;
        self.fill(shape, |r| low.wrapping_add(r.below(width) as i64))
    }

    fn fill<T: super::Element>(
        &mut self,
        shape: &[usize],
        mut f: impl FnMut(&mut Generator) -> T,
    ) -> Result<Array<T>, NumError> {
        let n = count(shape, size_of::<T>())?;
        let mut v = room(n)?;
        v.extend((0..n).map(|_| f(self)));
        Array::new(shape, v)
    }

    /// Puts things into a random order, each order as likely as the others.
    ///
    /// ```
    /// use brightkiln::num::random::Generator;
    /// let mut cards: Vec<u8> = (0..52).collect();
    /// Generator::new(3).shuffle(&mut cards);
    /// assert_ne!(cards[..4], [0, 1, 2, 3]);
    /// ```
    pub fn shuffle<T>(&mut self, things: &mut [T]) {
        for i in (1..things.len()).rev() {
            things.swap(i, self.below(i as u64 + 1) as usize);
        }
    }

    /// `k` different places of `n`, in random order: with [`Array::take`], a sample of an array, none twice. All `n` make a shuffle.
    ///
    /// ```
    /// use brightkiln::num::{random::Generator, Array};
    /// let a = Array::from(vec![10, 20, 30, 40]);
    /// let two = a.take(&Generator::new(5).sample(4, 2)?, 0)?;
    /// assert!(two.shape() == [2] && two.get(&[0]) != two.get(&[1]));
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn sample(&mut self, n: usize, k: usize) -> Result<Vec<i64>, NumError> {
        if k > n {
            return Err(NumError::invalid(format!("{k} different places of {n}")));
        }
        if n / 32 > k {
            // few of many (Floyd's way): the places so far are kept in order beside the result, to look them up in
            let mut seen = std::collections::HashSet::new();
            seen.try_reserve(k).map_err(|_| no_room(k))?;
            let mut out = room(k)?;
            for last in n - k..n {
                let at = self.below(last as u64 + 1) as usize;
                let at = if seen.insert(at) { at } else { last };
                seen.insert(at);
                out.push(at as i64);
            }
            self.shuffle(&mut out);
            return Ok(out);
        }
        let mut all = room(n)?;
        all.extend(0..n as i64);
        for i in 0..k {
            all.swap(i, i + self.below((n - i) as u64) as usize);
        }
        all.truncate(k);
        Ok(all)
    }

    /// `k` places, each drawn anew, with chances in proportion to `weights`.
    ///
    /// ```
    /// use brightkiln::num::random::Generator;
    /// let drops = Generator::new(2).weighted(&[90.0, 9.0, 1.0], 1000)?; // common, rare, epic
    /// assert!(drops.iter().filter(|&&d| d == 0).count() > 800);
    /// # Ok::<(), brightkiln::num::NumError>(())
    /// ```
    pub fn weighted<T: Real>(&mut self, weights: &[T], k: usize) -> Result<Vec<i64>, NumError> {
        let mut sums = room(weights.len())?;
        let mut sum = 0.0;
        for w in weights.iter().map(|w| w.to_f64()) {
            if !(w >= 0.0 && w.is_finite()) {
                return Err(NumError::invalid(format!("a weight of {w}")));
            }
            sum += w;
            sums.push(sum);
        }
        if sum == 0.0 || !sum.is_finite() {
            return Err(NumError::invalid(format!("weights with a sum of {sum}")));
        }
        // (never one with a weight of 0, whatever the rounding)
        let last = sums.partition_point(|&s| s < sum);
        let mut out = room(k)?;
        out.extend((0..k).map(|_| {
            let x = self.fraction() * sum;
            sums.partition_point(|&s| s <= x).min(last) as i64
        }));
        Ok(out)
    }
}

fn no_room(n: usize) -> NumError {
    NumError::new(crate::ErrorKind::Limit, format!("there is no memory for {n} elements"))
}

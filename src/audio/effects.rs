//! Effects for the mixer: filters, delay, reverb, a compressor, distortion, chorus and flanger.
//!
//! An [`Effect`] is a description: which effect and its settings. Insert one on a voice or a bus with
//! [`Mixer::add_effect`](super::mixer::Mixer::add_effect), change it with
//! [`Mixer::set_effect`](super::mixer::Mixer::set_effect), and take it out with
//! [`Mixer::remove_effect`](super::mixer::Mixer::remove_effect). The mixer runs the effects; this module holds the settings
//! and the signal processing.
//!
//! - **Smooth changes.** Every change of a setting glides over about 20 milliseconds, so nothing clicks. A filter can even
//!   change its kind (low-pass to peak, say) while it plays. A delay or pre-delay that changes its time crossfades from the
//!   old echo to the new one. Inserting an effect fades it in, removing one fades it out, and bypassing one crossfades.
//! - **Block-size independence.** Effects work one frame at a time and their glides count frames, so the same mixer
//!   gives exactly the same sound whether it is rendered in blocks of 1 frame or 10 000.
//! - **Mix.** Every effect has a `mix`, from 0.0 (only the dry sound) to 1.0 (only the effect): `dry + (wet - dry) * mix`.
//! - **Settings are clamped.** A setting outside its range is moved to the nearest end of it (the ranges are on each
//!   field); a setting that is not a number is an error.
//!
//! Filters are the second-order responses of the well-known "Audio EQ Cookbook" analog prototypes, mapped to digital with
//! the bilinear transform (frequency warped so the given frequency is exact). They are run as a state-variable filter
//! derived with the trapezoidal rule, which gives the same transfer function as the usual biquad but behaves well when its
//! settings move while it plays.
//!
//! ```
//! use brightkiln::audio::effects::{Filter, Reverb};
//! use brightkiln::audio::mixer::{BusId, EffectTarget, Mixer};
//!
//! let mut mixer = Mixer::new(48_000, 2).unwrap();
//! let muffle = mixer.add_effect(EffectTarget::Bus(BusId::MASTER), Filter::low_pass(800.0)).unwrap();
//! mixer.add_effect(EffectTarget::Bus(BusId::MASTER), Reverb::default()).unwrap();
//! assert_eq!(mixer.effect_bypassed(muffle), Some(false));
//! ```

use std::f64::consts::PI;

/// The most effects on one voice or one bus.
pub const BK_EFFECT_MAX_PER_TARGET: usize = 16;
/// The longest delay time, in seconds.
pub const BK_EFFECT_MAX_DELAY_SECONDS: f32 = 10.0;
/// The most points in a waveshaper curve.
pub const BK_EFFECT_MAX_CURVE_POINTS: usize = 4096;

/// How long a change of setting takes, in seconds.
const SMOOTH_SECONDS: f64 = 0.02;
/// How long a delay crossfades from the old time to the new one, in seconds.
const XFADE_SECONDS: f64 = 0.03;

/// The shape of a [`Filter`]'s response.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum FilterKind {
    /// Passes below the frequency (12 dB per octave above it).
    LowPass,
    /// Passes above the frequency.
    HighPass,
    /// Passes around the frequency, at 0 dB at the frequency itself; `q` sets the width.
    BandPass,
    /// Removes the frequency; `q` sets the width.
    Notch,
    /// Boosts or cuts around the frequency by `gain_db`; `q` sets the width.
    Peak,
    /// Boosts or cuts below the frequency by `gain_db` (the frequency is where it is half way, in dB).
    LowShelf,
    /// Boosts or cuts above the frequency by `gain_db`.
    HighShelf,
}

/// A second-order filter (a "biquad").
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Filter {
    /// Which filter.
    pub kind: FilterKind,
    /// The frequency, 10 Hz to 0.49 times the sample rate.
    pub freq_hz: f32,
    /// The resonance, 0.1 to 100 (0.7071 is the flattest pass band for low- and high-pass, and the usual shelf).
    pub q: f32,
    /// The boost (positive) or cut (negative) of a peak or shelf, -48 to 48 dB. The other kinds ignore it.
    pub gain_db: f32,
    /// 0.0 to 1.0.
    pub mix: f32,
}

impl Filter {
    /// A filter of this kind at this frequency, with `q` 0.7071, no gain and a full mix.
    pub fn new(kind: FilterKind, freq_hz: f32) -> Filter {
        Filter { kind, freq_hz, q: std::f32::consts::FRAC_1_SQRT_2, gain_db: 0.0, mix: 1.0 }
    }
    /// A low-pass filter: keeps what is below `freq_hz`.
    pub fn low_pass(freq_hz: f32) -> Filter {
        Filter::new(FilterKind::LowPass, freq_hz)
    }
    /// A high-pass filter: keeps what is above `freq_hz`.
    pub fn high_pass(freq_hz: f32) -> Filter {
        Filter::new(FilterKind::HighPass, freq_hz)
    }
    /// A band-pass filter: keeps a band around `freq_hz`, narrower as `q` rises.
    pub fn band_pass(freq_hz: f32, q: f32) -> Filter {
        Filter { q, ..Filter::new(FilterKind::BandPass, freq_hz) }
    }
    /// A notch filter: removes a band around `freq_hz`, narrower as `q` rises.
    pub fn notch(freq_hz: f32, q: f32) -> Filter {
        Filter { q, ..Filter::new(FilterKind::Notch, freq_hz) }
    }
    /// A peak (bell) filter: raises or lowers a band around `freq_hz` by `gain_db`.
    pub fn peak(freq_hz: f32, q: f32, gain_db: f32) -> Filter {
        Filter { q, gain_db, ..Filter::new(FilterKind::Peak, freq_hz) }
    }
    /// A low shelf: raises or lowers everything below `freq_hz` by `gain_db`.
    pub fn low_shelf(freq_hz: f32, gain_db: f32) -> Filter {
        Filter { gain_db, ..Filter::new(FilterKind::LowShelf, freq_hz) }
    }
    /// A high shelf: raises or lowers everything above `freq_hz` by `gain_db`.
    pub fn high_shelf(freq_hz: f32, gain_db: f32) -> Filter {
        Filter { gain_db, ..Filter::new(FilterKind::HighShelf, freq_hz) }
    }
}

impl Default for Filter {
    fn default() -> Self {
        Filter::low_pass(1000.0)
    }
}

/// An echo: the sound again after `time_secs`, and again, each time multiplied by `feedback`.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Delay {
    /// 0.001 to 10 seconds (and at least 2 frames). A change crossfades to the new time rather than gliding.
    pub time_secs: f32,
    /// How much of each echo comes back as the next one, -0.98 to 0.98.
    pub feedback: f32,
    /// Each echo loses its highs above this frequency (20 Hz to 0.45 times the sample rate), or 0.0 for no damping.
    pub damping_hz: f32,
    /// On a stereo mixer, the echoes alternate between left and right (the input is taken as mono).
    pub ping_pong: bool,
    /// The wet share, 0.0 (dry only) to 1.0 (wet only).
    pub mix: f32,
}

impl Default for Delay {
    fn default() -> Self {
        Delay { time_secs: 0.25, feedback: 0.35, damping_hz: 0.0, ping_pong: false, mix: 0.35 }
    }
}

/// A reverb: a feedback delay network of eight lines, with diffusion in front and a pre-delay.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Reverb {
    /// The time the reverb takes to die away by 60 dB at low frequencies, 0.1 to 30 seconds.
    pub decay_secs: f32,
    /// A gap before the reverb starts, 0 to 0.5 seconds.
    pub pre_delay_secs: f32,
    /// 0.0 (bright: highs last as long as lows) to 1.0 (dark: highs die away much sooner).
    pub damping: f32,
    /// 0.0 (mono) to 1.0 (the full width of the reverb). Ignored on a mono mixer.
    pub width: f32,
    /// The wet share, 0.0 (dry only) to 1.0 (wet only).
    pub mix: f32,
}

impl Default for Reverb {
    fn default() -> Self {
        Reverb { decay_secs: 1.5, pre_delay_secs: 0.01, damping: 0.3, width: 1.0, mix: 0.25 }
    }
}

/// A compressor: turns the sound down when it is louder than `threshold_db`.
///
/// The level is the frame's peak (all channels together, so the stereo image does not move). Above the threshold, each dB
/// more of input gives `1 / ratio` dB more of output; the knee rounds the corner over `knee_db`. The turning down follows
/// the level with `attack_secs` when it has to do more and `release_secs` when it can do less (both are time constants:
/// after that time it has gone 63% of the way).
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Compressor {
    /// -80 to 0 dB (0 dB is a full-scale sine's peak).
    pub threshold_db: f32,
    /// 1 to 100 (1 does nothing; 100 is close to a limiter).
    pub ratio: f32,
    /// 0 (a hard corner) to 24 dB.
    pub knee_db: f32,
    /// 0.00005 to 1 second.
    pub attack_secs: f32,
    /// 0.001 to 5 seconds.
    pub release_secs: f32,
    /// Gain after compressing, -24 to 48 dB.
    pub makeup_db: f32,
    /// The wet share, 0.0 (dry only) to 1.0 (wet only).
    pub mix: f32,
}

impl Default for Compressor {
    fn default() -> Self {
        Compressor {
            threshold_db: -18.0,
            ratio: 4.0,
            knee_db: 6.0,
            attack_secs: 0.01,
            release_secs: 0.1,
            makeup_db: 0.0,
            mix: 1.0,
        }
    }
}

/// The curve a [`Distortion`] bends the sound with.
#[derive(Clone, Debug, PartialEq)]
pub enum Shape {
    /// `tanh`: smooth, and never past 1.0.
    SoftClip,
    /// Cut off at -1.0 and 1.0.
    HardClip,
    /// Folded back at -1.0 and 1.0, again and again.
    Foldback,
    /// Your own curve: 2 to 4096 points spread evenly over the input from -1.0 to 1.0, joined by straight lines; past the
    /// ends it holds the end values. Points must be numbers, and are clamped to -16.0 to 16.0.
    Curve(Vec<f32>),
}

/// Distortion: a waveshaper. The sound is multiplied by the drive, bent by the shape, and multiplied by the output gain.
///
/// It is not oversampled, so a strong drive on high notes makes aliasing.
#[derive(Clone, Debug, PartialEq)]
pub struct Distortion {
    /// The shaping curve.
    pub shape: Shape,
    /// -24 to 60 dB.
    pub drive_db: f32,
    /// -60 to 24 dB.
    pub output_db: f32,
    /// The wet share, 0.0 (dry only) to 1.0 (wet only).
    pub mix: f32,
}

impl Default for Distortion {
    fn default() -> Self {
        Distortion { shape: Shape::SoftClip, drive_db: 12.0, output_db: -6.0, mix: 1.0 }
    }
}

/// Chorus and flanger: copies of the sound delayed by a time that a slow sine wave moves.
///
/// A chorus uses a few copies around 10 to 25 ms; a flanger one copy at a few ms with feedback. [`Chorus::default`] and
/// [`Chorus::flanger`] are starting points.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Chorus {
    /// How fast the delay moves, 0.01 to 20 Hz.
    pub rate_hz: f32,
    /// How far the delay moves either way, 0 to 0.02 seconds.
    pub depth_secs: f32,
    /// The delay in the middle of its movement, 0.0005 to 0.05 seconds.
    pub delay_secs: f32,
    /// -0.95 to 0.95.
    pub feedback: f32,
    /// Copies of the sound, 1 to 4, each at a different point of the movement.
    pub voices: u8,
    /// 0.0 (left and right move together) to 1.0 (opposite). Ignored on a mono mixer.
    pub spread: f32,
    /// The wet share, 0.0 (dry only) to 1.0 (wet only).
    pub mix: f32,
}

impl Default for Chorus {
    fn default() -> Self {
        Chorus { rate_hz: 0.8, depth_secs: 0.003, delay_secs: 0.015, feedback: 0.0, voices: 2, spread: 1.0, mix: 0.5 }
    }
}

impl Chorus {
    /// A flanger: one copy at about 3 ms, moving slowly, with feedback.
    pub fn flanger() -> Chorus {
        Chorus { rate_hz: 0.25, depth_secs: 0.002, delay_secs: 0.003, feedback: 0.6, voices: 1, spread: 0.5, mix: 0.5 }
    }
}

/// An effect and its settings.
#[derive(Clone, Debug, PartialEq)]
pub enum Effect {
    /// A filter.
    Filter(Filter),
    /// An echo delay.
    Delay(Delay),
    /// A reverb.
    Reverb(Reverb),
    /// A compressor.
    Compressor(Compressor),
    /// A distortion.
    Distortion(Distortion),
    /// A chorus.
    Chorus(Chorus),
}

impl Effect {
    /// "filter", "delay", "reverb", "compressor", "distortion" or "chorus".
    pub fn name(&self) -> &'static str {
        match self {
            Effect::Filter(_) => "filter",
            Effect::Delay(_) => "delay",
            Effect::Reverb(_) => "reverb",
            Effect::Compressor(_) => "compressor",
            Effect::Distortion(_) => "distortion",
            Effect::Chorus(_) => "chorus",
        }
    }

    /// The effect's wet share.
    pub fn mix(&self) -> f32 {
        match self {
            Effect::Filter(e) => e.mix,
            Effect::Delay(e) => e.mix,
            Effect::Reverb(e) => e.mix,
            Effect::Compressor(e) => e.mix,
            Effect::Distortion(e) => e.mix,
            Effect::Chorus(e) => e.mix,
        }
    }
}

impl From<Filter> for Effect {
    fn from(e: Filter) -> Effect {
        Effect::Filter(e)
    }
}
impl From<Delay> for Effect {
    fn from(e: Delay) -> Effect {
        Effect::Delay(e)
    }
}
impl From<Reverb> for Effect {
    fn from(e: Reverb) -> Effect {
        Effect::Reverb(e)
    }
}
impl From<Compressor> for Effect {
    fn from(e: Compressor) -> Effect {
        Effect::Compressor(e)
    }
}
impl From<Distortion> for Effect {
    fn from(e: Distortion) -> Effect {
        Effect::Distortion(e)
    }
}
impl From<Chorus> for Effect {
    fn from(e: Chorus) -> Effect {
        Effect::Chorus(e)
    }
}

/// Which effect, once it is in a mixer. Ids are never reused; once the effect is gone (removed, or its voice has ended),
/// its id refers to nothing, and using it is harmless.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct EffectId(pub(crate) u64);

// ---------------------------------------------------------------- checking settings

fn num(what: &str, v: f32) -> Result<f32, String> {
    if v.is_finite() {
        Ok(v)
    } else {
        Err(format!("{what} must be a number, not {v}"))
    }
}

fn clamp(what: &str, v: f32, lo: f32, hi: f32) -> Result<f32, String> {
    Ok(num(what, v)?.clamp(lo, hi.max(lo)))
}

/// Checks an effect's settings for a mixer at `rate` Hz: an error for anything that is not a number (or a curve with too
/// few or too many points), and every setting moved into its range.
pub(crate) fn checked(effect: &Effect, rate: u32) -> Result<Effect, String> {
    let fs = rate as f32;
    Ok(match effect {
        Effect::Filter(f) => Effect::Filter(Filter {
            kind: f.kind,
            freq_hz: clamp("the frequency", f.freq_hz, 10.0, 0.49 * fs)?,
            q: clamp("the Q", f.q, 0.1, 100.0)?,
            gain_db: clamp("the gain", f.gain_db, -48.0, 48.0)?,
            mix: clamp("the mix", f.mix, 0.0, 1.0)?,
        }),
        Effect::Delay(d) => {
            let damping = num("the damping", d.damping_hz)?;
            Effect::Delay(Delay {
                time_secs: clamp("the delay time", d.time_secs, (0.001f32).max(2.0 / fs), BK_EFFECT_MAX_DELAY_SECONDS)?,
                feedback: clamp("the feedback", d.feedback, -0.98, 0.98)?,
                damping_hz: if damping <= 0.0 { 0.0 } else { damping.clamp(20.0, (0.45 * fs).max(20.0)) },
                ping_pong: d.ping_pong,
                mix: clamp("the mix", d.mix, 0.0, 1.0)?,
            })
        }
        Effect::Reverb(r) => Effect::Reverb(Reverb {
            decay_secs: clamp("the decay", r.decay_secs, 0.1, 30.0)?,
            pre_delay_secs: clamp("the pre-delay", r.pre_delay_secs, 0.0, 0.5)?,
            damping: clamp("the damping", r.damping, 0.0, 1.0)?,
            width: clamp("the width", r.width, 0.0, 1.0)?,
            mix: clamp("the mix", r.mix, 0.0, 1.0)?,
        }),
        Effect::Compressor(c) => Effect::Compressor(Compressor {
            threshold_db: clamp("the threshold", c.threshold_db, -80.0, 0.0)?,
            ratio: clamp("the ratio", c.ratio, 1.0, 100.0)?,
            knee_db: clamp("the knee", c.knee_db, 0.0, 24.0)?,
            attack_secs: clamp("the attack", c.attack_secs, 0.00005, 1.0)?,
            release_secs: clamp("the release", c.release_secs, 0.001, 5.0)?,
            makeup_db: clamp("the makeup gain", c.makeup_db, -24.0, 48.0)?,
            mix: clamp("the mix", c.mix, 0.0, 1.0)?,
        }),
        Effect::Distortion(d) => {
            let shape = match &d.shape {
                Shape::Curve(points) => {
                    if points.len() < 2 || points.len() > BK_EFFECT_MAX_CURVE_POINTS {
                        return Err(format!(
                            "a curve has 2 to {BK_EFFECT_MAX_CURVE_POINTS} points, not {}",
                            points.len()
                        ));
                    }
                    let mut out = Vec::with_capacity(points.len());
                    for &p in points {
                        out.push(clamp("a curve point", p, -16.0, 16.0)?);
                    }
                    Shape::Curve(out)
                }
                other => other.clone(),
            };
            Effect::Distortion(Distortion {
                shape,
                drive_db: clamp("the drive", d.drive_db, -24.0, 60.0)?,
                output_db: clamp("the output gain", d.output_db, -60.0, 24.0)?,
                mix: clamp("the mix", d.mix, 0.0, 1.0)?,
            })
        }
        Effect::Chorus(c) => Effect::Chorus(Chorus {
            rate_hz: clamp("the rate", c.rate_hz, 0.01, 20.0)?,
            depth_secs: clamp("the depth", c.depth_secs, 0.0, 0.02)?,
            delay_secs: clamp("the delay", c.delay_secs, 0.0005, 0.05)?,
            feedback: clamp("the feedback", c.feedback, -0.95, 0.95)?,
            voices: c.voices.clamp(1, 4),
            spread: clamp("the spread", c.spread, 0.0, 1.0)?,
            mix: clamp("the mix", c.mix, 0.0, 1.0)?,
        }),
    })
}

// ---------------------------------------------------------------- building blocks

/// A value that moves in a straight line to a target over a set number of frames.
#[derive(Clone, Copy, Debug)]
struct Ramp {
    cur: f64,
    target: f64,
    step: f64,
    left: u32,
}

impl Ramp {
    fn at(v: f64) -> Ramp {
        Ramp { cur: v, target: v, step: 0.0, left: 0 }
    }
    fn to(&mut self, target: f64, frames: u32) {
        if target == self.target && (self.left > 0 || self.cur == target) {
            return;
        }
        self.target = target;
        if frames == 0 || self.cur == target {
            self.cur = target;
            self.left = 0;
        } else {
            self.step = (target - self.cur) / frames as f64;
            self.left = frames;
        }
    }
    fn jump(&mut self, v: f64) {
        *self = Ramp::at(v);
    }
    fn moving(&self) -> bool {
        self.left > 0
    }
    /// Moves one frame on and returns the new value.
    fn next(&mut self) -> f64 {
        if self.left > 0 {
            self.left -= 1;
            self.cur = if self.left == 0 { self.target } else { self.cur + self.step };
        }
        self.cur
    }
}

/// A delay line for one channel: what was written `d` frames ago, `d` at least 1 (or at least 2 when not a whole number).
struct Line {
    buf: Vec<f32>,
    w: usize,
}

impl Line {
    fn new(len: usize) -> Line {
        Line { buf: vec![0.0; len.max(4)], w: 0 }
    }
    /// Makes room for a delay of `frames` (a fractional delay needs two more), keeping what is in the line.
    fn ensure(&mut self, frames: usize) {
        let need = frames + 4;
        if self.buf.len() >= need {
            return;
        }
        let old = self.buf.len();
        let mut buf = vec![0.0; need.next_power_of_two()];
        for (age, slot) in buf[..old].iter_mut().rev().enumerate() {
            *slot = self.buf[(self.w + old - 1 - age) % old];
        }
        self.buf = buf;
        self.w = old;
    }
    fn clear(&mut self) {
        self.buf.iter_mut().for_each(|s| *s = 0.0);
    }
    fn at(&self, age: usize) -> f32 {
        let n = self.buf.len();
        self.buf[(self.w + n - age % n) % n]
    }
    fn read(&self, d: f64) -> f32 {
        let i = d.floor();
        let t = (d - i) as f32;
        let i = i as usize;
        if t == 0.0 {
            return self.at(i);
        }
        let (p0, p1, p2, p3) = (self.at(i - 1), self.at(i), self.at(i + 1), self.at(i + 2));
        0.5 * (2.0 * p1
            + (p2 - p0) * t
            + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t * t
            + (3.0 * p1 - p0 - 3.0 * p2 + p3) * t * t * t)
    }
    fn push(&mut self, v: f32) {
        let n = self.buf.len();
        self.buf[self.w] = v;
        self.w = (self.w + 1) % n;
    }
}

/// A delay time, in whole frames, that crossfades to a new value instead of gliding (a glide would bend the pitch). A
/// change that arrives during a crossfade waits for it to finish.
struct Tap {
    cur: f64,
    next: f64,
    pending: Option<f64>,
    fade: Ramp,
    frames: u32,
}

impl Tap {
    fn new(d: f64, frames: u32) -> Tap {
        let d = d.round();
        Tap { cur: d, next: d, pending: None, fade: Ramp::at(0.0), frames }
    }
    fn set(&mut self, d: f64) {
        let d = d.round();
        if self.fade.moving() {
            self.pending = Some(d);
        } else if d != self.cur {
            self.next = d;
            self.fade.jump(0.0);
            self.fade.to(1.0, self.frames);
        }
    }
    fn longest(&self) -> f64 {
        self.cur.max(self.next).max(self.pending.unwrap_or(0.0))
    }
    /// The two delays heard this frame and the share of the second (0.0 when not crossfading).
    fn now(&self) -> (f64, f64, f32) {
        if self.fade.moving() {
            (self.cur, self.next, self.fade.cur as f32)
        } else {
            (self.cur, self.cur, 0.0)
        }
    }
    fn step(&mut self) {
        if self.fade.moving() {
            self.fade.next();
            if !self.fade.moving() {
                self.cur = self.next;
                if let Some(d) = self.pending.take() {
                    self.set(d);
                }
            }
        }
    }
}

fn db(v: f64) -> f64 {
    10f64.powf(v / 20.0)
}

// ---------------------------------------------------------------- filter

/// (g, k, m0, m1, m2): the state-variable filter's tuning and damping, and how much of the input, band-pass and low-pass
/// outputs make the result.
pub(crate) fn filter_coefficients(f: &Filter, rate: f64) -> [f64; 5] {
    let t = (PI * f.freq_hz as f64 / rate).tan();
    let k = 1.0 / f.q as f64;
    let a = 10f64.powf(f.gain_db as f64 / 40.0);
    match f.kind {
        FilterKind::LowPass => [t, k, 0.0, 0.0, 1.0],
        FilterKind::HighPass => [t, k, 1.0, -k, -1.0],
        FilterKind::BandPass => [t, k, 0.0, k, 0.0],
        FilterKind::Notch => [t, k, 1.0, -k, 0.0],
        FilterKind::Peak => {
            let k = k / a;
            [t, k, 1.0, k * (a * a - 1.0), 0.0]
        }
        FilterKind::LowShelf => [t / a.sqrt(), k, 1.0, k * (a - 1.0), a * a - 1.0],
        FilterKind::HighShelf => [t * a.sqrt(), k, a * a, k * (a - a * a), 1.0 - a * a],
    }
}

// The state-variable filter, from the trapezoidal rule. With integrator states s1 (band-pass) and s2 (low-pass), a cutoff
// g = tan(pi f / fs) and damping k = 1/Q, solving the loop for this frame gives
//     bp = (g (x - s2) + s1) / (1 + g (g + k)),   lp = s2 + g bp,
// and each integrator's state moves to 2 * output - state. Its transfer functions are those of the analog prototype
// through the bilinear transform: lp = 1 / D, bp = s / D, x - k bp - lp = s^2 / D with D = s^2 + k s + 1.
struct FilterFx {
    c: [Ramp; 5],
    a: [f64; 3],
    s: [[f64; 2]; 2],
}

impl FilterFx {
    fn new(f: &Filter, rate: f64) -> FilterFx {
        let k = filter_coefficients(f, rate);
        let mut fx = FilterFx { c: k.map(Ramp::at), a: [0.0; 3], s: [[0.0; 2]; 2] };
        fx.tune();
        fx
    }
    fn tune(&mut self) {
        let (g, k) = (self.c[0].cur, self.c[1].cur);
        let a1 = 1.0 / (1.0 + g * (g + k));
        self.a = [a1, g * a1, g * g * a1];
    }
    fn set(&mut self, f: &Filter, rate: f64, ramp: u32) {
        for (r, v) in self.c.iter_mut().zip(filter_coefficients(f, rate)) {
            r.to(v, ramp);
        }
    }
    fn process(&mut self, frame: &mut [f32]) {
        if self.c.iter().any(Ramp::moving) {
            for r in self.c.iter_mut() {
                r.next();
            }
            self.tune();
        }
        let [a1, a2, a3] = self.a;
        let (m0, m1, m2) = (self.c[2].cur, self.c[3].cur, self.c[4].cur);
        for (x, s) in frame.iter_mut().zip(self.s.iter_mut()) {
            let v0 = *x as f64;
            let v3 = v0 - s[1];
            let v1 = a1 * s[0] + a2 * v3;
            let v2 = s[1] + a2 * s[0] + a3 * v3;
            s[0] = 2.0 * v1 - s[0];
            s[1] = 2.0 * v2 - s[1];
            *x = (m0 * v0 + m1 * v1 + m2 * v2) as f32;
        }
    }
}

// ---------------------------------------------------------------- delay

struct DelayFx {
    lines: [Line; 2],
    tap: Tap,
    feedback: Ramp,
    /// The one-pole low-pass in the feedback: the share of the new value per frame (1.0 is no damping).
    damp: Ramp,
    lp: [f32; 2],
    ping_pong: bool,
}

fn damp_coefficient(hz: f32, rate: f64) -> f64 {
    if hz <= 0.0 {
        1.0
    } else {
        1.0 - (-2.0 * PI * hz as f64 / rate).exp()
    }
}

impl DelayFx {
    fn new(d: &Delay, rate: f64) -> DelayFx {
        let frames = d.time_secs as f64 * rate;
        let mut lines = [Line::new(0), Line::new(0)];
        for l in lines.iter_mut() {
            l.ensure(frames.ceil() as usize);
        }
        DelayFx {
            lines,
            tap: Tap::new(frames, (XFADE_SECONDS * rate).max(1.0) as u32),
            feedback: Ramp::at(d.feedback as f64),
            damp: Ramp::at(damp_coefficient(d.damping_hz, rate)),
            lp: [0.0; 2],
            ping_pong: d.ping_pong,
        }
    }
    fn set(&mut self, d: &Delay, rate: f64, ramp: u32) {
        let frames = d.time_secs as f64 * rate;
        for l in self.lines.iter_mut() {
            l.ensure(frames.max(self.tap.longest()).ceil() as usize);
        }
        self.tap.set(frames);
        self.feedback.to(d.feedback as f64, ramp);
        self.damp.to(damp_coefficient(d.damping_hz, rate), ramp);
        self.ping_pong = d.ping_pong;
    }
    fn longest(&self) -> usize {
        self.tap.longest().ceil() as usize
    }
    fn reset(&mut self) {
        self.lines.iter_mut().for_each(Line::clear);
        self.lp = [0.0; 2];
    }
    fn process(&mut self, frame: &mut [f32]) {
        let fb = self.feedback.next() as f32;
        let a = self.damp.next() as f32;
        let (d0, d1, f) = self.tap.now();
        self.tap.step();
        let read = |l: &Line| if f == 0.0 { l.read(d0) } else { l.read(d0) * (1.0 - f) + l.read(d1) * f };
        if frame.len() == 1 {
            let y = read(&self.lines[0]);
            self.lp[0] += a * (y - self.lp[0]);
            self.lines[0].push(frame[0] + fb * self.lp[0]);
            frame[0] = y;
            return;
        }
        let (yl, yr) = (read(&self.lines[0]), read(&self.lines[1]));
        self.lp[0] += a * (yl - self.lp[0]);
        self.lp[1] += a * (yr - self.lp[1]);
        if self.ping_pong {
            let mono = 0.5 * (frame[0] + frame[1]);
            self.lines[0].push(mono + fb * self.lp[1]);
            self.lines[1].push(fb * self.lp[0]);
        } else {
            self.lines[0].push(frame[0] + fb * self.lp[0]);
            self.lines[1].push(frame[1] + fb * self.lp[1]);
        }
        frame[0] = yl;
        frame[1] = yr;
    }
}

// ---------------------------------------------------------------- reverb

const REVERB_LINES: usize = 8;

fn is_prime(n: usize) -> bool {
    n >= 2 && (2..).take_while(|d| d * d <= n).all(|d| n % d != 0)
}

/// The nearest prime to `n` that is not taken yet (searching outwards, the smaller first).
fn prime_near(n: usize, taken: &[usize]) -> usize {
    let n = n.max(2);
    for off in 0.. {
        for c in [n.saturating_sub(off), n + off] {
            if is_prime(c) && !taken.contains(&c) {
                return c;
            }
        }
    }
    unreachable!()
}

/// The lengths of the reverb's eight lines at `rate` Hz: primes near times spread evenly (on a log scale) from 31 to
/// 79 ms, so no two lines have a common factor and their echoes do not pile up.
pub(crate) fn reverb_lengths(rate: f64) -> [usize; REVERB_LINES] {
    let mut out = [0usize; REVERB_LINES];
    for i in 0..REVERB_LINES {
        let ms = 31.0 * (79.0f64 / 31.0).powf(i as f64 / (REVERB_LINES - 1) as f64);
        out[i] = prime_near((ms * 0.001 * rate).round() as usize, &out[..i]);
    }
    out
}

/// Diffusers before the network: all-pass filters at primes near these times.
const DIFFUSER_MS: [f64; 4] = [3.1, 4.7, 7.3, 11.3];
const DIFFUSER_GAIN: f32 = 0.6;
/// Signs that spread the input over the lines, and that pick the lines for the left and right outputs (three rows of a
/// Hadamard matrix, so the outputs are uncorrelated).
const SIGN_IN: [f32; REVERB_LINES] = [1.0, -1.0, 1.0, -1.0, 1.0, -1.0, 1.0, -1.0];
const SIGN_L: [f32; REVERB_LINES] = [1.0, 1.0, -1.0, -1.0, 1.0, 1.0, -1.0, -1.0];
const SIGN_R: [f32; REVERB_LINES] = [1.0, -1.0, -1.0, 1.0, 1.0, -1.0, -1.0, 1.0];

struct ReverbFx {
    lines: Vec<Line>,
    lens: [usize; REVERB_LINES],
    gains: [Ramp; REVERB_LINES],
    lp: [f32; REVERB_LINES],
    damp: Ramp,
    width: Ramp,
    pre_line: Line,
    pre: Tap,
    diffusers: Vec<(Line, usize)>,
    rate: f64,
}

fn reverb_gains(r: &Reverb, lens: &[usize; REVERB_LINES], rate: f64) -> [f64; REVERB_LINES] {
    // a loss of 60 dB over decay_secs: each pass through a line of n frames is n / (decay_secs * rate) of that
    lens.map(|n| 10f64.powf(-3.0 * n as f64 / (r.decay_secs as f64 * rate)))
}

impl ReverbFx {
    fn new(r: &Reverb, rate: f64) -> ReverbFx {
        let lens = reverb_lengths(rate);
        let mut taken = lens.to_vec();
        let diffusers = DIFFUSER_MS
            .iter()
            .map(|ms| {
                let n = prime_near((ms * 0.001 * rate).round() as usize, &taken);
                taken.push(n);
                (Line::new(n + 1), n)
            })
            .collect();
        let pre = r.pre_delay_secs as f64 * rate;
        let mut pre_line = Line::new(0);
        pre_line.ensure((0.5 * rate).ceil() as usize);
        ReverbFx {
            lines: lens.iter().map(|&n| Line::new(n + 1)).collect(),
            lens,
            gains: reverb_gains(r, &lens, rate).map(Ramp::at),
            lp: [0.0; REVERB_LINES],
            damp: Ramp::at(0.85 * r.damping as f64),
            width: Ramp::at(r.width as f64),
            pre_line,
            pre: Tap::new(pre.max(0.0), (XFADE_SECONDS * rate).max(1.0) as u32),
            diffusers,
            rate,
        }
    }
    fn set(&mut self, r: &Reverb, ramp: u32) {
        for (g, v) in self.gains.iter_mut().zip(reverb_gains(r, &self.lens, self.rate)) {
            g.to(v, ramp);
        }
        self.damp.to(0.85 * r.damping as f64, ramp);
        self.width.to(r.width as f64, ramp);
        self.pre.set(r.pre_delay_secs as f64 * self.rate);
    }
    fn longest(&self) -> usize {
        self.lens.iter().max().copied().unwrap_or(0)
            + self.pre.longest().ceil() as usize
            + self.diffusers.iter().map(|d| d.1).sum::<usize>()
    }
    fn reset(&mut self) {
        self.lines.iter_mut().for_each(Line::clear);
        self.diffusers.iter_mut().for_each(|d| d.0.clear());
        self.pre_line.clear();
        self.lp = [0.0; REVERB_LINES];
    }
    fn process(&mut self, frame: &mut [f32]) {
        let mono = frame.iter().sum::<f32>() / frame.len() as f32;
        // the pre-delay (read before this frame goes in, so a delay of 0 is the input itself)
        let (d0, d1, f) = self.pre.now();
        self.pre.step();
        let read = |d: f64| if d < 1.0 { mono } else { self.pre_line.read(d) };
        let mut x = if f == 0.0 { read(d0) } else { read(d0) * (1.0 - f) + read(d1) * f };
        self.pre_line.push(mono);
        for (line, n) in self.diffusers.iter_mut() {
            let d = line.at(*n);
            let w = x - DIFFUSER_GAIN * d;
            line.push(w);
            x = d + DIFFUSER_GAIN * w;
        }
        let p = self.damp.next() as f32;
        let mut s = [0.0f32; REVERB_LINES];
        for (i, si) in s.iter_mut().enumerate() {
            let out = self.lines[i].at(self.lens[i]);
            let g = self.gains[i].next() as f32;
            // a one-pole low-pass with a gain of 1 at 0 Hz: the decay at low frequencies is exactly decay_secs
            self.lp[i] = (1.0 - p) * (g * out) + p * self.lp[i];
            *si = self.lp[i];
        }
        // the Householder reflection I - (2/N) 1 1^T: energy-preserving, and every line feeds every other
        let sum = s.iter().sum::<f32>() * (2.0 / REVERB_LINES as f32);
        let scale = 1.0 / (REVERB_LINES as f32).sqrt();
        let (mut l, mut r) = (0.0f32, 0.0f32);
        for i in 0..REVERB_LINES {
            let out = self.lines[i].at(self.lens[i]);
            l += SIGN_L[i] * out;
            r += SIGN_R[i] * out;
            self.lines[i].push(s[i] - sum + SIGN_IN[i] * scale * x);
        }
        l *= scale;
        r *= scale;
        let w = self.width.next() as f32;
        if frame.len() == 1 {
            frame[0] = l;
        } else {
            let (m, sd) = (0.5 * (l + r), 0.5 * (l - r) * w);
            frame[0] = m + sd;
            frame[1] = m - sd;
        }
    }
}

// ---------------------------------------------------------------- compressor

/// The compressor's static curve: the change of level, in dB (zero or negative), for an input at `x` dB.
pub(crate) fn compressor_curve(c: &Compressor, x: f64) -> f64 {
    let (t, r, w) = (c.threshold_db as f64, c.ratio as f64, c.knee_db as f64);
    let over = x - t;
    let y = if 2.0 * over < -w {
        x
    } else if w > 0.0 && 2.0 * over.abs() <= w {
        x + (1.0 / r - 1.0) * (over + w / 2.0).powi(2) / (2.0 * w)
    } else {
        t + over / r
    };
    y - x
}

struct CompressorFx {
    settings: Compressor,
    attack: f64,
    release: f64,
    reduction: f64,
    makeup: Ramp,
}

impl CompressorFx {
    fn new(c: &Compressor, rate: f64) -> CompressorFx {
        let mut fx = CompressorFx { settings: *c, attack: 0.0, release: 0.0, reduction: 0.0, makeup: Ramp::at(0.0) };
        fx.set(c, rate, 0);
        fx
    }
    fn set(&mut self, c: &Compressor, rate: f64, ramp: u32) {
        self.settings = *c;
        self.attack = (-1.0 / (c.attack_secs as f64 * rate)).exp();
        self.release = (-1.0 / (c.release_secs as f64 * rate)).exp();
        self.makeup.to(c.makeup_db as f64, ramp);
    }
    fn reset(&mut self) {
        self.reduction = 0.0;
    }
    fn process(&mut self, frame: &mut [f32]) {
        let peak = frame.iter().fold(0.0f32, |m, s| m.max(s.abs())) as f64;
        let level = 20.0 * peak.max(1e-9).log10();
        let want = compressor_curve(&self.settings, level);
        let a = if want < self.reduction { self.attack } else { self.release };
        self.reduction = a * self.reduction + (1.0 - a) * want;
        let gain = db(self.reduction + self.makeup.next()) as f32;
        for s in frame.iter_mut() {
            *s *= gain;
        }
    }
}

// ---------------------------------------------------------------- distortion

fn shape(s: &Shape, x: f32) -> f32 {
    match s {
        Shape::SoftClip => x.tanh(),
        Shape::HardClip => x.clamp(-1.0, 1.0),
        Shape::Foldback => {
            let t = (x + 1.0).rem_euclid(4.0);
            if t < 2.0 {
                t - 1.0
            } else {
                3.0 - t
            }
        }
        Shape::Curve(p) => {
            let n = p.len() - 1;
            let pos = ((x.clamp(-1.0, 1.0) + 1.0) * 0.5) * n as f32;
            let i = (pos.floor() as usize).min(n - 1);
            let t = pos - i as f32;
            p[i] + (p[i + 1] - p[i]) * t
        }
    }
}

struct DistortionFx {
    shape: Shape,
    old: Option<Shape>,
    /// How much of the old shape is still heard, while the shape changes.
    old_share: Ramp,
    pending: Option<Shape>,
    ramp: u32,
    drive: Ramp,
    output: Ramp,
}

impl DistortionFx {
    fn new(d: &Distortion) -> DistortionFx {
        DistortionFx {
            shape: d.shape.clone(),
            old: None,
            old_share: Ramp::at(0.0),
            pending: None,
            ramp: 1,
            drive: Ramp::at(db(d.drive_db as f64)),
            output: Ramp::at(db(d.output_db as f64)),
        }
    }
    fn set(&mut self, d: &Distortion, ramp: u32) {
        self.ramp = ramp;
        if self.old.is_some() {
            // a change during a change waits for it to finish
            self.pending = (d.shape != self.shape).then(|| d.shape.clone());
        } else if d.shape != self.shape {
            self.old = Some(std::mem::replace(&mut self.shape, d.shape.clone()));
            self.old_share.jump(1.0);
            self.old_share.to(0.0, ramp);
        }
        self.drive.to(db(d.drive_db as f64), ramp);
        self.output.to(db(d.output_db as f64), ramp);
    }
    fn process(&mut self, frame: &mut [f32]) {
        let drive = self.drive.next() as f32;
        let out = self.output.next() as f32;
        let share = self.old_share.next() as f32;
        for s in frame.iter_mut() {
            let x = *s * drive;
            let mut y = shape(&self.shape, x);
            if let Some(old) = &self.old {
                y += (shape(old, x) - y) * share;
            }
            *s = y * out;
        }
        if self.old.is_some() && !self.old_share.moving() {
            self.old = None;
            if let Some(next) = self.pending.take() {
                self.old = Some(std::mem::replace(&mut self.shape, next));
                self.old_share.jump(1.0);
                self.old_share.to(0.0, self.ramp);
            }
        }
    }
}

// ---------------------------------------------------------------- chorus and flanger

/// Where each copy sits in the movement, as a fraction of a cycle: with two copies they are opposite.
const CHORUS_PHASES: [f64; 4] = [0.0, 0.5, 0.25, 0.75];

struct ChorusFx {
    lines: [Line; 2],
    phase: f64,
    rate: f64,
    lfo_hz: f64,
    base: Ramp,
    depth: Ramp,
    feedback: Ramp,
    spread: Ramp,
    weights: [Ramp; 4],
}

impl ChorusFx {
    fn new(c: &Chorus, rate: f64) -> ChorusFx {
        let mut lines = [Line::new(0), Line::new(0)];
        let room = ((0.05 + 0.02) * rate).ceil() as usize + 4;
        for l in lines.iter_mut() {
            l.ensure(room);
        }
        let mut fx = ChorusFx {
            lines,
            phase: 0.0,
            rate,
            lfo_hz: c.rate_hz as f64,
            base: Ramp::at(c.delay_secs as f64 * rate),
            depth: Ramp::at(c.depth_secs as f64 * rate),
            feedback: Ramp::at(c.feedback as f64),
            spread: Ramp::at(c.spread as f64),
            weights: [Ramp::at(0.0); 4],
        };
        for (i, w) in fx.weights.iter_mut().enumerate() {
            w.jump(if i < c.voices as usize { 1.0 / c.voices as f64 } else { 0.0 });
        }
        fx
    }
    fn set(&mut self, c: &Chorus, ramp: u32) {
        self.lfo_hz = c.rate_hz as f64;
        self.base.to(c.delay_secs as f64 * self.rate, ramp);
        self.depth.to(c.depth_secs as f64 * self.rate, ramp);
        self.feedback.to(c.feedback as f64, ramp);
        self.spread.to(c.spread as f64, ramp);
        for (i, w) in self.weights.iter_mut().enumerate() {
            w.to(if i < c.voices as usize { 1.0 / c.voices as f64 } else { 0.0 }, ramp);
        }
    }
    fn longest(&self) -> usize {
        (self.base.cur + self.depth.cur).ceil() as usize + 2
    }
    fn reset(&mut self) {
        self.lines.iter_mut().for_each(Line::clear);
        self.phase = 0.0;
    }
    fn process(&mut self, frame: &mut [f32]) {
        let base = self.base.next();
        let depth = self.depth.next();
        let fb = self.feedback.next() as f32;
        let spread = self.spread.next() * 0.5;
        let weights = [self.weights[0].next(), self.weights[1].next(), self.weights[2].next(), self.weights[3].next()];
        let max = (self.lines[0].buf.len() - 4) as f64;
        for (c, x) in frame.iter_mut().enumerate() {
            let offset = if c == 1 { spread } else { 0.0 };
            let mut wet = 0.0f32;
            for (v, &w) in weights.iter().enumerate() {
                if w == 0.0 {
                    continue;
                }
                let lfo = (2.0 * PI * (self.phase + CHORUS_PHASES[v] + offset)).sin();
                let d = (base + depth * lfo).clamp(2.0, max);
                wet += w as f32 * self.lines[c].read(d);
            }
            self.lines[c].push(*x + fb * wet);
            *x = wet;
        }
        self.phase = (self.phase + self.lfo_hz / self.rate).fract();
    }
}

// ---------------------------------------------------------------- a running effect, and a chain of them

enum State {
    Filter(FilterFx),
    Delay(Box<DelayFx>),
    Reverb(Box<ReverbFx>),
    Compressor(CompressorFx),
    Distortion(DistortionFx),
    Chorus(Box<ChorusFx>),
}

impl State {
    fn new(e: &Effect, rate: f64) -> State {
        match e {
            Effect::Filter(f) => State::Filter(FilterFx::new(f, rate)),
            Effect::Delay(d) => State::Delay(Box::new(DelayFx::new(d, rate))),
            Effect::Reverb(r) => State::Reverb(Box::new(ReverbFx::new(r, rate))),
            Effect::Compressor(c) => State::Compressor(CompressorFx::new(c, rate)),
            Effect::Distortion(d) => State::Distortion(DistortionFx::new(d)),
            Effect::Chorus(c) => State::Chorus(Box::new(ChorusFx::new(c, rate))),
        }
    }
    fn reset(&mut self) {
        match self {
            State::Filter(f) => f.s = [[0.0; 2]; 2],
            State::Delay(d) => d.reset(),
            State::Reverb(r) => r.reset(),
            State::Compressor(c) => c.reset(),
            State::Distortion(_) => {}
            State::Chorus(c) => c.reset(),
        }
    }
    fn process(&mut self, frame: &mut [f32]) {
        match self {
            State::Filter(f) => f.process(frame),
            State::Delay(d) => d.process(frame),
            State::Reverb(r) => r.process(frame),
            State::Compressor(c) => c.process(frame),
            State::Distortion(d) => d.process(frame),
            State::Chorus(c) => c.process(frame),
        }
    }
    /// The longest time, in frames, this effect can be silent and still have sound to come.
    fn memory(&self) -> usize {
        match self {
            State::Delay(d) => d.longest(),
            State::Reverb(r) => r.longest(),
            State::Chorus(c) => c.longest(),
            _ => 0,
        }
    }
}

/// One effect in a chain.
pub(crate) struct Slot {
    pub(crate) id: EffectId,
    pub(crate) settings: Effect,
    pub(crate) bypassed: bool,
    pub(crate) removing: bool,
    mix: Ramp,
    state: State,
}

/// The effects on a voice or a bus, in order.
#[derive(Default)]
pub(crate) struct Chain {
    pub(crate) slots: Vec<Slot>,
}

impl Chain {
    pub(crate) fn is_empty(&self) -> bool {
        self.slots.is_empty()
    }

    /// Adds an effect (already checked) at `index`. `fade_in` starts it silent and fades it in.
    pub(crate) fn insert(&mut self, index: usize, id: EffectId, e: Effect, rate: u32, fade_in: bool) {
        let rate = rate as f64;
        let mut mix = Ramp::at(e.mix() as f64);
        if fade_in {
            mix.jump(0.0);
            mix.to(e.mix() as f64, smooth_frames(rate));
        }
        let state = State::new(&e, rate);
        self.slots.insert(index, Slot { id, settings: e, bypassed: false, removing: false, mix, state });
    }

    /// Changes an effect's settings (already checked, and of the same kind).
    pub(crate) fn set(slot: &mut Slot, e: Effect, rate: u32) {
        let rate = rate as f64;
        let ramp = smooth_frames(rate);
        match (&mut slot.state, &e) {
            (State::Filter(s), Effect::Filter(f)) => s.set(f, rate, ramp),
            (State::Delay(s), Effect::Delay(d)) => s.set(d, rate, ramp),
            (State::Reverb(s), Effect::Reverb(r)) => s.set(r, ramp),
            (State::Compressor(s), Effect::Compressor(c)) => s.set(c, rate, ramp),
            (State::Distortion(s), Effect::Distortion(d)) => s.set(d, ramp),
            (State::Chorus(s), Effect::Chorus(c)) => s.set(c, ramp),
            _ => return,
        }
        slot.settings = e;
        Chain::retarget(slot, rate);
    }

    pub(crate) fn set_bypassed(slot: &mut Slot, bypassed: bool, rate: u32) {
        if slot.bypassed && !bypassed && slot.mix.cur == 0.0 {
            // it has been silent: start it again from nothing rather than from where it stopped
            slot.state.reset();
        }
        slot.bypassed = bypassed;
        Chain::retarget(slot, rate as f64);
    }

    /// Fades an effect out; it leaves the chain when it is silent. `now` takes it out at once.
    pub(crate) fn remove(&mut self, index: usize, now: bool, rate: u32) {
        if now || self.slots[index].mix.cur == 0.0 && !self.slots[index].mix.moving() {
            self.slots.remove(index);
        } else {
            self.slots[index].removing = true;
            Chain::retarget(&mut self.slots[index], rate as f64);
        }
    }

    fn retarget(slot: &mut Slot, rate: f64) {
        let on = !slot.bypassed && !slot.removing;
        slot.mix.to(if on { slot.settings.mix() as f64 } else { 0.0 }, smooth_frames(rate));
    }

    /// Runs one frame (1 or 2 samples) through every effect.
    pub(crate) fn process(&mut self, frame: &mut [f32]) {
        for slot in self.slots.iter_mut() {
            let m = slot.mix.next() as f32;
            if m == 0.0 && !slot.mix.moving() {
                continue;
            }
            let mut dry = [0.0f32; 2];
            dry[..frame.len()].copy_from_slice(frame);
            slot.state.process(frame);
            if frame.iter().any(|s| !s.is_finite()) {
                // cannot happen with finite input, but if it ever did, the effect would stay broken: start it afresh
                slot.state.reset();
                frame.copy_from_slice(&dry[..frame.len()]);
                continue;
            }
            if m != 1.0 {
                for (s, d) in frame.iter_mut().zip(dry) {
                    *s = d + (*s - d) * m;
                }
            }
        }
    }

    /// Drops effects that have finished fading out.
    pub(crate) fn tidy(&mut self) {
        self.slots.retain(|s| !(s.removing && s.mix.cur == 0.0 && !s.mix.moving()));
    }

    /// How many frames of silence the chain can make before more sound comes out of it.
    pub(crate) fn memory(&self) -> usize {
        self.slots.iter().map(|s| s.state.memory()).sum()
    }
}

pub(crate) fn smooth_frames(rate: f64) -> u32 {
    ((SMOOTH_SECONDS * rate) as u32).max(1)
}

// Reference responses for the tests, generated with scipy by scripts/gen_filter_reference.py (cbindgen: ignore)
/// cbindgen:ignore
#[cfg(test)]
#[path = "effects_reference.rs"]
mod effects_reference;
#[cfg(test)]
#[path = "effects_tests.rs"]
mod tests;

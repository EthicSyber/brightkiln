//! The mixer: plays many sounds at once into one stream.
//!
//! A [`Mixer`] holds loaded sounds, plays them as **voices**, sends each voice to a **bus**, sums the buses into the
//! master, and optionally limits the result. It does not touch the sound card: you ask it for audio with
//! [`Mixer::render`] (or [`Mixer::render_into`], which fills a slice) and do what you like with it. That makes it exactly
//! testable, and lets a sound-card backend simply call it for each block the device wants.
//!
//! - **Voices.** One per playing instance of a sound. Each has a volume, a pan, a pitch (playback speed), looping (forever,
//!   a number of times, or a region of the sound), a start delay, fades, pause and resume, and a priority that decides
//!   which voice is taken when there are too many. A [`VoiceId`] says which voice; once the voice has ended it refers to
//!   nothing, and using it is harmless.
//! - **Buses.** A tree that ends at the master ([`BusId::MASTER`]). Each bus has a volume and a mute. A voice plays into
//!   one bus; a bus plays into its parent.
//! - **No clicks.** Changes to a voice's volume or pan, to a bus's volume or mute, and starting and stopping with a fade,
//!   are all smoothed over a few milliseconds.
//!
//! **Pan.** A mono sound is panned with a constant-power law, so it keeps the same loudness wherever it sits (it is 3 dB
//! down in each side at the centre). A stereo sound is *balanced*: at the centre it passes unchanged, and panning left or
//! right turns the other side down in a straight line. On a mono mixer there is no pan, and a stereo sound is mixed down.
//!
//! **Pitch** is the playback speed: 2.0 is an octave up and twice as fast. It is interpolated with a cubic, and at exactly
//! 1.0 the samples are copied without any interpolation at all.
//!
//! ```
//! use brightkiln::audio::mixer::{BusId, Loop, Mixer, PlayOptions};
//! use brightkiln::audio::synth::{tone, Waveform};
//!
//! let mut mixer = Mixer::new(48_000, 2).unwrap();
//! let music = mixer.add_bus("music", BusId::MASTER).unwrap();
//! mixer.set_bus_volume(music, 0.5).unwrap();
//! let hum = mixer.load(&tone(Waveform::Saw, 110.0, 0.1, 48_000, 0.3).unwrap()).unwrap();
//! let options = PlayOptions { looping: Loop::Forever, bus: music, ..PlayOptions::default() };
//! let voice = mixer.play(hum, &options).unwrap();
//! mixer.render(48_000).unwrap(); // a second of a 0.1 s loop
//! assert!(mixer.is_playing(voice));
//! mixer.stop(voice, 480); // fades out over 10 ms
//! mixer.render(1_000).unwrap();
//! assert!(!mixer.is_playing(voice));
//! ```

use super::buffer::{
    AudioBuffer, BK_AUDIO_MAX_CHANNELS, BK_AUDIO_MAX_SAMPLES, BK_AUDIO_MAX_SAMPLE_RATE, BK_AUDIO_MIN_SAMPLE_RATE,
};
use super::effects::{self, Chain, Effect, EffectId, BK_EFFECT_MAX_PER_TARGET};
use super::stream::{self, Lookup, PreparedStream, StreamDecoder, StreamHandle, StreamOptions, StreamSource};
use super::AudioError;
use std::f64::consts::PI;
use std::sync::Arc;

/// The most voices a mixer can be asked to play at once.
pub const BK_MIXER_MAX_VOICES: usize = 1024;
/// The most buses, the master included.
pub const BK_MIXER_MAX_BUSES: usize = 64;
/// The most sounds loaded at once.
pub const BK_MIXER_MAX_SOUNDS: usize = 4096;
/// The most samples (all channels, all sounds) a mixer holds: 2^28, 1 GiB of floats.
pub const BK_MIXER_MAX_TOTAL_SAMPLES: usize = 1 << 28;
/// The slowest and fastest playback speed.
pub const BK_MIXER_MIN_PITCH: f64 = 1.0 / 16.0;
/// The fastest playback speed.
pub const BK_MIXER_MAX_PITCH: f64 = 16.0;
/// The loudest a voice or bus can be set (linear).
pub const BK_MIXER_MAX_VOLUME: f32 = 16.0;

const MAX_EVENTS: usize = 4096;
const RAMP_SECONDS: f64 = 0.005;
/// The longest a voice's effects ring on after its sound has ended.
const TAIL_SECONDS: f64 = 30.0;
/// Below this, a tail counts as quiet (-120 dB).
const TAIL_QUIET: f32 = 1e-6;

/// Which loaded sound. Stale once the sound is unloaded: it then refers to nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct SoundId {
    index: u32,
    generation: u32,
}

/// Which voice. Stale once the voice has ended: it then refers to nothing.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct VoiceId {
    index: u32,
    generation: u32,
}

/// Which bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub struct BusId(u32);

impl SoundId {
    /// The id as one number for the C interface: never 0 for a real sound.
    pub(crate) fn to_raw(self) -> u64 {
        ((self.generation as u64) << 32 | self.index as u64).wrapping_add(1)
    }

    /// Any number is accepted: one that names no loaded sound simply refers to nothing.
    pub(crate) fn from_raw(raw: u64) -> SoundId {
        let v = raw.wrapping_sub(1);
        SoundId { index: v as u32, generation: (v >> 32) as u32 }
    }
}

impl VoiceId {
    /// The id as one number for the C interface: never 0 for a real voice.
    pub(crate) fn to_raw(self) -> u64 {
        ((self.generation as u64) << 32 | self.index as u64).wrapping_add(1)
    }

    /// Any number is accepted: one that names no voice simply refers to nothing.
    pub(crate) fn from_raw(raw: u64) -> VoiceId {
        let v = raw.wrapping_sub(1);
        VoiceId { index: v as u32, generation: (v >> 32) as u32 }
    }
}

impl BusId {
    /// The master: every bus ends here.
    pub const MASTER: BusId = BusId(0);
    /// The position of this bus in the mixer's list (the master is 0; buses are numbered in the order they were added).
    pub fn index(self) -> usize {
        self.0 as usize
    }
}

/// How a voice repeats.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Loop {
    /// Play once.
    Off,
    /// Repeat until the voice is stopped.
    Forever,
    /// Play this many times in all (`Times(1)` plays once). Zero is not allowed.
    Times(u32),
}

/// What happened to a voice. Read with [`Mixer::take_events`].
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum MixerEvent {
    /// The voice came to its end, or was stopped.
    Finished(VoiceId),
    /// The voice was taken to make room for a more important one.
    Stolen(VoiceId),
}

/// Where an effect goes: on one voice, or on a bus.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum EffectTarget {
    /// On one voice.
    Voice(VoiceId),
    /// On a bus (everything mixed into it).
    Bus(BusId),
}

/// How to play a sound. `PlayOptions::default()` plays it once, at full volume, centred, at its own pitch, into the master.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct PlayOptions {
    /// Linear volume, 0.0 to 16.0 (more is clamped).
    pub volume: f32,
    /// -1.0 (left) to 1.0 (right).
    pub pan: f32,
    /// Playback speed, 1/16 to 16 (2.0 is an octave up).
    pub pitch: f64,
    /// Whether and how often it repeats.
    pub looping: Loop,
    /// Where a loop begins and ends, in frames of the sound: the whole sound by default.
    pub loop_start: usize,
    /// Where a loop ends (`None`: the end of the sound).
    pub loop_end: Option<usize>,
    /// The bus it plays into.
    pub bus: BusId,
    /// 0 to 255. When all the voices are in use, a new voice takes the lowest-priority one (the oldest of those), unless every
    /// voice has a higher priority than the new one, in which case the new voice is refused.
    pub priority: u8,
    /// Start this many frames after the next block begins.
    pub delay_frames: usize,
    /// Start this many frames into the sound.
    pub start_frame: usize,
    /// Fade in over this many frames (0 for none).
    pub fade_in_frames: usize,
}

impl Default for PlayOptions {
    fn default() -> Self {
        PlayOptions {
            volume: 1.0,
            pan: 0.0,
            pitch: 1.0,
            looping: Loop::Off,
            loop_start: 0,
            loop_end: None,
            bus: BusId::MASTER,
            priority: 128,
            delay_frames: 0,
            start_frame: 0,
            fade_in_frames: 0,
        }
    }
}

/// A sound at the mixer's sample rate, mono or stereo.
struct SoundData {
    channels: usize,
    frames: usize,
    data: Vec<f32>,
}

/// A sound converted for a mixer, not yet added to it. See [`Mixer::prepare_sound`].
pub struct PreparedSound(SoundData);

impl PreparedSound {
    /// How many samples it has, in all channels.
    pub(crate) fn samples(&self) -> usize {
        self.0.data.len()
    }
}

/// A sound unloaded from an output's mixer, to be freed once its lock is let go.
pub(crate) struct Retired(#[allow(dead_code)] Arc<SoundData>);

struct SoundSlot {
    generation: u32,
    data: Option<Arc<SoundData>>,
}

/// What a voice plays: a loaded sound, or a stream.
enum VoiceSound {
    Buffer(Arc<SoundData>),
    Stream(Box<StreamSource>),
}

struct Voice {
    sound: VoiceSound,
    /// How many times the voice has gone round its loop (streams keep each pass apart).
    pass: u64,
    sound_index: u32,
    pos: f64,
    rate: f64,
    volume: f32,
    pan: f32,
    looping: Loop,
    loops_left: u32,
    loop_start: usize,
    loop_end: usize,
    bus: usize,
    priority: u8,
    serial: u64,
    delay: usize,
    /// The level of the voice's own envelope (fades, pause) now, where it is going, and how fast per frame.
    env: f32,
    env_target: f32,
    env_step: f32,
    kill_at_zero: bool,
    pause_at_zero: bool,
    paused: bool,
    /// The gains used at the end of the last block, so the next block can ramp from them.
    gain: Option<(f32, f32)>,
    /// The voice's effects. After the sound ends, they keep running on silence until they are quiet (the tail).
    effects: Chain,
    tail: bool,
    /// Frames in a row the tail has been quiet, and frames of tail so far.
    quiet: usize,
    tail_frames: usize,
    rate_hz: u32,
}

struct VoiceSlot {
    generation: u32,
    voice: Option<Voice>,
}

struct Bus {
    name: String,
    parent: usize,
    volume: f32,
    muted: bool,
    /// The gain used at the end of the last block (None until the bus has been rendered once, so a bus set up before it
    /// first plays starts at its volume instead of ramping to it).
    last_gain: Option<f32>,
    effects: Chain,
}

impl Voice {
    fn looping_active(&self) -> bool {
        match self.looping {
            Loop::Off => false,
            Loop::Forever => true,
            Loop::Times(_) => self.loops_left > 0,
        }
    }

    /// A frame of the sound as (left, right); a mono sound gives the same value twice. Outside the sound it is silence,
    /// except inside a loop, where the sound wraps (so interpolation across the loop point is seamless).
    fn frame(&self, data: &SoundData, index: isize) -> (f32, f32) {
        let mut i = index;
        if self.looping_active() && i >= self.loop_end as isize {
            let len = (self.loop_end - self.loop_start) as isize;
            i = self.loop_start as isize + (i - self.loop_start as isize) % len;
        }
        if i < 0 || i >= data.frames as isize {
            return (0.0, 0.0);
        }
        let i = i as usize;
        if data.channels == 1 {
            let s = data.data[i];
            (s, s)
        } else {
            (data.data[2 * i], data.data[2 * i + 1])
        }
    }

    /// The sound at the current position, interpolated with a Catmull-Rom cubic. None if a stream has not been read
    /// that far yet.
    fn read(&mut self) -> Option<(f32, f32)> {
        let data = match &self.sound {
            VoiceSound::Buffer(d) => d.clone(),
            VoiceSound::Stream(_) => return self.read_stream(),
        };
        let i = self.pos.floor();
        let t = (self.pos - i) as f32;
        let i = i as isize;
        if t == 0.0 {
            return Some(self.frame(&data, i));
        }
        let taps = [self.frame(&data, i - 1), self.frame(&data, i), self.frame(&data, i + 1), self.frame(&data, i + 2)];
        Some(interpolate(taps, t))
    }

    /// Where frame `index` is for a stream: (pass, frame of the sound), wrapping into the next pass inside a loop,
    /// the way `frame` wraps for a loaded sound.
    fn stream_tap(&self, index: isize) -> (u64, i64) {
        if self.looping_active() && index >= self.loop_end as isize {
            let len = (self.loop_end - self.loop_start) as isize;
            return (self.pass + 1, (self.loop_start as isize + (index - self.loop_start as isize) % len) as i64);
        }
        (self.pass, index as i64)
    }

    /// Takes in what the stream has found out: where its loop really ends, and whether it ends before its loop starts.
    /// A position already past a loop end found only now wraps now, exactly as `advance` would have wrapped it.
    fn sync_stream(&mut self) {
        let VoiceSound::Stream(src) = &self.sound else { return };
        let (wrap_at, finish) = (src.wrap_at, src.finish);
        if let Some(at) = wrap_at {
            if (at as usize) < self.loop_end && at as usize > self.loop_start {
                self.loop_end = at as usize;
            }
        }
        if let Some((pass, _)) = finish {
            if self.pass >= pass && self.looping_active() {
                self.looping = Loop::Off;
                self.loops_left = 0;
            }
        }
        if self.loop_end != usize::MAX {
            while self.looping_active() && self.pos >= self.loop_end as f64 {
                self.pos -= (self.loop_end - self.loop_start) as f64;
                self.pass += 1;
                if let Loop::Times(_) = self.looping {
                    self.loops_left -= 1;
                }
            }
        }
    }

    fn read_stream(&mut self) -> Option<(f32, f32)> {
        loop {
            self.sync_stream();
            let known = (self.loop_end, self.looping);
            let i = self.pos.floor();
            let t = (self.pos - i) as f32;
            let i = i as isize;
            // no allocation here: this runs for every frame on the audio thread
            let wanted: &[isize] = if t == 0.0 { &[0] } else { &[-1, 0, 1, 2] };
            let mut lookups = [(0u64, 0i64); 4];
            for (slot, &d) in lookups.iter_mut().zip(wanted) {
                *slot = self.stream_tap(i + d);
            }
            let lookups = &lookups[..wanted.len()];
            let VoiceSound::Stream(src) = &mut self.sound else { return None };
            src.trim(self.pass, i as i64 - 1);
            let mut taps = [(0.0f32, 0.0f32); 4];
            for (k, &(pass, frame)) in lookups.iter().enumerate() {
                match src.frame(pass, frame) {
                    Lookup::Frame(l, r) => taps[k] = (l, r),
                    Lookup::Silence => {}
                    Lookup::Wait => return None,
                }
            }
            self.sync_stream();
            if (self.loop_end, self.looping) != known {
                continue; // a loop end found while looking: look again with it
            }
            return Some(if t == 0.0 { taps[0] } else { interpolate(taps, t) });
        }
    }

    /// The voice could not be given its next frame: it holds its place.
    fn stall(&mut self) {
        if let VoiceSound::Stream(src) = &self.sound {
            src.underrun();
        }
    }

    fn sound_channels(&self) -> usize {
        match &self.sound {
            VoiceSound::Buffer(d) => d.channels,
            VoiceSound::Stream(s) => s.channels,
        }
    }

    fn advance(&mut self) {
        self.pos += self.rate;
        while self.looping_active() && self.pos >= self.loop_end as f64 {
            self.pos -= (self.loop_end - self.loop_start) as f64;
            if let Loop::Times(_) = self.looping {
                self.loops_left -= 1;
            }
            self.pass += 1;
        }
    }

    fn at_end(&self) -> bool {
        if self.looping_active() {
            return false;
        }
        match &self.sound {
            VoiceSound::Buffer(d) => self.pos >= d.frames as f64,
            VoiceSound::Stream(s) => s.total.is_some_and(|t| self.pos >= t as f64),
        }
    }

    /// The gains for (left, right) of the sound, for an output with `channels` channels.
    fn target_gains(&self, channels: usize) -> (f32, f32) {
        let v = self.volume;
        if channels == 1 {
            (v, v)
        } else if self.sound_channels() == 1 {
            let angle = (self.pan as f64 + 1.0) * PI / 4.0;
            (v * angle.cos() as f32, v * angle.sin() as f32)
        } else {
            (v * (1.0 - self.pan.max(0.0)), v * (1.0 + self.pan.min(0.0)))
        }
    }

    /// Adds this voice's next `frames` frames to `out`. Returns whether the voice has ended.
    fn render(&mut self, out: &mut [f32], channels: usize, frames: usize, ramp: usize) -> bool {
        if !self.effects.is_empty() || self.tail {
            return self.render_with_effects(out, channels, frames, ramp);
        }
        let (ta, tb) = self.target_gains(channels);
        let (ca, cb) = self.gain.unwrap_or((ta, tb));
        let mut finished = false;
        for f in 0..frames {
            if self.delay > 0 {
                self.delay -= 1;
                continue;
            }
            if self.paused {
                continue;
            }
            let Some((l, r)) = self.read() else {
                self.stall();
                continue;
            };
            if self.env != self.env_target {
                self.env = if self.env < self.env_target {
                    (self.env + self.env_step).min(self.env_target)
                } else {
                    (self.env - self.env_step).max(self.env_target)
                };
                if self.env == 0.0 && self.env_target == 0.0 {
                    if self.kill_at_zero {
                        finished = true;
                        break;
                    }
                    if self.pause_at_zero {
                        self.paused = true;
                        self.pause_at_zero = false;
                        continue;
                    }
                }
            }
            let t = if f < ramp { (f + 1) as f32 / ramp as f32 } else { 1.0 };
            let ga = ca + (ta - ca) * t;
            let gb = cb + (tb - cb) * t;
            let e = self.env;
            if channels == 1 {
                out[f] += 0.5 * (l * ga + r * gb) * e;
            } else {
                out[2 * f] += l * ga * e;
                out[2 * f + 1] += r * gb * e;
            }
            self.advance();
            if self.at_end() {
                finished = true;
                break;
            }
        }
        self.gain = Some((ta, tb));
        finished
    }
}

impl Voice {
    /// Like `render`, through the voice's effects: the sound goes through the effects, then the volume, pan and fades are
    /// applied (so a fade or a stop fades the effects too). When the sound ends, the effects carry on over silence until
    /// they have been quiet for longer than they can hold sound, or for at most `TAIL_SECONDS`, after which it fades out.
    fn render_with_effects(&mut self, out: &mut [f32], channels: usize, frames: usize, ramp: usize) -> bool {
        let (ta, tb) = self.target_gains(channels);
        let (ca, cb) = self.gain.unwrap_or((ta, tb));
        let hold = self.effects.memory() + (self.rate_hz as usize / 100).max(1);
        let limit = (TAIL_SECONDS * self.rate_hz as f64) as usize;
        let mut finished = false;
        for f in 0..frames {
            if self.delay > 0 {
                self.delay -= 1;
                continue;
            }
            if self.paused {
                continue;
            }
            let (l, r) = if self.tail {
                (0.0, 0.0)
            } else {
                match self.read() {
                    Some(v) => v,
                    None => {
                        self.stall();
                        continue;
                    }
                }
            };
            if self.env != self.env_target {
                self.env = if self.env < self.env_target {
                    (self.env + self.env_step).min(self.env_target)
                } else {
                    (self.env - self.env_step).max(self.env_target)
                };
                if self.env == 0.0 && self.env_target == 0.0 {
                    if self.kill_at_zero {
                        finished = true;
                        break;
                    }
                    if self.pause_at_zero {
                        self.paused = true;
                        self.pause_at_zero = false;
                        continue;
                    }
                }
            }
            let t = if f < ramp { (f + 1) as f32 / ramp as f32 } else { 1.0 };
            let ga = ca + (ta - ca) * t;
            let gb = cb + (tb - cb) * t;
            let mut frame = [l, r];
            if channels == 1 {
                frame[0] = 0.5 * (l + r);
            }
            self.effects.process(&mut frame[..channels]);
            let e = self.env;
            if channels == 1 {
                out[f] += frame[0] * ga * e;
            } else {
                out[2 * f] += frame[0] * ga * e;
                out[2 * f + 1] += frame[1] * gb * e;
            }
            if self.tail {
                self.tail_frames += 1;
                if frame[..channels].iter().all(|s| s.abs() < TAIL_QUIET) {
                    self.quiet += 1;
                } else {
                    self.quiet = 0;
                }
                if self.quiet > hold || self.effects.is_empty() {
                    finished = true;
                    break;
                }
                if self.tail_frames == limit && !self.kill_at_zero {
                    self.env_target = 0.0;
                    self.env_step =
                        (self.env / (RAMP_SECONDS * self.rate_hz as f64).max(1.0) as f32).max(f32::MIN_POSITIVE);
                    self.kill_at_zero = true;
                }
            } else {
                self.advance();
                if self.at_end() {
                    self.tail = true;
                }
            }
        }
        self.effects.tidy();
        self.gain = Some((ta, tb));
        finished
    }
}

/// A Catmull-Rom cubic through four frames, at `t` (0 to 1) between the second and third.
fn interpolate(taps: [(f32, f32); 4], t: f32) -> (f32, f32) {
    let [(a0, b0), (a1, b1), (a2, b2), (a3, b3)] = taps;
    let cubic = |p0: f32, p1: f32, p2: f32, p3: f32| {
        0.5 * (2.0 * p1
            + (p2 - p0) * t
            + (2.0 * p0 - 5.0 * p1 + 4.0 * p2 - p3) * t * t
            + (3.0 * p1 - p0 - 3.0 * p2 + p3) * t * t * t)
    };
    (cubic(a0, a1, a2, a3), cubic(b0, b1, b2, b3))
}

/// Adds `src` to `dst`, scaled by a gain that moves from `from` to `to` over the first `ramp` frames.
fn add_ramped(dst: &mut [f32], src: &[f32], from: f32, to: f32, channels: usize, ramp: usize) {
    if from == to {
        for (d, s) in dst.iter_mut().zip(src) {
            *d += s * to;
        }
        return;
    }
    for f in 0..dst.len() / channels {
        let t = if f < ramp { (f + 1) as f32 / ramp as f32 } else { 1.0 };
        let g = from + (to - from) * t;
        for c in 0..channels {
            dst[f * channels + c] += src[f * channels + c] * g;
        }
    }
}

/// Runs a bus's effects over its block.
fn run_chain(chain: &mut Chain, buf: &mut [f32], channels: usize) {
    if chain.is_empty() {
        return;
    }
    for frame in buf.chunks_exact_mut(channels) {
        chain.process(frame);
    }
    chain.tidy();
}

fn check_finite(what: &str, v: f64) -> Result<(), String> {
    if v.is_finite() {
        Ok(())
    } else {
        Err(format!("{what} must be a number, not {v}"))
    }
}

/// The mixer. See the module documentation.
pub struct Mixer {
    sample_rate: u32,
    channels: usize,
    max_voices: usize,
    sounds: Vec<SoundSlot>,
    total_samples: usize,
    max_total_samples: usize,
    voices: Vec<VoiceSlot>,
    free_voices: Vec<u32>,
    active: usize,
    serial: u64,
    buses: Vec<Bus>,
    scratch: Vec<Vec<f32>>,
    limiter_on: bool,
    limiter_ceiling: f32,
    limiter_release: f64,
    /// Kept in f64: in f32 the slow climb back to 1.0 stalls short of it, and the longer the release the earlier.
    limiter_gain: f64,
    events: Vec<MixerEvent>,
    frames_rendered: u64,
    next_effect: u64,
    /// The sounds unloaded, kept for [`Mixer::take_retired`] (an output's mixer only).
    retired: Option<Vec<Retired>>,
}

impl Mixer {
    /// A mixer that renders at `sample_rate` Hz into 1 (mono) or 2 (stereo) channels, with room for 64 voices.
    pub fn new(sample_rate: u32, channels: u16) -> Result<Mixer, AudioError> {
        if !(BK_AUDIO_MIN_SAMPLE_RATE..=BK_AUDIO_MAX_SAMPLE_RATE).contains(&sample_rate) {
            return Err(format!("the sample rate must be from {BK_AUDIO_MIN_SAMPLE_RATE} to {BK_AUDIO_MAX_SAMPLE_RATE} Hz, not {sample_rate}").into());
        }
        if channels != 1 && channels != 2 {
            return Err(format!("a mixer has 1 (mono) or 2 (stereo) channels, not {channels} (the most a buffer can have is {BK_AUDIO_MAX_CHANNELS})").into());
        }
        Ok(Mixer {
            sample_rate,
            channels: channels as usize,
            max_voices: 64,
            sounds: Vec::new(),
            total_samples: 0,
            max_total_samples: BK_MIXER_MAX_TOTAL_SAMPLES,
            voices: Vec::new(),
            free_voices: Vec::new(),
            active: 0,
            serial: 0,
            buses: vec![Bus {
                name: "master".to_string(),
                parent: 0,
                volume: 1.0,
                muted: false,
                last_gain: None,
                effects: Chain::default(),
            }],
            scratch: vec![Vec::new()],
            limiter_on: false,
            limiter_ceiling: 1.0,
            limiter_release: 0.1,
            limiter_gain: 1.0,
            events: Vec::new(),
            frames_rendered: 0,
            next_effect: 0,
            retired: None,
        })
    }

    /// Frames per second of the mix.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Lowers the limit on the sound a mixer holds, so a test can reach it without allocating a gigabyte.
    #[cfg(test)]
    pub(crate) fn set_total_limit(&mut self, samples: usize) {
        self.max_total_samples = samples;
    }

    /// Channels of the mix (1 or 2).
    pub fn channels(&self) -> u16 {
        self.channels as u16
    }

    /// How many frames have been rendered so far.
    pub fn frames_rendered(&self) -> u64 {
        self.frames_rendered
    }

    /// The most voices that can play at once (64 until changed).
    pub fn max_voices(&self) -> usize {
        self.max_voices
    }

    /// Sets the most voices that can play at once (1 to `BK_MIXER_MAX_VOICES`).
    pub fn set_max_voices(&mut self, n: usize) -> Result<(), AudioError> {
        if n == 0 || n > BK_MIXER_MAX_VOICES {
            return Err(format!("the number of voices must be from 1 to {BK_MIXER_MAX_VOICES}, not {n}").into());
        }
        self.max_voices = n;
        Ok(())
    }

    /// How many voices are playing (or waiting to start, or paused).
    pub fn voice_count(&self) -> usize {
        self.active
    }

    // ---- sounds

    /// Converts a sound for a mixer that renders at `sample_rate`: to that rate, and to mono or stereo (more than two channels
    /// are mixed down). This is the slow part of loading, and it needs no mixer, so it can be done on one thread while
    /// another is playing; hand the result to [`Mixer::add_prepared`].
    pub fn prepare_sound(sample_rate: u32, sound: &AudioBuffer) -> Result<PreparedSound, AudioError> {
        if sound.is_empty() {
            return Err("that sound is empty".into());
        }
        let mut b = if sound.sample_rate() != sample_rate { sound.resampled(sample_rate)? } else { sound.clone() };
        if b.channels() > 2 {
            b = b.to_channels(2)?;
        }
        Ok(PreparedSound(SoundData { channels: b.channels() as usize, frames: b.frames(), data: b.into_samples() }))
    }

    /// Loads a sound: it is converted once to the mixer's sample rate and to mono or stereo (more than two channels are
    /// mixed down), and kept, so playing it costs no conversion.
    pub fn load(&mut self, sound: &AudioBuffer) -> Result<SoundId, AudioError> {
        let prepared = Mixer::prepare_sound(self.sample_rate, sound)?;
        self.add_prepared(prepared)
    }

    pub(crate) fn too_much_sound(limit: usize) -> AudioError {
        format!("the mixer cannot hold that much sound (the limit is {limit} samples in all)").into()
    }

    /// From now on unloaded sounds wait in [`Mixer::take_retired`] instead of being freed at once.
    pub(crate) fn keep_retired(&mut self) {
        self.retired.get_or_insert_with(Vec::new);
    }

    pub(crate) fn take_retired(&mut self) -> Vec<Retired> {
        self.retired.as_mut().map(std::mem::take).unwrap_or_default()
    }

    #[cfg(test)]
    pub(crate) fn retired_count(&self) -> usize {
        self.retired.as_ref().map_or(0, Vec::len)
    }

    /// Adds a sound made by [`Mixer::prepare_sound`] (for this mixer's sample rate).
    pub fn add_prepared(&mut self, prepared: PreparedSound) -> Result<SoundId, AudioError> {
        let samples = prepared.0.data.len();
        if samples > BK_AUDIO_MAX_SAMPLES || self.total_samples + samples > self.max_total_samples {
            return Err(Mixer::too_much_sound(self.max_total_samples));
        }
        let free = self.sounds.iter().position(|s| s.data.is_none());
        if free.is_none() && self.sounds.len() >= BK_MIXER_MAX_SOUNDS {
            return Err(format!("the mixer holds at most {BK_MIXER_MAX_SOUNDS} sounds").into());
        }
        // nothing can fail from here on, so the accounting is only touched for a sound that is really added
        let data = Arc::new(prepared.0);
        self.total_samples += samples;
        match free {
            Some(i) => {
                self.sounds[i].generation = self.sounds[i].generation.wrapping_add(1);
                self.sounds[i].data = Some(data);
                Ok(SoundId { index: i as u32, generation: self.sounds[i].generation })
            }
            None => {
                self.sounds.push(SoundSlot { generation: 0, data: Some(data) });
                Ok(SoundId { index: (self.sounds.len() - 1) as u32, generation: 0 })
            }
        }
    }

    /// Frees a sound and stops every voice that is playing it. Returns whether it was loaded.
    pub fn unload(&mut self, sound: SoundId) -> bool {
        let Some(slot) = self.sounds.get_mut(sound.index as usize) else { return false };
        if slot.generation != sound.generation || slot.data.is_none() {
            return false;
        }
        let data = slot.data.take().unwrap();
        self.total_samples -= data.data.len();
        if let Some(retired) = &mut self.retired {
            retired.push(Retired(data));
        }
        let doomed: Vec<usize> = (0..self.voices.len())
            .filter(|&i| self.voices[i].voice.as_ref().is_some_and(|v| v.sound_index == sound.index))
            .collect();
        for i in doomed {
            self.end_voice(i, false);
        }
        true
    }

    fn sound(&self, id: SoundId) -> Option<&Arc<SoundData>> {
        let slot = self.sounds.get(id.index as usize)?;
        if slot.generation == id.generation {
            slot.data.as_ref()
        } else {
            None
        }
    }

    /// How long a loaded sound is, in frames of the mixer's sample rate.
    pub fn sound_frames(&self, id: SoundId) -> Option<usize> {
        self.sound(id).map(|s| s.frames)
    }

    // ---- buses

    /// Adds a bus that plays into `parent`. Names are unique, and "master" is taken.
    pub fn add_bus(&mut self, name: &str, parent: BusId) -> Result<BusId, AudioError> {
        if name.is_empty() || name.len() > 64 {
            return Err("a bus name is 1 to 64 bytes".into());
        }
        if self.buses.iter().any(|b| b.name == name) {
            return Err(format!("there is already a bus called \"{name}\"").into());
        }
        if parent.index() >= self.buses.len() {
            return Err("the parent bus does not exist".into());
        }
        if self.buses.len() >= BK_MIXER_MAX_BUSES {
            return Err(format!("a mixer has at most {BK_MIXER_MAX_BUSES} buses").into());
        }
        self.buses.push(Bus {
            name: name.to_string(),
            parent: parent.index(),
            volume: 1.0,
            muted: false,
            last_gain: None,
            effects: Chain::default(),
        });
        self.scratch.push(Vec::new());
        Ok(BusId((self.buses.len() - 1) as u32))
    }

    /// The bus with this name ("master" is the master).
    pub fn bus_by_name(&self, name: &str) -> Option<BusId> {
        self.buses.iter().position(|b| b.name == name).map(|i| BusId(i as u32))
    }

    /// How many buses there are, the master bus included.
    pub fn bus_count(&self) -> usize {
        self.buses.len()
    }

    /// The bus at this position in the mixer's list (0 is the master).
    pub fn bus_id(&self, index: usize) -> Option<BusId> {
        (index < self.buses.len()).then_some(BusId(index as u32))
    }

    /// A bus's name.
    pub fn bus_name(&self, bus: BusId) -> Option<&str> {
        self.buses.get(bus.index()).map(|b| b.name.as_str())
    }

    /// The bus a bus plays into (the master's parent is itself).
    pub fn bus_parent(&self, bus: BusId) -> Option<BusId> {
        self.buses.get(bus.index()).map(|b| BusId(b.parent as u32))
    }

    /// A bus's volume.
    pub fn bus_volume(&self, bus: BusId) -> Option<f32> {
        self.buses.get(bus.index()).map(|b| b.volume)
    }

    /// Is the bus muted?
    pub fn bus_muted(&self, bus: BusId) -> Option<bool> {
        self.buses.get(bus.index()).map(|b| b.muted)
    }

    /// Sets a bus's volume (0.0 to 16.0; it ramps over a few milliseconds).
    pub fn set_bus_volume(&mut self, bus: BusId, volume: f32) -> Result<(), AudioError> {
        check_finite("the volume", volume as f64)?;
        let b = self.buses.get_mut(bus.index()).ok_or("that bus does not exist")?;
        b.volume = volume.clamp(0.0, BK_MIXER_MAX_VOLUME);
        Ok(())
    }

    /// Mutes or unmutes a bus.
    pub fn set_bus_muted(&mut self, bus: BusId, muted: bool) -> Result<(), AudioError> {
        self.buses.get_mut(bus.index()).ok_or("that bus does not exist")?.muted = muted;
        Ok(())
    }

    /// The volume of everything: the master bus's volume.
    pub fn set_master_volume(&mut self, volume: f32) -> Result<(), AudioError> {
        self.set_bus_volume(BusId::MASTER, volume)
    }

    /// Turns the limiter on or off. When on, the output never goes above `ceiling` (0.01 to 1.0): a peak is brought down at
    /// once, and the level comes back up over `release_secs` (0.001 to 10). Below the ceiling the sound is not touched.
    pub fn set_limiter(&mut self, on: bool, ceiling: f32, release_secs: f64) -> Result<(), AudioError> {
        if !(0.01..=1.0).contains(&ceiling) || !ceiling.is_finite() {
            return Err(format!("the limiter ceiling must be from 0.01 to 1.0, not {ceiling}").into());
        }
        if !(0.001..=10.0).contains(&release_secs) {
            return Err(format!("the limiter release must be from 0.001 to 10 seconds, not {release_secs}").into());
        }
        self.limiter_on = on;
        self.limiter_ceiling = ceiling;
        self.limiter_release = release_secs;
        Ok(())
    }

    // ---- voices

    fn voice_mut(&mut self, id: VoiceId) -> Option<&mut Voice> {
        let slot = self.voices.get_mut(id.index as usize)?;
        if slot.generation == id.generation {
            slot.voice.as_mut()
        } else {
            None
        }
    }

    fn push_event(&mut self, e: MixerEvent) {
        if self.events.len() >= MAX_EVENTS {
            self.events.remove(0);
        }
        self.events.push(e);
    }

    fn end_voice(&mut self, index: usize, stolen: bool) {
        let slot = &mut self.voices[index];
        if slot.voice.take().is_some() {
            let id = VoiceId { index: index as u32, generation: slot.generation };
            slot.generation = slot.generation.wrapping_add(1);
            self.free_voices.push(index as u32);
            self.active -= 1;
            self.push_event(if stolen { MixerEvent::Stolen(id) } else { MixerEvent::Finished(id) });
        }
    }

    /// Starts playing a sound. Returns the voice, or an error: the sound is not loaded, an option is not valid, or every
    /// voice is busy with something of higher priority.
    pub fn play(&mut self, sound: SoundId, options: &PlayOptions) -> Result<VoiceId, AudioError> {
        let data = self.sound(sound).ok_or("that sound is not loaded")?.clone();
        let frames = data.frames;
        self.start_voice(VoiceSound::Buffer(data), sound.index, Some(frames), options).map_err(AudioError::from)
    }

    /// The checks every voice's options get; `frames` is the sound's length when it is known.
    fn check_options(options: &PlayOptions, frames: Option<usize>) -> Result<(), String> {
        check_finite("the volume", options.volume as f64)?;
        check_finite("the pan", options.pan as f64)?;
        check_finite("the pitch", options.pitch)?;
        if let Some(frames) = frames {
            if options.start_frame >= frames {
                return Err(format!(
                    "the start is at frame {} but the sound has only {} frames",
                    options.start_frame, frames
                ));
            }
        }
        if options.looping != Loop::Off {
            let loop_end = options.loop_end.or(frames).unwrap_or(usize::MAX);
            if options.loop_start >= loop_end || frames.is_some_and(|f| loop_end > f) {
                return Err(match frames {
                    Some(f) => format!(
                        "the loop must be a region inside the sound: {} to {} of {} frames",
                        options.loop_start, loop_end, f
                    ),
                    None => format!("the loop must be a region of the sound: {} to {}", options.loop_start, loop_end),
                });
            }
        }
        if options.looping == Loop::Times(0) {
            return Err("a sound cannot play zero times".to_string());
        }
        Ok(())
    }

    fn start_voice(
        &mut self,
        sound: VoiceSound,
        sound_index: u32,
        frames: Option<usize>,
        options: &PlayOptions,
    ) -> Result<VoiceId, String> {
        Self::check_options(options, frames)?;
        if options.bus.index() >= self.buses.len() {
            return Err("that bus does not exist".to_string());
        }
        // a stream's loop with no end given ends where the sound does, which is found when it is read
        let loop_end = options.loop_end.or(frames).unwrap_or(usize::MAX);
        // all voices busy: take the least important one, if there is one less important than this
        if self.active >= self.max_voices {
            let victim = (0..self.voices.len())
                .filter_map(|i| self.voices[i].voice.as_ref().map(|v| (v.priority, v.serial, i)))
                .min()
                .ok_or("no voices")?;
            if victim.0 > options.priority {
                return Err("every voice is busy with something more important".to_string());
            }
            self.end_voice(victim.2, true);
        }
        let rate = options.pitch.clamp(BK_MIXER_MIN_PITCH, BK_MIXER_MAX_PITCH);
        let (env, step) =
            if options.fade_in_frames > 0 { (0.0, 1.0 / options.fade_in_frames as f32) } else { (1.0, 0.0) };
        self.serial += 1;
        let voice = Voice {
            sound,
            pass: 0,
            sound_index,
            pos: options.start_frame as f64,
            rate,
            volume: options.volume.clamp(0.0, BK_MIXER_MAX_VOLUME),
            pan: options.pan.clamp(-1.0, 1.0),
            looping: options.looping,
            loops_left: match options.looping {
                Loop::Times(n) => n - 1,
                _ => 0,
            },
            loop_start: options.loop_start,
            loop_end,
            bus: options.bus.index(),
            priority: options.priority,
            serial: self.serial,
            delay: options.delay_frames,
            env,
            env_target: 1.0,
            env_step: step,
            kill_at_zero: false,
            pause_at_zero: false,
            paused: false,
            gain: None,
            effects: Chain::default(),
            tail: false,
            quiet: 0,
            tail_frames: 0,
            rate_hz: self.sample_rate,
        };
        let index = match self.free_voices.pop() {
            Some(i) => i as usize,
            None => {
                self.voices.push(VoiceSlot { generation: 0, voice: None });
                self.voices.len() - 1
            }
        };
        self.voices[index].voice = Some(voice);
        self.active += 1;
        Ok(VoiceId { index: index as u32, generation: self.voices[index].generation })
    }

    // ---- streams

    /// Makes a stream ready to play on a mixer that renders at `sample_rate`: checks the options, fills the stream's
    /// ring and (for [`StreamReading::Thread`](super::stream::StreamReading::Thread)) starts its reader. This is the slow part, and it needs no mixer, so it
    /// can be done while another thread is playing; hand the result to [`Mixer::add_prepared_stream`].
    pub fn prepare_stream(
        sample_rate: u32,
        stream: StreamDecoder,
        options: &PlayOptions,
        stream_options: &StreamOptions,
    ) -> Result<PreparedStream, AudioError> {
        Self::check_stream(sample_rate, &stream, options, stream_options)?;
        stream::prepare(stream, sample_rate, options, stream_options).map_err(AudioError::from)
    }

    /// The checks [`Mixer::prepare_stream`] makes before it takes the stream, so a caller can keep the stream when they
    /// fail.
    pub(crate) fn check_stream(
        sample_rate: u32,
        stream: &StreamDecoder,
        options: &PlayOptions,
        stream_options: &StreamOptions,
    ) -> Result<(), String> {
        if !(BK_AUDIO_MIN_SAMPLE_RATE..=BK_AUDIO_MAX_SAMPLE_RATE).contains(&sample_rate) {
            return Err(format!("a mixer cannot run at {sample_rate} Hz"));
        }
        let secs = stream_options.buffer_seconds;
        if !secs.is_finite() || !(0.05..=30.0).contains(&secs) {
            return Err(format!("the stream buffer must be 0.05 to 30 seconds, not {secs}"));
        }
        let frames = stream.frames().map(|f| {
            if stream.sample_rate() == sample_rate {
                f
            } else {
                ((f as u128 * sample_rate as u128 + stream.sample_rate() as u128 / 2) / stream.sample_rate() as u128)
                    as u64
            }
        });
        Self::check_options(options, frames.map(|f| f.min(usize::MAX as u64) as usize))
    }

    /// Plays a stream made by [`Mixer::prepare_stream`] (for this mixer's sample rate). Returns the voice and the
    /// stream's handle.
    pub fn add_prepared_stream(&mut self, prepared: PreparedStream) -> Result<(VoiceId, StreamHandle), AudioError> {
        if prepared.sample_rate != self.sample_rate {
            return Err(format!(
                "that stream was prepared for {} Hz, but this mixer runs at {} Hz",
                prepared.sample_rate, self.sample_rate
            )
            .into());
        }
        let frames = prepared.total.map(|f| f.min(usize::MAX as u64) as usize);
        let handle = prepared.handle.clone();
        let options = prepared.options;
        let voice = self.start_voice(VoiceSound::Stream(Box::new(prepared.source)), u32::MAX, frames, &options)?;
        Ok((voice, handle))
    }

    /// Plays a file as it is read: see [`stream`]. The voice is like any other (stop, pause, volume, pan, pitch,
    /// effects, buses, [`Mixer::seek`]); the handle reports how the reading is going.
    ///
    /// This reads the start of the stream before it returns. When the mixer is playing on another thread (an
    /// [`AudioOutput`](super::output::AudioOutput)), use [`AudioOutput::play_stream`](super::output::AudioOutput::play_stream),
    /// which does that part without holding the mixer.
    pub fn play_stream(
        &mut self,
        stream: StreamDecoder,
        options: &PlayOptions,
        stream_options: &StreamOptions,
    ) -> Result<(VoiceId, StreamHandle), AudioError> {
        if options.bus.index() >= self.buses.len() {
            return Err("that bus does not exist".into());
        }
        let prepared = Mixer::prepare_stream(self.sample_rate, stream, options, stream_options)?;
        self.add_prepared_stream(prepared)
    }

    /// Moves a voice to frame `frame` of its sound (a stream starts reading again from there; until it has, the voice
    /// waits). Returns whether the voice was there.
    pub fn seek(&mut self, voice: VoiceId, frame: usize) -> Result<bool, AudioError> {
        let Some(v) = self.voice_mut(voice) else { return Ok(false) };
        match &v.sound {
            VoiceSound::Buffer(d) if frame >= d.frames => {
                return Err(format!("frame {frame} is past the end of the sound ({} frames)", d.frames).into());
            }
            VoiceSound::Stream(s) if s.total.is_some_and(|t| frame as u64 >= t) => {
                return Err(
                    format!("frame {frame} is past the end of the stream ({} frames)", s.total.unwrap_or(0)).into()
                );
            }
            _ => {}
        }
        v.pos = frame as f64;
        v.pass = 0;
        v.tail = false;
        v.quiet = 0;
        v.tail_frames = 0;
        let loops_left = match v.looping {
            Loop::Off => Some(0),
            Loop::Forever => None,
            Loop::Times(_) => Some(v.loops_left),
        };
        if let VoiceSound::Stream(s) = &mut v.sound {
            s.seek(frame as u64, loops_left);
        }
        Ok(true)
    }

    /// Whether this voice is still there (playing, waiting to start, or paused).
    pub fn is_playing(&self, voice: VoiceId) -> bool {
        self.voices.get(voice.index as usize).is_some_and(|s| s.generation == voice.generation && s.voice.is_some())
    }

    /// Where a voice is in its sound, in frames.
    pub fn position(&self, voice: VoiceId) -> Option<f64> {
        let s = self.voices.get(voice.index as usize)?;
        if s.generation == voice.generation {
            s.voice.as_ref().map(|v| v.pos)
        } else {
            None
        }
    }

    /// Stops a voice, fading it out over `fade_frames` (0 stops it at once). Returns whether the voice was still there.
    pub fn stop(&mut self, voice: VoiceId, fade_frames: usize) -> bool {
        if !self.is_playing(voice) {
            return false;
        }
        // a voice with nothing to fade (not started yet, or paused and so silent) just ends
        let silent = self.voice_mut(voice).is_some_and(|v| v.delay > 0 || v.env <= 0.0);
        if fade_frames == 0 || silent {
            self.end_voice(voice.index as usize, false);
        } else if let Some(v) = self.voice_mut(voice) {
            v.env_target = 0.0;
            v.env_step = (v.env / fade_frames as f32).max(f32::MIN_POSITIVE);
            v.kill_at_zero = true;
            v.paused = false;
            v.pause_at_zero = false;
            v.delay = 0;
        }
        true
    }

    /// Stops every voice, fading them out over `fade_frames`.
    pub fn stop_all(&mut self, fade_frames: usize) {
        let ids: Vec<VoiceId> = (0..self.voices.len())
            .filter(|&i| self.voices[i].voice.is_some())
            .map(|i| VoiceId { index: i as u32, generation: self.voices[i].generation })
            .collect();
        for id in ids {
            self.stop(id, fade_frames);
        }
    }

    fn ramp_frames(&self) -> usize {
        ((RAMP_SECONDS * self.sample_rate as f64) as usize).max(1)
    }

    /// Pauses a voice (a short fade, then it holds its place). Returns whether the voice was still there.
    pub fn pause(&mut self, voice: VoiceId) -> bool {
        let ramp = self.ramp_frames() as f32;
        match self.voice_mut(voice) {
            Some(v) if !v.kill_at_zero => {
                v.env_target = 0.0;
                v.env_step = (v.env / ramp).max(f32::MIN_POSITIVE);
                v.pause_at_zero = true;
                true
            }
            Some(_) => true,
            None => false,
        }
    }

    /// Carries on a paused voice (a short fade up).
    pub fn resume(&mut self, voice: VoiceId) -> bool {
        let ramp = self.ramp_frames() as f32;
        match self.voice_mut(voice) {
            Some(v) if !v.kill_at_zero => {
                v.paused = false;
                v.pause_at_zero = false;
                v.env_target = 1.0;
                v.env_step = ((1.0 - v.env) / ramp).max(f32::MIN_POSITIVE);
                true
            }
            Some(_) => true,
            None => false,
        }
    }

    /// Changes a voice's volume (0.0 to 16.0; it ramps over a few milliseconds).
    pub fn set_volume(&mut self, voice: VoiceId, volume: f32) -> Result<bool, AudioError> {
        check_finite("the volume", volume as f64)?;
        Ok(self.voice_mut(voice).map(|v| v.volume = volume.clamp(0.0, BK_MIXER_MAX_VOLUME)).is_some())
    }

    /// Changes a voice's pan (-1.0 to 1.0).
    pub fn set_pan(&mut self, voice: VoiceId, pan: f32) -> Result<bool, AudioError> {
        check_finite("the pan", pan as f64)?;
        Ok(self.voice_mut(voice).map(|v| v.pan = pan.clamp(-1.0, 1.0)).is_some())
    }

    /// Changes a voice's playback speed (1/16 to 16).
    pub fn set_pitch(&mut self, voice: VoiceId, pitch: f64) -> Result<bool, AudioError> {
        check_finite("the pitch", pitch)?;
        Ok(self.voice_mut(voice).map(|v| v.rate = pitch.clamp(BK_MIXER_MIN_PITCH, BK_MIXER_MAX_PITCH)).is_some())
    }

    /// What has happened to voices since the last call (the oldest are dropped if more than 4096 pile up).
    pub fn take_events(&mut self) -> Vec<MixerEvent> {
        std::mem::take(&mut self.events)
    }

    // ---- effects

    fn chain_mut(&mut self, target: EffectTarget) -> Option<(&mut Chain, bool)> {
        match target {
            EffectTarget::Bus(b) => self.buses.get_mut(b.index()).map(|b| {
                let started = b.last_gain.is_some();
                (&mut b.effects, started)
            }),
            EffectTarget::Voice(v) => self.voice_mut(v).map(|v| {
                let started = v.gain.is_some();
                (&mut v.effects, started)
            }),
        }
    }

    fn find_effect(&mut self, id: EffectId) -> Option<(&mut Chain, usize)> {
        let buses = self.buses.iter_mut().map(|b| &mut b.effects);
        let voices = self.voices.iter_mut().filter_map(|s| s.voice.as_mut()).map(|v| &mut v.effects);
        for chain in buses.chain(voices) {
            if let Some(i) = chain.slots.iter().position(|s| s.id == id && !s.removing) {
                return Some((chain, i));
            }
        }
        None
    }

    fn find_effect_ref(&self, id: EffectId) -> Option<&effects::Slot> {
        let buses = self.buses.iter().map(|b| &b.effects);
        let voices = self.voices.iter().filter_map(|s| s.voice.as_ref()).map(|v| &v.effects);
        buses.chain(voices).flat_map(|c| c.slots.iter()).find(|s| s.id == id && !s.removing)
    }

    /// Adds an effect at the end of a voice's or a bus's effects. On something already playing it fades in.
    ///
    /// The sound of a voice goes through its effects before its volume, pan and fades; when the sound ends, the voice
    /// stays (it is still playing) while its effects ring out, until they are quiet or for at most 30 seconds. A bus's
    /// effects work on everything that plays into it, before the bus's volume (and, on the master, before the limiter).
    pub fn add_effect(&mut self, target: EffectTarget, effect: impl Into<Effect>) -> Result<EffectId, AudioError> {
        self.insert_effect(target, usize::MAX, effect)
    }

    /// Like [`add_effect`](Self::add_effect), at a position in the effects (0 is the first; past the end is the end).
    pub fn insert_effect(
        &mut self,
        target: EffectTarget,
        index: usize,
        effect: impl Into<Effect>,
    ) -> Result<EffectId, AudioError> {
        let effect = effects::checked(&effect.into(), self.sample_rate)?;
        let id = EffectId(self.next_effect);
        let rate = self.sample_rate;
        let (chain, started) = self.chain_mut(target).ok_or(match target {
            EffectTarget::Bus(_) => "that bus does not exist",
            EffectTarget::Voice(_) => "that voice is not playing",
        })?;
        if chain.slots.len() >= BK_EFFECT_MAX_PER_TARGET {
            return Err(format!("a voice or bus has at most {BK_EFFECT_MAX_PER_TARGET} effects").into());
        }
        let index = index.min(chain.slots.len());
        chain.insert(index, id, effect, rate, started);
        self.next_effect += 1;
        Ok(id)
    }

    /// Changes an effect's settings (they glide to the new values). The effect must stay the same kind (a filter can
    /// change its `FilterKind`). Returns whether the effect was still there.
    pub fn set_effect(&mut self, id: EffectId, effect: impl Into<Effect>) -> Result<bool, AudioError> {
        let effect = effects::checked(&effect.into(), self.sample_rate)?;
        let rate = self.sample_rate;
        let Some((chain, i)) = self.find_effect(id) else {
            return Ok(false);
        };
        let slot = &mut chain.slots[i];
        if std::mem::discriminant(&slot.settings) != std::mem::discriminant(&effect) {
            return Err(format!("that effect is a {}, not a {}", slot.settings.name(), effect.name()).into());
        }
        Chain::set(slot, effect, rate);
        Ok(true)
    }

    /// An effect's settings (as clamped when they were set).
    pub fn effect(&self, id: EffectId) -> Option<Effect> {
        self.find_effect_ref(id).map(|s| s.settings.clone())
    }

    /// Bypasses an effect (it crossfades to the dry sound and stops working) or brings it back (from silence, as if new).
    /// Returns whether the effect was still there.
    pub fn set_effect_bypassed(&mut self, id: EffectId, bypassed: bool) -> bool {
        let rate = self.sample_rate;
        match self.find_effect(id) {
            Some((chain, i)) => {
                Chain::set_bypassed(&mut chain.slots[i], bypassed, rate);
                true
            }
            None => false,
        }
    }

    /// Is the effect bypassed (passing its input through)?
    pub fn effect_bypassed(&self, id: EffectId) -> Option<bool> {
        self.find_effect_ref(id).map(|s| s.bypassed)
    }

    /// Takes an effect out, fading it out first. Returns whether it was there.
    pub fn remove_effect(&mut self, id: EffectId) -> bool {
        let rate = self.sample_rate;
        match self.find_effect(id) {
            Some((chain, i)) => {
                chain.remove(i, false, rate);
                true
            }
            None => false,
        }
    }

    /// The effects on a voice or a bus, in order (empty if there is no such voice or bus).
    pub fn effects(&self, target: EffectTarget) -> Vec<EffectId> {
        let chain = match target {
            EffectTarget::Bus(b) => self.buses.get(b.index()).map(|b| &b.effects),
            EffectTarget::Voice(v) => self
                .voices
                .get(v.index as usize)
                .filter(|s| s.generation == v.generation)
                .and_then(|s| s.voice.as_ref())
                .map(|v| &v.effects),
        };
        chain.map(|c| c.slots.iter().filter(|s| !s.removing).map(|s| s.id).collect()).unwrap_or_default()
    }

    // ---- rendering

    /// Renders the next `frames` frames.
    pub fn render(&mut self, frames: usize) -> Result<AudioBuffer, AudioError> {
        match frames.checked_mul(self.channels) {
            Some(n) if n <= BK_AUDIO_MAX_SAMPLES => {}
            _ => return Err(format!("that is too much audio to render at once ({frames} frames)").into()),
        }
        let mut out = vec![0.0f32; frames * self.channels];
        self.render_into(&mut out);
        AudioBuffer::from_samples(self.sample_rate, self.channels as u16, out)
    }

    /// Renders into `out`, which holds whole frames (a length that is not a multiple of the channel count leaves its last
    /// few samples silent).
    pub fn render_into(&mut self, out: &mut [f32]) {
        let ch = self.channels;
        let frames = out.len() / ch;
        out.fill(0.0);
        if frames == 0 {
            return;
        }
        for buf in self.scratch.iter_mut() {
            buf.clear();
            buf.resize(frames * ch, 0.0);
        }
        let ramp = self.ramp_frames().min(frames);
        let mut finished = Vec::new();
        for (i, slot) in self.voices.iter_mut().enumerate() {
            if let Some(v) = slot.voice.as_mut() {
                if v.render(&mut self.scratch[v.bus], ch, frames, ramp) {
                    finished.push(i);
                }
            }
        }
        for i in finished {
            self.end_voice(i, false);
        }
        // buses play into their parents, children first (a parent always has a lower number than its children)
        for b in (1..self.buses.len()).rev() {
            run_chain(&mut self.buses[b].effects, &mut self.scratch[b], ch);
            let (head, tail) = self.scratch.split_at_mut(b);
            let target = if self.buses[b].muted { 0.0 } else { self.buses[b].volume };
            let from = self.buses[b].last_gain.unwrap_or(target);
            add_ramped(&mut head[self.buses[b].parent], &tail[0], from, target, ch, ramp);
            self.buses[b].last_gain = Some(target);
        }
        run_chain(&mut self.buses[0].effects, &mut self.scratch[0], ch);
        let master_target = if self.buses[0].muted { 0.0 } else { self.buses[0].volume };
        let n = frames * ch;
        let from = self.buses[0].last_gain.unwrap_or(master_target);
        add_ramped(&mut out[..n], &self.scratch[0][..n], from, master_target, ch, ramp);
        self.buses[0].last_gain = Some(master_target);
        if self.limiter_on {
            let coefficient = 1.0 - (-1.0 / (self.limiter_release * self.sample_rate as f64)).exp();
            for f in 0..frames {
                let frame = &mut out[f * ch..(f + 1) * ch];
                let peak = frame.iter().fold(0.0f32, |m, s| m.max(s.abs()));
                let wanted = if peak > self.limiter_ceiling { (self.limiter_ceiling / peak) as f64 } else { 1.0 };
                if wanted < self.limiter_gain {
                    self.limiter_gain = wanted;
                } else {
                    self.limiter_gain += (wanted - self.limiter_gain) * coefficient;
                }
                for s in frame.iter_mut() {
                    *s = ((*s as f64 * self.limiter_gain) as f32).clamp(-self.limiter_ceiling, self.limiter_ceiling);
                }
            }
        }
        for s in out.iter_mut() {
            if !s.is_finite() {
                *s = 0.0;
            }
        }
        self.frames_rendered += frames as u64;
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::analysis::dominant_frequency;
    use crate::audio::synth::{tone, Waveform};

    fn mono(samples: Vec<f32>) -> AudioBuffer {
        AudioBuffer::from_samples(44100, 1, samples).unwrap()
    }
    fn dc(frames: usize, v: f32) -> AudioBuffer {
        mono(vec![v; frames])
    }
    /// 0.001, 0.002, ...: every frame different, so copies can be checked exactly.
    fn counting(n: usize) -> AudioBuffer {
        mono((0..n).map(|i| (i + 1) as f32 / 1000.0).collect())
    }
    fn stereo_dc(frames: usize, l: f32, r: f32) -> AudioBuffer {
        AudioBuffer::from_samples(44100, 2, (0..frames).flat_map(|_| [l, r]).collect()).unwrap()
    }
    fn mixer(channels: u16) -> Mixer {
        Mixer::new(44100, channels).unwrap()
    }
    fn render(m: &mut Mixer, frames: usize) -> Vec<f32> {
        m.render(frames).unwrap().into_samples()
    }
    fn near(a: f32, b: f32, tol: f32) -> bool {
        (a - b).abs() <= tol
    }

    #[test]
    fn a_sound_plays_exactly_once_at_unit_settings() {
        let mut m = mixer(1);
        let s = counting(500);
        let id = m.load(&s).unwrap();
        let v = m.play(id, &PlayOptions::default()).unwrap();
        let out = render(&mut m, 700);
        assert_eq!(&out[..500], s.samples(), "a bit-exact copy");
        assert!(out[500..].iter().all(|&x| x == 0.0));
        assert!(!m.is_playing(v));
        assert_eq!(m.take_events(), vec![MixerEvent::Finished(v)]);
        assert_eq!((m.voice_count(), m.frames_rendered()), (0, 700));
    }

    #[test]
    fn a_voice_ends_on_exactly_the_frame_its_sound_ends() {
        let mut m = mixer(1);
        let id = m.load(&counting(500)).unwrap();
        let v = m.play(id, &PlayOptions::default()).unwrap();
        render(&mut m, 499);
        assert!(m.is_playing(v), "one frame to go");
        render(&mut m, 1);
        assert!(!m.is_playing(v), "that was the last frame");
        let v = m.play(id, &PlayOptions { looping: Loop::Times(2), ..PlayOptions::default() }).unwrap();
        render(&mut m, 999);
        assert!(m.is_playing(v));
        render(&mut m, 1);
        assert!(!m.is_playing(v));
    }

    #[test]
    fn a_loop_at_a_fractional_speed_keeps_its_phase_across_the_loop_point() {
        // a rising ramp is reproduced exactly by the interpolation, so what comes out can be predicted
        let mut m = mixer(1);
        let id = m.load(&counting(100)).unwrap();
        m.play(id, &PlayOptions { looping: Loop::Forever, pitch: 1.5, ..PlayOptions::default() }).unwrap();
        let out = render(&mut m, 400);
        let mut checked = 0;
        for (n, &x) in out.iter().enumerate() {
            let at = (1.5 * n as f64) % 100.0;
            if (5.0..95.0).contains(&at) {
                assert!((x as f64 - (at + 1.0) / 1000.0).abs() < 1e-6, "frame {n}: position {at}, got {x}");
                checked += 1;
            }
        }
        assert!(checked > 300, "{checked}");
    }

    #[test]
    fn the_master_can_be_muted_and_unmuted() {
        let mut m = mixer(1);
        let id = m.load(&dc(100_000, 0.5)).unwrap();
        m.play(id, &PlayOptions::default()).unwrap();
        render(&mut m, 500);
        m.set_bus_muted(BusId::MASTER, true).unwrap();
        let out = render(&mut m, 500);
        assert!(out[0] > 0.45 && out[250..].iter().all(|&x| x == 0.0), "a smooth fall to silence");
        m.set_bus_muted(BusId::MASTER, false).unwrap();
        render(&mut m, 500);
        assert!(render(&mut m, 10).iter().all(|&x| x == 0.5));
    }

    #[test]
    fn the_limiter_takes_hold_at_once_and_lets_go_slowly() {
        // one loud frame, then quiet sound: the frame after the loud one is already turned down, and recovers over the release
        let mut m = mixer(1);
        m.set_limiter(true, 1.0, 0.05).unwrap();
        let loud = m.load(&dc(1, 0.9)).unwrap();
        let quiet = m.load(&dc(100_000, 0.5)).unwrap();
        for _ in 0..2 {
            m.play(loud, &PlayOptions::default()).unwrap();
        }
        m.play(quiet, &PlayOptions { delay_frames: 1, ..PlayOptions::default() }).unwrap();
        let out = render(&mut m, 20000);
        assert!(out[0] == 1.0, "the loud frame is held to the ceiling");
        assert!((out[1] - 0.5 / 1.8).abs() < 0.005, "turned down by the amount the peak needed: {}", out[1]);
        assert!(
            out[1] < out[100] && out[100] < out[2000] && (out[19999] - 0.5).abs() < 1e-3,
            "and it comes back gradually"
        );
    }

    #[test]
    fn a_mono_sound_is_panned_with_constant_power() {
        for pan in [-1.0f32, -0.7, -0.25, 0.0, 0.3, 0.8, 1.0] {
            let mut m = mixer(2);
            let id = m.load(&dc(500, 0.5)).unwrap();
            m.play(id, &PlayOptions { pan, volume: 0.8, ..PlayOptions::default() }).unwrap();
            let out = render(&mut m, 100);
            let (l, r) = (out[100], out[101]);
            assert!(near(l * l + r * r, 0.4 * 0.4, 1e-6), "pan {pan}: the power is not kept ({l}, {r})");
        }
        let mut m = mixer(2);
        let id = m.load(&dc(500, 0.5)).unwrap();
        m.play(id, &PlayOptions { pan: -1.0, ..PlayOptions::default() }).unwrap();
        let out = render(&mut m, 10);
        assert_eq!((out[4], out[5]), (0.5, 0.0), "hard left is all in the left channel");
        let mut m = mixer(2);
        let id = m.load(&dc(500, 0.5)).unwrap();
        m.play(id, &PlayOptions::default()).unwrap();
        let out = render(&mut m, 10);
        assert!(
            near(out[4], 0.5 * std::f32::consts::FRAC_1_SQRT_2, 1e-6) && out[4] == out[5],
            "centred: 3 dB down in each side"
        );
    }

    #[test]
    fn a_stereo_sound_is_balanced_not_panned() {
        let cases = [(0.0, 0.4, 0.2), (1.0, 0.0, 0.2), (-1.0, 0.4, 0.0), (0.5, 0.2, 0.2), (-0.5, 0.4, 0.1)];
        for (pan, l, r) in cases {
            let mut m = mixer(2);
            let id = m.load(&stereo_dc(500, 0.4, 0.2)).unwrap();
            m.play(id, &PlayOptions { pan, ..PlayOptions::default() }).unwrap();
            let out = render(&mut m, 10);
            assert!(near(out[6], l, 1e-6) && near(out[7], r, 1e-6), "pan {pan}: {:?}", &out[6..8]);
        }
    }

    #[test]
    fn a_mono_mixer_mixes_a_stereo_sound_down() {
        let mut m = mixer(1);
        let id = m.load(&stereo_dc(100, 0.4, 0.2)).unwrap();
        m.play(id, &PlayOptions { pan: 1.0, ..PlayOptions::default() }).unwrap();
        assert!(near(render(&mut m, 10)[5], 0.3, 1e-6), "there is no pan on a mono mixer");
    }

    #[test]
    fn volume_scales_and_is_clamped_and_bad_numbers_are_refused() {
        let mut m = mixer(1);
        let id = m.load(&dc(1000, 0.5)).unwrap();
        m.play(id, &PlayOptions { volume: 0.25, ..PlayOptions::default() }).unwrap();
        m.play(id, &PlayOptions { volume: 100.0, ..PlayOptions::default() }).unwrap();
        assert!(near(render(&mut m, 10)[5], 0.125 + 8.0, 1e-5), "a volume above 16 counts as 16");
        for bad in [f32::NAN, f32::INFINITY] {
            assert!(m.play(id, &PlayOptions { volume: bad, ..PlayOptions::default() }).is_err());
            assert!(m.play(id, &PlayOptions { pan: bad, ..PlayOptions::default() }).is_err());
            assert!(m.set_bus_volume(BusId::MASTER, bad).is_err());
        }
        assert!(m.play(id, &PlayOptions { pitch: f64::NAN, ..PlayOptions::default() }).is_err());
    }

    #[test]
    fn pitch_changes_the_pitch_and_the_length() {
        let sine = tone(Waveform::Sine, 1000.0, 1.0, 44100, 0.5).unwrap();
        for (pitch, hz, frames) in
            [(2.0, 2000.0, 22050usize), (0.5, 500.0, 88200), (1.0, 1000.0, 44100), (1.5, 1500.0, 29400)]
        {
            let mut m = mixer(1);
            let id = m.load(&sine).unwrap();
            let v = m.play(id, &PlayOptions { pitch, ..PlayOptions::default() }).unwrap();
            let heard = dominant_frequency(&m.render(20000).unwrap()).unwrap();
            assert!((heard - hz).abs() < 3.0, "pitch {pitch}: heard {heard}, wanted {hz}");
            render(&mut m, frames - 20000 - 100);
            assert!(m.is_playing(v), "pitch {pitch} ended too soon");
            render(&mut m, 200);
            assert!(!m.is_playing(v), "pitch {pitch} lasted too long");
        }
    }

    #[test]
    fn interpolating_between_samples_is_accurate() {
        let wave: Vec<f32> = (0..44100).map(|n| 0.5 * (2.0 * PI * 1000.0 * n as f64 / 44100.0).sin() as f32).collect();
        let mut m = mixer(1);
        let id = m.load(&mono(wave)).unwrap();
        m.play(id, &PlayOptions { pitch: 1.5, ..PlayOptions::default() }).unwrap();
        let out = render(&mut m, 20000);
        let worst = out
            .iter()
            .enumerate()
            .map(|(n, &x)| (x as f64 - 0.5 * (2.0 * PI * 1500.0 * n as f64 / 44100.0).sin()).abs())
            .fold(0.0, f64::max);
        assert!(worst < 3e-3, "the worst error is {worst}");
    }

    #[test]
    fn sounds_loop_forever_a_number_of_times_or_in_a_region() {
        let s = counting(100);
        let mut m = mixer(1);
        let id = m.load(&s).unwrap();
        let v = m.play(id, &PlayOptions { looping: Loop::Forever, ..PlayOptions::default() }).unwrap();
        let out = render(&mut m, 350);
        assert!((0..350).all(|i| out[i] == s.samples()[i % 100]), "a seamless repeat");
        assert!(m.is_playing(v));
        m.stop(v, 0);
        let v = m.play(id, &PlayOptions { looping: Loop::Times(3), ..PlayOptions::default() }).unwrap();
        let out = render(&mut m, 400);
        assert!((0..300).all(|i| out[i] == s.samples()[i % 100]));
        assert!(out[300..].iter().all(|&x| x == 0.0) && !m.is_playing(v), "three times, then it ends");
        let v = m.play(id, &PlayOptions { looping: Loop::Times(1), ..PlayOptions::default() }).unwrap();
        render(&mut m, 101);
        assert!(!m.is_playing(v), "Times(1) is once");
        m.play(
            id,
            &PlayOptions { looping: Loop::Forever, loop_start: 40, loop_end: Some(60), ..PlayOptions::default() },
        )
        .unwrap();
        let out = render(&mut m, 200);
        assert_eq!(&out[..60], &s.samples()[..60]);
        assert!((0..140).all(|k| out[60 + k] == s.samples()[40 + k % 20]), "after the start, only the region repeats");
        for (start, end) in [(60, Some(40)), (10, Some(101)), (50, Some(50))] {
            assert!(
                m.play(
                    id,
                    &PlayOptions { looping: Loop::Forever, loop_start: start, loop_end: end, ..PlayOptions::default() }
                )
                .is_err(),
                "{start}..{end:?}"
            );
        }
        assert!(m.play(id, &PlayOptions { looping: Loop::Times(0), ..PlayOptions::default() }).is_err());
    }

    #[test]
    fn a_voice_can_start_late_and_part_way_in() {
        let s = counting(200);
        let mut m = mixer(1);
        let id = m.load(&s).unwrap();
        m.play(id, &PlayOptions { delay_frames: 50, ..PlayOptions::default() }).unwrap();
        let out = render(&mut m, 300);
        assert!(out[..50].iter().all(|&x| x == 0.0));
        assert_eq!(&out[50..250], s.samples());
        m.play(id, &PlayOptions { start_frame: 10, ..PlayOptions::default() }).unwrap();
        assert_eq!(&render(&mut m, 190)[..], &s.samples()[10..]);
        assert!(m.play(id, &PlayOptions { start_frame: 200, ..PlayOptions::default() }).is_err());
    }

    #[test]
    fn fading_in_and_out_is_a_straight_line_and_then_the_voice_is_gone() {
        let mut m = mixer(1);
        let id = m.load(&dc(100_000, 1.0)).unwrap();
        let v = m.play(id, &PlayOptions { fade_in_frames: 100, ..PlayOptions::default() }).unwrap();
        let out = render(&mut m, 150);
        assert!((0..100).all(|k| near(out[k], (k + 1) as f32 / 100.0, 1e-4)), "{:?}", &out[..5]);
        assert!(out[105..].iter().all(|&x| x == 1.0));
        assert!(m.stop(v, 100));
        let out = render(&mut m, 120);
        assert!(out[..99].windows(2).all(|w| w[1] < w[0]) && out[0] < 1.0, "falling all the way down");
        assert!(out[110..].iter().all(|&x| x == 0.0) && !m.is_playing(v));
        assert!(!m.stop(v, 100), "a voice that has ended is not there to stop");
        assert_eq!(m.take_events(), vec![MixerEvent::Finished(v)]);
    }

    #[test]
    fn pausing_holds_the_place_and_resuming_carries_on() {
        let mut m = mixer(1);
        let id = m.load(&counting(50_000)).unwrap();
        let v = m.play(id, &PlayOptions::default()).unwrap();
        render(&mut m, 100);
        assert!(m.pause(v));
        render(&mut m, 500);
        let held = m.position(v).unwrap();
        let out = render(&mut m, 500);
        assert!(out.iter().all(|&x| x == 0.0) && m.position(v) == Some(held), "silent and not moving");
        assert!(m.resume(v));
        let out = render(&mut m, 1000);
        assert!(out[500..].iter().all(|&x| x > 0.0) && m.position(v).unwrap() > held + 900.0);
        assert!(m.is_playing(v));
        m.pause(v);
        render(&mut m, 500);
        assert!(m.stop(v, 100) && render(&mut m, 5).iter().all(|&x| x == 0.0), "a paused voice can still be stopped");
        assert!(!m.is_playing(v));
    }

    #[test]
    fn handles_to_ended_voices_do_nothing_even_when_the_slot_is_reused() {
        let mut m = mixer(1);
        let id = m.load(&dc(100, 0.5)).unwrap();
        let old = m.play(id, &PlayOptions::default()).unwrap();
        assert!(m.stop(old, 0));
        let new = m.play(id, &PlayOptions::default()).unwrap();
        assert_ne!(old, new);
        assert!(!m.is_playing(old) && m.is_playing(new));
        assert_eq!(
            (m.set_volume(old, 0.0), m.set_pan(old, 0.5), m.set_pitch(old, 2.0)),
            (Ok(false), Ok(false), Ok(false))
        );
        assert!(!m.pause(old) && !m.resume(old) && m.position(old).is_none());
        assert!(near(render(&mut m, 10)[5], 0.5, 0.0), "the new voice is untouched");
    }

    #[test]
    fn changing_a_voice_or_a_bus_never_clicks() {
        let mut m = mixer(1);
        let id = m.load(&dc(100_000, 1.0)).unwrap();
        let v = m.play(id, &PlayOptions::default()).unwrap();
        render(&mut m, 1000);
        m.set_volume(v, 0.0).unwrap();
        let out = render(&mut m, 1000);
        let step = 1.0 / 220.0;
        assert!(out.windows(2).all(|w| w[0] >= w[1] && w[0] - w[1] <= step + 1e-5), "a smooth fall");
        assert!(
            out[0] > 1.0 - 2.0 * step && out[219] == 0.0 && out[220..].iter().all(|&x| x == 0.0),
            "over 5 ms, then silent"
        );
        m.set_volume(v, 1.0).unwrap();
        let bus = m.add_bus("fx", BusId::MASTER).unwrap();
        render(&mut m, 500);
        m.set_bus_volume(BusId::MASTER, 0.0).unwrap();
        let out = render(&mut m, 500);
        assert!(
            out[0] > 1.0 - 2.0 * step,
            "the master starts its fall from where it was, not from the new volume: {}",
            out[0]
        );
        assert!(out.windows(2).all(|w| w[0] - w[1] <= step + 1e-5) && out[300] == 0.0, "the master ramps too");
        m.set_bus_volume(BusId::MASTER, 1.0).unwrap();
        render(&mut m, 500);
        let fx = m.add_bus("ramp", BusId::MASTER).unwrap();
        m.set_bus_volume(fx, 0.5).unwrap();
        m.play(id, &PlayOptions { bus: fx, ..PlayOptions::default() }).unwrap();
        render(&mut m, 500);
        m.set_bus_volume(fx, 0.0).unwrap();
        let out = render(&mut m, 500);
        assert!(
            out[0] > 1.5 - 0.5 && out[0] < 1.5 && out.windows(2).all(|w| w[0] >= w[1]),
            "a bus ramps too: {}",
            out[0]
        );
        m.set_bus_volume(BusId::MASTER, 1.0).unwrap();
        m.set_bus_muted(bus, true).unwrap();
        assert_eq!(m.bus_muted(bus), Some(true));
    }

    #[test]
    fn buses_multiply_down_to_the_master_and_can_be_muted() {
        let mut m = mixer(1);
        let id = m.load(&dc(100_000, 0.8)).unwrap();
        let a = m.add_bus("a", BusId::MASTER).unwrap();
        let b = m.add_bus("b", a).unwrap();
        m.set_bus_volume(a, 0.5).unwrap();
        m.set_bus_volume(b, 0.5).unwrap();
        m.play(id, &PlayOptions { bus: b, ..PlayOptions::default() }).unwrap();
        m.play(id, &PlayOptions { bus: a, volume: 0.0, ..PlayOptions::default() }).unwrap();
        assert!(near(render(&mut m, 10)[5], 0.2, 1e-6), "0.8 * 0.5 * 0.5");
        m.set_master_volume(0.5).unwrap();
        render(&mut m, 500);
        assert!(near(render(&mut m, 10)[5], 0.1, 1e-6));
        m.set_bus_muted(a, true).unwrap();
        render(&mut m, 500);
        assert!(render(&mut m, 10).iter().all(|&x| x == 0.0), "muting a bus silences the buses below it");
        assert_eq!(
            (m.bus_by_name("b"), m.bus_by_name("master"), m.bus_by_name("nope")),
            (Some(b), Some(BusId::MASTER), None)
        );
        assert_eq!(
            (m.bus_name(b), m.bus_parent(b), m.bus_parent(BusId::MASTER), m.bus_count()),
            (Some("b"), Some(a), Some(BusId::MASTER), 3)
        );
    }

    #[test]
    fn bus_rules_are_enforced() {
        let mut m = mixer(2);
        let a = m.add_bus("a", BusId::MASTER).unwrap();
        assert!(m.add_bus("a", BusId::MASTER).unwrap_err().message.contains("already"));
        assert!(m.add_bus("master", BusId::MASTER).is_err());
        assert!(m.add_bus("", BusId::MASTER).is_err() && m.add_bus(&"x".repeat(65), BusId::MASTER).is_err());
        let missing = BusId(40);
        assert!(
            m.add_bus("c", missing).is_err()
                && m.set_bus_volume(missing, 1.0).is_err()
                && m.set_bus_muted(missing, true).is_err()
        );
        let id = m.load(&dc(10, 0.1)).unwrap();
        assert!(m.play(id, &PlayOptions { bus: missing, ..PlayOptions::default() }).is_err());
        for i in 0..BK_MIXER_MAX_BUSES {
            let before = m.bus_count();
            let r = m.add_bus(&format!("bus{i}"), a);
            assert_eq!(r.is_ok(), before < BK_MIXER_MAX_BUSES, "{i}");
        }
        assert_eq!(m.bus_count(), BK_MIXER_MAX_BUSES);
    }

    #[test]
    fn the_limiter_keeps_the_output_under_the_ceiling_and_leaves_quiet_sound_alone() {
        let mut m = mixer(1);
        let id = m.load(&dc(100_000, 0.9)).unwrap();
        m.play(id, &PlayOptions::default()).unwrap();
        m.play(id, &PlayOptions::default()).unwrap();
        assert!(near(render(&mut m, 10)[5], 1.8, 1e-6), "without the limiter, nothing is held back");
        m.set_limiter(true, 1.0, 0.01).unwrap();
        let out = render(&mut m, 2000);
        let peak = out.iter().fold(0.0f32, |a, &x| a.max(x.abs()));
        assert!(peak <= 1.0 && peak > 0.999, "{peak}");
        m.set_limiter(true, 0.5, 0.01).unwrap();
        assert!(render(&mut m, 2000).iter().all(|&x| x.abs() <= 0.5));
        m.stop_all(0);
        let id = m.load(&dc(100_000, 0.5)).unwrap();
        m.set_limiter(true, 1.0, 0.01).unwrap();
        m.play(id, &PlayOptions::default()).unwrap();
        render(&mut m, 8000);
        assert!(render(&mut m, 100).iter().all(|&x| x == 0.5), "the level has come back, and quiet sound is exact");
        assert!(
            m.set_limiter(true, 0.0, 0.1).is_err()
                && m.set_limiter(true, 1.5, 0.1).is_err()
                && m.set_limiter(true, f32::NAN, 0.1).is_err()
        );
        assert!(m.set_limiter(true, 1.0, 0.0).is_err() && m.set_limiter(true, 1.0, 11.0).is_err());
    }

    #[test]
    fn when_the_voices_run_out_the_least_important_oldest_one_is_taken() {
        let mut m = mixer(1);
        m.set_max_voices(3).unwrap();
        let id = m.load(&dc(100_000, 0.1)).unwrap();
        let play = |m: &mut Mixer, priority| m.play(id, &PlayOptions { priority, ..PlayOptions::default() });
        let (a, b, c) = (play(&mut m, 10).unwrap(), play(&mut m, 20).unwrap(), play(&mut m, 30).unwrap());
        let d = play(&mut m, 15).unwrap();
        assert!(!m.is_playing(a) && m.is_playing(b) && m.is_playing(c) && m.is_playing(d), "the lowest priority went");
        assert_eq!(m.take_events(), vec![MixerEvent::Stolen(a)]);
        assert!(play(&mut m, 5).unwrap_err().message.contains("more important"), "nothing less important to take");
        assert_eq!(m.voice_count(), 3);
        m.stop_all(0);
        let same: Vec<VoiceId> = (0..3).map(|_| play(&mut m, 50).unwrap()).collect();
        let newest = play(&mut m, 50).unwrap();
        assert!(
            !m.is_playing(same[0]) && m.is_playing(same[1]) && m.is_playing(newest),
            "equal priority: the oldest goes"
        );
        assert!(m.set_max_voices(0).is_err() && m.set_max_voices(BK_MIXER_MAX_VOICES + 1).is_err());
    }

    #[test]
    fn sounds_are_converted_when_loaded_and_unloading_stops_their_voices() {
        let mut m = mixer(1);
        let low = tone(Waveform::Sine, 440.0, 1.0, 22050, 0.5).unwrap();
        let id = m.load(&low).unwrap();
        assert_eq!(m.sound_frames(id), Some(44100), "22050 Hz becomes 44100 Hz");
        m.play(id, &PlayOptions::default()).unwrap();
        let heard = dominant_frequency(&m.render(20000).unwrap()).unwrap();
        assert!((heard - 440.0).abs() < 2.0, "the pitch is kept: {heard}");
        let surround = AudioBuffer::from_samples(44100, 6, vec![0.1; 600]).unwrap();
        assert!(m.load(&surround).is_ok(), "more than two channels are mixed down");
        assert!(m.load(&AudioBuffer::new(44100, 1).unwrap()).unwrap_err().message.contains("empty"));
        let v = m.play(id, &PlayOptions { looping: Loop::Forever, ..PlayOptions::default() }).unwrap();
        assert!(m.unload(id) && !m.is_playing(v), "its voices stop");
        assert!(!m.unload(id) && m.play(id, &PlayOptions::default()).is_err(), "and the handle is dead");
        let other = m.load(&dc(10, 0.1)).unwrap();
        assert_ne!(other, id);
        assert!(m.play(id, &PlayOptions::default()).is_err() && m.play(other, &PlayOptions::default()).is_ok());
        assert!(Mixer::new(500, 1).is_err() && Mixer::new(44100, 0).is_err() && Mixer::new(44100, 3).is_err());
    }

    #[test]
    fn the_sound_does_not_depend_on_how_it_is_asked_for() {
        let build = || {
            let mut m = mixer(2);
            m.set_limiter(true, 0.9, 0.05).unwrap();
            let fx = m.add_bus("fx", BusId::MASTER).unwrap();
            m.set_bus_volume(fx, 0.7).unwrap();
            let a = m.load(&tone(Waveform::Saw, 330.0, 0.2, 44100, 0.8).unwrap().to_channels(2).unwrap()).unwrap();
            let b = m.load(&counting(900)).unwrap();
            m.play(
                a,
                &PlayOptions { pitch: 1.37, pan: 0.3, looping: Loop::Forever, bus: fx, ..PlayOptions::default() },
            )
            .unwrap();
            m.play(
                b,
                &PlayOptions {
                    delay_frames: 777,
                    pan: -0.6,
                    volume: 2.0,
                    looping: Loop::Times(4),
                    fade_in_frames: 300,
                    ..PlayOptions::default()
                },
            )
            .unwrap();
            m.play(b, &PlayOptions { pitch: 0.77, start_frame: 100, delay_frames: 3, ..PlayOptions::default() })
                .unwrap();
            m
        };
        let whole = render(&mut build(), 6000);
        for chunk in [1usize, 7, 64, 333, 1000, 5999] {
            let mut m = build();
            let mut got = Vec::new();
            while got.len() < whole.len() {
                let frames = chunk.min((whole.len() - got.len()) / 2);
                got.extend(render(&mut m, frames));
            }
            assert_eq!(got, whole, "rendered in blocks of {chunk}");
        }
    }

    #[test]
    fn the_amount_of_sound_a_mixer_holds_is_limited_and_unloading_gives_the_room_back() {
        let mut m = mixer(1);
        m.set_total_limit(1000);
        let a = m.load(&dc(600, 0.1)).unwrap();
        assert!(m.load(&dc(600, 0.1)).unwrap_err().message.contains("cannot hold that much"));
        assert!(m.unload(a));
        let b = m.load(&dc(600, 0.1)).unwrap();
        let c = m.load(&dc(400, 0.1)).unwrap();
        assert!(m.load(&dc(1, 0.1)).is_err(), "exactly full");
        assert!(m.unload(b) && m.unload(c) && m.load(&dc(1000, 0.1)).is_ok());
    }

    #[test]
    fn the_number_of_sounds_a_mixer_holds_is_limited() {
        let mut m = mixer(1);
        let ids: Vec<SoundId> = (0..BK_MIXER_MAX_SOUNDS).map(|_| m.load(&dc(1, 0.1)).unwrap()).collect();
        assert!(m.load(&dc(1, 0.1)).unwrap_err().message.contains("at most"));
        assert!(m.unload(ids[100]) && m.load(&dc(1, 0.1)).is_ok(), "a freed place is reused");
        assert!(m.load(&dc(1, 0.1)).is_err());
    }

    #[test]
    fn rendering_edge_cases() {
        let mut m = mixer(2);
        assert_eq!(m.render(0).unwrap().frames(), 0);
        assert!(m.render(usize::MAX).is_err() && m.render(BK_AUDIO_MAX_SAMPLES).is_err());
        let id = m.load(&dc(100, 0.5)).unwrap();
        m.play(id, &PlayOptions::default()).unwrap();
        let mut odd = [9.0f32; 5];
        m.render_into(&mut odd);
        assert!(odd[0] != 9.0 && odd[4] == 0.0, "whole frames are filled, the stray sample is silent: {odd:?}");
        let mut none: [f32; 0] = [];
        m.render_into(&mut none);
    }

    #[test]
    fn a_long_random_sequence_of_calls_never_breaks_the_mixer() {
        let mut seed = 0x2545_F491u64;
        let mut rand = move |n: u64| {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed % n
        };
        for channels in [1u16, 2] {
            let mut m = mixer(channels);
            m.set_max_voices(8).unwrap();
            m.set_limiter(true, 0.8, 0.02).unwrap();
            let sounds: Vec<SoundId> = [
                counting(300),
                dc(5000, 0.9),
                tone(Waveform::Square, 200.0, 0.1, 44100, 1.0).unwrap(),
                stereo_dc(700, 0.3, -0.3),
            ]
            .iter()
            .map(|s| m.load(s).unwrap())
            .collect();
            let mut voices: Vec<VoiceId> = Vec::new();
            let mut buses = vec![BusId::MASTER];
            let wild = |r: u64| [0.0, -3.0, 0.5, 1.0, 17.0, f64::NAN, f64::INFINITY, 1e30][r as usize % 8];
            for step in 0..600 {
                match rand(12) {
                    0..=3 => {
                        let o = PlayOptions {
                            volume: wild(rand(8)) as f32,
                            pan: wild(rand(8)) as f32,
                            pitch: wild(rand(8)),
                            looping: [Loop::Off, Loop::Forever, Loop::Times(rand(4) as u32)][rand(3) as usize],
                            loop_start: rand(400) as usize,
                            loop_end: if rand(2) == 0 { None } else { Some(rand(800) as usize) },
                            bus: buses[rand(buses.len() as u64) as usize],
                            priority: rand(256) as u8,
                            delay_frames: rand(3000) as usize,
                            start_frame: rand(900) as usize,
                            fade_in_frames: rand(500) as usize,
                        };
                        if let Ok(v) = m.play(sounds[rand(4) as usize], &o) {
                            voices.push(v);
                        }
                    }
                    4 => {
                        if let Some(&v) = voices.get(rand(voices.len() as u64 + 1) as usize) {
                            m.stop(v, rand(800) as usize);
                        }
                    }
                    5 => {
                        if let Some(&v) = voices.get(rand(voices.len() as u64 + 1) as usize) {
                            let _ = m.set_volume(v, wild(rand(8)) as f32);
                            let _ = m.set_pan(v, wild(rand(8)) as f32);
                            let _ = m.set_pitch(v, wild(rand(8)));
                        }
                    }
                    6 => {
                        if let Some(&v) = voices.get(rand(voices.len() as u64 + 1) as usize) {
                            if rand(2) == 0 {
                                m.pause(v)
                            } else {
                                m.resume(v)
                            };
                        }
                    }
                    7 => {
                        if let Ok(b) = m.add_bus(&format!("b{step}"), buses[rand(buses.len() as u64) as usize]) {
                            buses.push(b);
                        }
                    }
                    8 => {
                        let b = buses[rand(buses.len() as u64) as usize];
                        let _ = m.set_bus_volume(b, wild(rand(8)) as f32);
                        let _ = m.set_bus_muted(b, rand(2) == 0);
                    }
                    9 => m.stop_all(rand(300) as usize),
                    _ => {
                        let out = render(&mut m, rand(2500) as usize);
                        assert!(
                            out.iter().all(|x| x.is_finite() && x.abs() <= 0.8),
                            "step {step}: {:?}",
                            out.iter().fold(0.0f32, |a, &x| a.max(x.abs()))
                        );
                        assert!(m.voice_count() <= 8, "{} voices", m.voice_count());
                    }
                }
                voices.retain(|&v| m.is_playing(v) || rand(10) == 0); // keep a few dead handles around on purpose
            }
        }
    }
}

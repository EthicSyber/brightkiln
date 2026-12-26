//! C interface to the audio layer: buffers, decoding, WAV writing, synthesis, the mixer (voices, buses, the limiter,
//! effects), the soundboard and sound output.
//!
//! **Handles.** `BkAudioBuffer`, `BkMixer`, `BkSoundboard`, `BkAudioOutput` and `BkAudioStream` are opaque handles. They are not addresses:
//! each is a number the library looks up in its table of live handles, and numbers are never reused. So a handle that was
//! freed, a handle of the wrong kind, or a made-up value is reported as `BK_ERR_HANDLE` instead of being dereferenced, and
//! freeing twice is an error, not a crash. A null handle is `BK_ERR_NULL` (freeing null does nothing, like `free`).
//!
//! **Threads.** Any handle can be used from any thread. Each call locks the object it works on, so two threads never touch
//! one object at the same time; a call that needs two objects never holds two locks of the same kind, so calls cannot
//! deadlock each other. The message of `bk_last_error_message` belongs to the thread that made the failing call.
//!
//! **Errors.** Every function that can fail returns 0 or a negative `BK_ERR_*` code, and on failure leaves a message for
//! `bk_last_error_message`. Nothing unwinds across the boundary: a panic inside is `BK_ERR_PANIC`.
//!
//! **Ids.** Sounds, voices and effects inside a mixer are 64-bit ids; 0 is never a real one. An id that no longer refers
//! to anything (the voice ended, the sound was unloaded) is harmless: functions report it as not found.

// Newer clippy suggests `is_multiple_of`, which older compilers do not have.
#![allow(unknown_lints)]
#![allow(clippy::manual_is_multiple_of)]

use crate::audio::analysis;
use crate::audio::decode;
use crate::audio::effects::{
    Chorus, Compressor, Delay, Distortion, Effect, EffectId, Filter, FilterKind, Reverb, Shape,
};
use crate::audio::mixer::{BusId, EffectTarget, Loop, Mixer, MixerEvent, PlayOptions, SoundId, VoiceId};
use crate::audio::output::{AudioOutput, Shared};
use crate::audio::soundboard::{Layout, PadMode, PadSpec, Soundboard};
use crate::audio::stream::{StreamDecoder, StreamHandle, StreamOptions, StreamReading};
use crate::audio::synth::{self, Adsr, NoiseKind, SweepCurve, Waveform};
use crate::audio::wav::{self, WavFormat};
use crate::audio::{AudioBuffer, AudioError};
use crate::ffi_imaging::{control_runner, named_path, BkControl};
use crate::{
    copy_out, next_handle, set_last_error, text_arg, BK_ERR_HANDLE, BK_ERR_INVALID, BK_ERR_IO, BK_ERR_NULL,
    BK_ERR_PANIC, BK_OK,
};
use std::collections::{HashMap, VecDeque};
use std::os::raw::c_char;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard};

/// The sound device could not be opened or failed; `bk_last_error_message` says why.
pub const BK_ERR_DEVICE: i32 = -8;

/// WAV sample formats for `bk_audio_encode_wav` and `bk_audio_save_wav`.
pub const BK_WAV_PCM16: i32 = 0;
/// 24-bit integer samples.
pub const BK_WAV_PCM24: i32 = 1;
/// 32-bit float samples.
pub const BK_WAV_FLOAT32: i32 = 2;

/// Waveforms for `bk_audio_tone` and `bk_audio_sweep` (`BK_WAVE_PULSE` takes a pulse width).
pub const BK_WAVE_SINE: i32 = 0;
/// A square wave.
pub const BK_WAVE_SQUARE: i32 = 1;
/// A triangle wave.
pub const BK_WAVE_TRIANGLE: i32 = 2;
/// A sawtooth wave.
pub const BK_WAVE_SAW: i32 = 3;
/// A pulse wave with a chosen pulse width.
pub const BK_WAVE_PULSE: i32 = 4;

/// Noise colours for `bk_audio_noise`: white (flat spectrum).
pub const BK_NOISE_WHITE: i32 = 0;
/// Pink noise (equal energy per octave).
pub const BK_NOISE_PINK: i32 = 1;
/// Brown noise (falling 6 dB per octave).
pub const BK_NOISE_BROWN: i32 = 2;

/// Sweep curves for `bk_audio_sweep`: frequency moves evenly in Hz.
pub const BK_SWEEP_LINEAR: i32 = 0;
/// Frequency moves evenly in pitch (octaves per second stay the same).
pub const BK_SWEEP_EXPONENTIAL: i32 = 1;

/// The master bus: every bus ends there.
pub const BK_BUS_MASTER: u32 = 0;

/// Kinds of `BkMixerEvent`.
pub const BK_MIXER_EVENT_FINISHED: i32 = 1;
/// A voice was stopped to make room for another (voice limit reached).
pub const BK_MIXER_EVENT_STOLEN: i32 = 2;

/// What an effect goes on: `target` is then a voice id or a bus number.
pub const BK_TARGET_VOICE: i32 = 0;
/// `target` is a bus number.
pub const BK_TARGET_BUS: i32 = 1;

/// Kinds of `BkEffect`.
pub const BK_EFFECT_FILTER: i32 = 1;
/// An echo delay.
pub const BK_EFFECT_DELAY: i32 = 2;
/// A reverb.
pub const BK_EFFECT_REVERB: i32 = 3;
/// A compressor.
pub const BK_EFFECT_COMPRESSOR: i32 = 4;
/// A distortion (wave shaper).
pub const BK_EFFECT_DISTORTION: i32 = 5;
/// A chorus.
pub const BK_EFFECT_CHORUS: i32 = 6;

/// Filter kinds for `BkEffect.filter_kind`: low-pass.
pub const BK_FILTER_LOW_PASS: i32 = 0;
/// High-pass.
pub const BK_FILTER_HIGH_PASS: i32 = 1;
/// Band-pass.
pub const BK_FILTER_BAND_PASS: i32 = 2;
/// Notch (band-stop).
pub const BK_FILTER_NOTCH: i32 = 3;
/// Peak (bell): boosts or cuts around the frequency by `gain_db`.
pub const BK_FILTER_PEAK: i32 = 4;
/// Low shelf: boosts or cuts below the frequency by `gain_db`.
pub const BK_FILTER_LOW_SHELF: i32 = 5;
/// High shelf: boosts or cuts above the frequency by `gain_db`.
pub const BK_FILTER_HIGH_SHELF: i32 = 6;

/// Distortion shapes for `BkEffect.shape`: a smooth soft clip.
pub const BK_SHAPE_SOFT_CLIP: i32 = 0;
/// A hard clip at full scale.
pub const BK_SHAPE_HARD_CLIP: i32 = 1;
/// Fold-back: peaks past full scale fold back down.
pub const BK_SHAPE_FOLDBACK: i32 = 2;
/// A curve of your own (`curve`, `curve_len`).
pub const BK_SHAPE_CURVE: i32 = 3;

/// Pad modes for `BkPad`.
pub const BK_PAD_ONE_SHOT: i32 = 0;
/// A press starts the sound looping; the next press stops it.
pub const BK_PAD_LOOP: i32 = 1;
/// Loops the sound while held; the release stops it.
pub const BK_PAD_HOLD: i32 = 2;
/// The longest pad or bus name, in bytes (the arrays in `BkPad` have room for a terminating zero too).
pub const BK_PAD_NAME_MAX: usize = 64;
/// The longest pad file path, in bytes.
pub const BK_PAD_FILE_MAX: usize = 1024;

/// An audio buffer: interleaved 32-bit float samples with a sample rate and a channel count.
#[allow(dead_code)]
pub struct BkAudioBuffer {
    _private: [u8; 0],
}

/// A mixer: sounds, voices, buses, a limiter and effects. Made with `bk_mixer_new`, or taken from an output with
/// `bk_audio_output_mixer`.
#[allow(dead_code)]
pub struct BkMixer {
    _private: [u8; 0],
}

/// A soundboard: pads over one mixer.
#[allow(dead_code)]
pub struct BkSoundboard {
    _private: [u8; 0],
}

/// A mixer playing through a sound device (or through no device, for `bk_audio_output_start_silent`).
#[allow(dead_code)]
pub struct BkAudioOutput {
    _private: [u8; 0],
}

/// A stream: a sound file read a piece at a time instead of decoded whole. Until it is played it is a decoder
/// (`bk_audio_stream_read`, `bk_audio_stream_seek`); `bk_mixer_play_stream` hands the decoder to a mixer voice, and from
/// then on the handle reports how the reading is going (`bk_audio_stream_status`, `bk_audio_stream_pump`).
#[allow(dead_code)]
pub struct BkAudioStream {
    _private: [u8; 0],
}

/// How a stream is read once it plays: by a reader thread the library starts, or by the program calling
/// `bk_audio_stream_pump` (at least a few times per buffer's length).
pub const BK_STREAM_READ_THREAD: i32 = 0;
/// The program reads it with `bk_audio_stream_pump`.
pub const BK_STREAM_READ_MANUAL: i32 = 1;

/// What a `BkAudioStream` handle is now (`BkStreamStatus.state`).
/// A decoder, not yet played.
pub const BK_STREAM_DECODER: i32 = 0;
/// Playing (or paused) in a mixer voice.
pub const BK_STREAM_PLAYING: i32 = 1;
/// The voice has ended (or playing it failed after the decoder was handed over); the handle only reports.
pub const BK_STREAM_CLOSED: i32 = 2;

/// How to stream. Fill it with `bk_stream_options_default` and change what you need.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkStreamOptions {
    /// How much audio is read ahead, in seconds (0.05 to 30).
    pub buffer_seconds: f64,
    /// `BK_STREAM_READ_THREAD` or `BK_STREAM_READ_MANUAL`.
    pub reading: i32,
}

/// How a stream is doing (see `bk_audio_stream_status`).
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkStreamStatus {
    /// `BK_STREAM_DECODER`, `BK_STREAM_PLAYING` or `BK_STREAM_CLOSED`.
    pub state: i32,
    /// 1 when the reading has reached the end (a decoder: nothing more to read; playing: until a seek or a loop).
    pub finished: i32,
    /// 1 when an error ended the stream early (`bk_audio_stream_error` says what).
    pub has_error: i32,
    /// Frames read ahead and waiting, and how many the stream's buffer holds (0 for a decoder).
    pub buffered_frames: u64,
    /// How many frames the stream's buffer holds (0 for a decoder).
    pub capacity_frames: u64,
    /// Frames the voice had to wait for because nothing had been read yet (silence, with its place held).
    pub underruns: u64,
    /// The length in frames (a decoder: at the file's rate; playing: at the mixer's rate), or -1 if not known yet.
    pub frames: i64,
    /// A decoder: the next frame `bk_audio_stream_read` returns. Otherwise 0.
    pub position: u64,
}

/// How to play a sound. Fill it with `bk_play_options_default` and change what you need.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkPlayOptions {
    /// Linear volume, 0 to 16.
    pub volume: f32,
    /// -1 (left) to 1 (right).
    pub pan: f32,
    /// Playback speed, 1/16 to 16 (2 is an octave up).
    pub pitch: f64,
    /// How many times to play: 1 plays once, 0 repeats until stopped.
    pub loops: u32,
    /// 0 to 255: when every voice is busy, a new voice takes the lowest-priority one.
    pub priority: u32,
    /// The bus number to play into (`BK_BUS_MASTER` is the master).
    pub bus: u32,
    /// Where a loop begins, in frames of the sound.
    pub loop_start: usize,
    /// Where a loop ends, in frames of the sound; 0 means the end of the sound.
    pub loop_end: usize,
    /// Start this many frames after the next block begins.
    pub delay_frames: usize,
    /// Start this many frames into the sound.
    pub start_frame: usize,
    /// Fade in over this many frames (0 for none).
    pub fade_in_frames: usize,
}

/// Something that happened to a voice (see `bk_mixer_take_events`).
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkMixerEvent {
    /// `BK_MIXER_EVENT_FINISHED` or `BK_MIXER_EVENT_STOLEN`.
    pub kind: i32,
    /// The voice's id.
    pub voice: u64,
}

/// An effect and its settings. `kind` says which group of fields is used; the others are ignored. `mix` (0 to 1, the
/// wet share) and `feedback` (delay and chorus) are shared. Fill it with `bk_effect_default` first.
#[repr(C)]
#[derive(Clone, Copy, Debug)]
pub struct BkEffect {
    /// `BK_EFFECT_*`.
    pub kind: i32,
    /// The wet share, 0 to 1.
    pub mix: f32,
    /// Filter: `BK_FILTER_*`, 10 Hz to 0.49 times the sample rate, resonance 0.1 to 100, gain -48 to 48 dB.
    pub filter_kind: i32,
    /// Filter frequency in Hz.
    pub freq_hz: f32,
    /// Filter resonance (Q).
    pub q: f32,
    /// Filter gain in dB (peak and shelf filters).
    pub gain_db: f32,
    /// Delay: 0.001 to 10 s; feedback -0.98 to 0.98 (chorus: -0.95 to 0.95); damping 0 (off) or 20 Hz and up; ping-pong 0 or 1.
    pub time_secs: f32,
    /// Delay and chorus feedback.
    pub feedback: f32,
    /// Delay damping in Hz (0: off).
    pub damping_hz: f32,
    /// Delay: 1 to bounce echoes between left and right.
    pub ping_pong: i32,
    /// Reverb: decay 0.1 to 30 s, pre-delay 0 to 0.5 s, damping 0 to 1, width 0 to 1.
    pub decay_secs: f32,
    /// Reverb pre-delay in seconds.
    pub pre_delay_secs: f32,
    /// Reverb damping, 0 to 1.
    pub damping: f32,
    /// Reverb stereo width, 0 to 1.
    pub width: f32,
    /// Compressor: threshold -80 to 0 dB, ratio 1 to 100, knee 0 to 24 dB, attack 0.00005 to 1 s, release 0.001 to 5 s,
    /// makeup -24 to 48 dB.
    pub threshold_db: f32,
    /// Compressor ratio.
    pub ratio: f32,
    /// Compressor knee in dB.
    pub knee_db: f32,
    /// Compressor attack in seconds.
    pub attack_secs: f32,
    /// Compressor release in seconds.
    pub release_secs: f32,
    /// Compressor makeup gain in dB.
    pub makeup_db: f32,
    /// Distortion: `BK_SHAPE_*`, drive -24 to 60 dB, output -60 to 24 dB. For `BK_SHAPE_CURVE`, `curve` points at
    /// `curve_len` (2 to 4096) values spread over the input from -1 to 1.
    pub shape: i32,
    /// Distortion drive in dB.
    pub drive_db: f32,
    /// Distortion output level in dB.
    pub output_db: f32,
    /// `BK_SHAPE_CURVE`: the curve's values.
    pub curve: *const f32,
    /// `BK_SHAPE_CURVE`: how many values `curve` holds.
    pub curve_len: usize,
    /// Chorus: rate 0.01 to 20 Hz, depth 0 to 0.02 s, delay 0.0005 to 0.05 s, 1 to 4 voices, spread 0 to 1.
    pub rate_hz: f32,
    /// Chorus depth in seconds.
    pub depth_secs: f32,
    /// Chorus delay in seconds.
    pub delay_secs: f32,
    /// Chorus voices, 1 to 4.
    pub voices: u32,
    /// Chorus stereo spread, 0 to 1.
    pub spread: f32,
}

/// One pad's settings. The strings are UTF-8 and zero-terminated.
#[repr(C)]
#[derive(Clone, Copy)]
pub struct BkPad {
    /// The pad's name (up to 64 bytes).
    pub name: [u8; 65],
    /// "master" or the name of a bus in the mixer.
    pub bus: [u8; 65],
    /// The sound file, relative to the layout file (empty for none). Only kept and saved: it is read by the layout loaders.
    pub file: [u8; 1025],
    /// Nonzero if `key` triggers the pad (see `bk_sound_board_press_key`).
    pub has_key: i32,
    /// The key code (`BK_K_*`) that triggers it.
    pub key: u32,
    /// `BK_PAD_*`.
    pub mode: i32,
    /// Linear volume, 0 to 16 (1 is unchanged).
    pub volume: f32,
    /// Pan, -1 (left) to 1 (right).
    pub pan: f32,
    /// -48 to 48 semitones.
    pub pitch_semitones: f32,
    /// How many copies can play at once, 1 to 32.
    pub polyphony: u32,
    /// 0 to 255, or -1 for none: pressing a pad stops the other pads of its choke group.
    pub choke_group: i32,
    /// 0 to 10000 ms.
    pub fade_out_ms: f32,
}

/// How the audio thread of an output has been doing.
#[repr(C)]
#[derive(Clone, Copy, Debug, Default)]
pub struct BkOutputStatus {
    /// How many times the audio thread asked for sound.
    pub callbacks: u64,
    /// Frames it was given in all.
    pub frames: u64,
    /// Blocks that were silent because the program held the mixer for too long.
    pub contended: u64,
    /// Blocks that were silent because the mixer panicked (this should be 0).
    pub panics: u64,
}

// ------------------------------------------------------------------ the handle table

struct MixerObj {
    mixer: MixerRef,
    /// Events read from the mixer that did not fit in the caller's array yet.
    pending: Mutex<VecDeque<BkMixerEvent>>,
}

enum MixerRef {
    Own(Box<Mutex<Mixer>>),
    Output(Arc<Shared>),
}

impl MixerObj {
    fn with<R>(&self, f: impl FnOnce(&mut Mixer) -> R) -> R {
        match &self.mixer {
            MixerRef::Own(m) => f(&mut lock(m)),
            MixerRef::Output(s) => f(&mut s.lock_mixer()),
        }
    }
}

struct BoardObj {
    board: Mutex<Soundboard>,
    mixer: Arc<MixerObj>,
    /// Messages from loading a layout (files that could not be read).
    problems: Vec<String>,
}

enum StreamState {
    Decoder(Box<StreamDecoder>),
    /// Handed to a mixer; `None` while `bk_mixer_play_stream` is making it ready.
    Playing(Option<StreamHandle>),
    /// Playing it failed after the decoder was taken: the message.
    Failed(String),
}

struct StreamObj {
    state: Mutex<StreamState>,
    /// What the file had (rate, channels, frames, format), kept once the decoder is handed over.
    info: Mutex<Option<StreamInfo>>,
}

type StreamInfo = (u32, u16, Option<u64>, &'static str);

#[derive(Clone)]
enum Obj {
    Buffer(Arc<Mutex<AudioBuffer>>),
    Mixer(Arc<MixerObj>),
    Board(Arc<BoardObj>),
    Output(Arc<Mutex<Option<AudioOutput>>>),
    Stream(Arc<StreamObj>),
}

impl Obj {
    fn kind(&self) -> &'static str {
        match self {
            Obj::Buffer(_) => "an audio buffer",
            Obj::Mixer(_) => "a mixer",
            Obj::Board(_) => "a soundboard",
            Obj::Output(_) => "an audio output",
            Obj::Stream(_) => "an audio stream",
        }
    }
}

static HANDLES: Mutex<Option<HashMap<usize, Obj>>> = Mutex::new(None);

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
}

fn table<R>(f: impl FnOnce(&mut HashMap<usize, Obj>) -> R) -> R {
    let mut guard = lock(&HANDLES);
    f(guard.get_or_insert_with(HashMap::new))
}

fn register(obj: Obj) -> usize {
    let id = next_handle();
    table(|t| t.insert(id, obj));
    id
}

fn fail(code: i32, msg: impl Into<String>) -> i32 {
    set_last_error(msg);
    code
}

fn invalid(msg: impl Into<String>) -> i32 {
    fail(BK_ERR_INVALID, msg)
}

/// Looks a handle up. `what` is the kind wanted, with its article ("a mixer").
fn find(h: usize, what: &str) -> Result<Obj, i32> {
    if h == 0 {
        return Err(fail(BK_ERR_NULL, format!("the handle is null (it should be {what})")));
    }
    match table(|t| t.get(&h).cloned()) {
        Some(obj) if obj.kind() == what => Ok(obj),
        Some(obj) => Err(fail(BK_ERR_HANDLE, format!("that handle is {}, not {what}", obj.kind()))),
        None => Err(fail(
            BK_ERR_HANDLE,
            format!("that is not a live handle (it should be {what}): it was freed already, or never made"),
        )),
    }
}

fn release(h: usize, what: &str) -> i32 {
    if h == 0 {
        return BK_OK;
    }
    let taken = table(|t| match t.get(&h) {
        Some(obj) if obj.kind() == what => Ok(t.remove(&h)),
        Some(obj) => Err(fail(BK_ERR_HANDLE, format!("that handle is {}, not {what}", obj.kind()))),
        None => Err(fail(BK_ERR_HANDLE, format!("that is not a live handle (it should be {what}): freed twice?"))),
    });
    // The object is dropped here, outside the table's lock (stopping an output waits for its audio thread).
    match taken {
        Ok(obj) => {
            if let Some(Obj::Output(o)) = obj {
                lock(&o).take();
            }
            BK_OK
        }
        Err(code) => code,
    }
}

fn get_buffer(h: *const BkAudioBuffer) -> Result<Arc<Mutex<AudioBuffer>>, i32> {
    match find(h as usize, "an audio buffer")? {
        Obj::Buffer(b) => Ok(b),
        _ => unreachable!(),
    }
}

fn mixer(h: *const BkMixer) -> Result<Arc<MixerObj>, i32> {
    match find(h as usize, "a mixer")? {
        Obj::Mixer(m) => Ok(m),
        _ => unreachable!(),
    }
}

fn board(h: *const BkSoundboard) -> Result<Arc<BoardObj>, i32> {
    match find(h as usize, "a soundboard")? {
        Obj::Board(b) => Ok(b),
        _ => unreachable!(),
    }
}

fn stream_obj(h: *const BkAudioStream) -> Result<Arc<StreamObj>, i32> {
    match find(h as usize, "an audio stream")? {
        Obj::Stream(s) => Ok(s),
        _ => unreachable!(),
    }
}

fn output(h: *const BkAudioOutput) -> Result<Arc<Mutex<Option<AudioOutput>>>, i32> {
    match find(h as usize, "an audio output")? {
        Obj::Output(o) => Ok(o),
        _ => unreachable!(),
    }
}

/// Runs the body of a C function: its errors are codes (with the message already set) and a panic becomes `BK_ERR_PANIC`.
fn run(f: impl FnOnce() -> Result<i32, i32>) -> i32 {
    match catch_unwind(AssertUnwindSafe(f)) {
        Ok(Ok(v)) | Ok(Err(v)) => v,
        Err(_) => {
            fail(BK_ERR_PANIC, "internal error: brightkiln's audio code panicked (this is a bug; please report it)")
        }
    }
}

fn out<'a, T>(p: *mut T, what: &str) -> Result<&'a mut T, i32> {
    // SAFETY: the caller promises a non-null pointer is valid for writes.
    unsafe { p.as_mut() }.ok_or_else(|| fail(BK_ERR_NULL, format!("the pointer for {what} is null")))
}

fn text<'a>(p: *const c_char, len: usize, what: &str) -> Result<&'a str, i32> {
    if p.is_null() && len > 0 {
        return Err(fail(BK_ERR_NULL, format!("{what} is null")));
    }
    // SAFETY: the caller promises `p` is valid for `len` bytes.
    unsafe { text_arg(p, len) }.ok_or_else(|| invalid(format!("{what} is not UTF-8 text")))
}

fn new_buffer(b: AudioBuffer, out_h: &mut *mut BkAudioBuffer) -> Result<i32, i32> {
    *out_h = register(Obj::Buffer(Arc::new(Mutex::new(b)))) as *mut BkAudioBuffer;
    Ok(BK_OK)
}

fn new_mixer(m: MixerRef) -> *mut BkMixer {
    register(Obj::Mixer(Arc::new(MixerObj { mixer: m, pending: Mutex::new(VecDeque::new()) }))) as *mut BkMixer
}

/// A copy of a buffer's contents, so no buffer lock is held while another object is locked.
fn snapshot(h: *const BkAudioBuffer) -> Result<AudioBuffer, i32> {
    let b = get_buffer(h)?;
    let copy = lock(&b).clone();
    Ok(copy)
}

fn bool_result(b: bool) -> Result<i32, i32> {
    Ok(b as i32)
}

// ------------------------------------------------------------------ buffers

/// A buffer of silence: `frames` frames of `channels` channels (1 to 8) at `sample_rate` (1000 to 768000).
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_new(
    sample_rate: u32,
    channels: u16,
    frames: usize,
    out_buffer: *mut *mut BkAudioBuffer,
) -> i32 {
    run(|| {
        let o = out(out_buffer, "the new buffer")?;
        new_buffer(AudioBuffer::silence(sample_rate, channels, frames).map_err(AudioError::fail)?, o)
    })
}

/// A buffer holding a copy of `count` interleaved samples (a whole number of frames). Values that are not numbers become 0.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_from_samples(
    sample_rate: u32,
    channels: u16,
    samples: *const f32,
    count: usize,
    out_buffer: *mut *mut BkAudioBuffer,
) -> i32 {
    run(|| {
        let o = out(out_buffer, "the new buffer")?;
        let data = slice(samples, count, "the samples")?;
        new_buffer(AudioBuffer::from_samples(sample_rate, channels, data.to_vec()).map_err(AudioError::fail)?, o)
    })
}

/// Like `bk_audio_buffer_from_samples`, from 16-bit integers (-32768 is -1.0).
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_from_i16(
    sample_rate: u32,
    channels: u16,
    samples: *const i16,
    count: usize,
    out_buffer: *mut *mut BkAudioBuffer,
) -> i32 {
    run(|| {
        let o = out(out_buffer, "the new buffer")?;
        let data = slice(samples, count, "the samples")?;
        new_buffer(AudioBuffer::from_i16(sample_rate, channels, data).map_err(AudioError::fail)?, o)
    })
}

fn slice<'a, T>(p: *const T, count: usize, what: &str) -> Result<&'a [T], i32> {
    if count == 0 {
        return Ok(&[]);
    }
    if p.is_null() {
        return Err(fail(BK_ERR_NULL, format!("{what} pointer is null")));
    }
    if count > crate::audio::BK_AUDIO_MAX_SAMPLES {
        return Err(invalid(format!("{count} samples is more than a buffer can hold")));
    }
    // SAFETY: the caller promises `p` points at `count` values.
    Ok(unsafe { std::slice::from_raw_parts(p, count) })
}

/// Frees a buffer. Freeing null does nothing; freeing twice is `BK_ERR_HANDLE`.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_free(buffer: *mut BkAudioBuffer) -> i32 {
    run(|| Ok(release(buffer as usize, "an audio buffer")))
}

/// A new buffer with the same contents.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_clone(
    buffer: *const BkAudioBuffer,
    out_buffer: *mut *mut BkAudioBuffer,
) -> i32 {
    run(|| {
        let o = out(out_buffer, "the new buffer")?;
        new_buffer(snapshot(buffer)?, o)
    })
}

/// The buffer's sample rate, channel count and length in frames. Any of the pointers may be null.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_info(
    buffer: *const BkAudioBuffer,
    sample_rate: *mut u32,
    channels: *mut u16,
    frames: *mut usize,
) -> i32 {
    run(|| {
        let b = get_buffer(buffer)?;
        let b = lock(&b);
        if let Some(p) = sample_rate.as_mut() {
            *p = b.sample_rate();
        }
        if let Some(p) = channels.as_mut() {
            *p = b.channels();
        }
        if let Some(p) = frames.as_mut() {
            *p = b.frames();
        }
        Ok(BK_OK)
    })
}

/// Copies interleaved samples, starting at sample `start`, into `out` (at most `cap`), and writes how many to `*written`.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_read(
    buffer: *const BkAudioBuffer,
    start: usize,
    out_samples: *mut f32,
    cap: usize,
    written: *mut usize,
) -> i32 {
    run(|| {
        let w = out(written, "the count")?;
        if out_samples.is_null() && cap > 0 {
            return Err(fail(BK_ERR_NULL, "the output array is null"));
        }
        let b = get_buffer(buffer)?;
        let b = lock(&b);
        let s = b.samples();
        if start > s.len() {
            return Err(invalid(format!("sample {start} is past the end of the buffer ({} samples)", s.len())));
        }
        let n = (s.len() - start).min(cap);
        if n > 0 {
            std::ptr::copy_nonoverlapping(s[start..].as_ptr(), out_samples, n);
        }
        *w = n;
        Ok(BK_OK)
    })
}

/// Like `bk_audio_buffer_read`, as 16-bit integers (clipped, rounded).
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_read_i16(
    buffer: *const BkAudioBuffer,
    start: usize,
    out_samples: *mut i16,
    cap: usize,
    written: *mut usize,
) -> i32 {
    run(|| {
        let w = out(written, "the count")?;
        if out_samples.is_null() && cap > 0 {
            return Err(fail(BK_ERR_NULL, "the output array is null"));
        }
        let b = get_buffer(buffer)?;
        let v = lock(&b).to_i16();
        if start > v.len() {
            return Err(invalid(format!("sample {start} is past the end of the buffer ({} samples)", v.len())));
        }
        let n = (v.len() - start).min(cap);
        if n > 0 {
            std::ptr::copy_nonoverlapping(v[start..].as_ptr(), out_samples, n);
        }
        *w = n;
        Ok(BK_OK)
    })
}

/// The largest absolute sample value and the root-mean-square level. Either pointer may be null.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_level(buffer: *const BkAudioBuffer, peak: *mut f32, rms: *mut f32) -> i32 {
    run(|| {
        let b = get_buffer(buffer)?;
        let b = lock(&b);
        if let Some(p) = peak.as_mut() {
            *p = b.peak();
        }
        if let Some(p) = rms.as_mut() {
            *p = b.rms();
        }
        Ok(BK_OK)
    })
}

fn edit(buffer: *mut BkAudioBuffer, f: impl FnOnce(&mut AudioBuffer) -> Result<(), AudioError>) -> i32 {
    run(|| {
        let b = get_buffer(buffer)?;
        let mut b = lock(&b);
        f(&mut b).map_err(AudioError::fail)?;
        Ok(BK_OK)
    })
}

/// Multiplies every sample by `factor` (0 to 1000).
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_gain(buffer: *mut BkAudioBuffer, factor: f32) -> i32 {
    edit(buffer, |b| b.gain(factor))
}

/// Changes the level by `db` decibels.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_gain_db(buffer: *mut BkAudioBuffer, db: f32) -> i32 {
    edit(buffer, |b| b.gain_db(db))
}

/// Scales the buffer so its peak is `target_peak`; writes the factor used to `*factor` (which may be null).
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_normalize(
    buffer: *mut BkAudioBuffer,
    target_peak: f32,
    factor: *mut f32,
) -> i32 {
    edit(buffer, |b| {
        let f = b.normalize(target_peak)?;
        if let Some(p) = factor.as_mut() {
            *p = f;
        }
        Ok(())
    })
}

/// Removes any constant offset from each channel.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_remove_dc(buffer: *mut BkAudioBuffer) -> i32 {
    edit(buffer, |b| {
        b.remove_dc();
        Ok(())
    })
}

/// Fades the first `frames` frames in from silence.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_fade_in(buffer: *mut BkAudioBuffer, frames: usize) -> i32 {
    edit(buffer, |b| {
        b.fade_in(frames);
        Ok(())
    })
}

/// Fades the last `frames` frames out to silence.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_fade_out(buffer: *mut BkAudioBuffer, frames: usize) -> i32 {
    edit(buffer, |b| {
        b.fade_out(frames);
        Ok(())
    })
}

/// Reverses the buffer in time.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_reverse(buffer: *mut BkAudioBuffer) -> i32 {
    edit(buffer, |b| {
        b.reverse();
        Ok(())
    })
}

/// Shapes the buffer with an attack-decay-sustain-release envelope (times in seconds, sustain 0 to 1).
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_envelope(
    buffer: *mut BkAudioBuffer,
    attack: f64,
    decay: f64,
    sustain: f32,
    release: f64,
) -> i32 {
    edit(buffer, |b| Adsr { attack, decay, sustain, release }.apply(b))
}

/// Adds `other` to the end of `buffer` (same sample rate and channels). `other` may be `buffer` itself.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_append(buffer: *mut BkAudioBuffer, other: *const BkAudioBuffer) -> i32 {
    run(|| {
        let src = snapshot(other)?;
        let b = get_buffer(buffer)?;
        lock(&b).append(&src).map_err(AudioError::fail)?;
        Ok(BK_OK)
    })
}

/// Mixes `other`, times `gain`, into `buffer` starting at frame `offset` (the buffer grows if need be).
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_mix_in(
    buffer: *mut BkAudioBuffer,
    other: *const BkAudioBuffer,
    offset: usize,
    gain: f32,
) -> i32 {
    run(|| {
        let src = snapshot(other)?;
        let b = get_buffer(buffer)?;
        lock(&b).mix_in(&src, offset, gain).map_err(AudioError::fail)?;
        Ok(BK_OK)
    })
}

fn derive(
    buffer: *const BkAudioBuffer,
    out_buffer: *mut *mut BkAudioBuffer,
    f: impl FnOnce(&AudioBuffer) -> Result<AudioBuffer, AudioError>,
) -> i32 {
    run(|| {
        let o = out(out_buffer, "the new buffer")?;
        let b = get_buffer(buffer)?;
        let made = f(&lock(&b)).map_err(AudioError::fail)?;
        new_buffer(made, o)
    })
}

/// A new buffer with frames `start` to `end` (clamped to the buffer).
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_slice(
    buffer: *const BkAudioBuffer,
    start: usize,
    end: usize,
    out_buffer: *mut *mut BkAudioBuffer,
) -> i32 {
    derive(buffer, out_buffer, |b| Ok(b.slice(start, end)))
}

/// A new buffer without the quiet (below `threshold`) at the start and end.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_trim_silence(
    buffer: *const BkAudioBuffer,
    threshold: f32,
    out_buffer: *mut *mut BkAudioBuffer,
) -> i32 {
    derive(buffer, out_buffer, |b| Ok(b.trim_silence(threshold)))
}

/// A new buffer with `channels` channels (mono is spread or summed; more channels are mixed down).
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_to_channels(
    buffer: *const BkAudioBuffer,
    channels: u16,
    out_buffer: *mut *mut BkAudioBuffer,
) -> i32 {
    derive(buffer, out_buffer, |b| b.to_channels(channels))
}

/// A new buffer converted to `sample_rate`.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_resample(
    buffer: *const BkAudioBuffer,
    sample_rate: u32,
    out_buffer: *mut *mut BkAudioBuffer,
) -> i32 {
    derive(buffer, out_buffer, |b| b.resampled(sample_rate))
}

// ------------------------------------------------------------------ files

/// The format of audio file bytes ("wav", "aiff", "caf", "flac", "ogg" or "mp3"), written like `bk_last_error_message`
/// (not zero-terminated; returns its length). Returns 0 if the bytes are not a format this library reads.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_detect_format(data: *const u8, len: usize, buf: *mut u8, cap: usize) -> usize {
    catch_unwind(|| {
        let Some(d) = crate::bytes(data, len) else { return 0 };
        decode::detect_format(d).map_or(0, |name| copy_out(name, buf, cap))
    })
    .unwrap_or(0)
}

/// Decodes audio file bytes (WAV, AIFF, CAF, FLAC, Ogg Vorbis, MP3). `BK_ERR_DECODE` if they cannot be read,
/// `BK_ERR_UNSUPPORTED` for a recognised format that is not supported (MP4, Matroska, Ogg Opus, MP3 Layer I and II),
/// `BK_ERR_LIMIT` for more audio than a buffer holds.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_decode(data: *const u8, len: usize, out_buffer: *mut *mut BkAudioBuffer) -> i32 {
    bk_audio_decode_ctl(data, len, std::ptr::null(), out_buffer)
}

/// `bk_audio_decode` with a control (null: none): its cancel flag is checked between frames, packets and blocks of
/// samples, and a cancelled call gives `BK_ERR_CANCELLED` (0.36).
#[no_mangle]
pub unsafe extern "C" fn bk_audio_decode_ctl(
    data: *const u8,
    len: usize,
    control: *const BkControl,
    out_buffer: *mut *mut BkAudioBuffer,
) -> i32 {
    run(|| {
        let o = out(out_buffer, "the new buffer")?;
        if data.is_null() && len > 0 {
            return Err(fail(BK_ERR_NULL, "the data pointer is null"));
        }
        let d = crate::bytes(data, len).ok_or_else(|| invalid("that length is too large"))?;
        let run = control_runner(control)?;
        new_buffer(decode::decode_on(d, &run).map_err(AudioError::fail)?, o)
    })
}

/// Reads and decodes a file (`path` is `len` bytes, the system's). `BK_ERR_IO` if it cannot be read, `BK_ERR_LIMIT`
/// if it is over 1 GiB, and `bk_audio_decode`'s statuses for its contents.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_decode_file(
    path: *const c_char,
    len: usize,
    out_buffer: *mut *mut BkAudioBuffer,
) -> i32 {
    bk_audio_decode_file_ctl(path, len, std::ptr::null(), out_buffer)
}

/// `bk_audio_decode_file` with a control (null: none), as `bk_audio_decode_ctl` (0.36).
#[no_mangle]
pub unsafe extern "C" fn bk_audio_decode_file_ctl(
    path: *const c_char,
    len: usize,
    control: *const BkControl,
    out_buffer: *mut *mut BkAudioBuffer,
) -> i32 {
    run(|| {
        let o = out(out_buffer, "the new buffer")?;
        let p = named_path(path, len, "path")?;
        let run = control_runner(control)?;
        new_buffer(decode::decode_file_on(&p, &run).map_err(AudioError::fail)?, o)
    })
}

fn wav_format(format: i32) -> Result<WavFormat, i32> {
    match format {
        BK_WAV_PCM16 => Ok(WavFormat::Pcm16),
        BK_WAV_PCM24 => Ok(WavFormat::Pcm24),
        BK_WAV_FLOAT32 => Ok(WavFormat::Float32),
        _ => Err(invalid(format!("{format} is not a WAV format (use BK_WAV_PCM16, BK_WAV_PCM24 or BK_WAV_FLOAT32)"))),
    }
}

/// Encodes a buffer as a WAV file. On success `*out`/`*out_len` describe bytes to release with `bk_buffer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_encode_wav(
    buffer: *const BkAudioBuffer,
    format: i32,
    out_data: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    run(|| {
        let (o, n) = (out(out_data, "the bytes")?, out(out_len, "the length")?);
        let format = wav_format(format)?;
        let b = get_buffer(buffer)?;
        crate::ffi_handle::give_bytes(wav::encode_wav(&lock(&b), format).map_err(AudioError::fail)?, o, n);
        Ok(BK_OK)
    })
}

/// Writes a buffer to a WAV file (`path` is `len` bytes of UTF-8).
#[no_mangle]
pub unsafe extern "C" fn bk_audio_save_wav(
    buffer: *const BkAudioBuffer,
    path: *const c_char,
    len: usize,
    format: i32,
) -> i32 {
    run(|| {
        let p = named_path(path, len, "path")?;
        let path = p.display();
        let format = wav_format(format)?;
        let bytes = {
            let b = get_buffer(buffer)?;
            let b = lock(&b);
            wav::encode_wav(&b, format).map_err(AudioError::fail)?
        };
        std::fs::write(&p, bytes).map_err(|e| fail(BK_ERR_IO, format!("could not write {path}: {e}")))?;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ synthesis

fn waveform(wave: i32, pulse_width: f32) -> Result<Waveform, i32> {
    match wave {
        BK_WAVE_SINE => Ok(Waveform::Sine),
        BK_WAVE_SQUARE => Ok(Waveform::Square),
        BK_WAVE_TRIANGLE => Ok(Waveform::Triangle),
        BK_WAVE_SAW => Ok(Waveform::Saw),
        BK_WAVE_PULSE => Ok(Waveform::Pulse(pulse_width)),
        _ => Err(invalid(format!("{wave} is not a waveform (use a BK_WAVE_ constant)"))),
    }
}

/// A mono tone: `secs` seconds of `freq` Hz at `amplitude` (0 to 1). `pulse_width` (0 to 1) is used by `BK_WAVE_PULSE`.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_tone(
    wave: i32,
    pulse_width: f32,
    freq: f64,
    secs: f64,
    sample_rate: u32,
    amplitude: f32,
    out_buffer: *mut *mut BkAudioBuffer,
) -> i32 {
    run(|| {
        let o = out(out_buffer, "the new buffer")?;
        let w = waveform(wave, pulse_width)?;
        new_buffer(synth::tone(w, freq, secs, sample_rate, amplitude).map_err(AudioError::fail)?, o)
    })
}

/// A mono tone gliding from `from_hz` to `to_hz` (`BK_SWEEP_LINEAR` or `BK_SWEEP_EXPONENTIAL`).
#[no_mangle]
pub unsafe extern "C" fn bk_audio_sweep(
    wave: i32,
    pulse_width: f32,
    from_hz: f64,
    to_hz: f64,
    secs: f64,
    sample_rate: u32,
    amplitude: f32,
    curve: i32,
    out_buffer: *mut *mut BkAudioBuffer,
) -> i32 {
    run(|| {
        let o = out(out_buffer, "the new buffer")?;
        let w = waveform(wave, pulse_width)?;
        let c = match curve {
            BK_SWEEP_LINEAR => SweepCurve::Linear,
            BK_SWEEP_EXPONENTIAL => SweepCurve::Exponential,
            _ => return Err(invalid(format!("{curve} is not a sweep curve"))),
        };
        new_buffer(synth::sweep(w, from_hz, to_hz, secs, sample_rate, amplitude, c).map_err(AudioError::fail)?, o)
    })
}

/// Mono noise (`BK_NOISE_*`). The same seed gives the same noise.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_noise(
    kind: i32,
    secs: f64,
    sample_rate: u32,
    amplitude: f32,
    seed: u64,
    out_buffer: *mut *mut BkAudioBuffer,
) -> i32 {
    run(|| {
        let o = out(out_buffer, "the new buffer")?;
        let k = match kind {
            BK_NOISE_WHITE => NoiseKind::White,
            BK_NOISE_PINK => NoiseKind::Pink,
            BK_NOISE_BROWN => NoiseKind::Brown,
            _ => return Err(invalid(format!("{kind} is not a kind of noise"))),
        };
        new_buffer(synth::noise(k, secs, sample_rate, amplitude, seed).map_err(AudioError::fail)?, o)
    })
}

/// The frequency of a MIDI note number (69 is A4, 440 Hz; fractions are cents).
#[no_mangle]
pub extern "C" fn bk_audio_midi_frequency(note: f64) -> f64 {
    synth::midi_frequency(note)
}

/// The frequency of a note name such as "A4", "C#3" or "Bb2" (`len` bytes of UTF-8).
#[no_mangle]
pub unsafe extern "C" fn bk_audio_note_frequency(name: *const c_char, len: usize, out_hz: *mut f64) -> i32 {
    run(|| {
        let o = out(out_hz, "the frequency")?;
        *o = synth::note_frequency(text(name, len, "the note name")?).map_err(AudioError::fail)?;
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ measuring

/// The magnitude spectrum of the first `size` of `count` samples of one channel (zero-padded if there are fewer):
/// `size / 2 + 1` values, for the frequencies 0, rate / size, 2 * rate / size, ... up to half the sample rate, written to `magnitudes`
/// (as many as fit in `cap`), and how many there are to `*len`. A full-scale sine reads about 1.0. `size` is a power of two
/// from 2 to `BK_AUDIO_MAX_FFT_SIZE` (`BK_ERR_INVALID` otherwise). Interleaved stereo samples give wrong frequencies: mix a
/// buffer down first (`bk_audio_buffer_to_channels`).
#[no_mangle]
pub unsafe extern "C" fn bk_audio_spectrum(
    samples: *const f32,
    count: usize,
    size: usize,
    magnitudes: *mut f32,
    cap: usize,
    len: *mut usize,
) -> i32 {
    run(|| {
        let n = out(len, "the length")?;
        let data = slice(samples, count, "the samples")?;
        analysis::check_size(size).map_err(AudioError::fail)?;
        if cap > 0 {
            if magnitudes.is_null() {
                return Err(fail(BK_ERR_NULL, "the pointer for the magnitudes is null"));
            }
            let m = analysis::spectrum(data, size).map_err(AudioError::fail)?;
            // SAFETY: the caller promises room for `cap` values at `magnitudes`.
            unsafe { std::ptr::copy_nonoverlapping(m.as_ptr(), magnitudes, m.len().min(cap)) };
        }
        *n = size / 2 + 1;
        Ok(BK_OK)
    })
}

/// The strength of the component at `freq_hz` (any frequency, not only `bk_audio_spectrum`'s) in `count` samples of one
/// channel, to `*strength`. A full-scale sine at that frequency reads about 1.0. 0 for fewer than two samples, a rate of 0 or
/// a frequency that is not a number.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_goertzel(
    samples: *const f32,
    count: usize,
    sample_rate: u32,
    freq_hz: f64,
    strength: *mut f32,
) -> i32 {
    run(|| {
        let o = out(strength, "the strength")?;
        *o = analysis::goertzel(slice(samples, count, "the samples")?, sample_rate, freq_hz);
        Ok(BK_OK)
    })
}

/// The strongest frequency in a buffer (its channels averaged), measured over up to 65536 frames from the middle: 1 with it in
/// `*hz`, or 0 with 0 there when the buffer is silent or shorter than 256 frames (so 1 is not a failure; those are
/// negative). That is the strongest component, which in the sound of an instrument can be an overtone.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_buffer_dominant_frequency(buffer: *const BkAudioBuffer, hz: *mut f32) -> i32 {
    run(|| {
        let o = out(hz, "the frequency")?;
        let found = analysis::dominant_frequency(&snapshot(buffer)?);
        *o = found.unwrap_or(0.0);
        bool_result(found.is_some())
    })
}

// ------------------------------------------------------------------ mixer

/// A mixer rendering at `sample_rate` with 1 or 2 channels. Free it with `bk_mixer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_new(sample_rate: u32, channels: u16, out_mixer: *mut *mut BkMixer) -> i32 {
    run(|| {
        let o = out(out_mixer, "the new mixer")?;
        let m = Mixer::new(sample_rate, channels).map_err(AudioError::fail)?;
        *o = new_mixer(MixerRef::Own(Box::new(Mutex::new(m))));
        Ok(BK_OK)
    })
}

/// Frees a mixer handle. A soundboard keeps its mixer alive until the soundboard is freed too.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_free(m: *mut BkMixer) -> i32 {
    run(|| Ok(release(m as usize, "a mixer")))
}

/// The mixer's sample rate, channel count, and how many frames it has rendered. Any pointer may be null.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_info(
    m: *const BkMixer,
    sample_rate: *mut u32,
    channels: *mut u16,
    frames_rendered: *mut u64,
) -> i32 {
    run(|| {
        let (r, c, f) = mixer(m)?.with(|m| (m.sample_rate(), m.channels(), m.frames_rendered()));
        if let Some(p) = sample_rate.as_mut() {
            *p = r;
        }
        if let Some(p) = channels.as_mut() {
            *p = c;
        }
        if let Some(p) = frames_rendered.as_mut() {
            *p = f;
        }
        Ok(BK_OK)
    })
}

/// How many voices are playing, and the most there can be. Either pointer may be null.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_voices(m: *const BkMixer, playing: *mut usize, max: *mut usize) -> i32 {
    run(|| {
        let (n, mx) = mixer(m)?.with(|m| (m.voice_count(), m.max_voices()));
        if let Some(p) = playing.as_mut() {
            *p = n;
        }
        if let Some(p) = max.as_mut() {
            *p = mx;
        }
        Ok(BK_OK)
    })
}

/// Sets the most voices that play at once (1 to 1024).
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_set_max_voices(m: *mut BkMixer, n: usize) -> i32 {
    run(|| {
        mixer(m)?.with(|m| m.set_max_voices(n)).map_err(AudioError::fail)?;
        Ok(BK_OK)
    })
}

/// Loads a sound (converted once to the mixer's rate and to mono or stereo) and writes its id to `*sound`.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_load(m: *mut BkMixer, buffer: *const BkAudioBuffer, sound: *mut u64) -> i32 {
    run(|| {
        let o = out(sound, "the sound id")?;
        let src = get_buffer(buffer)?;
        let mx = mixer(m)?;
        let prepared = {
            let rate = mx.with(|m| m.sample_rate());
            let b = lock(&src);
            Mixer::prepare_sound(rate, &b).map_err(AudioError::fail)?
        };
        *o = mx.with(|m| m.add_prepared(prepared)).map_err(AudioError::fail)?.to_raw();
        Ok(BK_OK)
    })
}

/// Unloads a sound and stops its voices: 1 if it was loaded, 0 if not.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_unload(m: *mut BkMixer, sound: u64) -> i32 {
    run(|| bool_result(mixer(m)?.with(|m| m.unload(SoundId::from_raw(sound)))))
}

/// A loaded sound's length in frames of the mixer's rate: 1 if found, 0 if the id refers to nothing.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_sound_frames(m: *const BkMixer, sound: u64, frames: *mut usize) -> i32 {
    run(|| {
        let o = out(frames, "the length")?;
        match mixer(m)?.with(|m| m.sound_frames(SoundId::from_raw(sound))) {
            Some(n) => {
                *o = n;
                Ok(1)
            }
            None => Ok(0),
        }
    })
}

/// Fills `options` with the defaults: once, full volume, centred, own pitch, priority 128, into the master.
#[no_mangle]
pub unsafe extern "C" fn bk_play_options_default(options: *mut BkPlayOptions) -> i32 {
    run(|| {
        *out(options, "the options")? = play_options_out(&PlayOptions::default());
        Ok(BK_OK)
    })
}

fn play_options_out(p: &PlayOptions) -> BkPlayOptions {
    BkPlayOptions {
        volume: p.volume,
        pan: p.pan,
        pitch: p.pitch,
        loops: match p.looping {
            Loop::Off => 1,
            Loop::Forever => 0,
            Loop::Times(n) => n,
        },
        priority: p.priority as u32,
        bus: p.bus.index() as u32,
        loop_start: p.loop_start,
        loop_end: p.loop_end.unwrap_or(0),
        delay_frames: p.delay_frames,
        start_frame: p.start_frame,
        fade_in_frames: p.fade_in_frames,
    }
}

fn play_options_in(m: &Mixer, o: &BkPlayOptions) -> Result<PlayOptions, String> {
    if o.priority > 255 {
        return Err(format!("the priority must be from 0 to 255, not {}", o.priority));
    }
    let bus = m.bus_id(o.bus as usize).ok_or("that bus does not exist")?;
    Ok(PlayOptions {
        volume: o.volume,
        pan: o.pan,
        pitch: o.pitch,
        looping: match o.loops {
            0 => Loop::Forever,
            1 => Loop::Off,
            n => Loop::Times(n),
        },
        loop_start: o.loop_start,
        loop_end: if o.loop_end == 0 { None } else { Some(o.loop_end) },
        bus,
        priority: o.priority as u8,
        delay_frames: o.delay_frames,
        start_frame: o.start_frame,
        fade_in_frames: o.fade_in_frames,
    })
}

/// Plays a sound (`options` may be null for the defaults) and writes the voice's id to `*voice`.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_play(
    m: *mut BkMixer,
    sound: u64,
    options: *const BkPlayOptions,
    voice: *mut u64,
) -> i32 {
    run(|| {
        let o = out(voice, "the voice id")?;
        let given = options.as_ref().copied();
        let v = mixer(m)?
            .with(|m| {
                let opts = match &given {
                    Some(g) => play_options_in(m, g)?,
                    None => PlayOptions::default(),
                };
                m.play(SoundId::from_raw(sound), &opts)
            })
            .map_err(AudioError::fail)?;
        *o = v.to_raw();
        Ok(BK_OK)
    })
}

/// 1 if the voice is still there (playing, waiting to start, or paused), 0 if not.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_is_playing(m: *const BkMixer, voice: u64) -> i32 {
    run(|| bool_result(mixer(m)?.with(|m| m.is_playing(VoiceId::from_raw(voice)))))
}

/// Where a voice is in its sound, in frames: 1 if found, 0 if the voice has ended.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_position(m: *const BkMixer, voice: u64, frames: *mut f64) -> i32 {
    run(|| {
        let o = out(frames, "the position")?;
        match mixer(m)?.with(|m| m.position(VoiceId::from_raw(voice))) {
            Some(p) => {
                *o = p;
                Ok(1)
            }
            None => Ok(0),
        }
    })
}

/// Stops a voice, fading out over `fade_frames` (0: at once): 1 if it was there, 0 if not.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_stop(m: *mut BkMixer, voice: u64, fade_frames: usize) -> i32 {
    run(|| bool_result(mixer(m)?.with(|m| m.stop(VoiceId::from_raw(voice), fade_frames))))
}

/// Stops every voice.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_stop_all(m: *mut BkMixer, fade_frames: usize) -> i32 {
    run(|| {
        mixer(m)?.with(|m| m.stop_all(fade_frames));
        Ok(BK_OK)
    })
}

/// Pauses a voice: 1 if it was there, 0 if not.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_pause(m: *mut BkMixer, voice: u64) -> i32 {
    run(|| bool_result(mixer(m)?.with(|m| m.pause(VoiceId::from_raw(voice)))))
}

/// Resumes a paused voice: 1 if it was there, 0 if not.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_resume(m: *mut BkMixer, voice: u64) -> i32 {
    run(|| bool_result(mixer(m)?.with(|m| m.resume(VoiceId::from_raw(voice)))))
}

/// Changes a voice's volume (it glides): 1 if the voice was there, 0 if not.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_set_volume(m: *mut BkMixer, voice: u64, volume: f32) -> i32 {
    run(|| bool_result(mixer(m)?.with(|m| m.set_volume(VoiceId::from_raw(voice), volume)).map_err(AudioError::fail)?))
}

/// Changes a voice's pan: 1 if the voice was there, 0 if not.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_set_pan(m: *mut BkMixer, voice: u64, pan: f32) -> i32 {
    run(|| bool_result(mixer(m)?.with(|m| m.set_pan(VoiceId::from_raw(voice), pan)).map_err(AudioError::fail)?))
}

/// Changes a voice's pitch: 1 if the voice was there, 0 if not.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_set_pitch(m: *mut BkMixer, voice: u64, pitch: f64) -> i32 {
    run(|| bool_result(mixer(m)?.with(|m| m.set_pitch(VoiceId::from_raw(voice), pitch)).map_err(AudioError::fail)?))
}

/// Writes what happened to voices since the last call (oldest first, at most `cap`) and their number to `*count`.
/// Events that do not fit are kept for the next call.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_take_events(
    m: *mut BkMixer,
    events: *mut BkMixerEvent,
    cap: usize,
    count: *mut usize,
) -> i32 {
    run(|| {
        let n = out(count, "the count")?;
        if events.is_null() && cap > 0 {
            return Err(fail(BK_ERR_NULL, "the events array is null"));
        }
        let mx = mixer(m)?;
        let new = mx.with(|m| m.take_events());
        let mut pending = lock(&mx.pending);
        pending.extend(new.into_iter().map(|e| match e {
            MixerEvent::Finished(v) => BkMixerEvent { kind: BK_MIXER_EVENT_FINISHED, voice: v.to_raw() },
            MixerEvent::Stolen(v) => BkMixerEvent { kind: BK_MIXER_EVENT_STOLEN, voice: v.to_raw() },
        }));
        // The mixer keeps at most 4096; so does this queue, dropping the oldest, so an unread queue cannot grow forever.
        while pending.len() > 4096 {
            pending.pop_front();
        }
        let k = cap.min(pending.len());
        for (i, e) in pending.drain(..k).enumerate() {
            *events.add(i) = e;
        }
        *n = k;
        Ok(BK_OK)
    })
}

/// Adds a bus called `name` (1 to 64 bytes) that plays into bus `parent`, and writes its number to `*bus`.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_add_bus(
    m: *mut BkMixer,
    name: *const c_char,
    len: usize,
    parent: u32,
    bus: *mut u32,
) -> i32 {
    run(|| {
        let o = out(bus, "the bus number")?;
        let name = text(name, len, "the bus name")?;
        let id = mixer(m)?
            .with(|m| {
                let p = m.bus_id(parent as usize).ok_or("the parent bus does not exist")?;
                m.add_bus(name, p)
            })
            .map_err(AudioError::fail)?;
        *o = id.index() as u32;
        Ok(BK_OK)
    })
}

/// The number of the bus called `name`: 1 if found, 0 if there is none.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_bus_by_name(
    m: *const BkMixer,
    name: *const c_char,
    len: usize,
    bus: *mut u32,
) -> i32 {
    run(|| {
        let o = out(bus, "the bus number")?;
        let name = text(name, len, "the bus name")?;
        match mixer(m)?.with(|m| m.bus_by_name(name)) {
            Some(b) => {
                *o = b.index() as u32;
                Ok(1)
            }
            None => Ok(0),
        }
    })
}

/// How many buses there are, the master included (buses are numbered 0 to count - 1).
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_bus_count(m: *const BkMixer, count: *mut usize) -> i32 {
    run(|| {
        *out(count, "the count")? = mixer(m)?.with(|m| m.bus_count());
        Ok(BK_OK)
    })
}

/// A bus's name (written like `bk_last_error_message`: not zero-terminated; its full length goes to `*name_len`), its
/// parent's number (the master is its own parent), volume and mute. Any output pointer may be null.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_bus_info(
    m: *const BkMixer,
    bus: u32,
    name: *mut u8,
    cap: usize,
    name_len: *mut usize,
    parent: *mut u32,
    volume: *mut f32,
    muted: *mut i32,
) -> i32 {
    run(|| {
        let info = mixer(m)?.with(|m| {
            let id = m.bus_id(bus as usize)?;
            Some((
                m.bus_name(id)?.to_string(),
                m.bus_parent(id).map_or(0, |p| p.index() as u32),
                m.bus_volume(id)?,
                m.bus_muted(id)?,
            ))
        });
        let Some((n, p, v, mu)) = info else { return Err(invalid(format!("there is no bus {bus}"))) };
        let full = copy_out(&n, name, cap);
        if let Some(o) = name_len.as_mut() {
            *o = full;
        }
        if let Some(o) = parent.as_mut() {
            *o = p;
        }
        if let Some(o) = volume.as_mut() {
            *o = v;
        }
        if let Some(o) = muted.as_mut() {
            *o = mu as i32;
        }
        Ok(BK_OK)
    })
}

fn bus_call(m: *mut BkMixer, bus: u32, f: impl FnOnce(&mut Mixer, BusId) -> Result<(), AudioError>) -> i32 {
    run(|| {
        mixer(m)?
            .with(|m| {
                let id = m.bus_id(bus as usize).ok_or_else(|| AudioError::invalid(format!("there is no bus {bus}")))?;
                f(m, id)
            })
            .map_err(AudioError::fail)?;
        Ok(BK_OK)
    })
}

/// Sets a bus's volume (0 to 16).
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_set_bus_volume(m: *mut BkMixer, bus: u32, volume: f32) -> i32 {
    bus_call(m, bus, |m, b| m.set_bus_volume(b, volume))
}

/// Mutes (nonzero) or unmutes (0) a bus.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_set_bus_muted(m: *mut BkMixer, bus: u32, muted: i32) -> i32 {
    bus_call(m, bus, |m, b| m.set_bus_muted(b, muted != 0))
}

/// Sets the master volume (0 to 16).
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_set_master_volume(m: *mut BkMixer, volume: f32) -> i32 {
    bus_call(m, BK_BUS_MASTER, |m, _| m.set_master_volume(volume))
}

/// Turns the limiter on the master on (nonzero) or off, with its ceiling (linear) and release time in seconds.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_set_limiter(m: *mut BkMixer, on: i32, ceiling: f32, release_secs: f64) -> i32 {
    bus_call(m, BK_BUS_MASTER, |m, _| m.set_limiter(on != 0, ceiling, release_secs))
}

/// Renders the next `frames` frames into a new buffer.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_render(m: *mut BkMixer, frames: usize, out_buffer: *mut *mut BkAudioBuffer) -> i32 {
    run(|| {
        let o = out(out_buffer, "the new buffer")?;
        let b = mixer(m)?.with(|m| m.render(frames)).map_err(AudioError::fail)?;
        new_buffer(b, o)
    })
}

/// Renders into `out` (`count` interleaved samples: a whole number of frames).
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_render_into(m: *mut BkMixer, out_samples: *mut f32, count: usize) -> i32 {
    run(|| {
        let mx = mixer(m)?;
        if count == 0 {
            return Ok(BK_OK);
        }
        if out_samples.is_null() {
            return Err(fail(BK_ERR_NULL, "the output array is null"));
        }
        if count > crate::audio::BK_AUDIO_MAX_SAMPLES {
            return Err(invalid("that is too much audio to render at once"));
        }
        let o = std::slice::from_raw_parts_mut(out_samples, count);
        mx.with(|m| {
            if count % m.channels() as usize != 0 {
                return Err(invalid(format!(
                    "{count} samples is not a whole number of {}-channel frames",
                    m.channels()
                )));
            }
            m.render_into(o);
            Ok(BK_OK)
        })
    })
}

// ------------------------------------------------------------------ effects

/// Fills `effect` with the default settings of `kind` (a `BK_EFFECT_*`; the filter's default is a 1 kHz low-pass). Every
/// field is filled, so the struct can then be changed and passed to `bk_mixer_add_effect`.
#[no_mangle]
pub unsafe extern "C" fn bk_effect_default(kind: i32, effect: *mut BkEffect) -> i32 {
    run(|| {
        let o = out(effect, "the effect")?;
        let e = match kind {
            BK_EFFECT_FILTER => Effect::Filter(Filter::default()),
            BK_EFFECT_DELAY => Effect::Delay(Delay::default()),
            BK_EFFECT_REVERB => Effect::Reverb(Reverb::default()),
            BK_EFFECT_COMPRESSOR => Effect::Compressor(Compressor::default()),
            BK_EFFECT_DISTORTION => Effect::Distortion(Distortion::default()),
            BK_EFFECT_CHORUS => Effect::Chorus(Chorus::default()),
            _ => return Err(invalid(format!("{kind} is not an effect kind (use a BK_EFFECT_ constant)"))),
        };
        *o = effect_out(&e);
        Ok(BK_OK)
    })
}

/// Fills `effect` with a flanger: a chorus with one copy at about 3 ms and feedback.
#[no_mangle]
pub unsafe extern "C" fn bk_effect_flanger(effect: *mut BkEffect) -> i32 {
    run(|| {
        *out(effect, "the effect")? = effect_out(&Effect::Chorus(Chorus::flanger()));
        Ok(BK_OK)
    })
}

fn all_defaults() -> BkEffect {
    let (f, d, r, c, x, ch) = (
        Filter::default(),
        Delay::default(),
        Reverb::default(),
        Compressor::default(),
        Distortion::default(),
        Chorus::default(),
    );
    BkEffect {
        kind: 0,
        mix: 1.0,
        filter_kind: filter_kind_out(f.kind),
        freq_hz: f.freq_hz,
        q: f.q,
        gain_db: f.gain_db,
        time_secs: d.time_secs,
        feedback: d.feedback,
        damping_hz: d.damping_hz,
        ping_pong: d.ping_pong as i32,
        decay_secs: r.decay_secs,
        pre_delay_secs: r.pre_delay_secs,
        damping: r.damping,
        width: r.width,
        threshold_db: c.threshold_db,
        ratio: c.ratio,
        knee_db: c.knee_db,
        attack_secs: c.attack_secs,
        release_secs: c.release_secs,
        makeup_db: c.makeup_db,
        shape: BK_SHAPE_SOFT_CLIP,
        drive_db: x.drive_db,
        output_db: x.output_db,
        curve: std::ptr::null(),
        curve_len: 0,
        rate_hz: ch.rate_hz,
        depth_secs: ch.depth_secs,
        delay_secs: ch.delay_secs,
        voices: ch.voices as u32,
        spread: ch.spread,
    }
}

fn filter_kind_out(k: FilterKind) -> i32 {
    match k {
        FilterKind::LowPass => BK_FILTER_LOW_PASS,
        FilterKind::HighPass => BK_FILTER_HIGH_PASS,
        FilterKind::BandPass => BK_FILTER_BAND_PASS,
        FilterKind::Notch => BK_FILTER_NOTCH,
        FilterKind::Peak => BK_FILTER_PEAK,
        FilterKind::LowShelf => BK_FILTER_LOW_SHELF,
        FilterKind::HighShelf => BK_FILTER_HIGH_SHELF,
    }
}

/// The C form of an effect. A distortion's curve is not pointed at (`curve` is null); `curve_len` is its length.
fn effect_out(e: &Effect) -> BkEffect {
    let mut o = all_defaults();
    o.mix = e.mix();
    match e {
        Effect::Filter(f) => {
            o.kind = BK_EFFECT_FILTER;
            o.filter_kind = filter_kind_out(f.kind);
            o.freq_hz = f.freq_hz;
            o.q = f.q;
            o.gain_db = f.gain_db;
        }
        Effect::Delay(d) => {
            o.kind = BK_EFFECT_DELAY;
            o.time_secs = d.time_secs;
            o.feedback = d.feedback;
            o.damping_hz = d.damping_hz;
            o.ping_pong = d.ping_pong as i32;
        }
        Effect::Reverb(r) => {
            o.kind = BK_EFFECT_REVERB;
            o.decay_secs = r.decay_secs;
            o.pre_delay_secs = r.pre_delay_secs;
            o.damping = r.damping;
            o.width = r.width;
        }
        Effect::Compressor(c) => {
            o.kind = BK_EFFECT_COMPRESSOR;
            o.threshold_db = c.threshold_db;
            o.ratio = c.ratio;
            o.knee_db = c.knee_db;
            o.attack_secs = c.attack_secs;
            o.release_secs = c.release_secs;
            o.makeup_db = c.makeup_db;
        }
        Effect::Distortion(x) => {
            o.kind = BK_EFFECT_DISTORTION;
            o.drive_db = x.drive_db;
            o.output_db = x.output_db;
            match &x.shape {
                Shape::SoftClip => o.shape = BK_SHAPE_SOFT_CLIP,
                Shape::HardClip => o.shape = BK_SHAPE_HARD_CLIP,
                Shape::Foldback => o.shape = BK_SHAPE_FOLDBACK,
                Shape::Curve(c) => {
                    o.shape = BK_SHAPE_CURVE;
                    o.curve_len = c.len();
                }
            }
        }
        Effect::Chorus(c) => {
            o.kind = BK_EFFECT_CHORUS;
            o.rate_hz = c.rate_hz;
            o.depth_secs = c.depth_secs;
            o.delay_secs = c.delay_secs;
            o.feedback = c.feedback;
            o.voices = c.voices as u32;
            o.spread = c.spread;
        }
    }
    o
}

/// The Rust form of a C effect. Ranges are checked (and clamped) by the mixer.
unsafe fn effect_in(e: &BkEffect) -> Result<Effect, i32> {
    Ok(match e.kind {
        BK_EFFECT_FILTER => Effect::Filter(Filter {
            kind: match e.filter_kind {
                BK_FILTER_LOW_PASS => FilterKind::LowPass,
                BK_FILTER_HIGH_PASS => FilterKind::HighPass,
                BK_FILTER_BAND_PASS => FilterKind::BandPass,
                BK_FILTER_NOTCH => FilterKind::Notch,
                BK_FILTER_PEAK => FilterKind::Peak,
                BK_FILTER_LOW_SHELF => FilterKind::LowShelf,
                BK_FILTER_HIGH_SHELF => FilterKind::HighShelf,
                k => return Err(invalid(format!("{k} is not a filter kind (use a BK_FILTER_ constant)"))),
            },
            freq_hz: e.freq_hz,
            q: e.q,
            gain_db: e.gain_db,
            mix: e.mix,
        }),
        BK_EFFECT_DELAY => Effect::Delay(Delay {
            time_secs: e.time_secs,
            feedback: e.feedback,
            damping_hz: e.damping_hz,
            ping_pong: e.ping_pong != 0,
            mix: e.mix,
        }),
        BK_EFFECT_REVERB => Effect::Reverb(Reverb {
            decay_secs: e.decay_secs,
            pre_delay_secs: e.pre_delay_secs,
            damping: e.damping,
            width: e.width,
            mix: e.mix,
        }),
        BK_EFFECT_COMPRESSOR => Effect::Compressor(Compressor {
            threshold_db: e.threshold_db,
            ratio: e.ratio,
            knee_db: e.knee_db,
            attack_secs: e.attack_secs,
            release_secs: e.release_secs,
            makeup_db: e.makeup_db,
            mix: e.mix,
        }),
        BK_EFFECT_DISTORTION => Effect::Distortion(Distortion {
            shape: match e.shape {
                BK_SHAPE_SOFT_CLIP => Shape::SoftClip,
                BK_SHAPE_HARD_CLIP => Shape::HardClip,
                BK_SHAPE_FOLDBACK => Shape::Foldback,
                BK_SHAPE_CURVE => {
                    if e.curve_len > crate::audio::effects::BK_EFFECT_MAX_CURVE_POINTS {
                        return Err(invalid(format!(
                            "a curve has at most {} points",
                            crate::audio::effects::BK_EFFECT_MAX_CURVE_POINTS
                        )));
                    }
                    Shape::Curve(slice(e.curve, e.curve_len, "the curve")?.to_vec())
                }
                s => return Err(invalid(format!("{s} is not a distortion shape (use a BK_SHAPE_ constant)"))),
            },
            drive_db: e.drive_db,
            output_db: e.output_db,
            mix: e.mix,
        }),
        BK_EFFECT_CHORUS => Effect::Chorus(Chorus {
            rate_hz: e.rate_hz,
            depth_secs: e.depth_secs,
            delay_secs: e.delay_secs,
            feedback: e.feedback,
            voices: e.voices.min(255) as u8,
            spread: e.spread,
            mix: e.mix,
        }),
        k => return Err(invalid(format!("{k} is not an effect kind (use a BK_EFFECT_ constant)"))),
    })
}

fn target(m: &Mixer, kind: i32, id: u64) -> Result<EffectTarget, String> {
    match kind {
        BK_TARGET_VOICE => Ok(EffectTarget::Voice(VoiceId::from_raw(id))),
        BK_TARGET_BUS => u32::try_from(id)
            .ok()
            .and_then(|b| m.bus_id(b as usize))
            .map(EffectTarget::Bus)
            .ok_or_else(|| "that bus does not exist".to_string()),
        _ => Err(format!("{kind} is not an effect target (use BK_TARGET_VOICE or BK_TARGET_BUS)")),
    }
}

/// Effect ids for C: 0 is never one.
fn effect_raw(id: EffectId) -> u64 {
    id.0.wrapping_add(1)
}

fn effect_from_raw(raw: u64) -> EffectId {
    EffectId(raw.wrapping_sub(1))
}

/// Puts an effect on a voice (`BK_TARGET_VOICE`, `target` a voice id) or a bus (`BK_TARGET_BUS`, `target` a bus number),
/// at position `index` of its effects (0 is first; anything past the end, such as `SIZE_MAX`, is the end). Writes the
/// effect's id to `*id`.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_add_effect(
    m: *mut BkMixer,
    target_kind: i32,
    target_id: u64,
    index: usize,
    effect: *const BkEffect,
    id: *mut u64,
) -> i32 {
    run(|| {
        let o = out(id, "the effect id")?;
        let e = effect_in(effect.as_ref().ok_or_else(|| fail(BK_ERR_NULL, "the effect is null"))?)?;
        let made = mixer(m)?
            .with(|m| {
                let t = target(m, target_kind, target_id)?;
                m.insert_effect(t, index, e)
            })
            .map_err(AudioError::fail)?;
        *o = effect_raw(made);
        Ok(BK_OK)
    })
}

/// Changes an effect's settings (same kind; they glide): 1 if the effect was there, 0 if not.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_set_effect(m: *mut BkMixer, id: u64, effect: *const BkEffect) -> i32 {
    run(|| {
        let e = effect_in(effect.as_ref().ok_or_else(|| fail(BK_ERR_NULL, "the effect is null"))?)?;
        bool_result(mixer(m)?.with(|m| m.set_effect(effect_from_raw(id), e)).map_err(AudioError::fail)?)
    })
}

/// An effect's settings (as clamped): 1 if found, 0 if not. For a distortion with a curve, the curve's points are copied
/// to `curve` (at most `cap`) and `effect->curve_len` is the full count; `effect->curve` is set to null.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_get_effect(
    m: *const BkMixer,
    id: u64,
    effect: *mut BkEffect,
    curve: *mut f32,
    cap: usize,
) -> i32 {
    run(|| {
        let o = out(effect, "the effect")?;
        if curve.is_null() && cap > 0 {
            return Err(fail(BK_ERR_NULL, "the curve array is null"));
        }
        let Some(e) = mixer(m)?.with(|m| m.effect(effect_from_raw(id))) else { return Ok(0) };
        if let Effect::Distortion(Distortion { shape: Shape::Curve(c), .. }) = &e {
            let n = c.len().min(cap);
            if n > 0 {
                std::ptr::copy_nonoverlapping(c.as_ptr(), curve, n);
            }
        }
        *o = effect_out(&e);
        Ok(1)
    })
}

/// Bypasses an effect (nonzero) or brings it back (0): 1 if the effect was there, 0 if not.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_set_effect_bypassed(m: *mut BkMixer, id: u64, bypassed: i32) -> i32 {
    run(|| bool_result(mixer(m)?.with(|m| m.set_effect_bypassed(effect_from_raw(id), bypassed != 0))))
}

/// Whether an effect is bypassed, to `*bypassed`: 1 if the effect was found, 0 if not.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_effect_bypassed(m: *const BkMixer, id: u64, bypassed: *mut i32) -> i32 {
    run(|| {
        let o = out(bypassed, "the answer")?;
        match mixer(m)?.with(|m| m.effect_bypassed(effect_from_raw(id))) {
            Some(b) => {
                *o = b as i32;
                Ok(1)
            }
            None => Ok(0),
        }
    })
}

/// Takes an effect out (it fades out first): 1 if it was there, 0 if not.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_remove_effect(m: *mut BkMixer, id: u64) -> i32 {
    run(|| bool_result(mixer(m)?.with(|m| m.remove_effect(effect_from_raw(id)))))
}

/// The ids of a voice's or bus's effects, in order: at most `cap` to `ids`, and the full count to `*count`.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_effects(
    m: *const BkMixer,
    target_kind: i32,
    target_id: u64,
    ids: *mut u64,
    cap: usize,
    count: *mut usize,
) -> i32 {
    run(|| {
        let n = out(count, "the count")?;
        if ids.is_null() && cap > 0 {
            return Err(fail(BK_ERR_NULL, "the ids array is null"));
        }
        let list = mixer(m)?
            .with(|m| match target(m, target_kind, target_id) {
                Ok(t) => Ok(m.effects(t)),
                // a bus that does not exist has no effects, like a voice that has ended
                Err(_) if target_kind == BK_TARGET_BUS => Ok(Vec::new()),
                Err(e) => Err(e),
            })
            .map_err(invalid)?;
        for (i, id) in list.iter().take(cap).enumerate() {
            *ids.add(i) = effect_raw(*id);
        }
        *n = list.len();
        Ok(BK_OK)
    })
}

// ------------------------------------------------------------------ soundboard

fn new_board(mx: Arc<MixerObj>, board: Soundboard, problems: Vec<String>) -> *mut BkSoundboard {
    register(Obj::Board(Arc::new(BoardObj { board: Mutex::new(board), mixer: mx, problems }))) as *mut BkSoundboard
}

impl BoardObj {
    /// The board's lock is always taken before its mixer's.
    fn with<R>(&self, f: impl FnOnce(&mut Soundboard, &mut Mixer) -> R) -> R {
        let mut b = lock(&self.board);
        self.mixer.with(|m| f(&mut b, m))
    }
}

/// An empty soundboard called `name`, over mixer `m` (which it keeps alive).
#[no_mangle]
pub unsafe extern "C" fn bk_sound_board_new(
    m: *mut BkMixer,
    name: *const c_char,
    len: usize,
    out_board: *mut *mut BkSoundboard,
) -> i32 {
    run(|| {
        let o = out(out_board, "the new soundboard")?;
        let name = text(name, len, "the name")?;
        *o = new_board(mixer(m)?, Soundboard::new(name), Vec::new());
        Ok(BK_OK)
    })
}

/// Builds a soundboard over `m` from a layout file: its buses are added to the mixer and each pad's sound file is read
/// from next to the layout. Unless `trusted` is nonzero, sound paths must stay inside that folder. A pad whose file cannot
/// be read is still added, without a sound; `bk_sound_board_problems` lists those.
#[no_mangle]
pub unsafe extern "C" fn bk_sound_board_load(
    m: *mut BkMixer,
    path: *const c_char,
    len: usize,
    trusted: i32,
    out_board: *mut *mut BkSoundboard,
) -> i32 {
    run(|| {
        let o = out(out_board, "the new soundboard")?;
        let path = named_path(path, len, "path")?;
        let layout = Layout::load(&path).map_err(AudioError::fail)?;
        let base = path.parent().map(Path::to_path_buf).unwrap_or_default();
        build_board(m, &layout, &base, trusted != 0, o)
    })
}

/// Like `bk_sound_board_load`, from a layout's JSON text; sound files are found relative to `base_dir`.
#[no_mangle]
pub unsafe extern "C" fn bk_sound_board_from_json(
    m: *mut BkMixer,
    json: *const c_char,
    json_len: usize,
    base_dir: *const c_char,
    base_len: usize,
    trusted: i32,
    out_board: *mut *mut BkSoundboard,
) -> i32 {
    run(|| {
        let o = out(out_board, "the new soundboard")?;
        let layout = Layout::from_json(text(json, json_len, "the layout")?).map_err(AudioError::fail)?;
        let base = crate::ffi_imaging::opt_path(base_dir, base_len, "folder")?.unwrap_or_default();
        build_board(m, &layout, &base, trusted != 0, o)
    })
}

fn build_board(
    m: *mut BkMixer,
    layout: &Layout,
    base: &Path,
    trusted: bool,
    o: &mut *mut BkSoundboard,
) -> Result<i32, i32> {
    let mx = mixer(m)?;
    // the files are read and converted with the mixer free, so what is playing goes on
    let prepared =
        Soundboard::prepare(mx.with(|m| m.sample_rate()), layout, base, trusted).map_err(AudioError::fail)?;
    let (board, problems) = mx.with(|m| prepared.build(m)).map_err(AudioError::fail)?;
    *o = new_board(mx, board, problems);
    Ok(BK_OK)
}

/// Frees a soundboard (its pads' voices keep playing; the mixer handle is not freed).
#[no_mangle]
pub unsafe extern "C" fn bk_sound_board_free(b: *mut BkSoundboard) -> i32 {
    run(|| Ok(release(b as usize, "a soundboard")))
}

/// The problems met while loading the layout, one per line (written like `bk_last_error_message`; returns the full
/// length to `*len`). Empty for a board made with `bk_sound_board_new`.
#[no_mangle]
pub unsafe extern "C" fn bk_sound_board_problems(
    b: *const BkSoundboard,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    run(|| {
        let n = out(len, "the length")?;
        *n = copy_out(&board(b)?.problems.join("\n"), buf, cap);
        Ok(BK_OK)
    })
}

/// The soundboard's setup as layout JSON (the mixer's buses and the pads). On success `*out`/`*out_len` describe bytes to
/// release with `bk_buffer_free`.
#[no_mangle]
pub unsafe extern "C" fn bk_sound_board_to_json(
    b: *const BkSoundboard,
    out_data: *mut *mut u8,
    out_len: *mut usize,
) -> i32 {
    run(|| {
        let (o, n) = (out(out_data, "the bytes")?, out(out_len, "the length")?);
        crate::ffi_handle::give_bytes(board(b)?.with(|b, m| b.layout(m)).to_json().into_bytes(), o, n);
        Ok(BK_OK)
    })
}

/// Saves the setup as a layout file.
#[no_mangle]
pub unsafe extern "C" fn bk_sound_board_save(b: *const BkSoundboard, path: *const c_char, len: usize) -> i32 {
    run(|| {
        let path = named_path(path, len, "path")?;
        board(b)?.with(|b, m| b.layout(m)).save(&path).map_err(AudioError::fail)?;
        Ok(BK_OK)
    })
}

/// How many pads there are (numbered 0 to count - 1).
#[no_mangle]
pub unsafe extern "C" fn bk_sound_board_pad_count(b: *const BkSoundboard, count: *mut usize) -> i32 {
    run(|| {
        *out(count, "the count")? = lock(&board(b)?.board).pad_count();
        Ok(BK_OK)
    })
}

fn put_str(dst: &mut [u8], s: &str) {
    dst.fill(0);
    let n = s.len().min(dst.len() - 1);
    dst[..n].copy_from_slice(&s.as_bytes()[..n]);
}

fn get_str<'a>(src: &'a [u8], what: &str) -> Result<&'a str, i32> {
    let end = src.iter().position(|&c| c == 0).ok_or_else(|| invalid(format!("the {what} is not zero-terminated")))?;
    std::str::from_utf8(&src[..end]).map_err(|_| invalid(format!("the {what} is not UTF-8 text")))
}

fn pad_out(s: &PadSpec) -> BkPad {
    let mut p = BkPad {
        name: [0; 65],
        bus: [0; 65],
        file: [0; 1025],
        has_key: s.key.is_some() as i32,
        key: s.key.unwrap_or(0),
        mode: match s.mode {
            PadMode::OneShot => BK_PAD_ONE_SHOT,
            PadMode::Loop => BK_PAD_LOOP,
            PadMode::Hold => BK_PAD_HOLD,
        },
        volume: s.volume,
        pan: s.pan,
        pitch_semitones: s.pitch_semitones,
        polyphony: s.polyphony,
        choke_group: s.choke_group.map_or(-1, |g| g as i32),
        fade_out_ms: s.fade_out_ms,
    };
    put_str(&mut p.name, &s.name);
    put_str(&mut p.bus, &s.bus);
    put_str(&mut p.file, &s.file);
    p
}

fn pad_in(p: &BkPad) -> Result<PadSpec, i32> {
    Ok(PadSpec {
        name: get_str(&p.name, "pad name")?.to_string(),
        file: get_str(&p.file, "file path")?.to_string(),
        key: if p.has_key != 0 { Some(p.key) } else { None },
        mode: match p.mode {
            BK_PAD_ONE_SHOT => PadMode::OneShot,
            BK_PAD_LOOP => PadMode::Loop,
            BK_PAD_HOLD => PadMode::Hold,
            k => return Err(invalid(format!("{k} is not a pad mode (use a BK_PAD_ constant)"))),
        },
        volume: p.volume,
        pan: p.pan,
        pitch_semitones: p.pitch_semitones,
        polyphony: p.polyphony,
        choke_group: match p.choke_group {
            -1 => None,
            g @ 0..=255 => Some(g as u8),
            g => return Err(invalid(format!("the choke group must be from 0 to 255, or -1 for none, not {g}"))),
        },
        bus: get_str(&p.bus, "bus name")?.to_string(),
        fade_out_ms: p.fade_out_ms,
    })
}

/// Fills `pad` with the usual settings for a pad called `name`: one-shot, full volume, centred, four copies, the master,
/// a 10 ms fade-out, no key.
#[no_mangle]
pub unsafe extern "C" fn bk_pad_default(name: *const c_char, len: usize, pad: *mut BkPad) -> i32 {
    run(|| {
        let o = out(pad, "the pad")?;
        let name = text(name, len, "the name")?;
        if name.len() > BK_PAD_NAME_MAX {
            return Err(invalid("a pad name is 1 to 64 bytes"));
        }
        *o = pad_out(&PadSpec::new(name));
        Ok(BK_OK)
    })
}

/// Adds a pad, loading `sound` into the mixer for it (`sound` may be null for a pad with no sound yet). Writes the pad's
/// number to `*index`.
#[no_mangle]
pub unsafe extern "C" fn bk_sound_board_add_pad(
    b: *mut BkSoundboard,
    pad: *const BkPad,
    sound: *const BkAudioBuffer,
    index: *mut usize,
) -> i32 {
    run(|| {
        let o = out(index, "the pad number")?;
        let spec = pad_in(pad.as_ref().ok_or_else(|| fail(BK_ERR_NULL, "the pad is null"))?)?;
        let snd = if sound.is_null() { None } else { Some(snapshot(sound)?) };
        let obj = board(b)?;
        let rate = obj.mixer.with(|m| m.sample_rate());
        // converted with the mixer free; a bad pad is still told before a bad sound
        let sound = snd.map(|s| Mixer::prepare_sound(rate, &s)).transpose();
        *o = obj
            .with(|b, m| {
                b.check_new_pad(m, &spec)?;
                b.add_prepared_pad(m, spec, sound?)
            })
            .map_err(AudioError::fail)?;
        Ok(BK_OK)
    })
}

/// A pad's settings.
#[no_mangle]
pub unsafe extern "C" fn bk_sound_board_get_pad(b: *const BkSoundboard, index: usize, pad: *mut BkPad) -> i32 {
    run(|| {
        let o = out(pad, "the pad")?;
        let spec =
            lock(&board(b)?.board).pad(index).cloned().ok_or_else(|| invalid(format!("there is no pad {index}")))?;
        *o = pad_out(&spec);
        Ok(BK_OK)
    })
}

/// Changes a pad's settings (checked; if they are not valid nothing changes).
#[no_mangle]
pub unsafe extern "C" fn bk_sound_board_set_pad(b: *mut BkSoundboard, index: usize, pad: *const BkPad) -> i32 {
    run(|| {
        let spec = pad_in(pad.as_ref().ok_or_else(|| fail(BK_ERR_NULL, "the pad is null"))?)?;
        board(b)?.with(|b, m| b.update_pad(m, index, |s| *s = spec)).map_err(AudioError::fail)?;
        Ok(BK_OK)
    })
}

/// Gives a pad a (new) sound.
#[no_mangle]
pub unsafe extern "C" fn bk_sound_board_set_pad_sound(
    b: *mut BkSoundboard,
    index: usize,
    sound: *const BkAudioBuffer,
) -> i32 {
    run(|| {
        let snd = snapshot(sound)?;
        let obj = board(b)?;
        let rate = obj.mixer.with(|m| m.sample_rate());
        let sound = Mixer::prepare_sound(rate, &snd);
        obj.with(|b, m| {
            b.check_pad(index)?;
            b.set_prepared_pad_sound(m, index, sound?)
        })
        .map_err(AudioError::fail)?;
        Ok(BK_OK)
    })
}

/// 1 if the pad has a sound, 0 if not (or there is no such pad).
#[no_mangle]
pub unsafe extern "C" fn bk_sound_board_has_sound(b: *const BkSoundboard, index: usize) -> i32 {
    run(|| bool_result(lock(&board(b)?.board).has_sound(index)))
}

/// Removes a pad (its voices stop, its sound is unloaded; later pads move up by one).
#[no_mangle]
pub unsafe extern "C" fn bk_sound_board_remove_pad(b: *mut BkSoundboard, index: usize) -> i32 {
    run(|| {
        board(b)?.with(|b, m| b.remove_pad(m, index)).map_err(AudioError::fail)?;
        Ok(BK_OK)
    })
}

/// Presses a pad: 1 and the voice it started in `*voice` (which may be null), or 0 if it started nothing (no sound, or a
/// loop pad that this press stopped).
#[no_mangle]
pub unsafe extern "C" fn bk_sound_board_press(b: *mut BkSoundboard, index: usize, voice: *mut u64) -> i32 {
    run(|| match board(b)?.with(|b, m| b.press(m, index)).map_err(AudioError::fail)? {
        Some(v) => {
            if let Some(o) = voice.as_mut() {
                *o = v.to_raw();
            }
            Ok(1)
        }
        None => Ok(0),
    })
}

/// Releases a pad (a hold pad stops).
#[no_mangle]
pub unsafe extern "C" fn bk_sound_board_release(b: *mut BkSoundboard, index: usize) -> i32 {
    run(|| {
        board(b)?.with(|b, m| b.release(m, index)).map_err(AudioError::fail)?;
        Ok(BK_OK)
    })
}

/// Presses every pad bound to `key`: their numbers go to `pads` (at most `cap`) and the full count to `*count`. If the
/// mixer refused one (every voice busy with something more important), the others are still pressed, the outputs are
/// still written, and the result is `BK_ERR_INVALID` with the first refusal as the message.
#[no_mangle]
pub unsafe extern "C" fn bk_sound_board_press_key(
    b: *mut BkSoundboard,
    key: u32,
    pads: *mut usize,
    cap: usize,
    count: *mut usize,
) -> i32 {
    run(|| {
        let n = out(count, "the count")?;
        if pads.is_null() && cap > 0 {
            return Err(fail(BK_ERR_NULL, "the pads array is null"));
        }
        let (pressed, error) = board(b)?.with(|b, m| b.press_key(m, key));
        for (i, p) in pressed.iter().take(cap).enumerate() {
            *pads.add(i) = *p;
        }
        *n = pressed.len();
        match error {
            Some(e) => Err(e.fail()),
            None => Ok(BK_OK),
        }
    })
}

/// Releases every pad bound to `key`.
#[no_mangle]
pub unsafe extern "C" fn bk_sound_board_release_key(b: *mut BkSoundboard, key: u32) -> i32 {
    run(|| {
        board(b)?.with(|b, m| b.release_key(m, key));
        Ok(BK_OK)
    })
}

/// Stops a pad's sound (with the pad's fade-out).
#[no_mangle]
pub unsafe extern "C" fn bk_sound_board_stop_pad(b: *mut BkSoundboard, index: usize) -> i32 {
    run(|| {
        board(b)?.with(|b, m| b.stop_pad(m, index)).map_err(AudioError::fail)?;
        Ok(BK_OK)
    })
}

/// Stops every pad.
#[no_mangle]
pub unsafe extern "C" fn bk_sound_board_stop_all(b: *mut BkSoundboard) -> i32 {
    run(|| {
        board(b)?.with(|b, m| b.stop_all(m));
        Ok(BK_OK)
    })
}

/// 1 if the pad is sounding, 0 if not.
#[no_mangle]
pub unsafe extern "C" fn bk_sound_board_is_active(b: *const BkSoundboard, index: usize) -> i32 {
    run(|| bool_result(board(b)?.with(|b, m| b.is_active(m, index))))
}

// ------------------------------------------------------------------ streams

fn new_stream(d: StreamDecoder, o: &mut *mut BkAudioStream) -> Result<i32, i32> {
    let obj = StreamObj { state: Mutex::new(StreamState::Decoder(Box::new(d))), info: Mutex::new(None) };
    *o = register(Obj::Stream(Arc::new(obj))) as *mut BkAudioStream;
    Ok(BK_OK)
}

/// Opens a file for streaming (`path` is `len` bytes, the system's): WAV, AIFF, CAF, FLAC, Ogg Vorbis or MP3. Only
/// the headers are read now. `BK_ERR_IO` if the file cannot be opened, `BK_ERR_DECODE` if it is not audio this library
/// streams, `BK_ERR_UNSUPPORTED` for a recognised format that is not supported.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_stream_open(
    path: *const c_char,
    len: usize,
    out_stream: *mut *mut BkAudioStream,
) -> i32 {
    bk_audio_stream_open_ctl(path, len, std::ptr::null(), out_stream)
}

/// `bk_audio_stream_open` with a control (null: none): finding an MP3's first frame past junk checks its cancel flag,
/// and a cancelled call gives `BK_ERR_CANCELLED` (0.36).
#[no_mangle]
pub unsafe extern "C" fn bk_audio_stream_open_ctl(
    path: *const c_char,
    len: usize,
    control: *const BkControl,
    out_stream: *mut *mut BkAudioStream,
) -> i32 {
    run(|| {
        let o = out(out_stream, "the new stream")?;
        let p = named_path(path, len, "path")?;
        let path = p.display();
        let meta = std::fs::metadata(&p).map_err(|e| fail(BK_ERR_IO, format!("could not open {path}: {e}")))?;
        if !meta.is_file() {
            return Err(fail(BK_ERR_IO, format!("{path} is not a file")));
        }
        let run = control_runner(control)?;
        new_stream(StreamDecoder::open_on(&p, &run).map_err(AudioError::fail)?, o)
    })
}

/// Streams from file bytes in memory (they are copied; memory use is the file's size). `BK_ERR_DECODE` if they are not
/// audio this library streams.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_stream_open_memory(
    data: *const u8,
    len: usize,
    out_stream: *mut *mut BkAudioStream,
) -> i32 {
    bk_audio_stream_open_memory_ctl(data, len, std::ptr::null(), out_stream)
}

/// `bk_audio_stream_open_memory` with a control (null: none), as `bk_audio_stream_open_ctl` (0.36).
#[no_mangle]
pub unsafe extern "C" fn bk_audio_stream_open_memory_ctl(
    data: *const u8,
    len: usize,
    control: *const BkControl,
    out_stream: *mut *mut BkAudioStream,
) -> i32 {
    run(|| {
        let o = out(out_stream, "the new stream")?;
        if data.is_null() && len > 0 {
            return Err(fail(BK_ERR_NULL, "the data pointer is null"));
        }
        let d = crate::bytes(data, len).ok_or_else(|| invalid("that length is too large"))?;
        let run = control_runner(control)?;
        new_stream(StreamDecoder::from_bytes_on(d.to_vec(), &run).map_err(AudioError::fail)?, o)
    })
}

/// Frees a stream handle. A voice playing the stream goes on playing (with `BK_STREAM_READ_MANUAL` nothing reads it
/// any more, so it soon waits in silence until stopped).
#[no_mangle]
pub unsafe extern "C" fn bk_audio_stream_free(s: *mut BkAudioStream) -> i32 {
    run(|| Ok(release(s as usize, "an audio stream")))
}

/// The stream's sample rate, channel count and length in frames (-1 if the file does not say) as the file has them. Any
/// pointer may be null. Works in every state: once played, it reports what the file had.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_stream_info(
    s: *const BkAudioStream,
    sample_rate: *mut u32,
    channels: *mut u16,
    frames: *mut i64,
) -> i32 {
    run(|| {
        let obj = stream_obj(s)?;
        let st = lock(&obj.state);
        let (r, c, f) = match &*st {
            StreamState::Decoder(d) => (d.sample_rate(), d.channels(), d.frames()),
            _ => {
                let i = lock(&obj.info).ok_or_else(|| invalid("that stream has no information"))?;
                (i.0, i.1, i.2)
            }
        };
        if let Some(p) = sample_rate.as_mut() {
            *p = r;
        }
        if let Some(p) = channels.as_mut() {
            *p = c;
        }
        if let Some(p) = frames.as_mut() {
            *p = f.map_or(-1, |f| f.min(i64::MAX as u64) as i64);
        }
        Ok(BK_OK)
    })
}

/// The file's format (`wav`, `aiff`, `caf`, `flac`, `ogg` or `mp3`), copied to `buf` (at most `cap` bytes, not
/// zero-terminated); its full length goes to `*len`.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_stream_format(
    s: *const BkAudioStream,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    run(|| {
        let n = out(len, "the length")?;
        let obj = stream_obj(s)?;
        let f = match &*lock(&obj.state) {
            StreamState::Decoder(d) => d.format(),
            _ => lock(&obj.info).map_or("", |i| i.3),
        };
        *n = copy_out(f, buf, cap);
        Ok(BK_OK)
    })
}

fn with_decoder<R>(s: *const BkAudioStream, f: impl FnOnce(&mut StreamDecoder) -> Result<R, i32>) -> Result<R, i32> {
    let obj = stream_obj(s)?;
    let mut st = lock(&obj.state);
    match &mut *st {
        StreamState::Decoder(d) => f(d),
        _ => Err(invalid("that stream has been played: it can no longer be read or seeked as a decoder")),
    }
}

/// Decodes up to `cap_frames` frames (interleaved, `channels` samples each) into `out_samples` and writes how many to
/// `*frames_read`; 0 means the end. Only for a stream that has not been played. `BK_ERR_DECODE` if the file could not
/// be read at all; damage later in the file ends the stream early instead (see `bk_audio_stream_error`).
#[no_mangle]
pub unsafe extern "C" fn bk_audio_stream_read(
    s: *mut BkAudioStream,
    out_samples: *mut f32,
    cap_frames: usize,
    frames_read: *mut usize,
) -> i32 {
    run(|| {
        let w = out(frames_read, "the count")?;
        if out_samples.is_null() && cap_frames > 0 {
            return Err(fail(BK_ERR_NULL, "the output array is null"));
        }
        with_decoder(s, |d| {
            let ch = d.channels() as usize;
            let fits = matches!(cap_frames.checked_mul(ch), Some(n) if n <= isize::MAX as usize / 4);
            if !fits {
                return Err(invalid("that many frames cannot be held in memory"));
            }
            let mut got = Vec::with_capacity(cap_frames.min(65536) * ch);
            let n = d.read(&mut got, cap_frames).map_err(AudioError::fail)?;
            if n > 0 {
                std::ptr::copy_nonoverlapping(got.as_ptr(), out_samples, n * ch);
            }
            *w = n;
            Ok(BK_OK)
        })
    })
}

/// Goes to frame `frame` (at the file's rate; past the end goes to the end): the next read gives that frame. Only for a
/// stream that has not been played (a playing stream is moved with `bk_mixer_seek`).
#[no_mangle]
pub unsafe extern "C" fn bk_audio_stream_seek(s: *mut BkAudioStream, frame: u64) -> i32 {
    bk_audio_stream_seek_ctl(s, frame, std::ptr::null())
}

/// `bk_audio_stream_seek` with a control (null: none): walking an MP3's frames to the target and decoding up to it
/// check its cancel flag. A cancelled seek gives `BK_ERR_CANCELLED`; one cancelled under way leaves the stream at
/// frame 0, one cancelled before it starts where it was (0.36).
#[no_mangle]
pub unsafe extern "C" fn bk_audio_stream_seek_ctl(s: *mut BkAudioStream, frame: u64, control: *const BkControl) -> i32 {
    run(|| {
        let run = control_runner(control)?;
        with_decoder(s, |d| d.seek_on(frame, &run).map(|_| BK_OK).map_err(AudioError::fail))
    })
}

/// What ended the stream early, if anything (the file is damaged or cut short there, or reading it failed), copied to
/// `buf` (at most `cap` bytes, not zero-terminated); its full length goes to `*len` (0: no error).
#[no_mangle]
pub unsafe extern "C" fn bk_audio_stream_error(
    s: *const BkAudioStream,
    buf: *mut u8,
    cap: usize,
    len: *mut usize,
) -> i32 {
    run(|| {
        let n = out(len, "the length")?;
        let obj = stream_obj(s)?;
        let msg = match &*lock(&obj.state) {
            StreamState::Decoder(d) => d.damage().map(str::to_string),
            StreamState::Playing(Some(h)) => h.status().error,
            StreamState::Playing(None) => None,
            StreamState::Failed(e) => Some(e.clone()),
        };
        *n = copy_out(msg.as_deref().unwrap_or(""), buf, cap);
        Ok(BK_OK)
    })
}

/// How the stream is doing.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_stream_status(s: *const BkAudioStream, status: *mut BkStreamStatus) -> i32 {
    run(|| {
        let st = out(status, "the status")?;
        let obj = stream_obj(s)?;
        let frames = |f: Option<u64>| f.map_or(-1, |f| f.min(i64::MAX as u64) as i64);
        *st = match &*lock(&obj.state) {
            StreamState::Decoder(d) => BkStreamStatus {
                state: BK_STREAM_DECODER,
                finished: d.is_finished() as i32,
                has_error: d.damage().is_some() as i32,
                frames: frames(d.frames()),
                position: d.position(),
                ..Default::default()
            },
            StreamState::Playing(Some(h)) => {
                let s = h.status();
                BkStreamStatus {
                    state: if h.is_closed() { BK_STREAM_CLOSED } else { BK_STREAM_PLAYING },
                    finished: s.finished as i32,
                    has_error: s.error.is_some() as i32,
                    buffered_frames: s.buffered_frames as u64,
                    capacity_frames: s.capacity_frames as u64,
                    underruns: s.underruns,
                    frames: frames(s.frames),
                    position: 0,
                }
            }
            StreamState::Playing(None) => BkStreamStatus { state: BK_STREAM_PLAYING, frames: -1, ..Default::default() },
            StreamState::Failed(_) => {
                BkStreamStatus { state: BK_STREAM_CLOSED, finished: 1, has_error: 1, frames: -1, ..Default::default() }
            }
        };
        Ok(BK_OK)
    })
}

/// Reads and decodes until the stream's buffer is full (for `BK_STREAM_READ_MANUAL`; with a reader thread it is
/// harmless). Returns 1 if there may be more to do later, 0 once everything has been read (until a seek on the voice
/// asks for more) or the voice has ended. `BK_ERR_INVALID` for a stream that has not been played.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_stream_pump(s: *mut BkAudioStream) -> i32 {
    run(|| {
        let obj = stream_obj(s)?;
        // The handle is cloned so the reading happens without the handle's lock held.
        let h = match &*lock(&obj.state) {
            StreamState::Decoder(_) => return Err(invalid("that stream has not been played yet")),
            StreamState::Playing(Some(h)) => h.clone(),
            StreamState::Playing(None) | StreamState::Failed(_) => return Ok(0),
        };
        Ok((h.pump() && !h.is_closed()) as i32)
    })
}

/// Fills `options` with the defaults: half a second read ahead, by a reader thread.
#[no_mangle]
pub unsafe extern "C" fn bk_stream_options_default(options: *mut BkStreamOptions) -> i32 {
    run(|| {
        let o = out(options, "the options")?;
        let d = StreamOptions::default();
        *o = BkStreamOptions { buffer_seconds: d.buffer_seconds, reading: BK_STREAM_READ_THREAD };
        Ok(BK_OK)
    })
}

/// Plays a stream in a mixer voice (`options` and `stream_options` may be null for the defaults) and writes the voice's
/// id to `*voice`. The voice is like any other: stop, pause, volume, pan, pitch, effects, buses and `bk_mixer_seek`.
///
/// The start of the stream is read before this returns, without the mixer locked, so a mixer that is playing through an
/// output is not interrupted. The stream must not have been played already. If the options are refused, the stream
/// stays a decoder; once it has been handed over, a failure (every voice busy with something more important, say) leaves
/// it `BK_STREAM_CLOSED` with the message in `bk_audio_stream_error`.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_play_stream(
    m: *mut BkMixer,
    s: *mut BkAudioStream,
    options: *const BkPlayOptions,
    stream_options: *const BkStreamOptions,
    voice: *mut u64,
) -> i32 {
    run(|| {
        let o = out(voice, "the voice id")?;
        let given = options.as_ref().copied();
        let so = match stream_options.as_ref() {
            None => StreamOptions::default(),
            Some(g) => StreamOptions {
                buffer_seconds: g.buffer_seconds,
                reading: match g.reading {
                    BK_STREAM_READ_THREAD => StreamReading::Thread,
                    BK_STREAM_READ_MANUAL => StreamReading::Manual,
                    r => return Err(invalid(format!("{r} is not a way of reading a stream"))),
                },
            },
        };
        let mx = mixer(m)?;
        // a short lock: the rate and the options (their bus is looked up in the mixer)
        let (rate, opts) = mx
            .with(|m| -> Result<_, String> {
                let opts = match &given {
                    Some(g) => play_options_in(m, g)?,
                    None => PlayOptions::default(),
                };
                Ok((m.sample_rate(), opts))
            })
            .map_err(invalid)?;
        let obj = stream_obj(s)?;
        let dec = {
            let mut st = lock(&obj.state);
            match &*st {
                StreamState::Decoder(d) => Mixer::check_stream(rate, d, &opts, &so).map_err(invalid)?,
                _ => return Err(invalid("that stream has been played already (open it again to play it again)")),
            }
            let info = match &*st {
                StreamState::Decoder(d) => (d.sample_rate(), d.channels(), d.frames(), d.format()),
                _ => unreachable!(),
            };
            *lock(&obj.info) = Some(info);
            match std::mem::replace(&mut *st, StreamState::Playing(None)) {
                StreamState::Decoder(d) => *d,
                _ => unreachable!(),
            }
        };
        // the slow part, with no lock held
        let played = Mixer::prepare_stream(rate, dec, &opts, &so).and_then(|p| mx.with(|m| m.add_prepared_stream(p)));
        let mut st = lock(&obj.state);
        match played {
            Ok((v, h)) => {
                *st = StreamState::Playing(Some(h));
                *o = v.to_raw();
                Ok(BK_OK)
            }
            Err(e) => {
                *st = StreamState::Failed(e.message.clone());
                Err(e.fail())
            }
        }
    })
}

/// Moves a voice to frame `frame` of its sound (a stream reads again from there, and the voice waits until it has).
/// Returns 1 if the voice was there, 0 if not; `BK_ERR_INVALID` for a frame past the end.
#[no_mangle]
pub unsafe extern "C" fn bk_mixer_seek(m: *mut BkMixer, voice: u64, frame: usize) -> i32 {
    run(|| bool_result(mixer(m)?.with(|m| m.seek(VoiceId::from_raw(voice), frame)).map_err(AudioError::fail)?))
}

// ------------------------------------------------------------------ output

fn new_output(r: Result<AudioOutput, AudioError>, o: &mut *mut BkAudioOutput) -> Result<i32, i32> {
    let a = r.map_err(AudioError::fail)?;
    *o = register(Obj::Output(Arc::new(Mutex::new(Some(a))))) as *mut BkAudioOutput;
    Ok(BK_OK)
}

/// Opens the system's default sound output (CoreAudio, ALSA or WASAPI) and starts it. `BK_ERR_DEVICE` if there is none.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_output_start_default(out_output: *mut *mut BkAudioOutput) -> i32 {
    run(|| {
        let o = out(out_output, "the new output")?;
        new_output(AudioOutput::start_default(), o)
    })
}

/// Starts an output with no sound card behind it: blocks are pulled in real time and thrown away.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_output_start_silent(
    sample_rate: u32,
    channels: u16,
    out_output: *mut *mut BkAudioOutput,
) -> i32 {
    run(|| {
        let o = out(out_output, "the new output")?;
        new_output(AudioOutput::start_silent(sample_rate, channels), o)
    })
}

/// Stops the output and frees it. Mixer handles taken from it stay usable (for rendering by hand) until freed.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_output_free(o: *mut BkAudioOutput) -> i32 {
    run(|| Ok(release(o as usize, "an audio output")))
}

fn with_output<R>(o: *const BkAudioOutput, f: impl FnOnce(&AudioOutput) -> R) -> Result<R, i32> {
    let arc = output(o)?;
    let guard = lock(&arc);
    // An output that is being freed on another thread is gone already.
    let a = guard.as_ref().ok_or_else(|| fail(BK_ERR_HANDLE, "that audio output was freed"))?;
    Ok(f(a))
}

/// The output's sample rate and channel count. Either pointer may be null.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_output_info(
    o: *const BkAudioOutput,
    sample_rate: *mut u32,
    channels: *mut u16,
) -> i32 {
    run(|| {
        let (r, c) = with_output(o, |a| (a.sample_rate(), a.channels()))?;
        if let Some(p) = sample_rate.as_mut() {
            *p = r;
        }
        if let Some(p) = channels.as_mut() {
            *p = c;
        }
        Ok(BK_OK)
    })
}

/// How the audio thread has been doing.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_output_status(o: *const BkAudioOutput, status: *mut BkOutputStatus) -> i32 {
    run(|| {
        let st = out(status, "the status")?;
        let s = with_output(o, |a| a.status())?;
        *st = BkOutputStatus { callbacks: s.callbacks, frames: s.frames, contended: s.contended, panics: s.panics };
        Ok(BK_OK)
    })
}

/// A mixer handle for the output's mixer: everything `bk_mixer_*` does then changes what plays. Free it with
/// `bk_mixer_free` (each call makes a new handle). Keep calls on it short: while one runs, the audio thread's next block
/// is silent.
#[no_mangle]
pub unsafe extern "C" fn bk_audio_output_mixer(o: *mut BkAudioOutput, out_mixer: *mut *mut BkMixer) -> i32 {
    run(|| {
        let om = out(out_mixer, "the mixer")?;
        let shared = with_output(o, |a| a.shared())?;
        *om = new_mixer(MixerRef::Output(shared));
        Ok(BK_OK)
    })
}

/// How many audio handles of every kind are live (for finding leaks).
#[no_mangle]
pub extern "C" fn bk_audio_live_handles() -> usize {
    catch_unwind(|| table(|t| t.len())).unwrap_or(0)
}

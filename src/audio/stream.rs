//! Streaming: playing long files while they are read, instead of decoding them whole into memory first.
//!
//! Two layers:
//!
//! - [`StreamDecoder`] reads an audio file a piece at a time. It gives the same samples as decoding the whole file with
//!   [`decode`](super::decode::decode), in pieces of any size, and it can seek. Memory use does not grow with the
//!   length of the file.
//! - [`Mixer::play_stream`](super::mixer::Mixer::play_stream) plays a `StreamDecoder` as a voice: it can be paused,
//!   stopped, faded, panned, pitched, looped, seeked and sent through effects and buses like any other voice. Reading
//!   and decoding happen on another thread (a reader thread the library starts, or your own thread calling
//!   [`StreamHandle::pump`]) and fill a ring of blocks; the audio thread only takes finished blocks from the ring, so it
//!   never waits for the disk or the decoder. If the ring runs dry (an *underrun*), the voice holds its place and is
//!   silent until there is more; the count of frames lost that way is in [`StreamStatus::underruns`].
//!
//! **Formats.** WAV (every kind the decoder reads, ADPCM included), AIFF, AIFF-C, CAF, FLAC, Ogg Vorbis and MP3 all
//! stream and seek. Seeking is to the exact frame: the decoders start a little before the target where they have to
//! (MP3's bit reservoir and filter bank, Vorbis's overlapping blocks) so the samples from the target on are the ones a
//! whole decode has. Formats that cannot be decoded at all (AAC, ALAC, Opus, Matroska, WMA) cannot be streamed either.
//!
//! **Damage.** A file that is damaged or cut short part way plays up to the damage, as a whole decode does; the stream
//! then ends, and [`StreamDecoder::damage`] (or [`StreamStatus::error`]) says what happened. A file with no audio at all
//! before the damage is an error when it is first read.

use super::buffer::{AudioBuffer, BK_AUDIO_MAX_CHANNELS};
use super::decode::cancelled_after;
use super::decode::detect_format;
use super::flac::FlacStream;
use super::mixer::{Loop, PlayOptions};
use super::mp3::Mp3Stream;
use super::pcm::PcmStream;
use super::resample::StreamResampler;
use super::source::{FileSource, MemSource, Source, Window};
use super::vorbis::VorbisStream;
use super::{aiff, caf, wav};
use super::{cancel, AudioError};
use crate::Runner;
use std::collections::VecDeque;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, MutexGuard};
use std::thread::JoinHandle;
use std::time::Duration;

impl Source for Box<dyn Source> {
    fn len(&self) -> u64 {
        (**self).len()
    }
    fn read_at(&mut self, pos: u64, buf: &mut [u8]) -> Result<usize, String> {
        (**self).read_at(pos, buf)
    }
}

type Src = Box<dyn Source>;

enum Inner {
    Pcm(PcmStream<Src>),
    Flac(FlacStream<Src>),
    Mp3(Box<Mp3Stream<Src>>),
    Vorbis(Box<VorbisStream<Src>>),
}

impl Inner {
    fn next(&mut self, out: &mut Vec<f32>) -> Result<bool, String> {
        match self {
            Inner::Pcm(s) => s.next(out),
            Inner::Flac(s) => s.next(out),
            Inner::Mp3(s) => s.next(out),
            Inner::Vorbis(s) => s.next(out),
        }
    }

    fn seek(&mut self, frame: u64) -> Result<u64, String> {
        match self {
            Inner::Pcm(s) => Ok(s.seek(frame)),
            Inner::Flac(s) => s.seek(frame),
            Inner::Mp3(s) => s.seek(frame),
            Inner::Vorbis(s) => s.seek(frame),
        }
    }
}

/// An audio file read a piece at a time. See the [module documentation](self).
pub struct StreamDecoder {
    inner: Inner,
    format: &'static str,
    sample_rate: u32,
    channels: u16,
    frames: Option<u64>,
    /// Decoded samples not read yet: `buf[at..]`.
    buf: Vec<f32>,
    at: usize,
    position: u64,
    ended: bool,
    damage: Option<String>,
    /// Something has been read (or a seek has moved away from the start): a failure from here on is damage part way,
    /// not a file that cannot be read.
    started: bool,
}

/// The decoders parse untrusted bytes: a bug in one is an error for that file, not a crash.
fn guarded<T>(f: impl FnOnce() -> Result<T, String>) -> Result<T, String> {
    catch_unwind(AssertUnwindSafe(f))
        .unwrap_or_else(|_| Err("the audio file could not be read (the decoder failed on it)".to_string()))
}

impl StreamDecoder {
    /// Opens a file for streaming. Only its headers are read now.
    pub fn open(path: impl AsRef<std::path::Path>) -> Result<StreamDecoder, AudioError> {
        let path = path.as_ref();
        let src = FileSource::open(path).map_err(AudioError::io)?;
        guarded(|| Self::from_source(Box::new(src))).map_err(|e| AudioError::decode(e).in_file(path))
    }

    /// [`open`](StreamDecoder::open) with a [`Runner`]'s cancel flag (0.36): finding the first frame of an MP3 past
    /// junk or tags checks it as it goes; a cancelled call gives an error of kind
    /// [`Cancelled`](crate::ErrorKind::Cancelled).
    pub fn open_on(path: impl AsRef<std::path::Path>, runner: &Runner) -> Result<StreamDecoder, AudioError> {
        if runner.cancelled() {
            return Err(AudioError::cancelled());
        }
        let got = cancel::on(runner, || Self::open(path));
        cancelled_after(got, runner)
    }

    /// Streams from bytes already in memory (mostly useful for testing: memory use is the file's size).
    pub fn from_bytes(data: Vec<u8>) -> Result<StreamDecoder, AudioError> {
        guarded(|| Self::from_source(Box::new(MemSource(data)))).map_err(AudioError::decode)
    }

    /// [`from_bytes`](StreamDecoder::from_bytes) with a [`Runner`]'s cancel flag, as
    /// [`open_on`](StreamDecoder::open_on) (0.36).
    pub fn from_bytes_on(data: Vec<u8>, runner: &Runner) -> Result<StreamDecoder, AudioError> {
        if runner.cancelled() {
            return Err(AudioError::cancelled());
        }
        let got = cancel::on(runner, || Self::from_bytes(data));
        cancelled_after(got, runner)
    }

    fn from_source(src: Src) -> Result<StreamDecoder, String> {
        let mut win = Window::new(src);
        if win.len() == 0 {
            return Err("the audio file is empty".to_string());
        }
        let head = win.get(0, 64)?.to_vec();
        let mut format = detect_format(&head);
        if head.starts_with(b"ID3") && head.len() >= 10 {
            // an ID3 tag in front of FLAC or MP3: which one is after the tag
            let size = head[6..10].iter().fold(0u64, |a, &b| (a << 7) | (b & 0x7F) as u64);
            let at = 10 + size + if head[5] & 0x10 != 0 { 10 } else { 0 };
            if win.exact(at, 4)?.as_deref() == Some(b"fLaC") {
                format = Some("flac");
            }
        }
        let inner = match format {
            Some("wav") => Inner::Pcm(PcmStream::new_checked(win, wav::layout)?),
            Some("aiff") => Inner::Pcm(PcmStream::new_checked(win, aiff::layout)?),
            Some("caf") => Inner::Pcm(PcmStream::new_checked(win, caf::layout)?),
            Some("flac") => Inner::Flac(FlacStream::open(win)?),
            Some("ogg") => Inner::Vorbis(Box::new(VorbisStream::open(win)?)),
            Some("mp3") => Inner::Mp3(Box::new(Mp3Stream::open(win)?)),
            Some("mp4") => return Err("MP4/M4A files (AAC, ALAC) are not supported yet".to_string()),
            Some("matroska") => return Err("Matroska/WebM files are not supported yet".to_string()),
            _ => {
                return Err(
                    "this is not a recognised audio file (WAV, AIFF, CAF, FLAC, Ogg Vorbis and MP3 are supported)"
                        .to_string(),
                )
            }
        };
        let (format, sample_rate, channels, frames) = match &inner {
            Inner::Pcm(s) => {
                let l = s.layout();
                let name = match format {
                    Some("aiff") => "aiff",
                    Some("caf") => "caf",
                    _ => "wav",
                };
                (name, l.sample_rate, l.channels, s.total())
            }
            Inner::Flac(s) => ("flac", s.sample_rate(), s.channels(), s.total()),
            Inner::Mp3(s) => ("mp3", s.sample_rate(), s.channels(), s.total()),
            Inner::Vorbis(s) => ("ogg", s.sample_rate(), s.channels(), s.total()),
        };
        if channels == 0 || channels > BK_AUDIO_MAX_CHANNELS as usize {
            return Err(format!("the file has {channels} channels (1 to {BK_AUDIO_MAX_CHANNELS} are handled)"));
        }
        // the same check every decoded buffer gets
        AudioBuffer::new(sample_rate, channels as u16).map_err(|e| e.message)?;
        Ok(StreamDecoder {
            inner,
            format,
            sample_rate,
            channels: channels as u16,
            frames,
            buf: Vec::new(),
            at: 0,
            position: 0,
            ended: false,
            damage: None,
            started: false,
        })
    }

    /// `"wav"`, `"aiff"`, `"caf"`, `"flac"`, `"ogg"` or `"mp3"`.
    pub fn format(&self) -> &'static str {
        self.format
    }

    /// Frames per second.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Channels per frame.
    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// How many frames the file holds, when it says so in its headers (WAV, AIFF, CAF always; FLAC when the encoder
    /// wrote it; MP3 when there is an information frame with the count; Ogg Vorbis from its last page). A file cut
    /// short holds fewer than it says.
    pub fn frames(&self) -> Option<u64> {
        self.frames
    }

    /// The next frame [`read`](StreamDecoder::read) gives.
    pub fn position(&self) -> u64 {
        self.position
    }

    /// Whether the end has been reached.
    pub fn is_finished(&self) -> bool {
        self.ended && self.at >= self.buf.len()
    }

    /// Why the stream ended early, if it did: the file is damaged or cut short at that point.
    pub fn damage(&self) -> Option<&str> {
        self.damage.as_deref()
    }

    /// Decodes more into `buf`. False at the end.
    fn fill(&mut self) -> Result<bool, String> {
        if self.ended {
            return Ok(false);
        }
        if self.at > 0 {
            self.buf.drain(..self.at);
            self.at = 0;
        }
        let before = self.buf.len();
        let inner = &mut self.inner;
        let buf = &mut self.buf;
        match guarded(|| inner.next(buf)) {
            Ok(true) => {
                let ch = self.channels as usize;
                self.buf.truncate(before + (self.buf.len() - before) / ch * ch);
                for s in &mut self.buf[before..] {
                    if !s.is_finite() {
                        *s = 0.0;
                    }
                }
                if self.buf.len() > before {
                    self.started = true;
                }
                Ok(true)
            }
            Ok(false) => {
                self.ended = true;
                Ok(false)
            }
            Err(e) => {
                self.buf.truncate(before);
                self.ended = true;
                if !self.started {
                    return Err(e);
                }
                self.damage = Some(e);
                Ok(false)
            }
        }
    }

    /// Appends up to `max_frames` frames (interleaved) to `out`. Returns how many; 0 means the end. An error means the
    /// file could not be read at all (there was no audio before the damage).
    pub fn read(&mut self, out: &mut Vec<f32>, max_frames: usize) -> Result<usize, AudioError> {
        let ch = self.channels as usize;
        while self.buf.len() - self.at < ch && self.fill().map_err(AudioError::decode)? {}
        let n = ((self.buf.len() - self.at) / ch).min(max_frames);
        out.extend_from_slice(&self.buf[self.at..self.at + n * ch]);
        self.at += n * ch;
        self.position += n as u64;
        Ok(n)
    }

    /// Reads up to `max_frames` frames as a buffer. None at the end.
    pub fn read_buffer(&mut self, max_frames: usize) -> Result<Option<AudioBuffer>, AudioError> {
        let mut out = Vec::new();
        let n = self.read(&mut out, max_frames)?;
        if n == 0 {
            return Ok(None);
        }
        AudioBuffer::from_samples(self.sample_rate, self.channels, out).map(Some)
    }

    /// Goes to frame `frame` (a frame past the end goes to the end). The next read gives that frame.
    pub fn seek(&mut self, frame: u64) -> Result<(), AudioError> {
        self.seek_text(frame).map_err(AudioError::decode)
    }

    /// [`seek`](StreamDecoder::seek) with a [`Runner`]'s cancel flag (0.36): walking an MP3's frames to the target
    /// and decoding from the block before it check it as they go. A cancelled seek gives an error of kind
    /// [`Cancelled`](crate::ErrorKind::Cancelled): one cancelled under way leaves the stream at its start (frame 0),
    /// one cancelled before it starts where it was.
    pub fn seek_on(&mut self, frame: u64, runner: &Runner) -> Result<(), AudioError> {
        if runner.cancelled() {
            return Err(AudioError::cancelled());
        }
        let got = cancel::on(runner, || self.seek(frame));
        match cancelled_after(got, runner) {
            Err(e) if e.is_cancelled() => {
                // the decoder may have stopped anywhere: start again from the beginning (no walk, so no cancel)
                let _ = self.seek(0);
                Err(e)
            }
            other => other,
        }
    }

    fn seek_text(&mut self, frame: u64) -> Result<(), String> {
        let inner = &mut self.inner;
        let got = guarded(|| inner.seek(frame))?;
        self.buf.clear();
        self.at = 0;
        self.ended = false;
        self.damage = None;
        self.started = frame > 0;
        self.position = got;
        let ch = self.channels as usize;
        // skip from the start of the block the decoder went to
        while self.position < frame {
            cancel::check()?;
            if self.buf.len() - self.at < ch && !self.fill()? {
                break;
            }
            let n = ((self.buf.len() - self.at) / ch).min((frame - self.position) as usize);
            self.at += n * ch;
            self.position += n as u64;
        }
        Ok(())
    }
}

impl std::fmt::Debug for StreamDecoder {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamDecoder")
            .field("format", &self.format)
            .field("sample_rate", &self.sample_rate)
            .field("channels", &self.channels)
            .field("frames", &self.frames)
            .field("position", &self.position)
            .field("damage", &self.damage)
            .finish()
    }
}

impl<S: Source> PcmStream<S> {
    fn new_checked(
        mut win: Window<S>,
        layout: fn(&mut Window<S>) -> Result<super::pcm::Layout, String>,
    ) -> Result<Self, String> {
        let l = layout(&mut win)?;
        Ok(PcmStream::new(win, l))
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// the ring between the reader and the audio thread

/// Frames in one block of the ring.
pub(crate) const BLOCK_FRAMES: usize = 1024;

/// How a segment of the ring ends (see [`Block`]).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SegEnd {
    /// The segment goes on in the next block.
    No,
    /// A loop pass ends here, at this frame of the sound (the loop's end, or the end of the sound if that comes first);
    /// the next pass starts at the loop start.
    Wrap(u64),
    /// The sound ends here: it has this many frames.
    Finish(u64),
}

/// A block of the ring: frames `start ..` of the sound at the mixer's rate, from loop pass `pass`, made for seek
/// generation `gen`. Each pass starts one frame early (at its start minus one), so interpolation has the frame before.
pub(crate) struct Block {
    pub gen: u32,
    pub pass: u64,
    pub start: u64,
    pub frames: usize,
    pub data: Vec<f32>,
    pub end: SegEnd,
}

impl Block {
    fn empty(channels: usize) -> Block {
        Block {
            gen: 0,
            pass: 0,
            start: 0,
            frames: 0,
            data: Vec::with_capacity(BLOCK_FRAMES * channels),
            end: SegEnd::No,
        }
    }
}

/// What the reader is asked to do: start from frame `start` (after a seek), with this many loop passes still to come
/// (`None`: forever; `Some(0)`: play on to the end).
#[derive(Clone, Copy, Debug)]
pub(crate) struct Request {
    pub gen: u32,
    pub start: u64,
    pub loops_left: Option<u32>,
}

/// What a stream's reader and its voice share. The ring's slots are only ever locked by one side at a time (the
/// reader fills the slot after `tail`, the voice empties the slot at `head`), so neither side ever waits on a lock.
pub(crate) struct Ring {
    slots: Vec<Mutex<Block>>,
    head: AtomicUsize,
    tail: AtomicUsize,
    pub channels: usize,
    /// The voice has gone (stopped, ended, or the mixer was dropped): the reader stops.
    pub closed: AtomicBool,
    /// The seek generation the voice wants: blocks of other generations are thrown away.
    gen: AtomicU32,
    request: Mutex<Option<Request>>,
    underruns: AtomicU64,
    /// The reader has given the last block (until a seek).
    finished: AtomicBool,
    error: Mutex<Option<String>>,
    /// The sound's length at the mixer's rate, once known.
    total: AtomicU64,
}

fn lock<T>(m: &Mutex<T>) -> MutexGuard<'_, T> {
    m.lock().unwrap_or_else(|p| p.into_inner())
}

const UNKNOWN: u64 = u64::MAX;

impl Ring {
    fn new(blocks: usize, channels: usize) -> Ring {
        Ring {
            slots: (0..blocks).map(|_| Mutex::new(Block::empty(channels))).collect(),
            head: AtomicUsize::new(0),
            tail: AtomicUsize::new(0),
            channels,
            closed: AtomicBool::new(false),
            gen: AtomicU32::new(0),
            request: Mutex::new(None),
            underruns: AtomicU64::new(0),
            finished: AtomicBool::new(false),
            error: Mutex::new(None),
            total: AtomicU64::new(UNKNOWN),
        }
    }

    fn len(&self) -> usize {
        self.tail.load(Ordering::Acquire).wrapping_sub(self.head.load(Ordering::Acquire))
    }

    /// (Reader) Puts a block in the ring, giving back an empty one to fill next. False if the ring is full.
    fn push(&self, block: &mut Block) -> bool {
        let tail = self.tail.load(Ordering::Relaxed);
        if tail.wrapping_sub(self.head.load(Ordering::Acquire)) >= self.slots.len() {
            return false;
        }
        std::mem::swap(&mut *lock(&self.slots[tail % self.slots.len()]), block);
        self.tail.store(tail.wrapping_add(1), Ordering::Release);
        true
    }

    /// (Voice) Takes the oldest block, putting `spare` in its place. False if the ring is empty.
    fn pop(&self, spare: &mut Block) -> bool {
        let head = self.head.load(Ordering::Relaxed);
        if head == self.tail.load(Ordering::Acquire) {
            return false;
        }
        std::mem::swap(&mut *lock(&self.slots[head % self.slots.len()]), spare);
        self.head.store(head.wrapping_add(1), Ordering::Release);
        true
    }
}

// ---------------------------------------------------------------------------------------------------------------------
// the reader side

/// How a stream is read.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum StreamReading {
    /// A reader thread the library starts (it stops when the voice ends).
    Thread,
    /// Your program calls [`StreamHandle::pump`] often enough (at least a few times per buffer's length).
    Manual,
}

/// How to stream.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct StreamOptions {
    /// How much audio is read ahead, in seconds (0.05 to 30). More survives longer stalls; less starts faster and
    /// seeks with less wasted reading.
    pub buffer_seconds: f64,
    /// Who reads the stream ahead.
    pub reading: StreamReading,
}

impl Default for StreamOptions {
    fn default() -> Self {
        StreamOptions { buffer_seconds: 0.5, reading: StreamReading::Thread }
    }
}

/// How a stream is doing.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct StreamStatus {
    /// Frames read ahead and waiting in the ring, and how many it holds.
    pub buffered_frames: usize,
    /// How many frames the ring holds.
    pub capacity_frames: usize,
    /// Frames the voice had to wait for (silence, with the place held) because the ring was empty.
    pub underruns: u64,
    /// The reader has read to the end (it starts again after a seek, or on a loop).
    pub finished: bool,
    /// What ended the stream early: the file is damaged or cut short there, or reading it failed.
    pub error: Option<String>,
    /// The sound's length at the mixer's rate, once known.
    pub frames: Option<u64>,
}

/// The reader's plan: which pass it is on and where that pass ends.
struct Plan {
    gen: u32,
    pass: u64,
    /// The next frame to put in the ring.
    cursor: u64,
    /// This pass wraps to the loop start (rather than playing on to the end).
    wraps: bool,
    /// Passes still to come after this one (None: forever).
    loops_left: Option<u32>,
}

/// Fills a stream's ring: decodes, converts to the mixer's rate (and to stereo when there are more channels), and
/// cuts the result into blocks for each loop pass.
pub(crate) struct Feeder {
    dec: StreamDecoder,
    res: StreamResampler,
    in_channels: usize,
    ring: Arc<Ring>,
    looping: bool,
    loop_start: u64,
    loop_end: Option<u64>,
    plan: Plan,
    block: Block,
    /// Converted frames not yet put in a block: `ready[used..]`.
    ready: Vec<f32>,
    used: usize,
    scratch: Vec<f32>,
    done: bool,
}

impl Feeder {
    fn new(dec: StreamDecoder, rate: u32, ring: Arc<Ring>, options: &PlayOptions) -> Feeder {
        let in_channels = dec.channels() as usize;
        let res = StreamResampler::new(in_channels, dec.sample_rate(), rate);
        let out_channels = ring.channels;
        let mut f = Feeder {
            dec,
            res,
            in_channels,
            ring,
            looping: options.looping != Loop::Off,
            loop_start: options.loop_start as u64,
            loop_end: options.loop_end.map(|e| e as u64),
            plan: Plan { gen: 0, pass: 0, cursor: 0, wraps: false, loops_left: None },
            block: Block::empty(out_channels),
            ready: Vec::new(),
            used: 0,
            scratch: Vec::new(),
            done: false,
        };
        let loops_left = match options.looping {
            Loop::Off => Some(0),
            Loop::Forever => None,
            Loop::Times(n) => Some(n.saturating_sub(1)),
        };
        f.start(Request { gen: 0, start: options.start_frame as u64, loops_left });
        f
    }

    /// Starts a pass at `start` (pass 0 after a seek or at the start; later passes at the loop start).
    fn begin_pass(&mut self, start: u64) {
        let from = start.saturating_sub(1); // the frame before, for interpolation
        let src = self.res.seek(from);
        let ok = match self.dec.seek(src) {
            Ok(()) => true,
            Err(e) => {
                *lock(&self.ring.error) = Some(e.message);
                false
            }
        };
        self.res.set_input_start(self.dec.position());
        if !ok {
            self.res.finish();
        }
        self.ready.clear();
        self.used = 0;
        self.plan.cursor = from;
        self.plan.wraps = self.looping && self.plan.loops_left != Some(0);
        self.block.gen = self.plan.gen;
        self.block.pass = self.plan.pass;
        self.block.start = from;
        self.block.frames = 0;
        self.block.data.clear();
        self.block.end = SegEnd::No;
    }

    fn start(&mut self, r: Request) {
        self.plan.gen = r.gen;
        self.plan.pass = 0;
        self.plan.loops_left = r.loops_left;
        self.done = false;
        self.ring.finished.store(false, Ordering::Release);
        self.begin_pass(r.start);
    }

    /// Converted frames, at least one, into `ready`. False at the end of the sound.
    fn more(&mut self) -> Result<bool, String> {
        if self.used > 0 {
            self.ready.drain(..self.used * self.ring.channels);
            self.used = 0;
        }
        loop {
            self.scratch.clear();
            let n = self.res.pull(&mut self.scratch, BLOCK_FRAMES);
            if n > 0 {
                if self.in_channels > 2 {
                    // mixed down the way a loaded sound is (after the rate conversion)
                    let b = AudioBuffer::from_samples(self.res_rate(), self.in_channels as u16, self.scratch.clone())
                        .and_then(|b| b.to_channels(2))
                        .map_err(|e| e.message)?;
                    self.ready.extend_from_slice(b.samples());
                } else {
                    self.ready.extend_from_slice(&self.scratch);
                }
                return Ok(true);
            }
            if self.res.done() || (self.res.finished() && n == 0) {
                if let Some(t) = self.res.total_out() {
                    self.ring.total.store(t, Ordering::Release);
                }
                return Ok(false);
            }
            let mut input = std::mem::take(&mut self.scratch);
            input.clear();
            let got = match self.dec.read(&mut input, 4096) {
                Ok(n) => n,
                Err(e) => {
                    *lock(&self.ring.error) = Some(e.message);
                    0
                }
            };
            if got == 0 {
                if let Some(d) = self.dec.damage() {
                    *lock(&self.ring.error) = Some(d.to_string());
                }
                self.res.finish();
            } else {
                self.res.push(&input);
            }
            self.scratch = input;
        }
    }

    fn res_rate(&self) -> u32 {
        // only used to build a buffer for the channel mix-down; any valid rate does
        self.dec.sample_rate().max(1000)
    }

    /// Ends the current block with `end` and starts the next one.
    fn finish_block(&mut self, end: SegEnd) -> bool {
        self.block.end = end;
        let next_start = self.block.start + self.block.frames as u64;
        let mut spare = Block::empty(0);
        std::mem::swap(&mut spare, &mut self.block);
        let mut b = spare;
        if !self.ring.push(&mut b) {
            // full: keep it and try again later
            std::mem::swap(&mut b, &mut self.block);
            return false;
        }
        // `b` is now the empty block the ring gave back
        b.gen = self.plan.gen;
        b.pass = self.plan.pass;
        b.start = next_start;
        b.frames = 0;
        b.data.clear();
        b.end = SegEnd::No;
        self.block = b;
        true
    }

    /// Does reading work until the ring is full or the stream is done. Returns whether there is more to do later.
    pub fn pump(&mut self) -> Result<bool, AudioError> {
        let ch = self.ring.channels;
        loop {
            let request = lock(&self.ring.request).take();
            if let Some(r) = request {
                self.start(r);
            }
            if self.done || self.ring.closed.load(Ordering::Acquire) {
                return Ok(false);
            }
            // a finished block that did not fit last time
            if self.block.end != SegEnd::No || self.block.frames == BLOCK_FRAMES {
                let end = self.block.end;
                if !self.finish_block(end) {
                    return Ok(true);
                }
                if end != SegEnd::No {
                    self.after_segment(end);
                    continue;
                }
            }
            if self.ring.len() >= self.ring.slots.len() {
                return Ok(true);
            }
            // fill the block
            let stop_at = if self.plan.wraps { self.loop_end } else { None };
            while self.block.frames < BLOCK_FRAMES {
                if stop_at.is_some_and(|e| self.plan.cursor >= e) {
                    self.block.end = SegEnd::Wrap(self.plan.cursor);
                    break;
                }
                let avail = self.ready.len() / ch - self.used;
                if avail == 0 {
                    if !self.more()? {
                        let at = self.plan.cursor;
                        self.block.end = if self.plan.wraps && at > self.loop_start {
                            SegEnd::Wrap(at)
                        } else {
                            SegEnd::Finish(self.res.total_out().unwrap_or(at))
                        };
                        break;
                    }
                    continue;
                }
                let mut n = avail.min(BLOCK_FRAMES - self.block.frames);
                if let Some(e) = stop_at {
                    n = n.min((e - self.plan.cursor) as usize);
                }
                let from = self.used * ch;
                self.block.data.extend_from_slice(&self.ready[from..from + n * ch]);
                self.block.frames += n;
                self.used += n;
                self.plan.cursor += n as u64;
            }
            let end = self.block.end;
            if !self.finish_block(end) {
                return Ok(true);
            }
            if end != SegEnd::No {
                self.after_segment(end);
            }
        }
    }

    fn after_segment(&mut self, end: SegEnd) {
        match end {
            SegEnd::Wrap(at) => {
                if self.loop_end.is_none_or_greater(at) {
                    self.loop_end = Some(at);
                }
                self.plan.pass += 1;
                if let Some(n) = self.plan.loops_left.as_mut() {
                    *n = n.saturating_sub(1);
                }
                self.begin_pass(self.loop_start);
            }
            SegEnd::Finish(_) => {
                self.done = true;
                self.ring.finished.store(true, Ordering::Release);
            }
            SegEnd::No => {}
        }
    }
}

trait NoneOrGreater {
    fn is_none_or_greater(&self, v: u64) -> bool;
}

impl NoneOrGreater for Option<u64> {
    fn is_none_or_greater(&self, v: u64) -> bool {
        match self {
            None => true,
            Some(x) => *x > v,
        }
    }
}

/// A stream being played: ask it how it is doing, and (with [`StreamReading::Manual`]) do its reading.
#[derive(Clone)]
pub struct StreamHandle {
    ring: Arc<Ring>,
    feeder: Arc<Mutex<Feeder>>,
}

impl StreamHandle {
    /// Reads and decodes until the ring is full (or the stream has ended). Returns whether there may be more to do
    /// later: false once everything has been read (until a seek on the voice asks for more) or the voice has ended.
    /// With [`StreamReading::Thread`] the reader thread does this, and calling it as well is harmless.
    pub fn pump(&self) -> bool {
        let mut f = lock(&self.feeder);
        match guarded(|| f.pump().map_err(|e| e.message)) {
            Ok(more) => more,
            Err(e) => {
                *lock(&self.ring.error) = Some(e);
                f.done = true;
                self.ring.finished.store(true, Ordering::Release);
                false
            }
        }
    }

    /// How the stream is doing.
    pub fn status(&self) -> StreamStatus {
        let total = self.ring.total.load(Ordering::Acquire);
        StreamStatus {
            buffered_frames: self.ring.len().min(self.ring.slots.len()) * BLOCK_FRAMES,
            capacity_frames: self.ring.slots.len() * BLOCK_FRAMES,
            underruns: self.ring.underruns.load(Ordering::Relaxed),
            finished: self.ring.finished.load(Ordering::Acquire),
            error: lock(&self.ring.error).clone(),
            frames: (total != UNKNOWN).then_some(total),
        }
    }

    /// Whether the voice playing it has ended.
    pub fn is_closed(&self) -> bool {
        self.ring.closed.load(Ordering::Acquire)
    }
}

impl std::fmt::Debug for StreamHandle {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("StreamHandle").field("status", &self.status()).field("closed", &self.is_closed()).finish()
    }
}

/// A stream made ready to play: its ring is filled and (for [`StreamReading::Thread`]) its reader is running. Made by
/// [`Mixer::prepare_stream`](super::mixer::Mixer::prepare_stream) and played by
/// [`Mixer::add_prepared_stream`](super::mixer::Mixer::add_prepared_stream).
pub struct PreparedStream {
    pub(crate) source: StreamSource,
    pub(crate) handle: StreamHandle,
    pub(crate) options: PlayOptions,
    pub(crate) sample_rate: u32,
    pub(crate) total: Option<u64>,
}

impl PreparedStream {
    /// The handle for status and manual reading.
    pub fn handle(&self) -> &StreamHandle {
        &self.handle
    }
}

/// The reader thread: keeps the ring full until the voice goes. It sleeps a fraction of the ring's length between
/// turns, so the audio thread never has to wake it.
struct ReaderThread {
    stop: Arc<AtomicBool>,
    join: Option<JoinHandle<()>>,
}

impl Drop for ReaderThread {
    fn drop(&mut self) {
        self.stop.store(true, Ordering::Release);
        if let Some(j) = self.join.take() {
            if j.thread().id() != std::thread::current().id() {
                let _ = j.join();
            }
        }
    }
}

pub(crate) fn prepare(
    dec: StreamDecoder,
    sample_rate: u32,
    options: &PlayOptions,
    stream_options: &StreamOptions,
) -> Result<PreparedStream, String> {
    let secs = stream_options.buffer_seconds;
    if !secs.is_finite() || !(0.05..=30.0).contains(&secs) {
        return Err(format!("the stream buffer must be 0.05 to 30 seconds, not {secs}"));
    }
    let channels = (dec.channels() as usize).min(2);
    let total = dec.frames().map(|f| {
        if dec.sample_rate() == sample_rate {
            f
        } else {
            ((f as u128 * sample_rate as u128 + dec.sample_rate() as u128 / 2) / dec.sample_rate() as u128) as u64
        }
    });
    let wanted = secs * sample_rate as f64;
    let base = ((wanted / BLOCK_FRAMES as f64).ceil() as usize).max(4);
    // Each loop pass starts a new block, so a pass boundary leaves at most one block part empty: give the ring one more
    // block for each pass that fits in the buffer's length (no more than the passes' own blocks, for loops shorter than
    // the buffer, and up to 8 times the plain size; shorter loops than that can still underrun).
    let mut blocks = base;
    if options.looping != Loop::Off {
        if let Some(end) = options.loop_end.map(|e| e as u64).or(total) {
            let len = end.saturating_sub(options.loop_start as u64).max(1);
            let per_pass = (len as usize + 1).div_ceil(BLOCK_FRAMES);
            let passes = (wanted / len as f64).ceil().min(1e6) as usize + 1;
            let needed = passes.saturating_mul(per_pass).min(base.saturating_add(passes));
            blocks = blocks.max(needed).min(base * 8);
        }
    }
    let ring = Arc::new(Ring::new(blocks, channels));
    if let Some(t) = total {
        ring.total.store(t, Ordering::Release);
    }
    let feeder = Arc::new(Mutex::new(Feeder::new(dec, sample_rate, ring.clone(), options)));
    let handle = StreamHandle { ring: ring.clone(), feeder: feeder.clone() };
    // fill the ring now, on this thread, so the voice has sound from its first block
    handle.pump();
    let thread = if stream_options.reading == StreamReading::Thread {
        let stop = Arc::new(AtomicBool::new(false));
        let (h, s) = (handle.clone(), stop.clone());
        let nap = Duration::from_secs_f64((secs / 8.0).clamp(0.002, 0.02));
        let join = std::thread::Builder::new()
            .name("brightkiln-stream".to_string())
            .spawn(move || {
                while !s.load(Ordering::Acquire) && !h.is_closed() {
                    h.pump();
                    std::thread::sleep(nap);
                }
            })
            .map_err(|e| format!("could not start the stream's reader thread: {e}"))?;
        Some(ReaderThread { stop, join: Some(join) })
    } else {
        None
    };
    let source = StreamSource {
        ring,
        gen: 0,
        local: VecDeque::new(),
        pool: (0..8).map(|_| Block::empty(channels)).collect(),
        channels,
        total,
        wrap_at: None,
        finish: None,
        reader: thread.map(Arc::new),
    };
    Ok(PreparedStream { source, handle, options: *options, sample_rate, total })
}

// ---------------------------------------------------------------------------------------------------------------------
// the voice side

/// What looking up a frame gives.
pub(crate) enum Lookup {
    Frame(f32, f32),
    /// Past the end of the sound: silence.
    Silence,
    /// Not read yet: the voice waits (an underrun).
    Wait,
}

/// The voice's end of a stream: the blocks it has taken from the ring and is reading from.
pub(crate) struct StreamSource {
    ring: Arc<Ring>,
    gen: u32,
    local: VecDeque<Block>,
    pool: Vec<Block>,
    pub channels: usize,
    /// The sound's length, once known (from the file's headers, or when the reader reaches the end).
    pub total: Option<u64>,
    /// Where loop passes really wrap (the loop end, or the end of the sound if that comes first), once a pass has.
    pub wrap_at: Option<u64>,
    /// The pass in which the sound ends, and its length: from that pass on, the voice does not loop.
    pub finish: Option<(u64, u64)>,
    #[allow(dead_code)] // held so the thread runs as long as the voice; dropping it stops the thread
    reader: Option<Arc<ReaderThread>>,
}

impl Drop for StreamSource {
    fn drop(&mut self) {
        self.ring.closed.store(true, Ordering::Release);
        // the reader thread is told to stop, not waited for: this may be the audio thread
        if let Some(r) = &self.reader {
            r.stop.store(true, Ordering::Release);
        }
        if let Some(r) = self.reader.take() {
            if let Ok(mut r) = Arc::try_unwrap(r) {
                r.join.take(); // detach: the thread sees the stop flag and ends on its own
            }
        }
    }
}

impl StreamSource {
    /// Takes the next block of the current generation from the ring. False if there is none yet.
    fn pull(&mut self) -> bool {
        loop {
            let Some(mut spare) = self.pool.pop() else { return false };
            if !self.ring.pop(&mut spare) {
                self.pool.push(spare);
                return false;
            }
            let b = spare;
            if b.gen != self.gen {
                self.pool.push(b);
                continue;
            }
            match b.end {
                SegEnd::Wrap(at) => {
                    if self.wrap_at.is_none_or_greater(at) {
                        self.wrap_at = Some(at);
                    }
                }
                SegEnd::Finish(t) => {
                    self.total = Some(t);
                    self.finish = Some((b.pass, t));
                }
                SegEnd::No => {}
            }
            self.local.push_back(b);
            return true;
        }
    }

    /// Lets go of blocks before `(pass, frame)`.
    pub fn trim(&mut self, pass: u64, frame: i64) {
        while let Some(b) = self.local.front() {
            let old = b.pass < pass
                || (b.pass == pass && ((b.start + b.frames as u64) as i64) <= frame && b.end == SegEnd::No);
            if !old {
                break;
            }
            let b = self.local.pop_front().unwrap();
            self.pool.push(b);
        }
    }

    /// Frame `frame` of the sound in loop pass `pass`.
    pub fn frame(&mut self, pass: u64, frame: i64) -> Lookup {
        if frame < 0 || self.total.is_some_and(|t| frame as u64 >= t) {
            return Lookup::Silence;
        }
        let f = frame as u64;
        let mut i = 0;
        loop {
            while i < self.local.len() {
                let b = &self.local[i];
                if b.pass == pass && f >= b.start && f < b.start + b.frames as u64 {
                    let k = (f - b.start) as usize;
                    return if self.channels == 1 {
                        Lookup::Frame(b.data[k], b.data[k])
                    } else {
                        Lookup::Frame(b.data[2 * k], b.data[2 * k + 1])
                    };
                }
                if b.pass > pass || (b.pass == pass && b.end != SegEnd::No && f >= b.start + b.frames as u64) {
                    // this pass has ended before the frame: there is nothing there
                    return Lookup::Silence;
                }
                i += 1;
            }
            if !self.pull() {
                return Lookup::Wait;
            }
        }
    }

    pub fn underrun(&self) {
        self.ring.underruns.fetch_add(1, Ordering::Relaxed);
    }

    /// Starts again at `start` (a seek): what was read ahead is thrown away.
    pub fn seek(&mut self, start: u64, loops_left: Option<u32>) {
        self.gen = self.gen.wrapping_add(1);
        while let Some(b) = self.local.pop_front() {
            self.pool.push(b);
        }
        self.finish = None;
        // empty the ring (this side is its only reader), so the reader has room for the new blocks at once
        while let Some(mut spare) = self.pool.pop() {
            let got = self.ring.pop(&mut spare);
            self.pool.push(spare);
            if !got {
                break;
            }
        }
        self.ring.gen.store(self.gen, Ordering::Release);
        *lock(&self.ring.request) = Some(Request { gen: self.gen, start, loops_left });
    }
}

#[cfg(test)]
#[path = "stream_tests.rs"]
mod tests;

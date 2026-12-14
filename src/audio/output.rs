//! Sound output: runs a [`Mixer`] against a sound device.
//!
//! An [`AudioOutput`] owns a mixer and a device. The device asks, on its own audio thread, for the next block of sound, and
//! the mixer renders it. Your program changes what plays from its own thread, through [`AudioOutput::with_mixer`].
//!
//! **The audio thread never waits.** The mixer sits behind a lock. The audio thread only ever *tries* the lock: if your
//! thread happens to hold it at that instant, that one block is silent (and counted in [`OutputStatus::contended`]) instead of
//! the device stalling. So keep the work inside `with_mixer` short (start a sound, stop a voice, change a volume), and do the
//! slow things (decoding a file, converting a sound) outside it. [`AudioOutput::load`] already does that for you.
//!
//! **Which devices.** [`AudioOutput::start_default`] opens the system's default output: CoreAudio on macOS, ALSA on Linux
//! (which most desktops route on to PipeWire or PulseAudio), WASAPI on Windows. Elsewhere it gives an error that says so. [`AudioOutput::start_silent`] needs no sound card: it
//! pulls blocks from the mixer in real time and throws them away, for programs and tests that should behave as if sound
//! were playing without a device.

use super::buffer::AudioBuffer;
use super::mixer::{Mixer, PlayOptions, SoundId, VoiceId};
use super::stream::{StreamDecoder, StreamHandle, StreamOptions};
use super::AudioError;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, TryLockError};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// What the audio thread shares with the rest of the program.
pub(crate) struct Shared {
    mixer: Mutex<Mixer>,
    channels: usize,
    callbacks: AtomicU64,
    frames: AtomicU64,
    contended: AtomicU64,
    panics: AtomicU64,
}

impl Shared {
    pub(crate) fn new(mixer: Mixer) -> Shared {
        Shared {
            channels: mixer.channels() as usize,
            mixer: Mutex::new(mixer),
            callbacks: AtomicU64::new(0),
            frames: AtomicU64::new(0),
            contended: AtomicU64::new(0),
            panics: AtomicU64::new(0),
        }
    }

    /// Locks the mixer (from the program's side: this waits for the audio thread's block to finish).
    pub(crate) fn lock_mixer(&self) -> std::sync::MutexGuard<'_, Mixer> {
        self.mixer.lock().unwrap_or_else(|poisoned| poisoned.into_inner())
    }

    #[cfg(any(target_os = "macos", test))]
    pub(crate) fn channels(&self) -> usize {
        self.channels
    }
}

/// Fills `out` (interleaved, whole frames) with the next block. This is what every device calls on its audio thread. It never
/// blocks and never panics: a busy mixer gives a silent block, and a panic inside the mixer is caught and gives a silent block.
pub(crate) fn fill(shared: &Shared, out: &mut [f32]) {
    let rendered = catch_unwind(AssertUnwindSafe(|| match shared.mixer.try_lock() {
        Ok(mut mixer) => {
            mixer.render_into(out);
            Some(true)
        }
        Err(TryLockError::Poisoned(poisoned)) => {
            poisoned.into_inner().render_into(out);
            Some(true)
        }
        Err(TryLockError::WouldBlock) => None,
    }));
    match rendered {
        Ok(Some(_)) => {}
        Ok(None) => {
            out.fill(0.0);
            shared.contended.fetch_add(1, Ordering::Relaxed);
        }
        Err(_) => {
            out.fill(0.0);
            shared.panics.fetch_add(1, Ordering::Relaxed);
        }
    }
    shared.callbacks.fetch_add(1, Ordering::Relaxed);
    shared.frames.fetch_add((out.len() / shared.channels.max(1)) as u64, Ordering::Relaxed);
}

/// A sound device: something that pulls blocks of sound on a thread of its own.
pub(crate) trait Device: Send {
    /// The sample rate and channel count the device wants (1 or 2 channels).
    fn format(&self) -> (u32, u16);
    /// Starts pulling blocks, calling [`fill`] with `shared` for each.
    fn start(&mut self, shared: Arc<Shared>) -> Result<(), String>;
    /// Stops. When this returns, no more blocks are pulled. Safe to call twice.
    fn stop(&mut self);
}

/// How the audio thread has been doing.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct OutputStatus {
    /// Blocks the device has asked for.
    pub callbacks: u64,
    /// Frames rendered (or replaced by silence).
    pub frames: u64,
    /// Blocks that were silent because the program's thread held the mixer at that moment.
    pub contended: u64,
    /// Blocks that were silent because the mixer panicked (this should be 0).
    pub panics: u64,
}

/// A mixer playing through a sound device. See the module documentation.
pub struct AudioOutput {
    shared: Arc<Shared>,
    device: Option<Box<dyn Device>>,
    sample_rate: u32,
    channels: u16,
}

impl AudioOutput {
    /// Opens the system's default sound output and starts it. The mixer is created at the device's sample rate.
    #[cfg(target_os = "macos")]
    pub fn start_default() -> Result<AudioOutput, AudioError> {
        AudioOutput::start_with_device(Box::new(super::coreaudio::CoreAudioDevice::open().map_err(AudioError::device)?))
    }

    /// Opens the system's default sound output and starts it. The mixer is created at the device's sample rate.
    #[cfg(target_os = "linux")]
    pub fn start_default() -> Result<AudioOutput, AudioError> {
        AudioOutput::start_with_device(Box::new(super::alsa::AlsaDevice::open_default().map_err(AudioError::device)?))
    }

    /// Opens the system's default sound output and starts it. The mixer is created at the device's sample rate.
    #[cfg(windows)]
    pub fn start_default() -> Result<AudioOutput, AudioError> {
        AudioOutput::start_with_device(Box::new(super::wasapi::WasapiDevice::open().map_err(AudioError::device)?))
    }

    /// Opens the system's default sound output and starts it.
    #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
    pub fn start_default() -> Result<AudioOutput, AudioError> {
        Err(AudioError::new(
            crate::ErrorKind::Unsupported,
            "sound output is not available on this platform: it works on macOS, Linux and Windows",
        ))
    }

    /// Starts an output with no sound card behind it: blocks are pulled from the mixer in real time and discarded. Use it where
    /// there is no audio device, or to run the same code path without making a sound.
    pub fn start_silent(sample_rate: u32, channels: u16) -> Result<AudioOutput, AudioError> {
        AudioOutput::start_with_device(Box::new(SilentDevice {
            sample_rate,
            channels,
            stop: Arc::new(AtomicBool::new(false)),
            thread: None,
        }))
    }

    pub(crate) fn start_with_device(mut device: Box<dyn Device>) -> Result<AudioOutput, AudioError> {
        let (sample_rate, channels) = device.format();
        let shared = Arc::new(Shared::new(Mixer::new(sample_rate, channels)?));
        device.start(shared.clone()).map_err(AudioError::device)?;
        Ok(AudioOutput { shared, device: Some(device), sample_rate, channels })
    }

    /// The sample rate of the mixer (the device's).
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// The number of channels of the mixer (1 or 2).
    pub fn channels(&self) -> u16 {
        self.channels
    }

    /// Runs `change` with the mixer. Keep it short: while it runs, the audio thread cannot use the mixer, and the block it was
    /// about to render is silent.
    pub fn with_mixer<R>(&self, change: impl FnOnce(&mut Mixer) -> R) -> R {
        change(&mut self.shared.lock_mixer())
    }

    /// What the audio thread shares: the C interface hands out mixer handles that point at it.
    pub(crate) fn shared(&self) -> Arc<Shared> {
        self.shared.clone()
    }

    /// Loads a sound into the mixer. The conversion (the slow part) happens before the mixer is locked, so playing is not interrupted.
    pub fn load(&self, sound: &AudioBuffer) -> Result<SoundId, AudioError> {
        let prepared = Mixer::prepare_sound(self.sample_rate, sound)?;
        self.with_mixer(|mixer| mixer.add_prepared(prepared))
    }

    /// Plays a file as it is read (see [`stream`](super::stream)). The start of the stream is read and decoded
    /// before the mixer is locked, so the sound already playing is not interrupted; then the voice is added. Returns the
    /// voice (use it with [`with_mixer`](AudioOutput::with_mixer) to stop, pause, seek, fade and so on) and the stream's
    /// handle.
    pub fn play_stream(
        &self,
        stream: StreamDecoder,
        options: &PlayOptions,
        stream_options: &StreamOptions,
    ) -> Result<(VoiceId, StreamHandle), AudioError> {
        let prepared = Mixer::prepare_stream(self.sample_rate, stream, options, stream_options)?;
        self.with_mixer(|mixer| mixer.add_prepared_stream(prepared))
    }

    /// How the audio thread has been doing.
    pub fn status(&self) -> OutputStatus {
        OutputStatus {
            callbacks: self.shared.callbacks.load(Ordering::Relaxed),
            frames: self.shared.frames.load(Ordering::Relaxed),
            contended: self.shared.contended.load(Ordering::Relaxed),
            panics: self.shared.panics.load(Ordering::Relaxed),
        }
    }

    /// Stops the output (dropping it does the same).
    pub fn stop(mut self) {
        self.shutdown();
    }

    fn shutdown(&mut self) {
        if let Some(mut device) = self.device.take() {
            device.stop();
        }
    }
}

impl Drop for AudioOutput {
    fn drop(&mut self) {
        self.shutdown();
    }
}

/// The device that is not there: a thread that pulls blocks in real time.
struct SilentDevice {
    sample_rate: u32,
    channels: u16,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl Device for SilentDevice {
    fn format(&self) -> (u32, u16) {
        (self.sample_rate, self.channels)
    }

    fn start(&mut self, shared: Arc<Shared>) -> Result<(), String> {
        const BLOCK: usize = 256;
        let stop = self.stop.clone();
        let block = Duration::from_secs_f64(BLOCK as f64 / self.sample_rate as f64);
        let channels = self.channels as usize;
        self.thread = Some(
            std::thread::Builder::new()
                .name("brightkiln-silent-output".to_string())
                .spawn(move || {
                    let mut buffer = vec![0.0f32; BLOCK * channels];
                    let mut next = Instant::now();
                    while !stop.load(Ordering::Relaxed) {
                        fill(&shared, &mut buffer);
                        next += block;
                        let now = Instant::now();
                        if next > now {
                            std::thread::sleep(next - now);
                        } else if now - next > block * 50 {
                            next = now; // far behind (the machine was suspended, say): do not rush to catch up
                        }
                    }
                })
                .map_err(|e| format!("could not start the output thread: {e}"))?,
        );
        Ok(())
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::mixer::{Loop, PlayOptions};

    fn dc(frames: usize, v: f32) -> AudioBuffer {
        AudioBuffer::from_samples(48000, 1, vec![v; frames]).unwrap()
    }

    fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(10), "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    #[test]
    fn the_audio_thread_renders_exactly_what_the_mixer_would() {
        let build = || {
            let mut m = Mixer::new(48000, 2).unwrap();
            let id = m.load(&dc(5000, 0.5)).unwrap();
            m.play(id, &PlayOptions { pan: 0.4, ..PlayOptions::default() }).unwrap();
            m
        };
        let mut direct = build();
        let want = direct.render(3000).unwrap().into_samples();
        let shared = Shared::new(build());
        let mut got = vec![0.0f32; 6000];
        for block in got.chunks_mut(500) {
            fill(&shared, block);
        }
        assert_eq!(got, want);
        assert_eq!((shared.callbacks.load(Ordering::Relaxed), shared.frames.load(Ordering::Relaxed)), (12, 3000));
    }

    #[test]
    fn a_busy_mixer_gives_a_silent_block_and_never_waits() {
        let shared = Shared::new(Mixer::new(48000, 1).unwrap());
        shared.mixer.lock().unwrap().load(&dc(100, 0.5)).unwrap();
        let guard = shared.mixer.lock().unwrap();
        let mut out = vec![9.0f32; 64];
        let start = Instant::now();
        fill(&shared, &mut out);
        assert!(start.elapsed() < Duration::from_millis(100), "it must not wait for the lock");
        assert!(out.iter().all(|&x| x == 0.0) && shared.contended.load(Ordering::Relaxed) == 1);
        drop(guard);
        fill(&shared, &mut out);
        assert_eq!(shared.contended.load(Ordering::Relaxed), 1);
    }

    #[test]
    fn a_mixer_left_poisoned_by_a_panic_keeps_playing() {
        let shared = Arc::new(Shared::new(Mixer::new(48000, 1).unwrap()));
        let s = shared.clone();
        let _ = std::thread::spawn(move || {
            let _guard = s.mixer.lock().unwrap();
            panic!("the program's own thread panics while it holds the mixer");
        })
        .join();
        assert!(shared.mixer.try_lock().is_err(), "the lock is poisoned");
        let id = shared.mixer.lock().unwrap_or_else(|p| p.into_inner()).load(&dc(1000, 0.25)).unwrap();
        shared.mixer.lock().unwrap_or_else(|p| p.into_inner()).play(id, &PlayOptions::default()).unwrap();
        let mut out = vec![0.0f32; 100];
        fill(&shared, &mut out);
        assert!(
            out.iter().all(|&x| x == 0.25)
                && shared.panics.load(Ordering::Relaxed) == 0
                && shared.contended.load(Ordering::Relaxed) == 0
        );
    }

    #[test]
    fn the_silent_device_runs_in_real_time_and_stops_when_asked() {
        let out = AudioOutput::start_silent(48000, 2).unwrap();
        assert_eq!((out.sample_rate(), out.channels()), (48000, 2));
        let id = out.load(&dc(48000 * 10, 0.5)).unwrap();
        let voice =
            out.with_mixer(|m| m.play(id, &PlayOptions { looping: Loop::Forever, ..PlayOptions::default() })).unwrap();
        let started = Instant::now();
        wait_for("blocks", || out.status().callbacks >= 50);
        let status = out.status();
        let elapsed = started.elapsed().as_secs_f64();
        let expected = elapsed * 48000.0;
        assert!(
            (status.frames as f64) < expected * 1.5 + 4000.0 && status.frames as f64 > expected * 0.4,
            "frames {} after {elapsed} s",
            status.frames
        );
        assert_eq!((status.panics, out.with_mixer(|m| m.is_playing(voice))), (0, true));
        assert!(out.with_mixer(|m| m.frames_rendered()) > 0);
        let before = Instant::now();
        out.stop();
        assert!(before.elapsed() < Duration::from_secs(2), "stopping is prompt");
    }

    #[test]
    fn dropping_the_output_stops_the_thread_and_nothing_is_rendered_afterwards() {
        let shared;
        {
            let out = AudioOutput::start_silent(44100, 1).unwrap();
            shared = out.shared.clone();
            wait_for("a block", || out.status().callbacks >= 3);
        }
        let n = shared.callbacks.load(Ordering::Relaxed);
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(shared.callbacks.load(Ordering::Relaxed), n);
        assert_eq!(Arc::strong_count(&shared), 1, "the thread let go of the shared state");
    }

    #[test]
    fn a_program_that_holds_the_mixer_costs_blocks_but_never_stalls_the_device() {
        let out = AudioOutput::start_silent(48000, 2).unwrap();
        wait_for("blocks", || out.status().callbacks >= 5);
        let before = out.status();
        out.with_mixer(|_| std::thread::sleep(Duration::from_millis(80))); // far too long to hold it
        let during = out.status();
        assert!(
            during.contended > before.contended,
            "blocks were lost while the mixer was held: {before:?} -> {during:?}"
        );
        let calls = out.status().callbacks;
        wait_for("it to carry on", || out.status().callbacks > calls + 5);
    }

    #[test]
    fn loading_converts_off_the_audio_lock_and_a_bad_sound_is_refused() {
        let out = AudioOutput::start_silent(44100, 2).unwrap();
        let id = out.load(&AudioBuffer::from_samples(22050, 1, vec![0.1; 22050]).unwrap()).unwrap();
        assert_eq!(out.with_mixer(|m| m.sound_frames(id)), Some(44100), "converted to the device's rate");
        assert!(out.load(&AudioBuffer::new(44100, 1).unwrap()).is_err());
    }

    #[test]
    fn loading_a_big_sound_does_not_make_the_audio_thread_miss_blocks() {
        let out = AudioOutput::start_silent(44100, 2).unwrap();
        wait_for("blocks", || out.status().callbacks >= 5);
        let before = out.status().contended;
        let big = AudioBuffer::from_samples(22050, 1, vec![0.1; 22050 * 8]).unwrap(); // 8 s that has to be converted
        let started = Instant::now();
        out.load(&big).unwrap();
        assert!(
            started.elapsed() > Duration::from_millis(40),
            "the conversion must take long enough for this test to mean anything"
        );
        assert!(
            out.status().contended <= before + 2,
            "the conversion happened with the mixer locked: {before} -> {}",
            out.status().contended
        );
    }

    #[test]
    fn devices_and_formats_that_cannot_work_are_refused() {
        assert!(AudioOutput::start_silent(500, 2).is_err() && AudioOutput::start_silent(44100, 3).is_err());
        #[cfg(not(any(target_os = "macos", target_os = "linux", windows)))]
        assert!(AudioOutput::start_default().err().unwrap().contains("not available on this platform"));
    }
}

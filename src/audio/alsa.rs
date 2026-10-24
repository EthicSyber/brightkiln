//! Sound output through ALSA, on Linux.
//!
//! Written from ALSA's documented PCM interface (`alsa/pcm.h`): the handful of functions below are declared here and looked
//! up in the system's `libasound.so.2` when an output is opened, so building needs no ALSA development files and a machine
//! without ALSA gets an error, not a program that will not start. On a desktop, ALSA's `default` device is usually routed to
//! PipeWire or PulseAudio by the system's ALSA configuration; that routing is the system's, not ours.
//!
//! The device is an ALSA PCM opened for playback with interleaved 32-bit float samples (16-bit integer if the device will
//! not take float), stereo, at 48 000 Hz (44 100 Hz if 48 000 is refused); ALSA's own `plug` layer converts to whatever the
//! hardware really wants. A thread of ours waits until the device has room for a period, renders it from the mixer and
//! writes it (see [`super::output`]). Underruns and resumes after suspend are recovered with `snd_pcm_recover`.
//!
//! **Some devices take sound faster than they play it.** ALSA's `null` device (and the `file` device that writes to it)
//! accepts any amount at once. The thread therefore never runs more than one device buffer ahead of the wall clock, so the
//! mixer plays at its real speed on such devices too. On real hardware the device itself sets the pace and this limit is
//! never reached.
//!
//! **What is verified.** The tests run this code against the real `libasound` (where it is installed) with ALSA's `null`
//! device, and with its `file` device, whose output is read back and compared sample for sample with what the mixer
//! renders on its own, and with a true sine computed independently. A fake ALSA in the tests checks the error paths
//! (refused formats, failed writes, underruns, unrecoverable errors) and that everything opened is closed. The
//! declarations are compiled against ALSA's own header by `scripts/check_alsa_decls.sh` and were compared with the
//! bindgen-generated `alsa-sys` bindings. No real sound card is used here: that it sounds right on hardware, and through
//! PipeWire or PulseAudio, has not been checked.

// NUL-terminated byte strings stand in for c"..." literals, which need Rust 1.77; older compilers must still build this.
// (unknown_lints: clippy releases before this lint existed would otherwise reject the name.)
#![allow(unknown_lints, clippy::manual_c_str_literals)]

use super::output::{fill, Device, Shared};
use std::ffi::{c_char, c_int, c_long, c_uint, c_ulong, c_void, CStr, CString};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

/// `snd_pcm_t *`
type Pcm = *mut c_void;

const SND_PCM_STREAM_PLAYBACK: c_uint = 0;
const SND_PCM_ACCESS_RW_INTERLEAVED: c_uint = 3;
const SND_PCM_FORMAT_S16_LE: c_int = 2;
const SND_PCM_FORMAT_FLOAT_LE: c_int = 14;
const EAGAIN: c_int = 11;

/// The rates asked for, in order of preference.
const RATES: [u32; 2] = [48000, 44100];
/// How much sound the device holds, in microseconds: short enough to feel immediate, long enough not to underrun.
const LATENCY_US: c_uint = 40_000;
/// How long the thread waits for room before checking whether it should stop, in milliseconds.
const WAIT_MS: c_int = 100;
/// The thread gives up after this many unrecoverable errors in a row.
const MAX_FAILURES: u32 = 8;

// The ALSA function types (checked against ALSA's header by scripts/check_alsa_decls.sh).
type OpenFn = unsafe extern "C" fn(*mut Pcm, *const c_char, c_uint, c_int) -> c_int;
type CloseFn = unsafe extern "C" fn(Pcm) -> c_int;
type SetParamsFn = unsafe extern "C" fn(Pcm, c_int, c_uint, c_uint, c_uint, c_int, c_uint) -> c_int;
type GetParamsFn = unsafe extern "C" fn(Pcm, *mut c_ulong, *mut c_ulong) -> c_int;
type WriteiFn = unsafe extern "C" fn(Pcm, *const c_void, c_ulong) -> c_long;
type WaitFn = unsafe extern "C" fn(Pcm, c_int) -> c_int;
type RecoverFn = unsafe extern "C" fn(Pcm, c_int, c_int) -> c_int;
type DropFn = unsafe extern "C" fn(Pcm) -> c_int;
type StrerrorFn = unsafe extern "C" fn(c_int) -> *const c_char;

/// The ALSA functions used, as found in `libasound.so.2` (or, in the tests, a fake).
#[derive(Clone, Copy)]
pub(crate) struct Lib {
    pub open: OpenFn,
    pub close: CloseFn,
    pub set_params: SetParamsFn,
    pub get_params: GetParamsFn,
    pub writei: WriteiFn,
    pub wait: WaitFn,
    pub recover: RecoverFn,
    pub drop: DropFn,
    pub strerror: StrerrorFn,
}

mod dl {
    use std::ffi::{c_char, c_int, c_void};
    /// The same value on Linux and macOS.
    pub const RTLD_NOW: c_int = 2;
    extern "C" {
        pub fn dlopen(filename: *const c_char, flags: c_int) -> *mut c_void;
        pub fn dlsym(handle: *mut c_void, symbol: *const c_char) -> *mut c_void;
    }
}

impl Lib {
    /// Finds `libasound.so.2`. It stays loaded for the rest of the program (it is never unloaded: a sound thread might
    /// still be inside it).
    pub(crate) fn load() -> Result<Lib, String> {
        unsafe {
            let handle = dl::dlopen(b"libasound.so.2\0".as_ptr() as *const c_char, dl::RTLD_NOW);
            if handle.is_null() {
                return Err("sound output needs ALSA (libasound.so.2), which was not found on this system".to_string());
            }
            let sym = |name: &[u8]| -> Result<*mut c_void, String> {
                let p = dl::dlsym(handle, name.as_ptr() as *const c_char);
                if p.is_null() {
                    Err(format!(
                        "this system's ALSA library has no {}",
                        String::from_utf8_lossy(&name[..name.len() - 1])
                    ))
                } else {
                    Ok(p)
                }
            };
            // each pointer is turned into the function type declared for it above (checked against ALSA's header)
            Ok(Lib {
                open: std::mem::transmute::<*mut c_void, OpenFn>(sym(b"snd_pcm_open\0")?),
                close: std::mem::transmute::<*mut c_void, CloseFn>(sym(b"snd_pcm_close\0")?),
                set_params: std::mem::transmute::<*mut c_void, SetParamsFn>(sym(b"snd_pcm_set_params\0")?),
                get_params: std::mem::transmute::<*mut c_void, GetParamsFn>(sym(b"snd_pcm_get_params\0")?),
                writei: std::mem::transmute::<*mut c_void, WriteiFn>(sym(b"snd_pcm_writei\0")?),
                wait: std::mem::transmute::<*mut c_void, WaitFn>(sym(b"snd_pcm_wait\0")?),
                recover: std::mem::transmute::<*mut c_void, RecoverFn>(sym(b"snd_pcm_recover\0")?),
                drop: std::mem::transmute::<*mut c_void, DropFn>(sym(b"snd_pcm_drop\0")?),
                strerror: std::mem::transmute::<*mut c_void, StrerrorFn>(sym(b"snd_strerror\0")?),
            })
        }
    }

    fn describe(&self, err: c_int) -> String {
        let text = unsafe { (self.strerror)(err) };
        if text.is_null() {
            format!("ALSA error {err}")
        } else {
            unsafe { CStr::from_ptr(text) }.to_string_lossy().into_owned()
        }
    }
}

/// The sample format the device was opened with.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum SampleFormat {
    F32,
    I16,
}

/// Float samples to 16-bit: clamped to [-1, 1], scaled by 32767 and rounded to nearest.
pub(crate) fn to_i16(input: &[f32], output: &mut [i16]) {
    for (o, &x) in output.iter_mut().zip(input) {
        let x = if x.is_nan() { 0.0 } else { x.clamp(-1.0, 1.0) };
        *o = (x * 32767.0).round() as i16;
    }
}

/// An ALSA playback device.
pub(crate) struct AlsaDevice {
    lib: Lib,
    pcm: Pcm,
    sample_rate: u32,
    channels: u16,
    format: SampleFormat,
    period: usize,
    buffer: usize,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<SendPcm>>,
}

// The PCM is used by one thread at a time: the opening thread, then the sound thread, then (after joining it) the opener.
unsafe impl Send for AlsaDevice {}

struct SendPcm(Pcm);
unsafe impl Send for SendPcm {}

impl AlsaDevice {
    /// Opens the system's default ALSA output.
    #[cfg(target_os = "linux")] // only start_default uses it; the tests open named devices
    pub(crate) fn open_default() -> Result<AlsaDevice, String> {
        AlsaDevice::open(Lib::load()?, "default")
    }

    /// Opens the named ALSA device (`default`, `null`, `hw:0,0`, `file:FILE=...`) and sets its format. Nothing plays until
    /// [`Device::start`].
    pub(crate) fn open(lib: Lib, name: &str) -> Result<AlsaDevice, String> {
        let c_name = CString::new(name).map_err(|_| "the ALSA device name contains a NUL byte".to_string())?;
        let mut pcm: Pcm = std::ptr::null_mut();
        let err = unsafe { (lib.open)(&mut pcm, c_name.as_ptr(), SND_PCM_STREAM_PLAYBACK, 0) };
        if err < 0 || pcm.is_null() {
            return Err(format!("could not open the ALSA device \"{name}\": {}", lib.describe(err)));
        }
        let mut device = AlsaDevice {
            lib,
            pcm,
            sample_rate: 0,
            channels: 2,
            format: SampleFormat::F32,
            period: 0,
            buffer: 0,
            stop: Arc::new(AtomicBool::new(false)),
            thread: None,
        };
        // from here on, an error drops `device`, which closes the PCM
        let mut last = 0;
        'search: for (format, alsa_format) in
            [(SampleFormat::F32, SND_PCM_FORMAT_FLOAT_LE), (SampleFormat::I16, SND_PCM_FORMAT_S16_LE)]
        {
            for rate in RATES {
                let err = unsafe {
                    (lib.set_params)(pcm, alsa_format, SND_PCM_ACCESS_RW_INTERLEAVED, 2, rate, 1, LATENCY_US)
                };
                if err == 0 {
                    device.format = format;
                    device.sample_rate = rate;
                    break 'search;
                }
                last = err;
            }
        }
        if device.sample_rate == 0 {
            return Err(format!("the ALSA device \"{name}\" refused every format offered: {}", lib.describe(last)));
        }
        let (mut buffer, mut period): (c_ulong, c_ulong) = (0, 0);
        let err = unsafe { (lib.get_params)(pcm, &mut buffer, &mut period) };
        if err < 0 {
            return Err(format!("could not read the ALSA device's buffer size: {}", lib.describe(err)));
        }
        // a period of 64 to 8192 frames; anything outside that is not believed
        device.period = (period as usize).clamp(64, 8192);
        device.buffer = (buffer as usize).clamp(device.period, 1 << 20);
        Ok(device)
    }

    #[cfg(test)]
    pub(crate) fn sample_format(&self) -> SampleFormat {
        self.format
    }
}

/// The sound thread. Returns the PCM so the owner can close it.
fn run(
    lib: Lib,
    pcm: SendPcm,
    shared: Arc<Shared>,
    stop: Arc<AtomicBool>,
    d: (u32, usize, usize, SampleFormat),
) -> SendPcm {
    let pcm = pcm.0;
    let (rate, period, buffer, format) = d;
    let channels = 2;
    let mut samples = vec![0.0f32; period * channels];
    let mut ints = vec![0i16; if format == SampleFormat::I16 { period * channels } else { 0 }];
    let start = Instant::now();
    let mut written: u64 = 0;
    let mut failures = 0u32;
    while !stop.load(Ordering::Relaxed) && failures < MAX_FAILURES {
        // never more than one device buffer ahead of the wall clock (see the module documentation)
        let due = (start.elapsed().as_secs_f64() * rate as f64) as u64 + buffer as u64;
        if written > due {
            let ahead = Duration::from_secs_f64((written - due) as f64 / rate as f64);
            std::thread::sleep(ahead.min(Duration::from_millis(WAIT_MS as u64)));
            continue;
        }
        let ready = unsafe { (lib.wait)(pcm, WAIT_MS) };
        if ready < 0 {
            if unsafe { (lib.recover)(pcm, ready, 1) } < 0 {
                failures += 1;
            }
            continue;
        }
        if ready == 0 {
            continue; // timed out: look at the stop flag again
        }
        fill(&shared, &mut samples);
        if format == SampleFormat::I16 {
            to_i16(&samples, &mut ints);
        }
        let mut done = 0usize;
        while done < period && !stop.load(Ordering::Relaxed) {
            let data = match format {
                SampleFormat::F32 => samples[done * channels..].as_ptr() as *const c_void,
                SampleFormat::I16 => ints[done * channels..].as_ptr() as *const c_void,
            };
            let n = unsafe { (lib.writei)(pcm, data, (period - done) as c_ulong) };
            if n > 0 {
                done += (n as usize).min(period - done);
                failures = 0;
            } else if n == -(EAGAIN as c_long) || n == 0 {
                unsafe { (lib.wait)(pcm, WAIT_MS) };
            } else if unsafe { (lib.recover)(pcm, n as c_int, 1) } < 0 {
                failures += 1;
                break;
            }
            // after a recovered underrun the rest of the period is written to the restarted device
        }
        written += period as u64;
    }
    SendPcm(pcm)
}

impl Device for AlsaDevice {
    fn format(&self) -> (u32, u16) {
        (self.sample_rate, self.channels)
    }

    fn start(&mut self, shared: Arc<Shared>) -> Result<(), String> {
        if self.thread.is_some() || self.pcm.is_null() {
            return Err("the audio output is already started".to_string());
        }
        let (lib, pcm, stop) = (self.lib, SendPcm(self.pcm), self.stop.clone());
        let settings = (self.sample_rate, self.period, self.buffer, self.format);
        // the thread owns the PCM until it is joined; if it cannot be started, the PCM stays ours (and is closed by stop)
        let thread = std::thread::Builder::new()
            .name("brightkiln-alsa-output".to_string())
            .spawn(move || run(lib, pcm, shared, stop, settings))
            .map_err(|e| format!("could not start the output thread: {e}"))?;
        self.pcm = std::ptr::null_mut();
        self.thread = Some(thread);
        Ok(())
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        if let Some(thread) = self.thread.take() {
            // a panic cannot happen in the thread (the mixer's are caught), but if one did, the PCM is leaked, not reused
            if let Ok(pcm) = thread.join() {
                self.pcm = pcm.0;
            }
        }
        if !self.pcm.is_null() {
            unsafe {
                (self.lib.drop)(self.pcm);
                (self.lib.close)(self.pcm);
            }
            self.pcm = std::ptr::null_mut();
        }
    }
}

impl Drop for AlsaDevice {
    fn drop(&mut self) {
        self.stop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::mixer::{Mixer, PlayOptions};
    use crate::audio::output::AudioOutput;
    use crate::audio::synth::{tone, Waveform};
    use std::collections::VecDeque;
    use std::sync::Mutex;

    /// A stand-in for libasound that records how it is used and fails on request.
    #[derive(Default)]
    struct Fake {
        log: Vec<String>,
        open_error: c_int,
        refuse_float: bool,
        refuse_all: bool,
        /// Results to return from the next writes instead of accepting the whole block.
        write_script: VecDeque<c_long>,
        recover_result: c_int,
        wait_result: c_int,
        format: c_int,
        f32_written: Vec<f32>,
        i16_written: Vec<i16>,
        open_pcms: i32,
        closes: u32,
    }

    static FAKE: Mutex<Option<Fake>> = Mutex::new(None);
    static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());
    const PCM: usize = 0x5000;

    fn with<R>(f: impl FnOnce(&mut Fake) -> R) -> R {
        f(FAKE.lock().unwrap_or_else(|p| p.into_inner()).as_mut().unwrap())
    }

    unsafe extern "C" fn open(pcm: *mut Pcm, name: *const c_char, stream: c_uint, mode: c_int) -> c_int {
        assert_eq!((stream, mode), (SND_PCM_STREAM_PLAYBACK, 0), "opened for blocking playback");
        let name = CStr::from_ptr(name).to_string_lossy().into_owned();
        with(|f| {
            f.log.push(format!("open {name}"));
            if f.open_error != 0 {
                return f.open_error;
            }
            f.open_pcms += 1;
            *pcm = PCM as Pcm;
            0
        })
    }
    unsafe extern "C" fn close(pcm: Pcm) -> c_int {
        assert_eq!(pcm as usize, PCM);
        with(|f| {
            f.log.push("close".into());
            f.open_pcms -= 1;
            f.closes += 1;
            0
        })
    }
    unsafe extern "C" fn set_params(
        pcm: Pcm,
        format: c_int,
        access: c_uint,
        channels: c_uint,
        rate: c_uint,
        soft_resample: c_int,
        latency: c_uint,
    ) -> c_int {
        assert_eq!(pcm as usize, PCM);
        assert_eq!((access, channels, soft_resample), (SND_PCM_ACCESS_RW_INTERLEAVED, 2, 1));
        assert!(latency > 0);
        with(|f| {
            f.log.push(format!("set_params {format} {rate}"));
            if f.refuse_all || (f.refuse_float && format == SND_PCM_FORMAT_FLOAT_LE) {
                -22
            } else {
                f.format = format;
                0
            }
        })
    }
    unsafe extern "C" fn get_params(pcm: Pcm, buffer: *mut c_ulong, period: *mut c_ulong) -> c_int {
        assert_eq!(pcm as usize, PCM);
        *buffer = 1920;
        *period = 480;
        0
    }
    unsafe extern "C" fn writei(pcm: Pcm, data: *const c_void, frames: c_ulong) -> c_long {
        assert_eq!(pcm as usize, PCM);
        assert!(frames > 0 && frames <= 480);
        with(|f| {
            let n = f.write_script.pop_front().unwrap_or(frames as c_long);
            if n > 0 {
                let n = (n as usize).min(frames as usize);
                if f.format == SND_PCM_FORMAT_FLOAT_LE {
                    f.f32_written.extend_from_slice(std::slice::from_raw_parts(data as *const f32, n * 2));
                } else {
                    f.i16_written.extend_from_slice(std::slice::from_raw_parts(data as *const i16, n * 2));
                }
            } else {
                f.log.push(format!("write {n}"));
            }
            n
        })
    }
    unsafe extern "C" fn wait(_pcm: Pcm, timeout: c_int) -> c_int {
        assert!(timeout > 0, "the thread never waits forever");
        let r = with(|f| f.wait_result);
        if r == 0 {
            std::thread::sleep(Duration::from_millis(timeout as u64));
        }
        r
    }
    unsafe extern "C" fn recover(_pcm: Pcm, err: c_int, silent: c_int) -> c_int {
        assert_eq!(silent, 1);
        with(|f| {
            f.log.push(format!("recover {err}"));
            f.recover_result
        })
    }
    unsafe extern "C" fn drop_pcm(_pcm: Pcm) -> c_int {
        with(|f| f.log.push("drop".into()));
        0
    }
    unsafe extern "C" fn strerror(err: c_int) -> *const c_char {
        if err == -2 {
            b"No such file or directory\0".as_ptr() as *const c_char
        } else {
            b"Invalid argument\0".as_ptr() as *const c_char
        }
    }

    fn fake(setup: impl FnOnce(&mut Fake)) -> (Lib, std::sync::MutexGuard<'static, ()>) {
        let guard = ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner());
        let mut f = Fake { wait_result: 1, ..Fake::default() };
        setup(&mut f);
        *FAKE.lock().unwrap_or_else(|p| p.into_inner()) = Some(f);
        let lib = Lib { open, close, set_params, get_params, writei, wait, recover, drop: drop_pcm, strerror };
        (lib, guard)
    }

    fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(10), "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn sine_mixer(rate: u32) -> Mixer {
        let mut m = Mixer::new(rate, 2).unwrap();
        let id = m.load(&tone(Waveform::Sine, 441.0, 2.0, rate, 0.5).unwrap()).unwrap();
        m.play(id, &PlayOptions::default()).unwrap();
        m
    }

    #[test]
    fn float_is_preferred_and_the_mixer_output_reaches_the_device_unchanged() {
        let (lib, _g) = fake(|_| {});
        let device = AlsaDevice::open(lib, "default").unwrap();
        assert_eq!((device.format(), device.sample_format()), ((48000, 2), SampleFormat::F32));
        let out = AudioOutput::start_with_device(Box::new(device)).unwrap();
        out.with_mixer(|m| *m = sine_mixer(48000));
        wait_for("sound", || with(|f| f.f32_written.len() >= 48000));
        out.stop();
        let got = with(|f| std::mem::take(&mut f.f32_written));
        // the blocks rendered before the sine was put in are silent; after that it is exactly the mixer's own rendering
        // (a sine starts at 0, so round back to the start of the block it began in: 480 frames)
        let first = got.iter().position(|&x| x != 0.0).unwrap() / 960 * 960;
        let want = sine_mixer(48000).render((got.len() - first) / 2).unwrap().into_samples();
        assert_eq!(&got[first..], &want[..]);
        with(|f| assert_eq!((f.open_pcms, f.closes), (0, 1)));
        with(|f| assert_eq!(f.log.last().map(String::as_str), Some("close")));
        with(|f| assert!(f.log.iter().any(|l| l == "drop"), "playback is stopped before the PCM is closed"));
    }

    #[test]
    fn a_device_that_refuses_float_gets_16_bit_samples_rounded_correctly() {
        let (lib, _g) = fake(|f| f.refuse_float = true);
        let device = AlsaDevice::open(lib, "default").unwrap();
        assert_eq!(device.sample_format(), SampleFormat::I16);
        with(|f| {
            assert_eq!(
                f.log,
                ["open default", "set_params 14 48000", "set_params 14 44100", "set_params 2 48000"].map(String::from)
            )
        });
        let out = AudioOutput::start_with_device(Box::new(device)).unwrap();
        out.with_mixer(|m| *m = sine_mixer(48000));
        wait_for("sound", || with(|f| f.i16_written.len() >= 20000));
        out.stop();
        let got = with(|f| std::mem::take(&mut f.i16_written));
        let first = got.iter().position(|&x| x != 0).unwrap() / 960 * 960;
        let want = sine_mixer(48000).render((got.len() - first) / 2).unwrap().into_samples();
        let mut ints = vec![0i16; want.len()];
        to_i16(&want, &mut ints);
        assert_eq!(&got[first..], &ints[..]);
    }

    #[test]
    fn sixteen_bit_conversion_matches_true_values() {
        let input = [0.0, 1.0, -1.0, 2.0, -7.0, 0.5, -0.5, 1.0 / 32767.0, 0.4 / 32767.0, f32::NAN, f32::INFINITY];
        let mut out = [0i16; 11];
        to_i16(&input, &mut out);
        assert_eq!(out, [0, 32767, -32767, 32767, -32767, 16384, -16384, 1, 0, 0, 32767]);
    }

    #[test]
    fn errors_say_what_failed_and_nothing_is_left_open() {
        let (lib, _g) = fake(|f| f.open_error = -2);
        let e = AlsaDevice::open(lib, "hw:9,0").err().unwrap();
        assert!(e.contains("hw:9,0") && e.contains("No such file"), "{e}");
        with(|f| assert_eq!(f.closes, 0));
        let (lib, _g2) = {
            drop(_g);
            fake(|f| f.refuse_all = true)
        };
        let e = AlsaDevice::open(lib, "default").err().unwrap();
        assert!(e.contains("refused every format"), "{e}");
        with(|f| {
            let tried = ["open default", "set_params 14 48000", "set_params 14 44100", "set_params 2 48000"];
            let want: Vec<String> =
                tried.iter().chain(&["set_params 2 44100", "drop", "close"]).map(|s| s.to_string()).collect();
            assert_eq!((f.open_pcms, &f.log), (0, &want));
        });
        let e = AlsaDevice::open(lib, "a\0b").err().unwrap();
        assert!(e.contains("NUL"), "{e}");
    }

    #[test]
    fn underruns_are_recovered_and_playing_goes_on() {
        let (lib, _g) = fake(|f| f.write_script = [-32, 100, -86, 0, -11].into_iter().collect());
        let out = AudioOutput::start_with_device(Box::new(AlsaDevice::open(lib, "default").unwrap())).unwrap();
        wait_for("blocks after the errors", || out.status().callbacks > 10);
        out.stop();
        with(|f| {
            assert!(
                f.log.iter().any(|l| l == "recover -32") && f.log.iter().any(|l| l == "recover -86"),
                "{:?}",
                f.log
            );
            assert!(
                !f.log.iter().any(|l| l == "recover -11" || l == "recover 0"),
                "EAGAIN is waited on, not recovered"
            );
            assert_eq!(f.closes, 1);
        });
    }

    #[test]
    fn a_device_that_cannot_recover_ends_the_thread_and_stop_still_cleans_up() {
        let (lib, _g) = fake(|f| {
            f.write_script = VecDeque::from(vec![-5; 100]);
            f.recover_result = -5;
        });
        let out = AudioOutput::start_with_device(Box::new(AlsaDevice::open(lib, "default").unwrap())).unwrap();
        wait_for("the thread to give up", || {
            with(|f| f.log.iter().filter(|l| *l == "recover -5").count()) >= MAX_FAILURES as usize
        });
        std::thread::sleep(Duration::from_millis(50));
        let tries = with(|f| f.log.iter().filter(|l| *l == "recover -5").count());
        assert_eq!(tries, MAX_FAILURES as usize, "it stops trying");
        out.stop();
        with(|f| assert_eq!((f.open_pcms, f.closes), (0, 1)));
    }

    #[test]
    fn stopping_is_prompt_even_when_the_device_never_has_room() {
        let (lib, _g) = fake(|f| f.wait_result = 0);
        let out = AudioOutput::start_with_device(Box::new(AlsaDevice::open(lib, "default").unwrap())).unwrap();
        std::thread::sleep(Duration::from_millis(30));
        let t = Instant::now();
        out.stop();
        assert!(t.elapsed() < Duration::from_millis(500), "stop took {:?}", t.elapsed());
        with(|f| assert_eq!((f.f32_written.len(), f.closes), (0, 1)));
    }

    #[test]
    #[cfg_attr(miri, ignore)] // Miri cannot call into a real library
    fn a_device_that_takes_sound_instantly_is_still_played_in_real_time() {
        let (lib, _g) = fake(|_| {});
        let out = AudioOutput::start_with_device(Box::new(AlsaDevice::open(lib, "default").unwrap())).unwrap();
        let t = Instant::now();
        std::thread::sleep(Duration::from_millis(300));
        let frames = out.status().frames as f64;
        let elapsed = t.elapsed().as_secs_f64();
        out.stop();
        // at most one buffer (1920) and one period (480) ahead of the clock
        assert!(frames <= elapsed * 48000.0 + 2400.0 + 480.0, "{frames} frames in {elapsed} s");
        assert!(frames >= 0.3 * 48000.0 * 0.8, "{frames} frames in {elapsed} s");
    }

    // ---- the real libasound (skipped where it is not installed) ----

    fn real() -> Option<Lib> {
        match Lib::load() {
            Ok(lib) => Some(lib),
            Err(e) => {
                eprintln!("skipped: {e}");
                None
            }
        }
    }

    #[test]
    #[cfg_attr(miri, ignore)] // Miri cannot call into a real library
    fn the_real_null_device_plays_in_real_time() {
        let Some(lib) = real() else { return };
        let device = AlsaDevice::open(lib, "null").unwrap();
        assert_eq!((device.format(), device.sample_format()), ((48000, 2), SampleFormat::F32));
        let out = AudioOutput::start_with_device(Box::new(device)).unwrap();
        let t = Instant::now();
        std::thread::sleep(Duration::from_millis(500));
        let (frames, elapsed) = (out.status().frames as f64, t.elapsed().as_secs_f64());
        let s = out.status();
        out.stop();
        assert!((frames - elapsed * 48000.0).abs() < 48000.0 * 0.1, "{frames} frames in {elapsed} s");
        assert_eq!((s.panics, s.contended), (0, 0));
    }

    #[test]
    #[cfg_attr(miri, ignore)] // Miri cannot call into a real library
    fn what_reaches_the_real_alsa_file_device_is_the_mixers_sound_and_a_true_sine() {
        let Some(lib) = real() else { return };
        let path = std::env::temp_dir().join(format!("brightkiln-alsa-{}.raw", std::process::id()));
        let _ = std::fs::remove_file(&path);
        let device = AlsaDevice::open(lib, &format!("file:FILE={},FORMAT=raw", path.display())).unwrap();
        let block = device.period * 2;
        let out = AudioOutput::start_with_device(Box::new(device)).unwrap();
        out.with_mixer(|m| *m = sine_mixer(48000));
        std::thread::sleep(Duration::from_millis(400));
        out.stop();
        let bytes = std::fs::read(&path).unwrap();
        let _ = std::fs::remove_file(&path);
        let got: Vec<f32> = bytes.chunks_exact(4).map(|b| f32::from_le_bytes([b[0], b[1], b[2], b[3]])).collect();
        assert!(got.len() >= 2 * 48000 / 10, "only {} samples reached the file", got.len());
        // blocks before the sine was put in are silent; the sine starts at 0, so round back to the start of its block
        let first = got.iter().position(|&x| x != 0.0).unwrap() / block * block;
        let want = sine_mixer(48000).render((got.len() - first) / 2).unwrap().into_samples();
        assert_eq!(&got[first..], &want[..], "the file holds exactly what the mixer renders");
        // and, independently of our synthesis code, it is a 441 Hz sine (100 samples per cycle) of amplitude 0.5
        let left: Vec<f64> = got[first..].iter().step_by(2).map(|&x| x as f64).collect();
        let mut worst = 0.0f64;
        for (n, &x) in left.iter().enumerate().take(4800) {
            let expect = 0.5 * (2.0 * std::f64::consts::PI * 441.0 * n as f64 / 48000.0).sin();
            // a mono sound at the centre is 3 dB down on each side (constant-power pan): cos(pi/4)
            worst = worst.max((x - expect * std::f64::consts::FRAC_1_SQRT_2).abs());
        }
        assert!(worst < 1e-4, "differs from a true sine by {worst}");
    }
}

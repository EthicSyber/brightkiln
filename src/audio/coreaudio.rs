//! Sound output through CoreAudio, on macOS.
//!
//! Written from Apple's documented interface (Audio Unit and Audio Component Services): the types, constants and functions
//! below are declared here, so nothing but the system's own `AudioToolbox` framework is involved. The device is a *default
//! output* audio unit with a render callback: the system calls the callback on its audio thread whenever it needs the next
//! block, and the callback fills it from the mixer (see [`super::output`]).
//!
//! The unit is asked what format the hardware has, and fed 32-bit float interleaved sound at that sample rate (mono if the
//! hardware is mono, otherwise stereo); the unit converts to whatever the device really wants.
//!
//! **Testing without a Mac.** On other platforms this file is compiled for the tests only, against a *fake* CoreAudio (the
//! `sys` module at the bottom) that checks the way the real one is used: the order of calls, the sizes of the structures, that
//! the format is set before the callback, that nothing is torn down while running, and that everything is released. That
//! covers this code's own logic.
//!
//! The declarations were also compared, structure by structure, constant by constant and function by function, with bindings
//! generated mechanically from Apple's own headers (the `objc2-audio-toolbox` and `objc2-core-audio-types` crates), and the
//! macOS build is type-checked and linted for `aarch64-apple-darwin` on every run of `scripts/test_all.sh` where that target
//! is installed. It has also been run on a Mac's built-in output (48 kHz, stereo, 512-frame blocks at real-time pace, no lost
//! blocks, pan correct); headphones plugged in mid-play and devices at 44.1 or 96 kHz are still unchecked.

use super::output::{fill, Device, Shared};
use std::ffi::c_void;
use std::sync::Arc;

type OSStatus = i32;
type AudioComponent = *mut c_void;
type AudioUnit = *mut c_void;

const fn four_cc(b: &[u8; 4]) -> u32 {
    ((b[0] as u32) << 24) | ((b[1] as u32) << 16) | ((b[2] as u32) << 8) | b[3] as u32
}

const K_AUDIO_UNIT_TYPE_OUTPUT: u32 = four_cc(b"auou");
const K_AUDIO_UNIT_SUB_TYPE_DEFAULT_OUTPUT: u32 = four_cc(b"def ");
const K_AUDIO_UNIT_MANUFACTURER_APPLE: u32 = four_cc(b"appl");
const K_AUDIO_FORMAT_LINEAR_PCM: u32 = four_cc(b"lpcm");
const K_AUDIO_FORMAT_FLAG_IS_FLOAT: u32 = 1;
const K_AUDIO_FORMAT_FLAG_IS_PACKED: u32 = 8;
const K_AUDIO_UNIT_PROPERTY_STREAM_FORMAT: u32 = 8;
const K_AUDIO_UNIT_PROPERTY_SET_RENDER_CALLBACK: u32 = 23;
const K_AUDIO_UNIT_SCOPE_INPUT: u32 = 1;
const K_AUDIO_UNIT_SCOPE_OUTPUT: u32 = 2;

#[repr(C)]
#[derive(Clone, Copy)]
struct AudioComponentDescription {
    component_type: u32,
    component_sub_type: u32,
    component_manufacturer: u32,
    component_flags: u32,
    component_flags_mask: u32,
}

#[repr(C)]
#[derive(Clone, Copy, Default)]
struct AudioStreamBasicDescription {
    sample_rate: f64,
    format_id: u32,
    format_flags: u32,
    bytes_per_packet: u32,
    frames_per_packet: u32,
    bytes_per_frame: u32,
    channels_per_frame: u32,
    bits_per_channel: u32,
    reserved: u32,
}

#[repr(C)]
struct AudioBuffer {
    number_channels: u32,
    data_byte_size: u32,
    data: *mut c_void,
}

#[repr(C)]
struct AudioBufferList {
    number_buffers: u32,
    buffers: [AudioBuffer; 1],
}

/// `AURenderCallback`: (refcon, action flags, time stamp, bus, frames, the buffers to fill) -> status.
type RenderProc =
    unsafe extern "C" fn(*mut c_void, *mut u32, *const c_void, u32, u32, *mut AudioBufferList) -> OSStatus;

#[repr(C)]
struct AURenderCallbackStruct {
    input_proc: RenderProc,
    input_proc_ref_con: *mut c_void,
}

fn check(status: OSStatus, what: &str) -> Result<(), String> {
    if status == 0 {
        Ok(())
    } else {
        Err(format!("{what} failed (CoreAudio error {status})"))
    }
}

/// The system calls this, on its audio thread, for every block. It must not block, allocate without need, or unwind.
unsafe extern "C" fn render_callback(
    ref_con: *mut c_void,
    _flags: *mut u32,
    _time_stamp: *const c_void,
    _bus: u32,
    frames: u32,
    io: *mut AudioBufferList,
) -> OSStatus {
    if ref_con.is_null() || io.is_null() {
        return 0;
    }
    let shared = &*(ref_con as *const Shared);
    let list = &mut *io;
    if list.number_buffers < 1 || list.buffers[0].data.is_null() {
        return 0;
    }
    let buffer = &mut list.buffers[0];
    // never write more than the system gave room for
    let room = buffer.data_byte_size as usize / std::mem::size_of::<f32>();
    let wanted = frames as usize * shared.channels();
    let out = std::slice::from_raw_parts_mut(buffer.data as *mut f32, wanted.min(room));
    fill(shared, out);
    0
}

/// The default output, as an audio unit.
pub(crate) struct CoreAudioDevice {
    unit: AudioUnit,
    sample_rate: u32,
    channels: u16,
    /// The `Arc<Shared>` handed to the callback, as a raw pointer, until the unit is gone.
    shared: *const Shared,
    started: bool,
}

// The unit is only ever touched by the thread that owns the device; the callback gets its own reference to the shared state.
unsafe impl Send for CoreAudioDevice {}

impl CoreAudioDevice {
    /// Finds the default output and asks the hardware what it is. Nothing plays until [`Device::start`].
    pub(crate) fn open() -> Result<CoreAudioDevice, String> {
        unsafe {
            let wanted = AudioComponentDescription {
                component_type: K_AUDIO_UNIT_TYPE_OUTPUT,
                component_sub_type: K_AUDIO_UNIT_SUB_TYPE_DEFAULT_OUTPUT,
                component_manufacturer: K_AUDIO_UNIT_MANUFACTURER_APPLE,
                component_flags: 0,
                component_flags_mask: 0,
            };
            let component = sys::AudioComponentFindNext(std::ptr::null_mut(), &wanted);
            if component.is_null() {
                return Err("no default audio output was found".to_string());
            }
            let mut unit: AudioUnit = std::ptr::null_mut();
            check(sys::AudioComponentInstanceNew(component, &mut unit), "creating the audio output")?;
            let mut device =
                CoreAudioDevice { unit, sample_rate: 44100, channels: 2, shared: std::ptr::null(), started: false };
            // from here on, an error drops `device`, which releases the unit
            let mut hardware = AudioStreamBasicDescription::default();
            let mut size = std::mem::size_of::<AudioStreamBasicDescription>() as u32;
            check(
                sys::AudioUnitGetProperty(
                    unit,
                    K_AUDIO_UNIT_PROPERTY_STREAM_FORMAT,
                    K_AUDIO_UNIT_SCOPE_OUTPUT,
                    0,
                    &mut hardware as *mut _ as *mut c_void,
                    &mut size,
                ),
                "asking the audio output for its format",
            )?;
            let rate = hardware.sample_rate;
            device.sample_rate =
                if rate.is_finite() && (1000.0..=768_000.0).contains(&rate) { rate as u32 } else { 44100 };
            device.channels = if hardware.channels_per_frame == 1 { 1 } else { 2 };
            let channels = device.channels as u32;
            let ours = AudioStreamBasicDescription {
                sample_rate: device.sample_rate as f64,
                format_id: K_AUDIO_FORMAT_LINEAR_PCM,
                format_flags: K_AUDIO_FORMAT_FLAG_IS_FLOAT | K_AUDIO_FORMAT_FLAG_IS_PACKED,
                bytes_per_packet: 4 * channels,
                frames_per_packet: 1,
                bytes_per_frame: 4 * channels,
                channels_per_frame: channels,
                bits_per_channel: 32,
                reserved: 0,
            };
            check(
                sys::AudioUnitSetProperty(
                    unit,
                    K_AUDIO_UNIT_PROPERTY_STREAM_FORMAT,
                    K_AUDIO_UNIT_SCOPE_INPUT,
                    0,
                    &ours as *const _ as *const c_void,
                    std::mem::size_of::<AudioStreamBasicDescription>() as u32,
                ),
                "setting the audio output's format",
            )?;
            Ok(device)
        }
    }
}

impl Device for CoreAudioDevice {
    fn format(&self) -> (u32, u16) {
        (self.sample_rate, self.channels)
    }

    fn start(&mut self, shared: Arc<Shared>) -> Result<(), String> {
        if self.started || !self.shared.is_null() {
            return Err("the audio output is already started".to_string());
        }
        self.shared = Arc::into_raw(shared);
        unsafe {
            let callback =
                AURenderCallbackStruct { input_proc: render_callback, input_proc_ref_con: self.shared as *mut c_void };
            check(
                sys::AudioUnitSetProperty(
                    self.unit,
                    K_AUDIO_UNIT_PROPERTY_SET_RENDER_CALLBACK,
                    K_AUDIO_UNIT_SCOPE_INPUT,
                    0,
                    &callback as *const _ as *const c_void,
                    std::mem::size_of::<AURenderCallbackStruct>() as u32,
                ),
                "connecting the audio output",
            )?;
            check(sys::AudioUnitInitialize(self.unit), "initialising the audio output")?;
            if let Err(e) = check(sys::AudioOutputUnitStart(self.unit), "starting the audio output") {
                sys::AudioUnitUninitialize(self.unit);
                return Err(e);
            }
        }
        self.started = true;
        Ok(())
    }

    fn stop(&mut self) {
        unsafe {
            if self.started {
                sys::AudioOutputUnitStop(self.unit);
                sys::AudioUnitUninitialize(self.unit);
                self.started = false;
            }
            if !self.unit.is_null() {
                sys::AudioComponentInstanceDispose(self.unit);
                self.unit = std::ptr::null_mut();
            }
            if !self.shared.is_null() {
                // the unit is gone, so the callback can no longer be running: now the shared state can be let go
                drop(Arc::from_raw(self.shared));
                self.shared = std::ptr::null();
            }
        }
    }
}

impl Drop for CoreAudioDevice {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The real thing: Apple's functions, from the system's AudioToolbox framework.
#[cfg(target_os = "macos")]
mod sys {
    use super::*;

    #[link(name = "AudioToolbox", kind = "framework")]
    extern "C" {
        pub fn AudioComponentFindNext(
            component: AudioComponent,
            description: *const AudioComponentDescription,
        ) -> AudioComponent;
        pub fn AudioComponentInstanceNew(component: AudioComponent, out: *mut AudioUnit) -> OSStatus;
        pub fn AudioComponentInstanceDispose(unit: AudioUnit) -> OSStatus;
        pub fn AudioUnitGetProperty(
            unit: AudioUnit,
            property: u32,
            scope: u32,
            element: u32,
            data: *mut c_void,
            size: *mut u32,
        ) -> OSStatus;
        pub fn AudioUnitSetProperty(
            unit: AudioUnit,
            property: u32,
            scope: u32,
            element: u32,
            data: *const c_void,
            size: u32,
        ) -> OSStatus;
        pub fn AudioUnitInitialize(unit: AudioUnit) -> OSStatus;
        pub fn AudioUnitUninitialize(unit: AudioUnit) -> OSStatus;
        pub fn AudioOutputUnitStart(unit: AudioUnit) -> OSStatus;
        pub fn AudioOutputUnitStop(unit: AudioUnit) -> OSStatus;
    }
}

/// A stand-in for CoreAudio that insists on being used correctly. Only compiled for tests on other platforms.
#[cfg(not(target_os = "macos"))]
mod sys {
    #![allow(non_snake_case)]
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};
    use std::sync::Mutex;
    use std::thread::JoinHandle;

    pub struct Fake {
        pub log: Vec<&'static str>,
        pub device_rate: f64,
        pub device_channels: u32,
        pub no_device: bool,
        /// Make the nth (from 0) call of this function fail.
        pub fail: Option<(&'static str, usize)>,
        pub format: Option<AudioStreamBasicDescription>,
        pub callback: Option<(RenderProc, usize)>,
        pub initialized: bool,
        pub running: bool,
        pub live_units: i32,
        pub stop: Option<Arc<AtomicBool>>,
        pub thread: Option<JoinHandle<()>>,
        pub captured: Arc<Mutex<Vec<f32>>>,
        /// How many owners the callback's shared state had at the moment the unit was stopped.
        pub owners_at_stop: Option<usize>,
    }

    pub static FAKE: Mutex<Option<Fake>> = Mutex::new(None);
    /// Tests that use the fake take this first, so they do not trample each other.
    pub static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    pub fn reset(rate: f64, channels: u32) {
        *FAKE.lock().unwrap() = Some(Fake {
            log: Vec::new(),
            device_rate: rate,
            device_channels: channels,
            no_device: false,
            fail: None,
            format: None,
            callback: None,
            initialized: false,
            running: false,
            live_units: 0,
            stop: None,
            thread: None,
            captured: Arc::new(Mutex::new(Vec::new())),
            owners_at_stop: None,
        });
    }

    pub fn with<R>(f: impl FnOnce(&mut Fake) -> R) -> R {
        f(FAKE.lock().unwrap().as_mut().expect("the fake must be reset first"))
    }

    /// Logs the call; returns the error status if this call is the one made to fail.
    fn enter(name: &'static str) -> OSStatus {
        with(|f| {
            let n = f.log.iter().filter(|&&l| l == name).count();
            f.log.push(name);
            if f.fail == Some((name, n)) {
                -50
            } else {
                0
            }
        })
    }

    const UNIT: usize = 0x1000;

    pub unsafe fn AudioComponentFindNext(
        _component: AudioComponent,
        description: *const AudioComponentDescription,
    ) -> AudioComponent {
        enter("AudioComponentFindNext");
        let d = *description;
        assert_eq!(
            (d.component_type, d.component_sub_type, d.component_manufacturer),
            (four_cc(b"auou"), four_cc(b"def "), four_cc(b"appl"))
        );
        assert_eq!((d.component_flags, d.component_flags_mask), (0, 0));
        if with(|f| f.no_device) {
            std::ptr::null_mut()
        } else {
            0x2000 as AudioComponent
        }
    }

    pub unsafe fn AudioComponentInstanceNew(component: AudioComponent, out: *mut AudioUnit) -> OSStatus {
        assert!(!component.is_null());
        let status = enter("AudioComponentInstanceNew");
        if status == 0 {
            with(|f| f.live_units += 1);
            *out = UNIT as AudioUnit;
        }
        status
    }

    pub unsafe fn AudioUnitGetProperty(
        unit: AudioUnit,
        property: u32,
        scope: u32,
        element: u32,
        data: *mut c_void,
        size: *mut u32,
    ) -> OSStatus {
        assert_eq!(unit as usize, UNIT);
        let status = enter("AudioUnitGetProperty");
        assert_eq!(
            (property, scope, element),
            (8, 2, 0),
            "the hardware format is asked for on the output scope of element 0"
        );
        assert_eq!(*size as usize, std::mem::size_of::<AudioStreamBasicDescription>());
        if status == 0 {
            let (rate, channels) = with(|f| (f.device_rate, f.device_channels));
            *(data as *mut AudioStreamBasicDescription) = AudioStreamBasicDescription {
                sample_rate: rate,
                format_id: K_AUDIO_FORMAT_LINEAR_PCM,
                format_flags: K_AUDIO_FORMAT_FLAG_IS_FLOAT | K_AUDIO_FORMAT_FLAG_IS_PACKED,
                bytes_per_packet: 4 * channels,
                frames_per_packet: 1,
                bytes_per_frame: 4 * channels,
                channels_per_frame: channels,
                bits_per_channel: 32,
                reserved: 0,
            };
        }
        status
    }

    pub unsafe fn AudioUnitSetProperty(
        unit: AudioUnit,
        property: u32,
        scope: u32,
        element: u32,
        data: *const c_void,
        size: u32,
    ) -> OSStatus {
        assert_eq!(unit as usize, UNIT);
        let status = enter("AudioUnitSetProperty");
        assert_eq!((scope, element), (1, 0), "what we feed is set on the input scope of element 0");
        assert!(!with(|f| f.initialized), "properties are set before the unit is initialised");
        match property {
            8 => {
                assert_eq!(size as usize, std::mem::size_of::<AudioStreamBasicDescription>());
                if status == 0 {
                    with(|f| f.format = Some(*(data as *const AudioStreamBasicDescription)));
                }
            }
            23 => {
                assert_eq!(size as usize, std::mem::size_of::<AURenderCallbackStruct>());
                assert!(with(|f| f.format.is_some()), "the format is set before the callback");
                if status == 0 {
                    let cb = &*(data as *const AURenderCallbackStruct);
                    with(|f| f.callback = Some((cb.input_proc, cb.input_proc_ref_con as usize)));
                }
            }
            other => panic!("an unexpected property {other}"),
        }
        status
    }

    pub unsafe fn AudioUnitInitialize(unit: AudioUnit) -> OSStatus {
        assert_eq!(unit as usize, UNIT);
        let status = enter("AudioUnitInitialize");
        assert!(with(|f| f.callback.is_some()), "the callback is connected before the unit is initialised");
        if status == 0 {
            with(|f| f.initialized = true);
        }
        status
    }

    pub unsafe fn AudioOutputUnitStart(unit: AudioUnit) -> OSStatus {
        assert_eq!(unit as usize, UNIT);
        let status = enter("AudioOutputUnitStart");
        assert!(with(|f| f.initialized), "the unit is initialised before it is started");
        if status != 0 {
            return status;
        }
        let (proc, ref_con, format, captured) = with(|f| {
            let (p, r) = f.callback.unwrap();
            (p, r, f.format.unwrap(), f.captured.clone())
        });
        let stop = Arc::new(AtomicBool::new(false));
        let flag = stop.clone();
        let thread = std::thread::spawn(move || {
            let channels = format.channels_per_frame as usize;
            let frames = 512usize;
            while !flag.load(Ordering::Relaxed) {
                let mut block = vec![f32::NAN; frames * channels];
                let mut list = AudioBufferList {
                    number_buffers: 1,
                    buffers: [AudioBuffer {
                        number_channels: channels as u32,
                        data_byte_size: (block.len() * 4) as u32,
                        data: block.as_mut_ptr() as *mut c_void,
                    }],
                };
                let mut flags = 0u32;
                let result = proc(ref_con as *mut c_void, &mut flags, std::ptr::null(), 0, frames as u32, &mut list);
                assert_eq!(result, 0);
                assert!(block.iter().all(|s| !s.is_nan()), "the callback must fill the whole block");
                captured.lock().unwrap().extend_from_slice(&block);
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
        });
        with(|f| {
            f.stop = Some(stop);
            f.thread = Some(thread);
            f.running = true;
        });
        0
    }

    pub unsafe fn AudioOutputUnitStop(unit: AudioUnit) -> OSStatus {
        assert_eq!(unit as usize, UNIT);
        let status = enter("AudioOutputUnitStop");
        assert!(with(|f| f.running), "only a running unit is stopped");
        // the callback is still running, so whatever it points at must still be alive: count its owners without touching more
        let (_, ref_con) = with(|f| f.callback.unwrap());
        let ptr = ref_con as *const Shared;
        Arc::increment_strong_count(ptr);
        let probe = Arc::from_raw(ptr);
        let owners = Arc::strong_count(&probe) - 1;
        drop(probe);
        with(|f| f.owners_at_stop = Some(owners));
        let (stop, thread) = with(|f| (f.stop.take(), f.thread.take()));
        if let Some(stop) = stop {
            stop.store(true, Ordering::Relaxed);
        }
        if let Some(t) = thread {
            t.join().unwrap(); // not holding the fake's lock, so the callback thread can finish
        }
        with(|f| f.running = false);
        status
    }

    pub unsafe fn AudioUnitUninitialize(unit: AudioUnit) -> OSStatus {
        assert_eq!(unit as usize, UNIT);
        let status = enter("AudioUnitUninitialize");
        assert!(!with(|f| f.running), "a unit is stopped before it is uninitialised");
        with(|f| f.initialized = false);
        status
    }

    pub unsafe fn AudioComponentInstanceDispose(unit: AudioUnit) -> OSStatus {
        assert_eq!(unit as usize, UNIT);
        let status = enter("AudioComponentInstanceDispose");
        assert!(with(|f| !f.running && !f.initialized), "a unit is stopped and uninitialised before it is disposed");
        with(|f| f.live_units -= 1);
        status
    }
}

#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    use super::sys::{reset, with, ONE_AT_A_TIME};
    use super::*;
    use crate::audio::mixer::PlayOptions;
    use crate::audio::output::AudioOutput;
    use crate::audio::AudioBuffer as Sound;
    use std::time::{Duration, Instant};

    fn serial() -> std::sync::MutexGuard<'static, ()> {
        ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn dc(frames: usize, v: f32, rate: u32) -> Sound {
        Sound::from_samples(rate, 1, vec![v; frames]).unwrap()
    }

    #[test]
    fn the_structures_have_the_sizes_and_layout_of_apples() {
        use std::mem::size_of;
        assert_eq!(size_of::<AudioComponentDescription>(), 20);
        assert_eq!(size_of::<AudioStreamBasicDescription>(), 40);
        let asbd = AudioStreamBasicDescription::default();
        let offset = |field: *const u32| field as usize - &asbd as *const _ as usize;
        assert_eq!((offset(&asbd.format_id), offset(&asbd.channels_per_frame), offset(&asbd.reserved)), (8, 28, 36));
        assert_eq!(size_of::<AudioBuffer>(), 16);
        let list = AudioBufferList {
            number_buffers: 1,
            buffers: [AudioBuffer { number_channels: 0, data_byte_size: 0, data: std::ptr::null_mut() }],
        };
        assert_eq!(
            (size_of::<AudioBufferList>(), &list.buffers as *const _ as usize - &list as *const _ as usize),
            (24, 8)
        );
        assert_eq!(size_of::<AURenderCallbackStruct>(), 16);
        assert_eq!(
            (K_AUDIO_UNIT_TYPE_OUTPUT, K_AUDIO_FORMAT_LINEAR_PCM),
            (0x6175_6F75, 0x6C70_636D),
            "'auou' and 'lpcm'"
        );
        assert_eq!(
            (K_AUDIO_UNIT_SUB_TYPE_DEFAULT_OUTPUT, K_AUDIO_UNIT_MANUFACTURER_APPLE),
            (0x6465_6620, 0x6170_706C),
            "'def ' and 'appl'"
        );
    }

    #[test]
    fn opening_asks_the_hardware_and_sets_a_float_interleaved_format_to_match() {
        let _one = serial();
        reset(48000.0, 2);
        let device = CoreAudioDevice::open().unwrap();
        assert_eq!(device.format(), (48000, 2));
        let f = with(|f| f.format).unwrap();
        assert_eq!((f.sample_rate, f.format_id, f.format_flags), (48000.0, K_AUDIO_FORMAT_LINEAR_PCM, 1 | 8));
        assert_eq!(
            (f.channels_per_frame, f.bytes_per_frame, f.bytes_per_packet, f.frames_per_packet, f.bits_per_channel),
            (2, 8, 8, 1, 32)
        );
        drop(device);
        reset(44100.0, 1);
        assert_eq!(CoreAudioDevice::open().unwrap().format(), (44100, 1), "a mono device is fed mono");
        reset(96000.0, 6);
        let six = CoreAudioDevice::open().unwrap();
        assert_eq!(six.format(), (96000, 2), "more than two channels: fed stereo");
        reset(0.0, 2);
        assert_eq!(CoreAudioDevice::open().unwrap().format(), (44100, 2), "a rate that makes no sense is replaced");
        reset(f64::NAN, 2);
        assert_eq!(CoreAudioDevice::open().unwrap().format().0, 44100);
    }

    #[test]
    fn the_calls_are_made_in_the_order_the_api_needs_and_everything_is_released() {
        let _one = serial();
        reset(48000.0, 2);
        let shared = Arc::new(Shared::new(crate::audio::mixer::Mixer::new(48000, 2).unwrap()));
        let mut device = CoreAudioDevice::open().unwrap();
        device.start(shared.clone()).unwrap();
        assert_eq!(Arc::strong_count(&shared), 2, "the callback holds its own reference");
        let before_stop = Arc::strong_count(&shared);
        assert!(device.start(shared.clone()).is_err(), "starting twice is refused");
        assert_eq!(Arc::strong_count(&shared), 2);
        std::thread::sleep(Duration::from_millis(20));
        device.stop();
        device.stop();
        assert_eq!(
            with(|f| f.owners_at_stop),
            Some(before_stop),
            "the device still held its reference when the unit was stopped"
        );
        assert_eq!(Arc::strong_count(&shared), 1, "and gives it back");
        let log = with(|f| f.log.clone());
        assert_eq!(
            log,
            [
                "AudioComponentFindNext",
                "AudioComponentInstanceNew",
                "AudioUnitGetProperty",
                "AudioUnitSetProperty",
                "AudioUnitSetProperty",
                "AudioUnitInitialize",
                "AudioOutputUnitStart",
                "AudioOutputUnitStop",
                "AudioUnitUninitialize",
                "AudioComponentInstanceDispose",
            ]
        );
        assert_eq!(with(|f| f.live_units), 0);
        let blocks = with(|f| f.captured.clone()).lock().unwrap().len();
        std::thread::sleep(Duration::from_millis(20));
        assert_eq!(with(|f| f.captured.clone()).lock().unwrap().len(), blocks, "nothing is rendered after the stop");
        drop(device);
        assert_eq!(with(|f| f.log.len()), 10, "dropping a stopped device calls nothing more");
    }

    #[test]
    fn a_device_that_is_dropped_without_being_stopped_cleans_up() {
        let _one = serial();
        reset(48000.0, 2);
        let shared = Arc::new(Shared::new(crate::audio::mixer::Mixer::new(48000, 2).unwrap()));
        {
            let mut d = CoreAudioDevice::open().unwrap();
            d.start(shared.clone()).unwrap();
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!((with(|f| f.live_units), Arc::strong_count(&shared)), (0, 1));
        assert!(with(|f| !f.running && !f.initialized));
        reset(48000.0, 2);
        drop(CoreAudioDevice::open().unwrap());
        assert_eq!(with(|f| f.live_units), 0, "one that was never started too");
    }

    #[test]
    fn every_failure_is_reported_and_leaves_nothing_behind() {
        let _one = serial();
        reset(48000.0, 2);
        with(|f| f.no_device = true);
        assert!(CoreAudioDevice::open().err().unwrap().contains("no default audio output"));
        for (name, nth) in [("AudioComponentInstanceNew", 0), ("AudioUnitGetProperty", 0), ("AudioUnitSetProperty", 0)]
        {
            reset(48000.0, 2);
            with(|f| f.fail = Some((name, nth)));
            let e = CoreAudioDevice::open().err().expect(name);
            assert!(e.contains("CoreAudio error -50"), "{name}: {e}");
            assert_eq!(with(|f| f.live_units), 0, "{name}: the unit is released");
        }
        for (name, nth) in [("AudioUnitSetProperty", 1), ("AudioUnitInitialize", 0), ("AudioOutputUnitStart", 0)] {
            reset(48000.0, 2);
            let shared = Arc::new(Shared::new(crate::audio::mixer::Mixer::new(48000, 2).unwrap()));
            let mut d = CoreAudioDevice::open().unwrap();
            with(|f| f.fail = Some((name, nth)));
            let e = d.start(shared.clone()).unwrap_err();
            assert!(e.contains("CoreAudio error -50"), "{name}: {e}");
            drop(d);
            assert_eq!(with(|f| f.live_units), 0, "{name}: the unit is released");
            assert_eq!(Arc::strong_count(&shared), 1, "{name}: the shared state is given back");
            assert!(with(|f| !f.running && !f.initialized), "{name}");
        }
    }

    #[test]
    fn what_the_mixer_plays_is_what_the_callback_hands_to_the_system() {
        let _one = serial();
        reset(48000.0, 2);
        let out = AudioOutput::start_with_device(Box::new(CoreAudioDevice::open().unwrap())).unwrap();
        assert_eq!((out.sample_rate(), out.channels()), (48000, 2));
        let id = out.load(&dc(48000, 0.5, 44100)).unwrap(); // a different rate: converted on the way in
        out.with_mixer(|m| m.play(id, &PlayOptions::default())).unwrap();
        let captured = with(|f| f.captured.clone());
        let start = Instant::now();
        while captured.lock().unwrap().iter().filter(|&&s| s != 0.0).count() < 4000 {
            assert!(start.elapsed() < Duration::from_secs(10), "no sound arrived");
            std::thread::sleep(Duration::from_millis(2));
        }
        let heard: Vec<f32> = captured.lock().unwrap().iter().copied().filter(|&s| s != 0.0).collect();
        let centred = 0.5 * std::f32::consts::FRAC_1_SQRT_2;
        assert!(
            heard.iter().skip(200).take(3000).all(|&s| (s - centred).abs() < 1e-3),
            "the voice arrives, centred, in both channels"
        );
        assert!(out.status().callbacks > 5 && out.status().panics == 0);
        out.stop();
        assert_eq!(with(|f| f.live_units), 0);
    }

    #[test]
    fn a_callback_that_is_given_nothing_or_too_little_does_no_harm() {
        let _one = serial();
        let shared = Shared::new(crate::audio::mixer::Mixer::new(48000, 2).unwrap());
        let ptr = &shared as *const Shared as *mut c_void;
        unsafe {
            assert_eq!(
                render_callback(
                    std::ptr::null_mut(),
                    std::ptr::null_mut(),
                    std::ptr::null(),
                    0,
                    64,
                    std::ptr::null_mut()
                ),
                0
            );
            assert_eq!(render_callback(ptr, std::ptr::null_mut(), std::ptr::null(), 0, 64, std::ptr::null_mut()), 0);
            let mut empty = AudioBufferList {
                number_buffers: 0,
                buffers: [AudioBuffer { number_channels: 2, data_byte_size: 0, data: std::ptr::null_mut() }],
            };
            assert_eq!(render_callback(ptr, std::ptr::null_mut(), std::ptr::null(), 0, 64, &mut empty), 0);
            let mut none = AudioBufferList {
                number_buffers: 1,
                buffers: [AudioBuffer { number_channels: 2, data_byte_size: 512, data: std::ptr::null_mut() }],
            };
            assert_eq!(render_callback(ptr, std::ptr::null_mut(), std::ptr::null(), 0, 64, &mut none), 0);
            // the system offers room for 10 frames but asks for 64: only 10 are written, and nothing past them is touched
            let mut block = vec![7.0f32; 64 * 2];
            let mut small = AudioBufferList {
                number_buffers: 1,
                buffers: [AudioBuffer {
                    number_channels: 2,
                    data_byte_size: 10 * 2 * 4,
                    data: block.as_mut_ptr() as *mut c_void,
                }],
            };
            assert_eq!(render_callback(ptr, std::ptr::null_mut(), std::ptr::null(), 0, 64, &mut small), 0);
            assert!(block[..20].iter().all(|&s| s == 0.0) && block[20..].iter().all(|&s| s == 7.0));
        }
    }
}

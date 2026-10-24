//! Sound output through WASAPI, on Windows.
//!
//! Written from Microsoft's documented Core Audio interfaces (`mmdeviceapi.h`, `audioclient.h`): the COM interfaces are
//! declared here as plain tables of functions, so nothing but the system's own `ole32` and `kernel32` is involved. The
//! device is the default render endpoint, opened in shared mode with event-driven buffering: the system signals an event
//! whenever it has room, and our thread fills that room from the mixer (see [`super::output`]).
//!
//! The endpoint is asked for its mix format, and fed 32-bit float interleaved sound at that sample rate (mono if the
//! endpoint is mono, otherwise stereo); `AUTOCONVERTPCM` asks the system to convert to whatever the endpoint really wants.
//! Every COM call happens on the one thread this module starts, which joins the multithreaded apartment for its own use.
//!
//! **Testing without Windows.** On other platforms this file is compiled for the tests only, against a *fake* WASAPI (the
//! `sys` module at the bottom) that checks the way the real one is used: the order of calls, the format handed over, that
//! the event is set before starting, that no more is written than there is room for, that every buffer obtained is
//! released, that every reference counted object is released exactly once, and that COM is left as it was found.
//!
//! The declarations (structures, constants, GUIDs, and the order of every method in every interface) are compiled against
//! the MinGW-w64 headers by `scripts/check_wasapi_decls.sh` and were compared with the `windows` crate's bindings, which
//! are generated from Microsoft's metadata. The Windows build is type-checked and linted for `x86_64-pc-windows-gnu` on every
//! run of `scripts/test_all.sh` where that target is installed. Only running it on Windows can show that it sounds right.

// Microsoft's names are kept for its types, so they can be found in its documentation and headers
#![allow(clippy::upper_case_acronyms)]

use super::output::{fill, Device, Shared};
use std::ffi::c_void;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::mpsc::{sync_channel, Receiver, SyncSender};
use std::sync::Arc;
use std::thread::JoinHandle;

type HRESULT = i32;
type HANDLE = *mut c_void;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct GUID {
    data1: u32,
    data2: u16,
    data3: u16,
    data4: [u8; 8],
}

const fn guid(data1: u32, data2: u16, data3: u16, d: u64) -> GUID {
    GUID { data1, data2, data3, data4: d.to_be_bytes() }
}

const CLSID_MM_DEVICE_ENUMERATOR: GUID = guid(0xBCDE0395, 0xE52F, 0x467C, 0x8E3D_C457_9291_692E);
const IID_IMM_DEVICE_ENUMERATOR: GUID = guid(0xA95664D2, 0x9614, 0x4F35, 0xA746_DE8D_B636_17E6);
const IID_IAUDIO_CLIENT: GUID = guid(0x1CB9AD4C, 0xDBFA, 0x4C32, 0xB178_C2F5_68A7_03B2);
const IID_IAUDIO_RENDER_CLIENT: GUID = guid(0xF294ACFC, 0x3146, 0x4483, 0xA7BF_ADDC_A7C2_60E2);
const KSDATAFORMAT_SUBTYPE_IEEE_FLOAT: GUID = guid(0x00000003, 0x0000, 0x0010, 0x8000_00AA_0038_9B71);

const COINIT_MULTITHREADED: u32 = 0;
const CLSCTX_ALL: u32 = 0x17;
const E_RENDER: i32 = 0;
const E_CONSOLE: i32 = 0;
const AUDCLNT_SHAREMODE_SHARED: i32 = 0;
const AUDCLNT_STREAMFLAGS_EVENTCALLBACK: u32 = 0x0004_0000;
const AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY: u32 = 0x0800_0000;
const AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM: u32 = 0x8000_0000;
const AUDCLNT_BUFFERFLAGS_SILENT: u32 = 2;
const WAVE_FORMAT_EXTENSIBLE: u16 = 0xFFFE;
const SPEAKER_FRONT_LEFT: u32 = 1;
const SPEAKER_FRONT_RIGHT: u32 = 2;
const SPEAKER_FRONT_CENTER: u32 = 4;
const WAIT_OBJECT_0: u32 = 0;
const WAIT_TIMEOUT: u32 = 0x102;
const RPC_E_CHANGED_MODE: HRESULT = 0x8001_0106_u32 as HRESULT;
/// 100-nanosecond units: 40 ms of buffer, as with the other devices.
const BUFFER_DURATION: i64 = 400_000;
/// How long the thread waits for the event before checking whether it should stop, in milliseconds.
const WAIT_MS: u32 = 100;
/// The thread gives up after this many failed calls in a row (the endpoint was unplugged, say).
const MAX_FAILURES: u32 = 8;

/// `WAVEFORMATEX`: byte-packed, 18 bytes.
#[repr(C, packed)]
#[derive(Clone, Copy)]
struct WAVEFORMATEX {
    format_tag: u16,
    channels: u16,
    samples_per_sec: u32,
    avg_bytes_per_sec: u32,
    block_align: u16,
    bits_per_sample: u16,
    cb_size: u16,
}

/// `WAVEFORMATEXTENSIBLE`: byte-packed, 40 bytes.
#[repr(C, packed)]
#[derive(Clone, Copy)]
struct WAVEFORMATEXTENSIBLE {
    format: WAVEFORMATEX,
    valid_bits_per_sample: u16,
    channel_mask: u32,
    sub_format: GUID,
}

type Unused = usize;

#[repr(C)]
struct IUnknownVtbl {
    query_interface: Unused,
    add_ref: unsafe extern "system" fn(*mut c_void) -> u32,
    release: unsafe extern "system" fn(*mut c_void) -> u32,
}

#[repr(C)]
struct IMMDeviceEnumeratorVtbl {
    base: IUnknownVtbl,
    enum_audio_endpoints: Unused,
    get_default_audio_endpoint: unsafe extern "system" fn(*mut c_void, i32, i32, *mut *mut c_void) -> HRESULT,
    get_device: Unused,
    register_endpoint_notification_callback: Unused,
    unregister_endpoint_notification_callback: Unused,
}

#[repr(C)]
struct IMMDeviceVtbl {
    base: IUnknownVtbl,
    activate: unsafe extern "system" fn(*mut c_void, *const GUID, u32, *const c_void, *mut *mut c_void) -> HRESULT,
    open_property_store: Unused,
    get_id: Unused,
    get_state: Unused,
}

#[repr(C)]
struct IAudioClientVtbl {
    base: IUnknownVtbl,
    initialize: unsafe extern "system" fn(*mut c_void, i32, u32, i64, i64, *const WAVEFORMATEX, *const GUID) -> HRESULT,
    get_buffer_size: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
    get_stream_latency: Unused,
    get_current_padding: unsafe extern "system" fn(*mut c_void, *mut u32) -> HRESULT,
    is_format_supported: Unused,
    get_mix_format: unsafe extern "system" fn(*mut c_void, *mut *mut WAVEFORMATEX) -> HRESULT,
    get_device_period: Unused,
    start: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    stop: unsafe extern "system" fn(*mut c_void) -> HRESULT,
    reset: Unused,
    set_event_handle: unsafe extern "system" fn(*mut c_void, HANDLE) -> HRESULT,
    get_service: unsafe extern "system" fn(*mut c_void, *const GUID, *mut *mut c_void) -> HRESULT,
}

#[repr(C)]
struct IAudioRenderClientVtbl {
    base: IUnknownVtbl,
    get_buffer: unsafe extern "system" fn(*mut c_void, u32, *mut *mut u8) -> HRESULT,
    release_buffer: unsafe extern "system" fn(*mut c_void, u32, u32) -> HRESULT,
}

/// A COM interface pointer, released when dropped.
struct Com<V> {
    ptr: *mut c_void,
    _vtbl: std::marker::PhantomData<V>,
}

impl<V> Com<V> {
    /// Takes ownership of one reference. `ptr` must be a live interface pointer of the kind `V` describes.
    unsafe fn new(ptr: *mut c_void) -> Result<Com<V>, String> {
        if ptr.is_null() {
            Err("the system returned no object".to_string())
        } else {
            Ok(Com { ptr, _vtbl: std::marker::PhantomData })
        }
    }

    fn vtbl(&self) -> &V {
        // a COM object starts with a pointer to its function table
        unsafe { &**(self.ptr as *const *const V) }
    }
}

impl<V> Drop for Com<V> {
    fn drop(&mut self) {
        unsafe {
            let base = &**(self.ptr as *const *const IUnknownVtbl);
            (base.release)(self.ptr);
        }
    }
}

fn check(hr: HRESULT, what: &str) -> Result<(), String> {
    if hr >= 0 {
        Ok(())
    } else {
        Err(format!("{what} failed (error 0x{:08X})", hr as u32))
    }
}

/// COM on this thread, left when dropped (if it was this thread's to leave).
struct ComApartment(bool);

impl ComApartment {
    fn join() -> Result<ComApartment, String> {
        let hr = unsafe { sys::CoInitializeEx(std::ptr::null(), COINIT_MULTITHREADED) };
        if hr == RPC_E_CHANGED_MODE {
            Ok(ComApartment(false)) // this thread already uses COM in another mode: use it as it is, and do not leave it
        } else {
            check(hr, "starting COM")?;
            Ok(ComApartment(true))
        }
    }
}

impl Drop for ComApartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { sys::CoUninitialize() }
        }
    }
}

/// An auto-reset event, closed when dropped.
struct Event(HANDLE);

impl Drop for Event {
    fn drop(&mut self) {
        unsafe { sys::CloseHandle(self.0) };
    }
}

/// Everything opened for one stream. Fields drop in order: the render client first, COM last.
struct Stream {
    render: Com<IAudioRenderClientVtbl>,
    client: Com<IAudioClientVtbl>,
    _device: Com<IMMDeviceVtbl>,
    _enumerator: Com<IMMDeviceEnumeratorVtbl>,
    event: Event,
    buffer_frames: u32,
    channels: usize,
    _com: ComApartment,
}

/// Opens the default endpoint and sets up a stream on it. Returns the stream and its (sample rate, channels).
fn open_stream() -> Result<(Stream, u32, u16), String> {
    unsafe {
        let com = ComApartment::join()?;
        let mut p: *mut c_void = std::ptr::null_mut();
        check(
            sys::CoCreateInstance(
                &CLSID_MM_DEVICE_ENUMERATOR,
                std::ptr::null_mut(),
                CLSCTX_ALL,
                &IID_IMM_DEVICE_ENUMERATOR,
                &mut p,
            ),
            "finding the sound devices",
        )?;
        let enumerator = Com::<IMMDeviceEnumeratorVtbl>::new(p)?;
        p = std::ptr::null_mut();
        check(
            (enumerator.vtbl().get_default_audio_endpoint)(enumerator.ptr, E_RENDER, E_CONSOLE, &mut p),
            "finding the default sound output",
        )?;
        let device = Com::<IMMDeviceVtbl>::new(p)?;
        p = std::ptr::null_mut();
        check(
            (device.vtbl().activate)(device.ptr, &IID_IAUDIO_CLIENT, CLSCTX_ALL, std::ptr::null(), &mut p),
            "opening the sound output",
        )?;
        let client = Com::<IAudioClientVtbl>::new(p)?;
        let mut mix: *mut WAVEFORMATEX = std::ptr::null_mut();
        check((client.vtbl().get_mix_format)(client.ptr, &mut mix), "asking the sound output for its format")?;
        if mix.is_null() {
            return Err("the sound output did not say what format it has".to_string());
        }
        let mix_format = std::ptr::read_unaligned(mix);
        sys::CoTaskMemFree(mix as *mut c_void);
        let rate = mix_format.samples_per_sec;
        let rate = if (1000..=768_000).contains(&rate) { rate } else { 48000 };
        let channels: u16 = if mix_format.channels == 1 { 1 } else { 2 };
        let ours = WAVEFORMATEXTENSIBLE {
            format: WAVEFORMATEX {
                format_tag: WAVE_FORMAT_EXTENSIBLE,
                channels,
                samples_per_sec: rate,
                avg_bytes_per_sec: rate * 4 * channels as u32,
                block_align: 4 * channels,
                bits_per_sample: 32,
                cb_size: (std::mem::size_of::<WAVEFORMATEXTENSIBLE>() - std::mem::size_of::<WAVEFORMATEX>()) as u16,
            },
            valid_bits_per_sample: 32,
            channel_mask: if channels == 1 { SPEAKER_FRONT_CENTER } else { SPEAKER_FRONT_LEFT | SPEAKER_FRONT_RIGHT },
            sub_format: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
        };
        check(
            (client.vtbl().initialize)(
                client.ptr,
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_EVENTCALLBACK
                    | AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM
                    | AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY,
                BUFFER_DURATION,
                0,
                &ours as *const WAVEFORMATEXTENSIBLE as *const WAVEFORMATEX,
                std::ptr::null(),
            ),
            "setting up the sound output",
        )?;
        let mut buffer_frames = 0u32;
        check((client.vtbl().get_buffer_size)(client.ptr, &mut buffer_frames), "asking for the buffer size")?;
        if buffer_frames == 0 {
            return Err("the sound output has no buffer".to_string());
        }
        let handle = sys::CreateEventW(std::ptr::null(), 0, 0, std::ptr::null());
        if handle.is_null() {
            return Err("could not create an event for the sound output".to_string());
        }
        let event = Event(handle);
        check((client.vtbl().set_event_handle)(client.ptr, event.0), "connecting the sound output's event")?;
        p = std::ptr::null_mut();
        check(
            (client.vtbl().get_service)(client.ptr, &IID_IAUDIO_RENDER_CLIENT, &mut p),
            "opening the sound output for writing",
        )?;
        let render = Com::<IAudioRenderClientVtbl>::new(p)?;
        let stream = Stream {
            render,
            client,
            _device: device,
            _enumerator: enumerator,
            event,
            buffer_frames,
            channels: channels as usize,
            _com: com,
        };
        Ok((stream, rate, channels))
    }
}

/// Gives the endpoint `frames` frames, from the mixer (or silence when `shared` is `None`).
fn write(stream: &Stream, frames: u32, shared: Option<&Shared>, scratch: &mut Vec<f32>) -> Result<(), String> {
    unsafe {
        let mut data: *mut u8 = std::ptr::null_mut();
        check((stream.render.vtbl().get_buffer)(stream.render.ptr, frames, &mut data), "getting the output buffer")?;
        let samples = frames as usize * stream.channels;
        let flags = match shared {
            Some(shared) if !data.is_null() => {
                if data as usize % std::mem::align_of::<f32>() == 0 {
                    fill(shared, std::slice::from_raw_parts_mut(data as *mut f32, samples));
                } else {
                    scratch.resize(samples, 0.0);
                    fill(shared, scratch);
                    std::ptr::copy_nonoverlapping(scratch.as_ptr() as *const u8, data, samples * 4);
                }
                0
            }
            _ => AUDCLNT_BUFFERFLAGS_SILENT,
        };
        check((stream.render.vtbl().release_buffer)(stream.render.ptr, frames, flags), "releasing the output buffer")
    }
}

/// Plays until `stop` is set or the endpoint fails for good.
fn play(stream: &Stream, shared: &Shared, stop: &AtomicBool) {
    let mut scratch = Vec::new();
    // the buffer starts full of silence, as Microsoft recommends, so the first period does not glitch
    if write(stream, stream.buffer_frames, None, &mut scratch).is_err() {
        return;
    }
    let client = &stream.client;
    if check(unsafe { (client.vtbl().start)(client.ptr) }, "starting the sound output").is_err() {
        return;
    }
    let mut failures = 0u32;
    while !stop.load(Ordering::Relaxed) && failures < MAX_FAILURES {
        let woke = unsafe { sys::WaitForSingleObject(stream.event.0, WAIT_MS) };
        if woke != WAIT_OBJECT_0 {
            if woke != WAIT_TIMEOUT {
                failures += 1;
            }
            continue;
        }
        let mut padding = 0u32;
        if unsafe { (client.vtbl().get_current_padding)(client.ptr, &mut padding) } < 0 {
            failures += 1;
            continue;
        }
        let room = stream.buffer_frames.saturating_sub(padding);
        if room == 0 {
            continue;
        }
        match write(stream, room, Some(shared), &mut scratch) {
            Ok(()) => failures = 0,
            Err(_) => failures += 1,
        }
    }
    unsafe { (client.vtbl().stop)(client.ptr) };
}

/// The default output endpoint, run by a thread of its own.
pub(crate) struct WasapiDevice {
    sample_rate: u32,
    channels: u16,
    start: Option<SyncSender<Arc<Shared>>>,
    stop: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
}

impl WasapiDevice {
    /// Opens the default output (on the device's own thread) and reports its format. Nothing plays until [`Device::start`].
    pub(crate) fn open() -> Result<WasapiDevice, String> {
        let (opened_tx, opened_rx) = sync_channel::<Result<(u32, u16), String>>(1);
        let (start_tx, start_rx): (SyncSender<Arc<Shared>>, Receiver<Arc<Shared>>) = sync_channel(1);
        let stop = Arc::new(AtomicBool::new(false));
        let thread_stop = stop.clone();
        let thread = std::thread::Builder::new()
            .name("brightkiln-wasapi-output".to_string())
            .spawn(move || {
                let (stream, rate, channels) = match open_stream() {
                    Ok(opened) => opened,
                    Err(e) => {
                        let _ = opened_tx.send(Err(e));
                        return;
                    }
                };
                let _ = opened_tx.send(Ok((rate, channels)));
                // wait to be started; if the device is dropped first, the channel closes and the stream is let go
                if let Ok(shared) = start_rx.recv() {
                    play(&stream, &shared, &thread_stop);
                }
                drop(stream);
            })
            .map_err(|e| format!("could not start the output thread: {e}"))?;
        match opened_rx.recv() {
            Ok(Ok((sample_rate, channels))) => {
                Ok(WasapiDevice { sample_rate, channels, start: Some(start_tx), stop, thread: Some(thread) })
            }
            Ok(Err(e)) => {
                let _ = thread.join();
                Err(e)
            }
            Err(_) => {
                let _ = thread.join();
                Err("the sound output thread ended unexpectedly".to_string())
            }
        }
    }
}

impl Device for WasapiDevice {
    fn format(&self) -> (u32, u16) {
        (self.sample_rate, self.channels)
    }

    fn start(&mut self, shared: Arc<Shared>) -> Result<(), String> {
        let start = self.start.take().ok_or_else(|| "the audio output is already started".to_string())?;
        start.send(shared).map_err(|_| "the sound output thread ended unexpectedly".to_string())
    }

    fn stop(&mut self) {
        self.stop.store(true, Ordering::Relaxed);
        self.start = None; // a thread still waiting to be started gives up
        if let Some(thread) = self.thread.take() {
            let _ = thread.join();
        }
    }
}

impl Drop for WasapiDevice {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The real thing: the system's COM and synchronisation functions.
#[cfg(windows)]
mod sys {
    use super::*;

    #[link(name = "ole32")]
    extern "system" {
        pub fn CoInitializeEx(reserved: *const c_void, coinit: u32) -> HRESULT;
        pub fn CoUninitialize();
        pub fn CoCreateInstance(
            clsid: *const GUID,
            outer: *mut c_void,
            context: u32,
            iid: *const GUID,
            out: *mut *mut c_void,
        ) -> HRESULT;
        pub fn CoTaskMemFree(p: *mut c_void);
    }

    #[link(name = "kernel32")]
    extern "system" {
        pub fn CreateEventW(
            attributes: *const c_void,
            manual_reset: i32,
            initial_state: i32,
            name: *const u16,
        ) -> HANDLE;
        pub fn WaitForSingleObject(handle: HANDLE, milliseconds: u32) -> u32;
        pub fn CloseHandle(handle: HANDLE) -> i32;
    }
}

/// A stand-in for WASAPI that insists on being used correctly. Only compiled for tests on other platforms.
#[cfg(not(windows))]
mod sys {
    #![allow(non_snake_case)]
    use super::*;
    use std::sync::Mutex;
    use std::time::{Duration, Instant};

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    pub enum Kind {
        Enumerator,
        Device,
        Client,
        Render,
    }

    #[repr(C)]
    struct Object {
        vtbl: *const c_void,
        kind: Kind,
    }

    pub struct Fake {
        pub log: Vec<&'static str>,
        /// The endpoint's mix format.
        pub mix_rate: u32,
        pub mix_channels: u16,
        /// Make the nth (from 0) call of this function fail.
        pub fail: Option<(&'static str, usize)>,
        /// Make every call of this function fail from now on.
        pub fail_all: Option<&'static str>,
        pub com_thread: Option<std::thread::ThreadId>,
        pub com_depth: i32,
        /// Live references, by kind.
        pub refs: Vec<(Kind, i32)>,
        pub mix_allocations: Vec<usize>,
        pub initialized: Option<(u16, u32)>,
        pub event: Option<usize>,
        pub events_open: i32,
        pub buffer_frames: u32,
        pub started_at: Option<Instant>,
        pub queued: u64,
        pub outstanding: Option<u32>,
        pub stopped: bool,
        pub captured: Vec<f32>,
        /// Where in `captured` each written block starts.
        pub block_starts: Vec<usize>,
        pub silent_frames: u64,
    }

    pub static FAKE: Mutex<Option<Fake>> = Mutex::new(None);
    pub static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    pub fn reset(mix_rate: u32, mix_channels: u16) {
        *FAKE.lock().unwrap() = Some(Fake {
            log: Vec::new(),
            mix_rate,
            mix_channels,
            fail: None,
            fail_all: None,
            com_thread: None,
            com_depth: 0,
            refs: Vec::new(),
            mix_allocations: Vec::new(),
            initialized: None,
            event: None,
            events_open: 0,
            buffer_frames: 0,
            started_at: None,
            queued: 0,
            outstanding: None,
            stopped: false,
            captured: Vec::new(),
            block_starts: Vec::new(),
            silent_frames: 0,
        });
    }

    pub fn with<R>(f: impl FnOnce(&mut Fake) -> R) -> R {
        f(FAKE.lock().unwrap().as_mut().expect("the fake must be reset first"))
    }

    const E_FAIL: HRESULT = 0x8000_4005_u32 as HRESULT;

    /// Logs the call, checks it comes from the thread that joined COM, and returns the error if this call is made to fail.
    fn enter(name: &'static str) -> HRESULT {
        with(|f| {
            assert_eq!(f.com_thread, Some(std::thread::current().id()), "{name} called outside the COM thread");
            assert!(f.com_depth > 0, "{name} called with COM not started");
            let n = f.log.iter().filter(|&&l| l == name).count();
            f.log.push(name);
            if f.fail == Some((name, n)) || f.fail_all == Some(name) {
                E_FAIL
            } else {
                0
            }
        })
    }

    fn object(p: *mut c_void, kind: Kind) -> &'static Object {
        assert!(!p.is_null());
        let o = unsafe { &*(p as *const Object) };
        assert_eq!(o.kind, kind, "an interface was called through the wrong object");
        o
    }

    fn new_object(kind: Kind, vtbl: *const c_void) -> *mut c_void {
        with(|f| match f.refs.iter_mut().find(|(k, _)| *k == kind) {
            Some((_, n)) => *n += 1,
            None => f.refs.push((kind, 1)),
        });
        Box::into_raw(Box::new(Object { vtbl, kind })) as *mut c_void
    }

    unsafe extern "system" fn add_ref(_p: *mut c_void) -> u32 {
        panic!("this code never needs to add a reference");
    }

    unsafe extern "system" fn release(p: *mut c_void) -> u32 {
        let kind = (*(p as *const Object)).kind;
        if kind == Kind::Client {
            with(|f| assert!(f.started_at.is_none() || f.stopped, "the client was released while running"));
        }
        let left = with(|f| {
            assert_eq!(f.com_thread, Some(std::thread::current().id()), "released outside the COM thread");
            let entry = f.refs.iter_mut().find(|(k, _)| *k == kind).expect("released something never created");
            entry.1 -= 1;
            assert!(entry.1 >= 0, "{kind:?} released more often than it was obtained");
            entry.1
        });
        drop(Box::from_raw(p as *mut Object));
        left as u32
    }

    // --- IMMDeviceEnumerator
    unsafe extern "system" fn get_default_audio_endpoint(
        p: *mut c_void,
        flow: i32,
        role: i32,
        out: *mut *mut c_void,
    ) -> HRESULT {
        object(p, Kind::Enumerator);
        assert_eq!((flow, role), (E_RENDER, E_CONSOLE));
        let hr = enter("GetDefaultAudioEndpoint");
        if hr == 0 {
            *out = new_object(Kind::Device, &DEVICE as *const _ as *const c_void);
        }
        hr
    }
    static ENUMERATOR: IMMDeviceEnumeratorVtbl = IMMDeviceEnumeratorVtbl {
        base: IUnknownVtbl { query_interface: 0, add_ref, release },
        enum_audio_endpoints: 0,
        get_default_audio_endpoint,
        get_device: 0,
        register_endpoint_notification_callback: 0,
        unregister_endpoint_notification_callback: 0,
    };

    // --- IMMDevice
    unsafe extern "system" fn activate(
        p: *mut c_void,
        iid: *const GUID,
        context: u32,
        params: *const c_void,
        out: *mut *mut c_void,
    ) -> HRESULT {
        object(p, Kind::Device);
        assert_eq!((*iid, context, params.is_null()), (IID_IAUDIO_CLIENT, CLSCTX_ALL, true));
        let hr = enter("Activate");
        if hr == 0 {
            *out = new_object(Kind::Client, &CLIENT as *const _ as *const c_void);
        }
        hr
    }
    static DEVICE: IMMDeviceVtbl = IMMDeviceVtbl {
        base: IUnknownVtbl { query_interface: 0, add_ref, release },
        activate,
        open_property_store: 0,
        get_id: 0,
        get_state: 0,
    };

    // --- IAudioClient
    unsafe extern "system" fn initialize(
        p: *mut c_void,
        mode: i32,
        flags: u32,
        duration: i64,
        periodicity: i64,
        format: *const WAVEFORMATEX,
        session: *const GUID,
    ) -> HRESULT {
        object(p, Kind::Client);
        let hr = enter("Initialize");
        with(|f| {
            assert!(f.initialized.is_none(), "initialized twice");
            assert!(!f.log.contains(&"GetBufferSize"), "the buffer size is only known after initialising");
            assert_eq!(mode, AUDCLNT_SHAREMODE_SHARED);
            assert_ne!(flags & AUDCLNT_STREAMFLAGS_EVENTCALLBACK, 0, "event-driven");
            assert_ne!(flags & AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM, 0, "the system converts the format");
            assert!(duration > 0 && periodicity == 0 && session.is_null());
            assert_eq!(f.mix_allocations.len(), 0, "the mix format was freed before going on");
            let x = std::ptr::read_unaligned(format as *const WAVEFORMATEXTENSIBLE);
            let w = x.format;
            let (tag, ch, rate, avg, align, bits, cb) = (
                w.format_tag,
                w.channels,
                w.samples_per_sec,
                w.avg_bytes_per_sec,
                w.block_align,
                w.bits_per_sample,
                w.cb_size,
            );
            assert_eq!((tag, bits, cb), (WAVE_FORMAT_EXTENSIBLE, 32, 22));
            let (valid, mask, sub) = (x.valid_bits_per_sample, x.channel_mask, x.sub_format);
            assert_eq!((valid, sub), (32, KSDATAFORMAT_SUBTYPE_IEEE_FLOAT));
            let want_ch = if f.mix_channels == 1 { 1 } else { 2 };
            assert_eq!((ch, rate), (want_ch, f.mix_rate), "float at the endpoint's rate, mono or stereo");
            assert_eq!((align as u32, avg), (4 * ch as u32, rate * 4 * ch as u32));
            assert_eq!(mask, if ch == 1 { 4 } else { 3 });
            if hr == 0 {
                f.initialized = Some((ch, rate));
                f.buffer_frames = rate / 25; // 40 ms
            }
        });
        hr
    }
    unsafe extern "system" fn get_buffer_size(p: *mut c_void, out: *mut u32) -> HRESULT {
        object(p, Kind::Client);
        let hr = enter("GetBufferSize");
        with(|f| {
            assert!(f.initialized.is_some());
            *out = f.buffer_frames;
        });
        hr
    }
    /// What is still waiting to be played: the device plays in real time from the moment it is started.
    fn padding(f: &Fake) -> u32 {
        let played = match f.started_at {
            Some(t) if !f.stopped => (t.elapsed().as_secs_f64() * f.mix_rate as f64) as u64,
            _ => 0,
        };
        f.queued.saturating_sub(played) as u32
    }
    unsafe extern "system" fn get_current_padding(p: *mut c_void, out: *mut u32) -> HRESULT {
        object(p, Kind::Client);
        let hr = enter("GetCurrentPadding");
        with(|f| *out = padding(f));
        hr
    }
    unsafe extern "system" fn get_mix_format(p: *mut c_void, out: *mut *mut WAVEFORMATEX) -> HRESULT {
        object(p, Kind::Client);
        let hr = enter("GetMixFormat");
        if hr == 0 {
            let (rate, ch) = with(|f| (f.mix_rate, f.mix_channels));
            let x = Box::new(WAVEFORMATEXTENSIBLE {
                format: WAVEFORMATEX {
                    format_tag: WAVE_FORMAT_EXTENSIBLE,
                    channels: ch,
                    samples_per_sec: rate,
                    avg_bytes_per_sec: rate * 4 * ch as u32,
                    block_align: 4 * ch,
                    bits_per_sample: 32,
                    cb_size: 22,
                },
                valid_bits_per_sample: 32,
                channel_mask: 0x3F,
                sub_format: KSDATAFORMAT_SUBTYPE_IEEE_FLOAT,
            });
            let raw = Box::into_raw(x);
            with(|f| f.mix_allocations.push(raw as usize));
            *out = raw as *mut WAVEFORMATEX;
        }
        hr
    }
    unsafe extern "system" fn start(p: *mut c_void) -> HRESULT {
        object(p, Kind::Client);
        let hr = enter("Start");
        with(|f| {
            assert!(f.event.is_some(), "the event is set before starting");
            assert!(f.queued > 0, "the buffer is filled before starting");
            assert!(f.started_at.is_none());
            if hr == 0 {
                f.started_at = Some(Instant::now());
            }
        });
        hr
    }
    unsafe extern "system" fn stop(p: *mut c_void) -> HRESULT {
        object(p, Kind::Client);
        let hr = enter("Stop");
        with(|f| f.stopped = true);
        hr
    }
    unsafe extern "system" fn set_event_handle(p: *mut c_void, h: HANDLE) -> HRESULT {
        object(p, Kind::Client);
        let hr = enter("SetEventHandle");
        with(|f| {
            assert!(f.initialized.is_some() && !h.is_null());
            if hr == 0 {
                f.event = Some(h as usize);
            }
        });
        hr
    }
    unsafe extern "system" fn get_service(p: *mut c_void, iid: *const GUID, out: *mut *mut c_void) -> HRESULT {
        object(p, Kind::Client);
        assert_eq!(*iid, IID_IAUDIO_RENDER_CLIENT);
        let hr = enter("GetService");
        if hr == 0 {
            with(|f| assert!(f.initialized.is_some()));
            *out = new_object(Kind::Render, &RENDER as *const _ as *const c_void);
        }
        hr
    }
    static CLIENT: IAudioClientVtbl = IAudioClientVtbl {
        base: IUnknownVtbl { query_interface: 0, add_ref, release },
        initialize,
        get_buffer_size,
        get_stream_latency: 0,
        get_current_padding,
        is_format_supported: 0,
        get_mix_format,
        get_device_period: 0,
        start,
        stop,
        reset: 0,
        set_event_handle,
        get_service,
    };

    // --- IAudioRenderClient
    static mut BUFFER: [f32; 48000] = [0.0; 48000];
    unsafe extern "system" fn get_buffer(p: *mut c_void, frames: u32, out: *mut *mut u8) -> HRESULT {
        object(p, Kind::Render);
        let hr = enter("GetBuffer");
        with(|f| {
            assert!(f.outstanding.is_none(), "a buffer was asked for before the last was released");
            assert!(frames > 0 && frames <= f.buffer_frames - padding(f), "asked for more than there is room for");
            if hr == 0 {
                f.outstanding = Some(frames);
                // a fresh buffer holds garbage: anything not written stays recognisable
                let b = &mut *std::ptr::addr_of_mut!(BUFFER);
                b.fill(f32::NAN);
                *out = b.as_mut_ptr() as *mut u8;
            }
        });
        hr
    }
    unsafe extern "system" fn release_buffer(p: *mut c_void, frames: u32, flags: u32) -> HRESULT {
        object(p, Kind::Render);
        let hr = enter("ReleaseBuffer");
        with(|f| {
            assert_eq!(f.outstanding.take(), Some(frames), "released a different amount than was obtained");
            assert!(flags == 0 || flags == AUDCLNT_BUFFERFLAGS_SILENT);
            if flags == 0 {
                let ch = f.initialized.unwrap().0 as usize;
                let b = &*std::ptr::addr_of!(BUFFER);
                let written = &b[..frames as usize * ch];
                assert!(written.iter().all(|x| x.is_finite()), "part of the buffer was left unwritten");
                f.block_starts.push(f.captured.len());
                f.captured.extend_from_slice(written);
            } else {
                f.silent_frames += frames as u64;
            }
            f.queued += frames as u64;
        });
        hr
    }
    static RENDER: IAudioRenderClientVtbl = IAudioRenderClientVtbl {
        base: IUnknownVtbl { query_interface: 0, add_ref, release },
        get_buffer,
        release_buffer,
    };

    // --- ole32 and kernel32
    pub unsafe fn CoInitializeEx(reserved: *const c_void, coinit: u32) -> HRESULT {
        assert!(reserved.is_null());
        assert_eq!(coinit, COINIT_MULTITHREADED);
        with(|f| {
            assert!(f.com_thread.is_none() || f.com_thread == Some(std::thread::current().id()));
            f.com_thread = Some(std::thread::current().id());
            f.com_depth += 1;
            f.log.push("CoInitializeEx");
        });
        if with(|f| f.fail == Some(("CoInitializeEx", 0))) {
            with(|f| f.com_depth -= 1);
            return E_FAIL;
        }
        0
    }
    pub unsafe fn CoUninitialize() {
        with(|f| {
            assert_eq!(f.com_thread, Some(std::thread::current().id()), "COM left on another thread");
            f.com_depth -= 1;
            assert!(f.com_depth >= 0);
            f.log.push("CoUninitialize");
        });
    }
    pub unsafe fn CoCreateInstance(
        clsid: *const GUID,
        outer: *mut c_void,
        context: u32,
        iid: *const GUID,
        out: *mut *mut c_void,
    ) -> HRESULT {
        assert_eq!(
            (*clsid, outer.is_null(), context, *iid),
            (CLSID_MM_DEVICE_ENUMERATOR, true, CLSCTX_ALL, IID_IMM_DEVICE_ENUMERATOR)
        );
        let hr = enter("CoCreateInstance");
        if hr == 0 {
            *out = new_object(Kind::Enumerator, &ENUMERATOR as *const _ as *const c_void);
        }
        hr
    }
    pub unsafe fn CoTaskMemFree(p: *mut c_void) {
        with(|f| {
            let i = f.mix_allocations.iter().position(|&a| a == p as usize).expect("freed memory COM never gave out");
            f.mix_allocations.remove(i);
        });
        drop(Box::from_raw(p as *mut WAVEFORMATEXTENSIBLE));
    }
    pub unsafe fn CreateEventW(attributes: *const c_void, manual_reset: i32, initial: i32, name: *const u16) -> HANDLE {
        assert!(attributes.is_null() && name.is_null());
        assert_eq!((manual_reset, initial), (0, 0), "an auto-reset event, initially clear");
        with(|f| {
            f.events_open += 1;
            f.log.push("CreateEventW");
        });
        0x7000 as HANDLE
    }
    pub unsafe fn WaitForSingleObject(h: HANDLE, ms: u32) -> u32 {
        assert!(ms > 0 && ms < 10_000, "never waits forever");
        assert_eq!(with(|f| f.event), Some(h as usize));
        // the device signals every 10 ms while it runs
        std::thread::sleep(Duration::from_millis(10));
        if with(|f| f.started_at.is_some() && !f.stopped) {
            WAIT_OBJECT_0
        } else {
            WAIT_TIMEOUT
        }
    }
    pub unsafe fn CloseHandle(h: HANDLE) -> i32 {
        assert_eq!(h as usize, 0x7000);
        with(|f| {
            f.events_open -= 1;
            f.log.push("CloseHandle");
        });
        1
    }
}

#[cfg(all(test, not(windows)))]
mod tests {
    use super::sys::{reset, with, ONE_AT_A_TIME};
    use super::*;
    use crate::audio::buffer::AudioBuffer;
    use crate::audio::mixer::{Mixer, PlayOptions};
    use crate::audio::output::AudioOutput;
    use std::time::{Duration, Instant};

    fn lock() -> std::sync::MutexGuard<'static, ()> {
        ONE_AT_A_TIME.lock().unwrap_or_else(|p| p.into_inner())
    }

    fn all_released() {
        with(|f| {
            for (kind, n) in &f.refs {
                assert_eq!(*n, 0, "{kind:?} still referenced");
            }
            assert_eq!((f.com_depth, f.events_open, f.mix_allocations.len()), (0, 0, 0), "{:?}", f.log);
            assert!(f.outstanding.is_none());
        });
    }

    fn wait_for(what: &str, mut done: impl FnMut() -> bool) {
        let start = Instant::now();
        while !done() {
            assert!(start.elapsed() < Duration::from_secs(10), "timed out waiting for {what}");
            std::thread::sleep(Duration::from_millis(2));
        }
    }

    fn ramp_mixer(rate: u32, channels: u16) -> Mixer {
        let mut m = Mixer::new(rate, channels).unwrap();
        let samples: Vec<f32> = (0..20000).map(|i| (i % 1000) as f32 / 2000.0).collect();
        let id = m.load(&AudioBuffer::from_samples(rate, 1, samples).unwrap()).unwrap();
        m.play(id, &PlayOptions::default()).unwrap();
        m
    }

    #[test]
    fn what_the_mixer_plays_is_what_the_endpoint_receives_and_everything_is_released() {
        let _g = lock();
        reset(44100, 6);
        let out = AudioOutput::start_with_device(Box::new(WasapiDevice::open().unwrap())).unwrap();
        assert_eq!((out.sample_rate(), out.channels()), (44100, 2), "a 5.1 endpoint is fed stereo at its own rate");
        wait_for("blocks", || out.status().callbacks >= 3);
        out.with_mixer(|m| *m = ramp_mixer(44100, 2));
        wait_for("sound", || with(|f| f.captured.iter().filter(|&&x| x != 0.0).count() > 20000));
        out.stop();
        let got = with(|f| std::mem::take(&mut f.captured));
        let starts = with(|f| f.block_starts.clone());
        let first = got.iter().position(|&x| x != 0.0).unwrap();
        // a ramp starts at 0, so the sound began at the start of the block holding the first non-zero sample, or earlier
        let s = *starts.iter().rev().find(|&&s| s <= first).unwrap();
        let want = ramp_mixer(44100, 2).render((got.len() - s) / 2).unwrap().into_samples();
        assert!(got[s..] == want[..], "the endpoint did not receive exactly the mixer's sound");
        with(|f| {
            assert!(f.silent_frames >= f.buffer_frames as u64, "the buffer was primed with silence");
            let order: Vec<_> = f
                .log
                .iter()
                .copied()
                .filter(|l| !matches!(*l, "GetBuffer" | "ReleaseBuffer" | "GetCurrentPadding"))
                .collect();
            assert_eq!(
                order,
                [
                    "CoInitializeEx",
                    "CoCreateInstance",
                    "GetDefaultAudioEndpoint",
                    "Activate",
                    "GetMixFormat",
                    "Initialize",
                    "GetBufferSize",
                    "CreateEventW",
                    "SetEventHandle",
                    "GetService",
                    "Start",
                    "Stop",
                    "CloseHandle",
                    "CoUninitialize"
                ]
            );
        });
        all_released();
    }

    #[test]
    fn a_mono_endpoint_gets_mono() {
        let _g = lock();
        reset(16000, 1);
        let out = AudioOutput::start_with_device(Box::new(WasapiDevice::open().unwrap())).unwrap();
        assert_eq!((out.sample_rate(), out.channels()), (16000, 1));
        wait_for("blocks", || out.status().frames > 1000);
        out.stop();
        all_released();
    }

    #[test]
    fn every_failure_while_opening_is_reported_and_leaves_nothing_behind() {
        let _g = lock();
        for step in [
            "CoInitializeEx",
            "CoCreateInstance",
            "GetDefaultAudioEndpoint",
            "Activate",
            "GetMixFormat",
            "Initialize",
            "GetBufferSize",
            "SetEventHandle",
            "GetService",
        ] {
            reset(48000, 2);
            with(|f| f.fail = Some((step, 0)));
            let e = WasapiDevice::open().err().unwrap_or_else(|| panic!("a failing {step} was not reported"));
            assert!(e.contains("0x80004005"), "{step}: {e}");
            all_released();
        }
    }

    #[test]
    fn a_failing_start_ends_quietly_and_releases_everything() {
        let _g = lock();
        reset(48000, 2);
        with(|f| f.fail = Some(("Start", 0)));
        let out = AudioOutput::start_with_device(Box::new(WasapiDevice::open().unwrap())).unwrap();
        std::thread::sleep(Duration::from_millis(50));
        assert_eq!(out.status().callbacks, 0);
        out.stop();
        all_released();
    }

    #[test]
    fn an_endpoint_that_keeps_failing_is_given_up_on_and_stop_still_cleans_up() {
        let _g = lock();
        reset(48000, 2);
        let out = AudioOutput::start_with_device(Box::new(WasapiDevice::open().unwrap())).unwrap();
        wait_for("blocks", || out.status().callbacks > 2);
        // from now on every padding query fails (the endpoint was unplugged, say)
        with(|f| f.fail_all = Some("GetCurrentPadding"));
        wait_for("the thread to stop the client", || with(|f| f.stopped));
        let asked = || with(|f| f.log.iter().filter(|&&l| l == "GetCurrentPadding").count());
        let before = asked();
        std::thread::sleep(Duration::from_millis(60));
        assert_eq!(before, asked(), "the thread stopped asking");
        out.stop();
        all_released();
    }

    #[test]
    fn dropping_an_output_that_was_never_started_releases_everything() {
        let _g = lock();
        reset(48000, 2);
        drop(WasapiDevice::open().unwrap());
        with(|f| assert!(!f.log.contains(&"Start")));
        all_released();
    }

    #[test]
    fn the_structures_have_the_sizes_and_layouts_of_microsofts() {
        use std::mem::{size_of, MaybeUninit};
        assert_eq!((size_of::<WAVEFORMATEX>(), size_of::<WAVEFORMATEXTENSIBLE>(), size_of::<GUID>()), (18, 40, 16));
        // the slot each method occupies, in the order of Microsoft's headers (checked against them by
        // scripts/check_wasapi_decls.sh, which asserts the same numbers)
        macro_rules! slot {
            ($t:ty, $($f:ident).+) => {{
                let v = MaybeUninit::<$t>::uninit();
                let base = v.as_ptr() as usize;
                (unsafe { std::ptr::addr_of!((*v.as_ptr()).$($f).+) } as usize - base) / size_of::<usize>()
            }};
        }
        assert_eq!((slot!(IUnknownVtbl, add_ref), slot!(IUnknownVtbl, release)), (1, 2));
        assert_eq!(slot!(IMMDeviceEnumeratorVtbl, get_default_audio_endpoint), 4);
        assert_eq!(slot!(IMMDeviceVtbl, activate), 3);
        assert_eq!(
            [
                slot!(IAudioClientVtbl, initialize),
                slot!(IAudioClientVtbl, get_buffer_size),
                slot!(IAudioClientVtbl, get_current_padding),
                slot!(IAudioClientVtbl, get_mix_format),
                slot!(IAudioClientVtbl, start),
                slot!(IAudioClientVtbl, stop),
                slot!(IAudioClientVtbl, set_event_handle),
                slot!(IAudioClientVtbl, get_service),
            ],
            [3, 4, 6, 8, 10, 11, 13, 14]
        );
        assert_eq!((slot!(IAudioRenderClientVtbl, get_buffer), slot!(IAudioRenderClientVtbl, release_buffer)), (3, 4));
        assert_eq!(
            [size_of::<IMMDeviceEnumeratorVtbl>(), size_of::<IMMDeviceVtbl>(), size_of::<IAudioClientVtbl>()],
            [8, 7, 15].map(|n| n * size_of::<usize>())
        );
    }
}

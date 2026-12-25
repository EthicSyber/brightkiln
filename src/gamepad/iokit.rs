//! Gamepads through IOKit HID, on macOS.
//!
//! Written from Apple's documented interface (IOHIDManager and Core Foundation): the types, constants and functions
//! below are declared here, so nothing but the system's own `IOKit` and `CoreFoundation` frameworks is involved.
//!
//! A thread of its own owns an `IOHIDManager` that matches joysticks, gamepads and multi-axis controllers (Generic
//! Desktop usages 4, 5 and 8, so keyboards and mice are never opened and no Input Monitoring permission is asked for),
//! scheduled on that thread's run loop. The manager calls back when a device appears (including those present at the
//! start), when one goes away and when an input value changes; the callbacks turn these into raw events
//! ([`super::hid`] says which elements are controls and how values scale) and leave them for [`Backend::poll`].
//!
//! Until a device first reports an axis, the axis rests in the middle, or released for a trigger. If nobody polls,
//! the waiting events are kept bounded by keeping only the latest value of each axis; button and hat changes are all
//! kept, in order.
//!
//! **Rumble** is for the Xbox Wireless Controller over Bluetooth (the only way such pads reach IOKit's HID manager):
//! a pad from Microsoft whose HID descriptor has an output on the Physical Interface page with the DC Enable
//! Actuators usage gets that output report, which is nine bytes: the report id, which actuators to set (bit 0 the
//! right, light motor; bit 1 the left, heavy one; the trigger motors are left alone), four strengths from 0 to 100
//! (left trigger, right trigger, left motor, right motor), then how long in 10 ms steps (at most 2.55 s), a start
//! delay and a repeat count (both 0). The report id is read from the device. `IOHIDDeviceSetReport` is called on the
//! caller's thread, while the device is held by the backend's (a lock keeps it from being let go in between). A
//! rumble longer than 2.55 s is sent again by `poll` every 2 s, each time for what is left, so it stops on time and
//! stops by itself within 2.55 s if the program stops updating.
//!
//! **Testing without a Mac.** On other platforms this file is compiled for the tests only, against a *fake* IOKit (the
//! `sys` module at the bottom) that plays the system's part: devices that come and go, values that change, callbacks
//! made only while the run loop runs, and a count of every object created, retained and released, so leaks and
//! use after release show. The tests replay the recording of a real Xbox Wireless Controller through it. On a Mac,
//! `scripts/check_iokit_decls.sh` compiles the same declarations against Apple's headers.

use super::hid::{self, Element, Layout};
use super::{Backend, DeviceDesc, RawEvent};
use std::collections::{HashMap, HashSet};
use std::ffi::{c_char, c_void, CStr};
use std::ptr::null;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{mpsc, Arc, Mutex};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

type CFTypeRef = *const c_void;
type CFAllocatorRef = *const c_void;
type CFStringRef = *const c_void;
type CFNumberRef = *const c_void;
type CFDictionaryRef = *const c_void;
type CFArrayRef = *const c_void;
type CFRunLoopRef = *const c_void;
type CFIndex = isize;
type CFTypeID = usize;
type Boolean = u8;
type IOReturn = i32;
type IOHIDManagerRef = *const c_void;
type IOHIDDeviceRef = *const c_void;
type IOHIDElementRef = *const c_void;
type IOHIDValueRef = *const c_void;
type IOHIDReportType = u32;

type IOHIDDeviceCallback = unsafe extern "C" fn(*mut c_void, IOReturn, *mut c_void, IOHIDDeviceRef);
type IOHIDValueCallback = unsafe extern "C" fn(*mut c_void, IOReturn, *mut c_void, IOHIDValueRef);

const K_CF_STRING_ENCODING_UTF8: u32 = 0x0800_0100;
const K_CF_NUMBER_SINT32_TYPE: CFIndex = 3;
const K_IOHID_OPTIONS_TYPE_NONE: u32 = 0;
const K_IOHID_ELEMENT_TYPE_INPUT_MISC: u32 = 1;
const K_IOHID_ELEMENT_TYPE_INPUT_AXIS: u32 = 3;
const K_IOHID_ELEMENT_TYPE_OUTPUT: u32 = 129;
const K_IOHID_REPORT_TYPE_OUTPUT: IOHIDReportType = 1;
const K_IO_RETURN_SUCCESS: IOReturn = 0;

/// The Physical Interface Device page and its DC Enable Actuators usage (the start of the Xbox pad's rumble report).
const PAGE_PID: u32 = 0x0f;
const PID_DC_ENABLE_ACTUATORS: u32 = 0x97;
/// The longest rumble one report asks for, and how often a longer one is sent again.
const REPORT_LONGEST_MS: u32 = 2550;
const RESEND: Duration = Duration::from_millis(2000);
const K_CF_RUN_LOOP_RUN_FINISHED: i32 = 1;

/// The most raw events kept waiting before the axes are coalesced.
const BACKLOG: usize = 4096;

#[derive(Default)]
struct Queue {
    events: Vec<RawEvent>,
    limit: usize,
}

#[derive(Default)]
struct Shared {
    queue: Mutex<Queue>,
    stop: AtomicBool,
    /// Pads that can rumble, by key: the device (retained by the thread while here) and its rumble report's id.
    outputs: Mutex<HashMap<u64, (usize, u8)>>,
}

/// The rumble report for these strengths (0..1) and length.
fn rumble_report(id: u8, low: f32, high: f32, ms: u32) -> [u8; 9] {
    let strength = |v: f32| (v.clamp(0.0, 1.0) * 100.0).round() as u8;
    let steps = ms.min(REPORT_LONGEST_MS).div_ceil(10) as u8;
    [id, 0x03, 0, 0, strength(low), strength(high), steps, 0, 0]
}

/// A rumble longer than one report: what to send, until when, and when next.
struct Long {
    low: f32,
    high: f32,
    until: Instant,
    next: Instant,
}

impl Shared {
    fn push(&self, e: RawEvent) {
        let mut q = self.queue.lock().unwrap_or_else(|p| p.into_inner());
        q.events.push(e);
        if q.events.len() > q.limit.max(BACKLOG) {
            coalesce_axes(&mut q.events);
            q.limit = q.events.len() * 2;
        }
    }
}

/// Keep only the last event of each axis; everything else stays, in order.
fn coalesce_axes(v: &mut Vec<RawEvent>) {
    let mut seen = HashSet::new();
    let keep: Vec<bool> = v
        .iter()
        .rev()
        .map(|e| match *e {
            RawEvent::Axis(k, a, _) => seen.insert((k, a)),
            _ => true,
        })
        .collect();
    let mut it = keep.into_iter().rev();
    v.retain(|_| it.next().unwrap_or(true));
}

/// The IOKit backend: the thread, and the events it leaves.
pub(crate) struct IoKit {
    shared: Arc<Shared>,
    thread: Option<JoinHandle<()>>,
    /// The thread's run loop (retained), to wake it when stopping.
    run_loop: usize,
    /// Rumbles still to be sent again, by key.
    long: HashMap<u64, Long>,
}

impl IoKit {
    /// Start the thread. `None` if the system has no HID manager to give.
    pub fn start() -> Option<Self> {
        let shared = Arc::new(Shared::default());
        let (tx, rx) = mpsc::channel();
        let s = shared.clone();
        let thread = std::thread::Builder::new().name("bk-gamepads".into()).spawn(move || run(s, tx)).ok()?;
        match rx.recv() {
            Ok(Some(run_loop)) => Some(Self { shared, thread: Some(thread), run_loop, long: HashMap::new() }),
            _ => {
                let _ = thread.join();
                None
            }
        }
    }
}

impl IoKit {
    /// Send a rumble report to a pad: Ok, or why not.
    fn send(&self, key: u64, low: f32, high: f32, ms: u32) -> Result<(), String> {
        let outputs = self.shared.outputs.lock().unwrap_or_else(|p| p.into_inner());
        let &(dev, id) = outputs.get(&key).ok_or("this pad cannot rumble")?;
        let report = rumble_report(id, low, high, ms);
        // SAFETY: the device is retained while it is in `outputs`, and the lock keeps it there for this call.
        let r = unsafe {
            sys::IOHIDDeviceSetReport(
                dev as IOHIDDeviceRef,
                K_IOHID_REPORT_TYPE_OUTPUT,
                id as CFIndex,
                report.as_ptr(),
                report.len() as CFIndex,
            )
        };
        if r != K_IO_RETURN_SUCCESS {
            return Err(format!("the pad refused the rumble (IOReturn {r:#x})"));
        }
        Ok(())
    }
}

impl Backend for IoKit {
    fn poll(&mut self, out: &mut Vec<RawEvent>) {
        {
            let mut q = self.shared.queue.lock().unwrap_or_else(|p| p.into_inner());
            out.append(&mut q.events);
            q.limit = 0;
        }
        let now = Instant::now();
        let due: Vec<u64> = self.long.iter().filter(|(_, l)| now >= l.next).map(|(&k, _)| k).collect();
        for key in due {
            let Some(l) = self.long.get_mut(&key) else { continue };
            let left = l.until.saturating_duration_since(now).as_millis().min(u32::MAX as u128) as u32;
            l.next = now + RESEND;
            let (low, high, last) = (l.low, l.high, left <= REPORT_LONGEST_MS);
            if last {
                self.long.remove(&key);
            }
            if left > 0 && self.send(key, low, high, left).is_err() {
                self.long.remove(&key);
            }
        }
    }

    fn rumble(&mut self, key: u64, low: f32, high: f32, ms: u32) -> Result<(), String> {
        self.long.remove(&key);
        let stop = ms == 0 || (low == 0.0 && high == 0.0);
        if stop {
            // Strengths of 0 for the longest time a report can ask, so a pad that skips zero-length effects stops too.
            return self.send(key, 0.0, 0.0, REPORT_LONGEST_MS);
        }
        self.send(key, low, high, ms)?;
        if ms > REPORT_LONGEST_MS {
            let now = Instant::now();
            let until = now + Duration::from_millis(ms as u64);
            self.long.insert(key, Long { low, high, until, next: now + RESEND });
        }
        Ok(())
    }
}

impl Drop for IoKit {
    fn drop(&mut self) {
        self.shared.stop.store(true, Ordering::Release);
        // SAFETY: the run loop was retained by its thread for us, so it is alive until released below.
        unsafe { sys::CFRunLoopStop(self.run_loop as CFRunLoopRef) };
        if let Some(t) = self.thread.take() {
            let _ = t.join();
        }
        // SAFETY: the reference taken by the thread, given back once.
        unsafe { sys::CFRelease(self.run_loop as CFTypeRef) };
    }
}

/// A device the thread knows: its key for the raw events and its controls.
struct Dev {
    key: u64,
    layout: Layout,
}

/// What the callbacks work on. Only the backend's thread touches it, from inside its run loop.
struct State {
    shared: Arc<Shared>,
    /// By the device's address (each is retained while here, so the address is not reused).
    devices: HashMap<usize, Dev>,
    next_key: u64,
    vendor_key: CFStringRef,
    product_key: CFStringRef,
    name_key: CFStringRef,
}

/// A Core Foundation string from a NUL-terminated byte string.
unsafe fn cf_string(s: &[u8]) -> CFStringRef {
    sys::CFStringCreateWithCString(null(), s.as_ptr() as *const c_char, K_CF_STRING_ENCODING_UTF8)
}

unsafe fn cf_number(v: i32) -> CFNumberRef {
    sys::CFNumberCreate(null(), K_CF_NUMBER_SINT32_TYPE, &v as *const i32 as *const c_void)
}

unsafe fn release(cf: CFTypeRef) {
    if !cf.is_null() {
        sys::CFRelease(cf);
    }
}

/// An array of matching dictionaries: page Generic Desktop, usage joystick, gamepad or multi-axis controller.
unsafe fn matching() -> CFArrayRef {
    let page_key = cf_string(b"DeviceUsagePage\0");
    let usage_key = cf_string(b"DeviceUsage\0");
    let page = cf_number(hid::PAGE_GENERIC_DESKTOP as i32);
    let mut dicts = [null(); 3];
    for (d, usage) in dicts.iter_mut().zip([hid::USAGE_JOYSTICK, hid::USAGE_GAMEPAD, hid::USAGE_MULTI_AXIS]) {
        let usage = cf_number(usage as i32);
        let keys = [page_key, usage_key];
        let values = [page, usage];
        *d = sys::CFDictionaryCreate(
            null(),
            keys.as_ptr(),
            values.as_ptr(),
            2,
            sys::dictionary_key_callbacks(),
            sys::dictionary_value_callbacks(),
        );
        release(usage);
    }
    let array = sys::CFArrayCreate(null(), dicts.as_ptr(), 3, sys::array_callbacks());
    for d in dicts {
        release(d);
    }
    for x in [page, page_key, usage_key] {
        release(x);
    }
    array
}

unsafe fn number_property(dev: IOHIDDeviceRef, key: CFStringRef) -> Option<i32> {
    let v = sys::IOHIDDeviceGetProperty(dev, key);
    if v.is_null() || sys::CFGetTypeID(v) != sys::CFNumberGetTypeID() {
        return None;
    }
    let mut out = 0i32;
    (sys::CFNumberGetValue(v, K_CF_NUMBER_SINT32_TYPE, &mut out as *mut i32 as *mut c_void) != 0).then_some(out)
}

unsafe fn string_property(dev: IOHIDDeviceRef, key: CFStringRef) -> Option<String> {
    let v = sys::IOHIDDeviceGetProperty(dev, key);
    if v.is_null() || sys::CFGetTypeID(v) != sys::CFStringGetTypeID() {
        return None;
    }
    let mut buf = [0u8; 256];
    if sys::CFStringGetCString(v, buf.as_mut_ptr() as *mut c_char, buf.len() as CFIndex, K_CF_STRING_ENCODING_UTF8) == 0
    {
        return None;
    }
    let s = CStr::from_ptr(buf.as_ptr() as *const c_char).to_string_lossy().trim().to_string();
    (!s.is_empty()).then_some(s)
}

/// The device's input elements, and the id of its rumble report if it has the Xbox pad's (see the module notes).
unsafe fn elements(dev: IOHIDDeviceRef) -> (Vec<Element>, Option<u8>) {
    let array = sys::IOHIDDeviceCopyMatchingElements(dev, null(), K_IOHID_OPTIONS_TYPE_NONE);
    if array.is_null() {
        return (Vec::new(), None);
    }
    let (mut out, mut rumble) = (Vec::new(), None);
    for i in 0..sys::CFArrayGetCount(array) {
        let e = sys::CFArrayGetValueAtIndex(array, i);
        if e.is_null() {
            continue;
        }
        let t = sys::IOHIDElementGetType(e);
        let (page, usage) = (sys::IOHIDElementGetUsagePage(e), sys::IOHIDElementGetUsage(e));
        if t == K_IOHID_ELEMENT_TYPE_OUTPUT && (page, usage) == (PAGE_PID, PID_DC_ENABLE_ACTUATORS) {
            rumble = u8::try_from(sys::IOHIDElementGetReportID(e)).ok().filter(|&id| id != 0).or(rumble);
        }
        if !(K_IOHID_ELEMENT_TYPE_INPUT_MISC..=K_IOHID_ELEMENT_TYPE_INPUT_AXIS).contains(&t) {
            continue;
        }
        out.push(Element {
            cookie: sys::IOHIDElementGetCookie(e),
            page,
            usage,
            min: sys::IOHIDElementGetLogicalMin(e) as i64,
            max: sys::IOHIDElementGetLogicalMax(e) as i64,
        });
    }
    sys::CFRelease(array);
    (out, rumble)
}

impl State {
    unsafe fn add(&mut self, dev: IOHIDDeviceRef) {
        if dev.is_null() || self.devices.contains_key(&(dev as usize)) {
            return;
        }
        let vendor = number_property(dev, self.vendor_key).unwrap_or(0) as u16;
        let product = number_property(dev, self.product_key).unwrap_or(0) as u16;
        let name = string_property(dev, self.name_key).unwrap_or_else(|| "Gamepad".to_string());
        let (inputs, rumble) = elements(dev);
        let layout = Layout::new(&inputs);
        let (mapping, known) = hid::mapping_for(vendor, product, &layout);
        let rest = hid::resting_axes(&mapping);
        let key = self.next_key;
        self.next_key += 1;
        sys::CFRetain(dev);
        let (buttons, axes, hats) = (layout.buttons, layout.axes, layout.hats);
        self.shared
            .push(RawEvent::Added(key, DeviceDesc { name, vendor, product, buttons, axes, hats, mapping, known }));
        for (i, v) in rest {
            self.shared.push(RawEvent::Axis(key, i, v));
        }
        self.devices.insert(dev as usize, Dev { key, layout });
        if let (0x045e, Some(id)) = (vendor, rumble) {
            self.shared.outputs.lock().unwrap_or_else(|p| p.into_inner()).insert(key, (dev as usize, id));
        }
    }

    unsafe fn remove(&mut self, dev: IOHIDDeviceRef) {
        if let Some(d) = self.devices.remove(&(dev as usize)) {
            self.shared.outputs.lock().unwrap_or_else(|p| p.into_inner()).remove(&d.key);
            self.shared.push(RawEvent::Removed(d.key));
            sys::CFRelease(dev);
        }
    }

    unsafe fn value(&mut self, value: IOHIDValueRef) {
        if value.is_null() || sys::IOHIDValueGetLength(value) > 8 {
            return;
        }
        let e = sys::IOHIDValueGetElement(value);
        if e.is_null() {
            return;
        }
        let Some(d) = self.devices.get(&(sys::IOHIDElementGetDevice(e) as usize)) else { return };
        let cookie = sys::IOHIDElementGetCookie(e);
        if let Some(ev) = d.layout.event(d.key, cookie, sys::IOHIDValueGetIntegerValue(value) as i64) {
            self.shared.push(ev);
        }
    }
}

unsafe extern "C" fn on_match(ctx: *mut c_void, _: IOReturn, _: *mut c_void, dev: IOHIDDeviceRef) {
    (*(ctx as *mut State)).add(dev);
}

unsafe extern "C" fn on_removal(ctx: *mut c_void, _: IOReturn, _: *mut c_void, dev: IOHIDDeviceRef) {
    (*(ctx as *mut State)).remove(dev);
}

unsafe extern "C" fn on_value(ctx: *mut c_void, _: IOReturn, _: *mut c_void, value: IOHIDValueRef) {
    (*(ctx as *mut State)).value(value);
}

/// The thread: set up, tell `start` how it went (the retained run loop, or `None`), run until stopped, tear down.
fn run(shared: Arc<Shared>, ready: mpsc::Sender<Option<usize>>) {
    // SAFETY: every object is used per Apple's ownership rules: what is created or copied is released once, what is
    // only got is not; the state outlives the manager's callbacks, which come only from this thread's run loop.
    unsafe {
        let manager = sys::IOHIDManagerCreate(null(), K_IOHID_OPTIONS_TYPE_NONE);
        if manager.is_null() {
            let _ = ready.send(None);
            return;
        }
        let m = matching();
        sys::IOHIDManagerSetDeviceMatchingMultiple(manager, m);
        release(m);
        let state = Box::into_raw(Box::new(State {
            shared: shared.clone(),
            devices: HashMap::new(),
            next_key: 1,
            vendor_key: cf_string(b"VendorID\0"),
            product_key: cf_string(b"ProductID\0"),
            name_key: cf_string(b"Product\0"),
        }));
        let ctx = state as *mut c_void;
        sys::IOHIDManagerRegisterDeviceMatchingCallback(manager, on_match, ctx);
        sys::IOHIDManagerRegisterDeviceRemovalCallback(manager, on_removal, ctx);
        sys::IOHIDManagerRegisterInputValueCallback(manager, on_value, ctx);
        let run_loop = sys::CFRunLoopGetCurrent();
        let mode = sys::run_loop_default_mode();
        sys::IOHIDManagerScheduleWithRunLoop(manager, run_loop, mode);
        // A refusal here still lets devices that can be opened later arrive, so it is not fatal.
        let _ = sys::IOHIDManagerOpen(manager, K_IOHID_OPTIONS_TYPE_NONE);
        sys::CFRetain(run_loop);
        if ready.send(Some(run_loop as usize)).is_err() {
            shared.stop.store(true, Ordering::Release);
        }
        while !shared.stop.load(Ordering::Acquire) {
            if sys::CFRunLoopRunInMode(mode, 0.25, 0) == K_CF_RUN_LOOP_RUN_FINISHED {
                std::thread::sleep(Duration::from_millis(50));
            }
        }
        sys::IOHIDManagerUnscheduleFromRunLoop(manager, run_loop, mode);
        sys::IOHIDManagerClose(manager, K_IOHID_OPTIONS_TYPE_NONE);
        let state = Box::from_raw(state);
        state.shared.outputs.lock().unwrap_or_else(|p| p.into_inner()).clear();
        for &dev in state.devices.keys() {
            sys::CFRelease(dev as CFTypeRef);
        }
        for k in [state.vendor_key, state.product_key, state.name_key] {
            release(k);
        }
        sys::CFRelease(manager);
    }
}

/// The real thing: Apple's functions, from the system's IOKit and CoreFoundation frameworks.
#[cfg(target_os = "macos")]
mod sys {
    use super::*;

    /// Core Foundation's callback tables are only ever passed by address.
    #[repr(C)]
    pub struct Opaque {
        _private: [u8; 0],
    }

    #[link(name = "CoreFoundation", kind = "framework")]
    extern "C" {
        static kCFRunLoopDefaultMode: CFStringRef;
        static kCFTypeDictionaryKeyCallBacks: Opaque;
        static kCFTypeDictionaryValueCallBacks: Opaque;
        static kCFTypeArrayCallBacks: Opaque;
        pub fn CFRetain(cf: CFTypeRef) -> CFTypeRef;
        pub fn CFRelease(cf: CFTypeRef);
        pub fn CFGetTypeID(cf: CFTypeRef) -> CFTypeID;
        pub fn CFNumberGetTypeID() -> CFTypeID;
        pub fn CFStringGetTypeID() -> CFTypeID;
        pub fn CFNumberCreate(allocator: CFAllocatorRef, the_type: CFIndex, value: *const c_void) -> CFNumberRef;
        pub fn CFNumberGetValue(number: CFNumberRef, the_type: CFIndex, value: *mut c_void) -> Boolean;
        pub fn CFStringCreateWithCString(allocator: CFAllocatorRef, s: *const c_char, encoding: u32) -> CFStringRef;
        pub fn CFStringGetCString(s: CFStringRef, buffer: *mut c_char, size: CFIndex, encoding: u32) -> Boolean;
        pub fn CFDictionaryCreate(
            allocator: CFAllocatorRef,
            keys: *const *const c_void,
            values: *const *const c_void,
            count: CFIndex,
            key_callbacks: *const c_void,
            value_callbacks: *const c_void,
        ) -> CFDictionaryRef;
        pub fn CFArrayCreate(
            allocator: CFAllocatorRef,
            values: *const *const c_void,
            count: CFIndex,
            callbacks: *const c_void,
        ) -> CFArrayRef;
        pub fn CFArrayGetCount(array: CFArrayRef) -> CFIndex;
        pub fn CFArrayGetValueAtIndex(array: CFArrayRef, index: CFIndex) -> *const c_void;
        pub fn CFRunLoopGetCurrent() -> CFRunLoopRef;
        pub fn CFRunLoopRunInMode(mode: CFStringRef, seconds: f64, return_after_source_handled: Boolean) -> i32;
        pub fn CFRunLoopStop(run_loop: CFRunLoopRef);
    }

    #[link(name = "IOKit", kind = "framework")]
    extern "C" {
        pub fn IOHIDManagerCreate(allocator: CFAllocatorRef, options: u32) -> IOHIDManagerRef;
        pub fn IOHIDManagerSetDeviceMatchingMultiple(manager: IOHIDManagerRef, multiple: CFArrayRef);
        pub fn IOHIDManagerRegisterDeviceMatchingCallback(
            manager: IOHIDManagerRef,
            callback: IOHIDDeviceCallback,
            context: *mut c_void,
        );
        pub fn IOHIDManagerRegisterDeviceRemovalCallback(
            manager: IOHIDManagerRef,
            callback: IOHIDDeviceCallback,
            context: *mut c_void,
        );
        pub fn IOHIDManagerRegisterInputValueCallback(
            manager: IOHIDManagerRef,
            callback: IOHIDValueCallback,
            context: *mut c_void,
        );
        pub fn IOHIDManagerScheduleWithRunLoop(manager: IOHIDManagerRef, run_loop: CFRunLoopRef, mode: CFStringRef);
        pub fn IOHIDManagerUnscheduleFromRunLoop(manager: IOHIDManagerRef, run_loop: CFRunLoopRef, mode: CFStringRef);
        pub fn IOHIDManagerOpen(manager: IOHIDManagerRef, options: u32) -> IOReturn;
        pub fn IOHIDManagerClose(manager: IOHIDManagerRef, options: u32) -> IOReturn;
        pub fn IOHIDDeviceGetProperty(device: IOHIDDeviceRef, key: CFStringRef) -> CFTypeRef;
        pub fn IOHIDDeviceCopyMatchingElements(
            device: IOHIDDeviceRef,
            matching: CFDictionaryRef,
            options: u32,
        ) -> CFArrayRef;
        pub fn IOHIDElementGetCookie(element: IOHIDElementRef) -> u32;
        pub fn IOHIDElementGetType(element: IOHIDElementRef) -> u32;
        pub fn IOHIDElementGetUsagePage(element: IOHIDElementRef) -> u32;
        pub fn IOHIDElementGetUsage(element: IOHIDElementRef) -> u32;
        pub fn IOHIDElementGetLogicalMin(element: IOHIDElementRef) -> CFIndex;
        pub fn IOHIDElementGetLogicalMax(element: IOHIDElementRef) -> CFIndex;
        pub fn IOHIDElementGetDevice(element: IOHIDElementRef) -> IOHIDDeviceRef;
        pub fn IOHIDElementGetReportID(element: IOHIDElementRef) -> u32;
        pub fn IOHIDDeviceSetReport(
            device: IOHIDDeviceRef,
            report_type: IOHIDReportType,
            report_id: CFIndex,
            report: *const u8,
            report_length: CFIndex,
        ) -> IOReturn;
        pub fn IOHIDValueGetElement(value: IOHIDValueRef) -> IOHIDElementRef;
        pub fn IOHIDValueGetIntegerValue(value: IOHIDValueRef) -> CFIndex;
        pub fn IOHIDValueGetLength(value: IOHIDValueRef) -> CFIndex;
    }

    pub unsafe fn run_loop_default_mode() -> CFStringRef {
        kCFRunLoopDefaultMode
    }
    pub unsafe fn dictionary_key_callbacks() -> *const c_void {
        std::ptr::addr_of!(kCFTypeDictionaryKeyCallBacks) as *const c_void
    }
    pub unsafe fn dictionary_value_callbacks() -> *const c_void {
        std::ptr::addr_of!(kCFTypeDictionaryValueCallBacks) as *const c_void
    }
    pub unsafe fn array_callbacks() -> *const c_void {
        std::ptr::addr_of!(kCFTypeArrayCallBacks) as *const c_void
    }
}

/// A stand-in for IOKit and Core Foundation that plays the system's part and keeps count of every object. Only
/// compiled for tests on other platforms.
#[cfg(not(target_os = "macos"))]
mod sys {
    #![allow(non_snake_case)]
    use super::*;
    use std::collections::VecDeque;
    use std::sync::{Condvar, MutexGuard};
    use std::time::Instant;

    const TYPE_STRING: CFTypeID = 7;
    const TYPE_NUMBER: CFTypeID = 22;

    #[derive(Clone, Debug, PartialEq)]
    pub enum Obj {
        Str(String),
        Num(i32),
        Dict(Vec<(usize, usize)>),
        Array(Vec<usize>),
        Manager,
        RunLoop,
        Mode,
        /// The index of the hardware.
        Device(usize),
        /// The device object, the hardware's index and the element's index.
        Element(usize, usize, usize),
        /// The element object and the value.
        Value(usize, i64),
    }

    struct Entry {
        obj: Obj,
        /// References held by the code under test: from a create or copy, or retained.
        held: i64,
        /// Kept alive by the system (a present device and its elements, a value during its callback).
        system: bool,
    }

    /// A device the fake system can have plugged in.
    #[derive(Clone, Debug)]
    pub struct FakeDevice {
        /// Its primary (usage page, usage).
        pub usage: (i32, i32),
        pub vendor: Option<i32>,
        pub product: Option<i32>,
        pub name: Option<String>,
        /// (cookie, element type, usage page, usage, logical min, logical max).
        pub elements: Vec<(u32, u32, u32, u32, i64, i64)>,
        /// (cookie, report id) for elements in a report with an id (0 for the others).
        pub report_ids: Vec<(u32, u32)>,
    }

    pub enum Cmd {
        Attach(usize),
        Detach(usize),
        /// Hardware index, element cookie, value.
        Value(usize, u32, i64),
    }

    enum Call {
        Device(IOHIDDeviceCallback, usize, usize),
        Value(IOHIDValueCallback, usize, usize),
    }

    pub struct Fake {
        pub log: Vec<&'static str>,
        objs: HashMap<usize, Entry>,
        next: usize,
        pub fail_create: bool,
        /// Reports sent: (hardware index, report type, report id, bytes).
        pub reports: Vec<(usize, u32, CFIndex, Vec<u8>)>,
        /// What `IOHIDDeviceSetReport` answers.
        pub report_result: IOReturn,
        hardware: Vec<FakeDevice>,
        present: Vec<usize>,
        /// Hardware index → device object, once the manager has announced it.
        announced: HashMap<usize, usize>,
        pending: VecDeque<Cmd>,
        /// The (usage page, usage) pairs asked for.
        pub matching: Vec<(i32, i32)>,
        on_match: Option<(IOHIDDeviceCallback, usize)>,
        on_removal: Option<(IOHIDDeviceCallback, usize)>,
        on_value: Option<(IOHIDValueCallback, usize)>,
        manager: usize,
        pub scheduled: bool,
        pub opened: bool,
        stop: bool,
        busy: bool,
        run_loop: usize,
        mode: usize,
    }

    static FAKE: Mutex<Option<Fake>> = Mutex::new(None);
    static WAKE: Condvar = Condvar::new();
    /// Tests that use the fake take this first, so they do not trample each other.
    pub static ONE_AT_A_TIME: Mutex<()> = Mutex::new(());

    const DICT_KEY_CALLBACKS: usize = 0x10;
    const DICT_VALUE_CALLBACKS: usize = 0x20;
    const ARRAY_CALLBACKS: usize = 0x30;

    fn lock() -> MutexGuard<'static, Option<Fake>> {
        FAKE.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// A fresh system with this hardware, of which `present` is plugged in.
    pub fn reset(hardware: Vec<FakeDevice>, present: &[usize]) {
        let mut f = Fake {
            log: Vec::new(),
            objs: HashMap::new(),
            next: 0x1000,
            fail_create: false,
            reports: Vec::new(),
            report_result: 0,
            hardware,
            present: present.to_vec(),
            announced: HashMap::new(),
            pending: VecDeque::new(),
            matching: Vec::new(),
            on_match: None,
            on_removal: None,
            on_value: None,
            manager: 0,
            scheduled: false,
            opened: false,
            stop: false,
            busy: false,
            run_loop: 0,
            mode: 0,
        };
        f.run_loop = f.new_obj(Obj::RunLoop, 0, true);
        f.mode = f.new_obj(Obj::Mode, 0, true);
        *lock() = Some(f);
    }

    pub fn with<R>(f: impl FnOnce(&mut Fake) -> R) -> R {
        f(lock().as_mut().expect("the fake must be reset first"))
    }

    /// Something happens to the hardware; the run loop passes it on when it next runs.
    pub fn post(c: Cmd) {
        with(|f| f.pending.push_back(c));
        WAKE.notify_all();
    }

    /// Wait until the run loop has passed on everything that happened. It fails only after 10 s without progress
    /// (5 minutes under Miri; a slow machine or a sanitizer build may take much longer for a big backlog, but keeps getting through it).
    pub fn settle() {
        let patience = Duration::from_secs(if cfg!(miri) { 300 } else { 10 });
        let mut deadline = Instant::now() + patience;
        let mut g = lock();
        let mut left = g.as_ref().map_or(0, |f| f.pending.len());
        while g.as_ref().is_some_and(|f| f.work_left()) {
            let now = g.as_ref().map_or(0, |f| f.pending.len());
            if now < left {
                left = now;
                deadline = Instant::now() + patience;
            }
            assert!(Instant::now() < deadline, "the run loop did not get to the work");
            g = WAKE.wait_timeout(g, Duration::from_millis(20)).unwrap_or_else(|p| p.into_inner()).0;
        }
    }

    impl Fake {
        fn new_obj(&mut self, obj: Obj, held: i64, system: bool) -> usize {
            let id = self.next;
            self.next += 0x10;
            self.objs.insert(id, Entry { obj, held, system });
            id
        }

        fn created(&mut self, obj: Obj) -> *const c_void {
            self.new_obj(obj, 1, false) as *const c_void
        }

        fn obj(&self, p: *const c_void) -> &Obj {
            &self.objs.get(&(p as usize)).unwrap_or_else(|| panic!("{p:?} is not a live object")).obj
        }

        /// What the code under test still holds.
        pub fn held(&self) -> Vec<Obj> {
            self.objs.values().filter(|e| e.held > 0).map(|e| e.obj.clone()).collect()
        }

        fn matches(&self, d: usize) -> bool {
            self.matching.contains(&self.hardware[d].usage)
        }

        fn work_left(&self) -> bool {
            let unannounced = self.opened
                && self.scheduled
                && self.present.iter().any(|d| !self.announced.contains_key(d) && self.matches(*d));
            !self.pending.is_empty() || self.busy || unannounced
        }

        /// Forget what neither the system, the code nor a live dictionary or array holds (CF's retain their items).
        fn collect(&mut self) {
            loop {
                let mut contained = HashSet::new();
                for e in self.objs.values() {
                    match &e.obj {
                        Obj::Dict(pairs) => contained.extend(pairs.iter().flat_map(|&(k, v)| [k, v])),
                        Obj::Array(items) => contained.extend(items.iter().copied()),
                        _ => {}
                    }
                }
                let before = self.objs.len();
                self.objs.retain(|id, e| e.system || e.held > 0 || contained.contains(id));
                if self.objs.len() == before {
                    return;
                }
            }
        }

        fn announce(&mut self, d: usize, calls: &mut Vec<Call>) {
            if self.announced.contains_key(&d) || !self.matches(d) {
                return;
            }
            let dev = self.new_obj(Obj::Device(d), 0, true);
            for i in 0..self.hardware[d].elements.len() {
                self.new_obj(Obj::Element(dev, d, i), 0, true);
            }
            self.announced.insert(d, dev);
            if let Some((cb, ctx)) = self.on_match {
                calls.push(Call::Device(cb, ctx, dev));
            }
        }

        fn elements_of(&self, dev: usize) -> Vec<usize> {
            let mut v: Vec<(usize, usize)> = self
                .objs
                .iter()
                .filter_map(|(&id, e)| match e.obj {
                    Obj::Element(d, _, i) if d == dev => Some((i, id)),
                    _ => None,
                })
                .collect();
            v.sort();
            v.into_iter().map(|x| x.1).collect()
        }

        fn take_work(&mut self) -> Vec<Call> {
            let mut calls = Vec::new();
            if !self.scheduled {
                return calls;
            }
            if self.opened {
                for d in self.present.clone() {
                    self.announce(d, &mut calls);
                }
            }
            while let Some(c) = self.pending.pop_front() {
                match c {
                    Cmd::Attach(d) => {
                        self.present.push(d);
                        if self.opened {
                            self.announce(d, &mut calls);
                        }
                    }
                    Cmd::Detach(d) => {
                        self.present.retain(|&p| p != d);
                        if let Some(dev) = self.announced.remove(&d) {
                            for id in self.elements_of(dev).into_iter().chain([dev]) {
                                self.objs.get_mut(&id).unwrap().system = false;
                            }
                            if let Some((cb, ctx)) = self.on_removal {
                                calls.push(Call::Device(cb, ctx, dev));
                            }
                        }
                    }
                    Cmd::Value(d, cookie, v) => {
                        let Some(&dev) = self.announced.get(&d) else { continue };
                        let el = self.elements_of(dev).into_iter().find(|&id| match self.objs[&id].obj {
                            Obj::Element(_, d, i) => self.hardware[d].elements[i].0 == cookie,
                            _ => false,
                        });
                        let (Some(el), Some((cb, ctx))) = (el, self.on_value) else { continue };
                        let value = self.new_obj(Obj::Value(el, v), 0, true);
                        calls.push(Call::Value(cb, ctx, value));
                    }
                }
            }
            calls
        }

        fn element(&self, e: IOHIDElementRef) -> (usize, (u32, u32, u32, u32, i64, i64)) {
            match *self.obj(e) {
                Obj::Element(dev, d, i) => (dev, self.hardware[d].elements[i]),
                ref o => panic!("not an element: {o:?}"),
            }
        }
    }

    fn enter(name: &'static str) {
        with(|f| f.log.push(name));
    }

    pub unsafe fn run_loop_default_mode() -> CFStringRef {
        with(|f| f.mode) as CFStringRef
    }
    pub unsafe fn dictionary_key_callbacks() -> *const c_void {
        DICT_KEY_CALLBACKS as *const c_void
    }
    pub unsafe fn dictionary_value_callbacks() -> *const c_void {
        DICT_VALUE_CALLBACKS as *const c_void
    }
    pub unsafe fn array_callbacks() -> *const c_void {
        ARRAY_CALLBACKS as *const c_void
    }

    pub unsafe fn CFRetain(cf: CFTypeRef) -> CFTypeRef {
        with(|f| f.objs.get_mut(&(cf as usize)).unwrap_or_else(|| panic!("CFRetain of {cf:?}")).held += 1);
        cf
    }
    pub unsafe fn CFRelease(cf: CFTypeRef) {
        with(|f| {
            let e = f.objs.get_mut(&(cf as usize)).unwrap_or_else(|| panic!("CFRelease of {cf:?}, not a live object"));
            assert!(e.held > 0, "{:?} released more often than created and retained", e.obj);
            e.held -= 1;
            f.collect();
        });
    }
    pub unsafe fn CFGetTypeID(cf: CFTypeRef) -> CFTypeID {
        with(|f| match f.obj(cf) {
            Obj::Str(_) => TYPE_STRING,
            Obj::Num(_) => TYPE_NUMBER,
            _ => 1,
        })
    }
    pub unsafe fn CFNumberGetTypeID() -> CFTypeID {
        TYPE_NUMBER
    }
    pub unsafe fn CFStringGetTypeID() -> CFTypeID {
        TYPE_STRING
    }
    pub unsafe fn CFNumberCreate(allocator: CFAllocatorRef, the_type: CFIndex, value: *const c_void) -> CFNumberRef {
        assert!(allocator.is_null());
        assert_eq!(the_type, K_CF_NUMBER_SINT32_TYPE);
        let v = *(value as *const i32);
        with(|f| f.created(Obj::Num(v)))
    }
    pub unsafe fn CFNumberGetValue(number: CFNumberRef, the_type: CFIndex, value: *mut c_void) -> Boolean {
        assert_eq!(the_type, K_CF_NUMBER_SINT32_TYPE);
        let Obj::Num(v) = with(|f| f.obj(number).clone()) else { panic!("not a number") };
        *(value as *mut i32) = v;
        1
    }
    pub unsafe fn CFStringCreateWithCString(allocator: CFAllocatorRef, s: *const c_char, encoding: u32) -> CFStringRef {
        assert!(allocator.is_null());
        assert_eq!(encoding, K_CF_STRING_ENCODING_UTF8);
        let s = CStr::from_ptr(s).to_str().unwrap().to_string();
        with(|f| f.created(Obj::Str(s)))
    }
    pub unsafe fn CFStringGetCString(s: CFStringRef, buffer: *mut c_char, size: CFIndex, encoding: u32) -> Boolean {
        assert_eq!(encoding, K_CF_STRING_ENCODING_UTF8);
        let Obj::Str(s) = with(|f| f.obj(s).clone()) else { panic!("not a string") };
        if s.len() + 1 > size as usize {
            return 0;
        }
        std::ptr::copy_nonoverlapping(s.as_ptr(), buffer as *mut u8, s.len());
        *buffer.add(s.len()) = 0;
        1
    }
    pub unsafe fn CFDictionaryCreate(
        allocator: CFAllocatorRef,
        keys: *const *const c_void,
        values: *const *const c_void,
        count: CFIndex,
        key_callbacks: *const c_void,
        value_callbacks: *const c_void,
    ) -> CFDictionaryRef {
        assert!(allocator.is_null());
        assert_eq!((key_callbacks as usize, value_callbacks as usize), (DICT_KEY_CALLBACKS, DICT_VALUE_CALLBACKS));
        let pairs: Vec<(usize, usize)> =
            (0..count as usize).map(|i| (*keys.add(i) as usize, *values.add(i) as usize)).collect();
        with(|f| {
            for &(k, v) in &pairs {
                f.obj(k as CFTypeRef);
                f.obj(v as CFTypeRef);
            }
            f.created(Obj::Dict(pairs))
        })
    }
    pub unsafe fn CFArrayCreate(
        allocator: CFAllocatorRef,
        values: *const *const c_void,
        count: CFIndex,
        callbacks: *const c_void,
    ) -> CFArrayRef {
        assert!(allocator.is_null());
        assert_eq!(callbacks as usize, ARRAY_CALLBACKS);
        let items: Vec<usize> = (0..count as usize).map(|i| *values.add(i) as usize).collect();
        with(|f| f.created(Obj::Array(items)))
    }
    pub unsafe fn CFArrayGetCount(array: CFArrayRef) -> CFIndex {
        with(|f| match f.obj(array) {
            Obj::Array(v) => v.len() as CFIndex,
            o => panic!("not an array: {o:?}"),
        })
    }
    pub unsafe fn CFArrayGetValueAtIndex(array: CFArrayRef, index: CFIndex) -> *const c_void {
        with(|f| match f.obj(array) {
            Obj::Array(v) => v[index as usize] as *const c_void,
            o => panic!("not an array: {o:?}"),
        })
    }
    pub unsafe fn CFRunLoopGetCurrent() -> CFRunLoopRef {
        with(|f| f.run_loop) as CFRunLoopRef
    }
    pub unsafe fn CFRunLoopRunInMode(mode: CFStringRef, seconds: f64, _return_after_source_handled: Boolean) -> i32 {
        let deadline = Instant::now() + Duration::from_secs_f64(seconds);
        let mut g = lock();
        loop {
            let f = g.as_mut().unwrap();
            assert_eq!(mode as usize, f.mode);
            if f.stop {
                f.stop = false;
                return 2;
            }
            if !f.scheduled {
                return K_CF_RUN_LOOP_RUN_FINISHED;
            }
            let calls = f.take_work();
            if !calls.is_empty() {
                f.busy = true;
                drop(g);
                for c in calls {
                    match c {
                        Call::Device(cb, ctx, dev) => {
                            cb(ctx as *mut c_void, 0, null::<c_void>() as *mut c_void, dev as _)
                        }
                        Call::Value(cb, ctx, v) => cb(ctx as *mut c_void, 0, null::<c_void>() as *mut c_void, v as _),
                    }
                }
                with(|f| {
                    f.busy = false;
                    for e in f.objs.values_mut() {
                        if matches!(e.obj, Obj::Value(..)) {
                            e.system = false;
                        }
                    }
                    f.collect();
                });
                WAKE.notify_all();
                return 4;
            }
            let now = Instant::now();
            if now >= deadline {
                return 3;
            }
            g = WAKE.wait_timeout(g, deadline - now).unwrap_or_else(|p| p.into_inner()).0;
        }
    }
    pub unsafe fn CFRunLoopStop(run_loop: CFRunLoopRef) {
        with(|f| {
            assert_eq!(run_loop as usize, f.run_loop);
            f.stop = true;
        });
        WAKE.notify_all();
    }

    fn manager_is(m: IOHIDManagerRef) {
        with(|f| assert!(f.manager != 0 && m as usize == f.manager, "not the manager"));
    }

    pub unsafe fn IOHIDManagerCreate(allocator: CFAllocatorRef, options: u32) -> IOHIDManagerRef {
        assert!(allocator.is_null());
        assert_eq!(options, 0);
        enter("IOHIDManagerCreate");
        with(|f| {
            if f.fail_create {
                return null();
            }
            let m = f.created(Obj::Manager);
            f.manager = m as usize;
            m
        })
    }
    pub unsafe fn IOHIDManagerSetDeviceMatchingMultiple(manager: IOHIDManagerRef, multiple: CFArrayRef) {
        manager_is(manager);
        enter("IOHIDManagerSetDeviceMatchingMultiple");
        with(|f| {
            let Obj::Array(dicts) = f.obj(multiple).clone() else { panic!("not an array") };
            for d in dicts {
                let Obj::Dict(pairs) = f.obj(d as CFTypeRef).clone() else { panic!("not a dictionary") };
                let mut page_usage = (-1, -1);
                for (k, v) in pairs {
                    let (Obj::Str(k), Obj::Num(v)) = (f.obj(k as CFTypeRef).clone(), f.obj(v as CFTypeRef).clone())
                    else {
                        panic!("matching keys are strings and values numbers")
                    };
                    match k.as_str() {
                        "DeviceUsagePage" => page_usage.0 = v,
                        "DeviceUsage" => page_usage.1 = v,
                        other => panic!("unexpected matching key {other}"),
                    }
                }
                f.matching.push(page_usage);
            }
        });
    }
    pub unsafe fn IOHIDManagerRegisterDeviceMatchingCallback(
        manager: IOHIDManagerRef,
        callback: IOHIDDeviceCallback,
        context: *mut c_void,
    ) {
        manager_is(manager);
        with(|f| f.on_match = Some((callback, context as usize)));
    }
    pub unsafe fn IOHIDManagerRegisterDeviceRemovalCallback(
        manager: IOHIDManagerRef,
        callback: IOHIDDeviceCallback,
        context: *mut c_void,
    ) {
        manager_is(manager);
        with(|f| f.on_removal = Some((callback, context as usize)));
    }
    pub unsafe fn IOHIDManagerRegisterInputValueCallback(
        manager: IOHIDManagerRef,
        callback: IOHIDValueCallback,
        context: *mut c_void,
    ) {
        manager_is(manager);
        with(|f| f.on_value = Some((callback, context as usize)));
    }
    pub unsafe fn IOHIDManagerScheduleWithRunLoop(manager: IOHIDManagerRef, run_loop: CFRunLoopRef, mode: CFStringRef) {
        manager_is(manager);
        enter("IOHIDManagerScheduleWithRunLoop");
        with(|f| {
            assert_eq!((run_loop as usize, mode as usize), (f.run_loop, f.mode));
            assert!(!f.scheduled);
            f.scheduled = true;
        });
    }
    pub unsafe fn IOHIDManagerUnscheduleFromRunLoop(
        manager: IOHIDManagerRef,
        run_loop: CFRunLoopRef,
        mode: CFStringRef,
    ) {
        manager_is(manager);
        enter("IOHIDManagerUnscheduleFromRunLoop");
        with(|f| {
            assert_eq!((run_loop as usize, mode as usize), (f.run_loop, f.mode));
            assert!(f.scheduled);
            f.scheduled = false;
        });
    }
    pub unsafe fn IOHIDManagerOpen(manager: IOHIDManagerRef, options: u32) -> IOReturn {
        manager_is(manager);
        assert_eq!(options, 0);
        enter("IOHIDManagerOpen");
        with(|f| f.opened = true);
        WAKE.notify_all();
        0
    }
    pub unsafe fn IOHIDManagerClose(manager: IOHIDManagerRef, options: u32) -> IOReturn {
        manager_is(manager);
        assert_eq!(options, 0);
        enter("IOHIDManagerClose");
        with(|f| {
            assert!(f.opened);
            f.opened = false;
            // The system lets go of the devices it had announced.
            let devs: Vec<usize> = f.announced.drain().map(|x| x.1).collect();
            for dev in devs {
                for id in f.elements_of(dev).into_iter().chain([dev]) {
                    f.objs.get_mut(&id).unwrap().system = false;
                }
            }
            f.collect();
        });
        0
    }
    pub unsafe fn IOHIDDeviceGetProperty(device: IOHIDDeviceRef, key: CFStringRef) -> CFTypeRef {
        with(|f| {
            let Obj::Device(d) = *f.obj(device) else { panic!("not a device") };
            let Obj::Str(k) = f.obj(key).clone() else { panic!("a property key is a string") };
            let hw = f.hardware[d].clone();
            let v = match k.as_str() {
                "VendorID" => hw.vendor.map(Obj::Num),
                "ProductID" => hw.product.map(Obj::Num),
                "Product" => hw.name.map(Obj::Str),
                other => panic!("unexpected property {other}"),
            };
            // Got, not created: the system owns it (here, until the next collection after a release).
            v.map_or(null(), |v| f.new_obj(v, 0, true) as CFTypeRef)
        })
    }
    pub unsafe fn IOHIDDeviceCopyMatchingElements(
        device: IOHIDDeviceRef,
        matching: CFDictionaryRef,
        options: u32,
    ) -> CFArrayRef {
        assert!(matching.is_null());
        assert_eq!(options, 0);
        with(|f| {
            assert!(matches!(f.obj(device), Obj::Device(_)));
            let els = f.elements_of(device as usize);
            f.created(Obj::Array(els))
        })
    }
    pub unsafe fn IOHIDElementGetCookie(element: IOHIDElementRef) -> u32 {
        with(|f| f.element(element).1 .0)
    }
    pub unsafe fn IOHIDElementGetType(element: IOHIDElementRef) -> u32 {
        with(|f| f.element(element).1 .1)
    }
    pub unsafe fn IOHIDElementGetUsagePage(element: IOHIDElementRef) -> u32 {
        with(|f| f.element(element).1 .2)
    }
    pub unsafe fn IOHIDElementGetUsage(element: IOHIDElementRef) -> u32 {
        with(|f| f.element(element).1 .3)
    }
    pub unsafe fn IOHIDElementGetLogicalMin(element: IOHIDElementRef) -> CFIndex {
        with(|f| f.element(element).1 .4 as CFIndex)
    }
    pub unsafe fn IOHIDElementGetLogicalMax(element: IOHIDElementRef) -> CFIndex {
        with(|f| f.element(element).1 .5 as CFIndex)
    }
    pub unsafe fn IOHIDElementGetDevice(element: IOHIDElementRef) -> IOHIDDeviceRef {
        with(|f| f.element(element).0) as IOHIDDeviceRef
    }
    pub unsafe fn IOHIDElementGetReportID(element: IOHIDElementRef) -> u32 {
        with(|f| {
            let Obj::Element(_, d, i) = *f.obj(element) else { panic!("not an element") };
            let cookie = f.hardware[d].elements[i].0;
            f.hardware[d].report_ids.iter().find(|r| r.0 == cookie).map_or(0, |r| r.1)
        })
    }
    pub unsafe fn IOHIDDeviceSetReport(
        device: IOHIDDeviceRef,
        report_type: IOHIDReportType,
        report_id: CFIndex,
        report: *const u8,
        report_length: CFIndex,
    ) -> IOReturn {
        let bytes = std::slice::from_raw_parts(report, report_length as usize).to_vec();
        with(|f| {
            // A device the code let go of is no longer an object: this panics on use after release.
            let Obj::Device(d) = *f.obj(device) else { panic!("not a device") };
            f.reports.push((d, report_type, report_id, bytes));
            f.report_result
        })
    }
    fn value(v: IOHIDValueRef) -> (usize, i64) {
        with(|f| match *f.obj(v) {
            Obj::Value(e, x) => (e, x),
            ref o => panic!("not a value: {o:?}"),
        })
    }
    pub unsafe fn IOHIDValueGetElement(v: IOHIDValueRef) -> IOHIDElementRef {
        value(v).0 as IOHIDElementRef
    }
    pub unsafe fn IOHIDValueGetIntegerValue(v: IOHIDValueRef) -> CFIndex {
        value(v).1 as CFIndex
    }
    pub unsafe fn IOHIDValueGetLength(v: IOHIDValueRef) -> CFIndex {
        value(v);
        2
    }
}

#[cfg(all(test, not(target_os = "macos")))]
mod tests;

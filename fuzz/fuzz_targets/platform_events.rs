//! What the platform code reads from the system's messages (0.36 4c1), with any bytes: inotify's records, X11's
//! events, and XDND's types, versions, statuses and URI lists. Any input ends, without a crash, and what must hold of
//! the results is checked inside (`platform::check_events`).
#![no_main]
use brightkiln::platform::check_events;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| check_events(data));

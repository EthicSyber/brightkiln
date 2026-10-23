#![no_main]
use libfuzzer_sys::fuzz_target;
use std::sync::Once;

static HOOK: Once = Once::new();

/// libFuzzer installs a panic hook that aborts on *any* panic, even one the code under test catches and handles.
/// `Font` deliberately contains panics from the third-party font libraries (they parse untrusted bytes, and have
/// bugs) and draws a blank glyph instead, so those are not failures. This hook lets them pass, and hands every other
/// panic (brightkiln's own code) to libFuzzer's hook, which still stops the fuzzer. A panic in a library that
/// `Font` did NOT contain unwinds out of the fuzz body, and libFuzzer aborts on that too.
fn allow_contained_font_library_panics() {
    HOOK.call_once(|| {
        let libfuzzer_hook = std::panic::take_hook();
        std::panic::set_hook(Box::new(move |info| {
            let in_a_dependency = info.location().is_some_and(|l| l.file().contains(".cargo/registry/src/"));
            if !in_a_dependency {
                libfuzzer_hook(info);
            }
        }));
    });
}

fuzz_target!(|data: &[u8]| {
    allow_contained_font_library_panics();
    if let Ok(mut f) = brightkiln::Font::from_bytes(data) {
        let mut s = brightkiln::Surface::new(64, 64);
        f.draw(&mut s, "Hello, fuzz!\nline 2", 0, 0, 20.0, brightkiln::Color::new(255, 255, 255, 255));
        let _ = f.measure("Hello", 20.0);
    }
});

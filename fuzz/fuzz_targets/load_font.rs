#![no_main]
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if let Ok(mut f) = brightkiln::Font::from_bytes(data) {
        let mut s = brightkiln::Surface::new(64, 64);
        f.draw(&mut s, "Hello, fuzz!\nline 2", 0, 0, 20.0, brightkiln::Color::new(255, 255, 255, 255));
        let _ = f.measure("Hello", 20.0);
    }
});

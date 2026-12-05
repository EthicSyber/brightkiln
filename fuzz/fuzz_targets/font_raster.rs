#![no_main]
//! The UI's `Font` on any bytes (0.35, piece 2): glyphs read by brightkiln's font reader and drawn by its coverage
//! rasterizer, measured and drawn at several sizes and every quarter-pixel position, in the software renderer. The
//! first byte picks the size; the rest is the font file. No panics are allowed anywhere (the code is all
//! brightkiln's own).
use brightkiln::{Color, Font, Surface};
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    let Some((&pick, font)) = data.split_first() else { return };
    let Ok(mut f) = Font::from_bytes(font) else { return };
    let px = [1.0, 7.5, 13.0, 20.25, 48.0, 133.0, 512.0, f32::NAN][pick as usize % 8];
    let mut s = Surface::new(64, 48);
    let white = Color::new(255, 255, 255, 255);
    // Pens at x + 0, 1/4, 1/2 and 3/4: "i" is narrow in most fonts, so its advance lands on many quarters.
    for (k, text) in ["Hello, fuzz!\nline 2", "iiiiiiii Wa", "\u{0}\u{FFFD}\u{4E00}\u{1F600}"].iter().enumerate() {
        f.draw(&mut s, text, -3 + k as i32, k as i32 * 9, px, white);
        let _ = f.measure(text, px);
    }
});

//! Rough software-renderer timings: `cargo run --release --no-default-features --example bench`
use brightkiln::{Color, Font, Rect, Surface};
use std::time::Instant;

fn time<F: FnMut()>(name: &str, iters: u32, mut f: F) {
    f(); // warm-up
    let t = Instant::now();
    for _ in 0..iters {
        f();
    }
    let per = t.elapsed().as_secs_f64() * 1000.0 / iters as f64;
    println!("{name:<34} {per:>9.3} ms/iter");
}

/// The original `flip` conversion loop, for before/after comparison.
fn old_present(src: &Surface, dst: &mut [u32], dw: usize, dh: usize) {
    let (fw, fh) = (src.width() as usize, src.height() as usize);
    let bytes = src.as_bytes();
    for y in 0..dh {
        let sy = y * fh / dh;
        for x in 0..dw {
            let sx = x * fw / dw;
            let i = (sy * fw + sx) * 4;
            dst[y * dw + x] = ((bytes[i] as u32) << 16) | ((bytes[i + 1] as u32) << 8) | bytes[i + 2] as u32;
        }
    }
}

fn main() {
    let (w, h) = (1920, 1080);
    let mut s = Surface::new(w, h);
    let opaque = Color::new(200, 80, 40, 255);
    let alpha = Color::new(40, 120, 220, 128);
    println!("surface {w}x{h}");
    time("fill", 50, || s.fill(opaque));
    time("rect 800x600 opaque", 50, || s.rect(Rect { x: 100, y: 100, w: 800, h: 600 }, opaque));
    time("rect 800x600 alpha", 20, || s.rect(Rect { x: 100, y: 100, w: 800, h: 600 }, alpha));
    time("circle r=400 opaque", 50, || s.circle(960, 540, 400, opaque));
    time("1000 lines", 20, || {
        for i in 0..1000 {
            s.line(i, 0, 1919 - i, 1079, opaque)
        }
    });
    time("polygon (star)", 50, || s.polygon(&[(960, 50), (1100, 1000), (200, 400), (1720, 400), (820, 1000)], opaque));
    let mut sprite = Surface::new(256, 256);
    sprite.circle(128, 128, 120, alpha);
    time("1000 blits 256x256 alpha", 5, || {
        for i in 0..1000 {
            s.blit(&sprite, (i * 7) % 1700, (i * 5) % 800)
        }
    });
    let mut font = Font::from_bytes(include_bytes!("../tests/assets/DejaVuSans.ttf")).unwrap();
    time("text 200 chars @24px", 50, || {
        font.draw(&mut s, &"The quick brown fox jumps. ".repeat(8), 10, 10, 24.0, opaque)
    });
    println!("\npresent (framebuffer -> window pixels; excludes the OS compositor copy)");
    for (name, dw, dh) in
        [("1:1  1920x1080", 1920, 1080), ("2x   3840x2160", 3840, 2160), ("1.33x 2560x1440", 2560, 1440)]
    {
        let mut buf = vec![0u32; dw * dh];
        time(&format!("{name} old"), 20, || old_present(&s, &mut buf, dw, dh));
        time(&format!("{name} new"), 20, || brightkiln::present::to_xrgb_scaled(&s, &mut buf, dw));
    }
}

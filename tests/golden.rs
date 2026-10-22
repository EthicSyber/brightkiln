//! Golden-image tests. Regenerate with: BRIGHTKILN_UPDATE_GOLDEN=1 cargo test --test golden
use brightkiln::{imageio, Color, Font, Rect, Surface};
use std::path::PathBuf;

fn golden_path(name: &str) -> PathBuf {
    PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("tests/golden").join(format!("{name}.png"))
}

/// Compare against the stored PNG. `tol` is the allowed max per-channel difference.
fn check(name: &str, actual: &Surface, tol: u8) {
    let path = golden_path(name);
    if std::env::var("BRIGHTKILN_UPDATE_GOLDEN").is_ok() {
        std::fs::write(&path, imageio::encode_png(actual).unwrap()).unwrap();
        return;
    }
    let expected = imageio::decode(
        &std::fs::read(&path)
            .unwrap_or_else(|_| panic!("missing golden {path:?}; run with BRIGHTKILN_UPDATE_GOLDEN=1 to create it")),
    )
    .unwrap();
    match actual.diff(&expected) {
        Some((max, _)) if max <= tol => {}
        other => {
            let out = PathBuf::from(env!("CARGO_MANIFEST_DIR")).join("target/golden-failures");
            std::fs::create_dir_all(&out).ok();
            std::fs::write(out.join(format!("{name}.png")), imageio::encode_png(actual).unwrap()).ok();
            panic!("golden mismatch for {name}: {other:?} (tolerance {tol}); actual saved to target/golden-failures");
        }
    }
}

const fn c(r: u8, g: u8, b: u8) -> Color {
    Color::new(r, g, b, 255)
}

#[test]
fn shapes() {
    let mut s = Surface::new(160, 120);
    s.fill(c(18, 20, 32));
    s.rect(Rect { x: 8, y: 8, w: 40, h: 28 }, c(220, 70, 70));
    s.rect_outline(Rect { x: 56, y: 8, w: 40, h: 28 }, 3, c(240, 200, 80));
    s.circle(28, 70, 20, c(80, 200, 140));
    s.circle_outline(76, 70, 20, c(120, 160, 255));
    s.line(104, 8, 152, 40, c(255, 255, 255));
    s.line_thick(104, 50, 152, 70, 6.0, c(200, 120, 255));
    s.polygon(&[(120, 80), (130, 110), (100, 90), (140, 90), (110, 110)], c(255, 160, 40));
    s.circle(60, 40, 30, Color::new(255, 255, 255, 90)); // translucent overlap
    check("shapes", &s, 0);
}

#[test]
fn text() {
    let mut font = Font::from_bytes(include_bytes!("assets/DejaVuSans.ttf")).unwrap();
    let mut s = Surface::new(220, 110);
    s.fill(c(250, 250, 245));
    font.draw(&mut s, "Hello, kiln!", 8, 6, 24.0, c(20, 20, 20));
    font.draw(&mut s, "Second line\nthird (16px)", 8, 44, 16.0, c(30, 60, 160));
    let (w, h) = font.measure("Hello, kiln!", 24.0);
    assert!((100..200).contains(&w) && (24..40).contains(&h), "measure gave {w}x{h}");
    check("text", &s, 4); // small tolerance for cross-platform float differences
}

#[test]
fn blit_alpha_sprite() {
    let mut bg = Surface::new(64, 64);
    bg.fill(c(40, 40, 60));
    let mut sprite = Surface::new(24, 24);
    sprite.circle(12, 12, 11, Color::new(255, 220, 80, 200));
    bg.blit(&sprite, 10, 10);
    bg.blit(&sprite, 40, 50); // partially off-screen
    bg.blit(&sprite, -12, -12);
    check("blit_alpha_sprite", &bg, 0);
}

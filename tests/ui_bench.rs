//! Speed of painting a colour picker's images (square, hue and alpha strips, swatches) at a large UI scale:
//! `cargo test --release --no-default-features --test ui_bench -- --ignored --nocapture`.
//! Each row gives the best of 5 runs in ms (a new `Ui` each run, so every image is painted again).
//! The painting's bytes are checked against the old per-pixel painting by `ui::picker`'s unit tests.
use brightkiln::ui::Ui;
use std::time::Instant;

fn paint_once(scale: f32) -> f64 {
    let mut ui = Ui::new(600, 400);
    ui.set_scale(scale).unwrap();
    let p = ui.add_color_picker(ui.root(), [200, 30, 40, 128], 8).unwrap();
    let t = Instant::now();
    ui.layout();
    let n = ui.draw_list().len();
    assert!(n > 0 && ui.rect(p).is_some());
    t.elapsed().as_secs_f64() * 1000.0
}

#[test]
#[ignore]
fn picker_painting() {
    for scale in [1.0, 4.0, 16.0] {
        let best = (0..5).map(|_| paint_once(scale)).fold(f64::INFINITY, f64::min);
        println!("picker at scale {scale:>4}: {best:9.2} ms");
    }
}

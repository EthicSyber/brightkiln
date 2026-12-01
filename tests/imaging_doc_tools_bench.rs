//! Stroke latency through the tool controller (0.34 3c3): for brushes of 10, 100 and 500 pixels on a 4000 x 3000
//! document at 8 and 16 bits, the time from a pointer event to the stroke's tiles composited (`event`), and to the
//! view's chunks ready over them (`ready`: `View::update` and `wait` sharing the history's render cache): mean, median
//! and 95th percentile over 120 events of a long wavy drag at 100%, 11 logical pixels an event. A 500-pixel brush
//! places a dab every 125 pixels (spacing 0.25), so most of its events paint nothing: its mean is the row to read.
//!
//! `cargo test --release --no-default-features --test imaging_doc_tools_bench -- --ignored --nocapture`

use brightkiln::actions::Mods;
use brightkiln::imaging::doc::tools::{Input, Tool, Tools};
use brightkiln::imaging::doc::{Document, History, Layer, View};
use brightkiln::imaging::{Depth, PixelFormat, Raster};
use brightkiln::ui::Platform;
use std::time::Instant;

fn ms(v: &mut [f64], q: f64) -> f64 {
    v.sort_by(f64::total_cmp);
    v[((v.len() - 1) as f64 * q).round() as usize]
}

#[test]
#[ignore]
fn stroke_latency() {
    println!("stroke latency, ms per event (120 events, 1600 x 1000 view at 100%)");
    println!(
        "{:>6} {:>5} | {:>8} {:>8} {:>8} | {:>8} {:>8} {:>8}",
        "depth", "size", "event", "median", "p95", "ready", "median", "p95"
    );
    for depth in [Depth::U8, Depth::U16] {
        for size in [10.0f32, 100.0, 500.0] {
            let mut d = Document::new(4000, 3000, depth).unwrap();
            let mut r = Raster::new(4000, 3000, PixelFormat::RGBA8).unwrap();
            r.fill([0.9, 0.85, 0.8, 1.0]);
            let id = d.push(Layer::pixels("paper", r)).unwrap();
            let mut hist = History::new(d, Default::default());
            let mut view = View::new(1600, 1000, 1.0).unwrap();
            view.set_cache(hist.render_cache().clone());
            view.set_zoom(1.0, None).unwrap();
            view.set_origin(-1200, -1000); // canvas (1200, 1000) at the view's corner
            view.render(hist.document()).unwrap();
            let mut tools = Tools::new();
            tools.set_platform(Platform::Other);
            tools.set_layer(Some(id));
            tools.set_tool(Tool::Brush);
            let mut o = tools.options().clone();
            o.brush.size = size;
            o.brush.hardness = 0.5;
            tools.set_options(o).unwrap();
            let n = Mods::NONE;
            let (mut ev, mut ready) = (Vec::new(), Vec::new());
            tools.event(&mut hist, &mut view, &Input::press(100.0, 500.0, 0.0, n)).unwrap();
            for i in 1..=120 {
                let f = i as f64;
                let p = (100.0 + f * 11.0, 500.0 + 300.0 * (f * 0.08).sin());
                let t0 = Instant::now();
                tools.event(&mut hist, &mut view, &Input::drag(p.0, p.1, f * 0.008, true, n)).unwrap();
                let t1 = Instant::now();
                view.update(hist.document());
                view.wait();
                let t2 = Instant::now();
                ev.push((t1 - t0).as_secs_f64() * 1e3);
                ready.push((t2 - t0).as_secs_f64() * 1e3);
            }
            tools.event(&mut hist, &mut view, &Input::release(1420.0, 500.0, 2.0, n)).unwrap();
            assert!(hist.can_undo());
            let bits = if depth == Depth::U16 { 16 } else { 8 };
            let mean = |v: &[f64]| v.iter().sum::<f64>() / v.len() as f64;
            println!(
                "{bits:>6} {size:>5} | {:>8.2} {:>8.2} {:>8.2} | {:>8.2} {:>8.2} {:>8.2}",
                mean(&ev),
                ms(&mut ev.clone(), 0.5),
                ms(&mut ev, 0.95),
                mean(&ready),
                ms(&mut ready.clone(), 0.5),
                ms(&mut ready, 0.95)
            );
        }
    }
}

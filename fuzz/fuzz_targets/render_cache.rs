#![no_main]
//! Render caches and the tile pyramid (0.34 3a1): random sessions of every command (undo and redo too) on random
//! documents, drawn through a shared cache of a fuzzed budget at fuzzed thread counts: the canvas and every level
//! asked for are the bytes of a fresh flattening and the slow halving reference, the budget holds. Since 4a3,
//! documents may start in linear light with a random profile, and sessions turn it on and off.
#[path = "../../tests/support/doc_fix.rs"]
mod doc_fix;
#[path = "../../tests/support/icc_ref.rs"]
mod icc_ref;
#[path = "../../tests/support/lin_ref.rs"]
mod lin_ref;
#[path = "../../tests/support/pyramid_ref.rs"]
mod pyramid_ref;

use brightkiln::imaging::doc::{History, RenderCache, RenderOptions, Renderer};
use brightkiln::imaging::Depth;
use brightkiln::Rect;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if data.len() < 12 {
        return;
    }
    let seed = u64::from_le_bytes(data[..8].try_into().unwrap());
    let depth = if data[8] & 1 == 1 { Depth::U16 } else { Depth::U8 };
    let (w, h) = (1 + data[9] as u32 * 3, 1 + data[10] as u32 * 2);
    let mut doc = doc_fix::random_doc(seed, w, h, depth, 1 + (data[11] % 4) as u32);
    if data[8] & 8 != 0 {
        doc.assign_profile(Some(&lin_ref::random_profile(&mut icc_ref::Rng(seed | 1)))).unwrap();
        doc.set_linear_light(true);
    }
    let mut hist = History::new(doc, Default::default());
    hist.set_threads(1);
    let budget = [0u64, 1 << 18, 1 << 20, 64 << 20][(data[8] >> 1) as usize % 4];
    let cache = RenderCache::new(budget);
    hist.set_render_cache(cache.clone());
    let mut r = Renderer::with_cache(cache.clone());
    let mut rng = doc_fix::Lcg(seed ^ 0xcace);
    for &b in &data[12..data.len().min(30)] {
        match b % 5 {
            0 => {
                let _ = hist.undo();
            }
            1 => {
                let _ = hist.redo();
            }
            2 if b >= 0x80 => {
                let on = !hist.document().linear_light();
                hist.set_linear_light(on).unwrap();
            }
            2 => {
                let c = doc_fix::command(&mut rng, hist.document());
                let _ = hist.apply(c);
            }
            _ => {
                let d = hist.document();
                let o = RenderOptions { threads: 1 + (b >> 5) as usize, ..Default::default() };
                let flat = d.flatten(&Default::default()).unwrap();
                let levels = if d.linear_light() {
                    let p = d.profile().unwrap_or_else(|_| brightkiln::imaging::color::Profile::srgb());
                    lin_ref::LinRef::new(&p).levels(&flat)
                } else {
                    pyramid_ref::levels(&flat)
                };
                let level = (b >> 3) as usize % levels.len();
                let lv = &levels[level];
                let full = Rect { x: 0, y: 0, w: lv.width() as i32, h: lv.height() as i32 };
                let got = r.render_level(d, level as u32, full, &o).unwrap();
                assert!(got == *lv, "level {level} differs from the reference");
                let got = r.render(d, d.bounds(), &o).unwrap();
                assert!(got == flat, "the canvas differs from the flattened document");
                assert!(cache.stats().bytes <= budget);
            }
        }
    }
});

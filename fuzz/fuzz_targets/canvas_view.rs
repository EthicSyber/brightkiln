#![no_main]
//! The canvas view (0.34 3a2): a view driven by fuzzed zooms, pans, sizes, device scales, settings and document
//! changes (random commands, undo and redo), at fuzzed thread counts and with updates cancelled or replaced
//! midway: once it is current, its pixels are those of a fresh view of the same document, zoom and origin.
#[path = "../../tests/support/doc_fix.rs"]
mod doc_fix;

use brightkiln::imaging::doc::{Grid, Guide, History, Outline, View, ViewSettings, ViewState};
use brightkiln::imaging::Depth;
use libfuzzer_sys::fuzz_target;

fn fresh(v: &View, doc: &brightkiln::imaging::doc::Document) -> Vec<u8> {
    let (w, h) = v.size();
    let mut f = View::new(w, h, v.scale()).unwrap();
    f.set_settings(v.settings().clone()).unwrap();
    f.set_guides(v.guides().to_vec()).unwrap();
    f.set_ants_phase(v.ants_phase());
    f.set_threads(1);
    f.update(doc);
    f.set_zoom(v.zoom(), None).unwrap();
    f.set_origin(v.origin().0, v.origin().1);
    assert_eq!((f.zoom(), f.origin()), (v.zoom(), v.origin()));
    f.render(doc).unwrap().to_bytes()
}

fuzz_target!(|data: &[u8]| {
    if data.len() < 12 {
        return;
    }
    let seed = u64::from_le_bytes(data[..8].try_into().unwrap());
    let depth = if data[8] & 1 == 1 { Depth::U16 } else { Depth::U8 };
    let (w, h) = (1 + data[9] as u32 * 3, 1 + data[10] as u32 * 2);
    let doc = doc_fix::random_doc(seed, w, h, depth, 1 + (data[11] % 4) as u32);
    let mut hist = History::new(doc, Default::default());
    hist.set_threads(1);
    let scale = [1.0, 2.0, 1.25, 0.5][(data[8] >> 1) as usize % 4];
    let mut v = View::new(20 + data[9] as u32 % 90, 20 + data[10] as u32 % 70, scale).unwrap();
    v.set_cache(hist.render_cache().clone());
    v.set_threads(1 + (data[8] >> 3) as usize % 3);
    let mut rng = doc_fix::Lcg(seed ^ 0x5ee);
    for &b in &data[12..data.len().min(32)] {
        match b % 9 {
            0 => {
                let _ = hist.undo();
            }
            1 => {
                let c = doc_fix::command(&mut rng, hist.document());
                let _ = hist.apply(c);
            }
            2 => {
                let z = f64::from_bits(rng.next_u32() as u64 | ((0x3f6 + (b as u64 >> 4) % 18) << 52));
                let _ = v.set_zoom(z, Some((rng.below(100) as f64, rng.below(100) as f64)));
            }
            3 => {
                let _ = v.pan_by(rng.below(600) as f64 - 300.0, rng.below(600) as f64 - 300.0);
            }
            4 => {
                let _ = v.zoom_step(rng.below(7) as i32 - 3, None);
            }
            5 => {
                let mut s = ViewSettings::default();
                s.outline = [Outline::Ants, Outline::None, Outline::Static([9, 9, 9])][b as usize % 3];
                if b & 16 == 16 {
                    s.grid = Some(Grid::new(1.0 + rng.below(40) as f64, 1 + rng.below(4)));
                }
                s.bounds = hist.document().ids().first().copied();
                v.set_settings(s).unwrap();
                v.set_guides(vec![Guide::Vertical(rng.below(300) as f64 / 3.0)]).unwrap();
                v.set_ants_phase(b);
            }
            6 => {
                let _ = v.set_size(rng.below(120), rng.below(90), scale);
            }
            7 => {
                v.update(hist.document());
                if b & 32 == 32 {
                    v.cancel();
                }
            }
            _ => {
                let d = hist.document();
                let got = v.render(d).unwrap().to_bytes();
                assert_eq!(v.state(), ViewState::Current);
                assert!(got == fresh(&v, d), "the view differs from a fresh one");
            }
        }
    }
});

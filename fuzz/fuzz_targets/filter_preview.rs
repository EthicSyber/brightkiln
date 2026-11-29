#![no_main]
//! Filter previews (0.34 2e): previews of random filters on random documents, started, polled, cancelled, replaced
//! by newer ones and applied at fuzzed points. A preview ends cancelled, failed or done; a cancelled one changes
//! nothing; a finished one applied gives the document the filter alone gives.
#[path = "../../tests/support/doc_fix.rs"]
mod doc_fix;

use brightkiln::imaging::doc::{History, PreviewState};
use brightkiln::imaging::Depth;
use brightkiln::Rect;
use libfuzzer_sys::fuzz_target;
use std::time::Duration;

fuzz_target!(|data: &[u8]| {
    if data.len() < 12 {
        return;
    }
    let seed = u64::from_le_bytes(data[..8].try_into().unwrap());
    let depth = if data[8] & 1 == 1 { Depth::U16 } else { Depth::U8 };
    let (w, h) = (20 + data[9] as u32 * 2, 20 + data[10] as u32 * 2);
    let mut doc = doc_fix::random_doc(seed, w, h, depth, 1 + (data[11] % 3) as u32);
    for id in doc.ids() {
        doc.edit(id, |l| l.locked = false).unwrap();
    }
    let mut hist = History::new(doc, Default::default());
    hist.set_threads(1 + (data[8] >> 4) as usize % 4);
    let mut rng = doc_fix::Lcg(seed ^ 0xf11e);
    let mut live = Vec::new();
    for &b in &data[12..data.len().min(28)] {
        match b % 6 {
            0 | 1 => {
                let Some(f) = doc_fix::filter(&mut rng, hist.document()) else { continue };
                let region = (b & 8 == 8).then(|| Rect { x: (b as i32) % 40, y: 3, w: 30, h: 50 });
                if let Ok(p) = hist.preview(f, region) {
                    live.push(p);
                }
            }
            2 => {
                if let Some(p) = live.last() {
                    p.cancel();
                }
            }
            3 => {
                if let Some(p) = live.last() {
                    let _ = p.wait_for(Duration::from_micros((b as u64) * 20));
                    let (done, total) = p.progress();
                    assert!(total == 0 || done <= total);
                }
            }
            4 => {
                if let Some(p) = live.pop() {
                    let before = hist.document().clone();
                    let st = p.wait();
                    let f = p.filter().clone();
                    let r = hist.apply_preview(&p);
                    match st {
                        PreviewState::Done if r.is_ok() => {
                            let mut alone = History::new(before, Default::default());
                            alone.filter(f).unwrap();
                            assert!(alone.document() == hist.document(), "a preview applied differs from the filter");
                        }
                        PreviewState::Done => {}
                        _ => {
                            assert!(r.is_err());
                            assert!(*hist.document() == before);
                        }
                    }
                }
            }
            _ => {
                let c = doc_fix::command(&mut rng, hist.document());
                let _ = hist.apply(c);
            }
        }
    }
});

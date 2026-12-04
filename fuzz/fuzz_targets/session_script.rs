#![no_main]
//! Session scripts: any input read as a script fails cleanly or plays without panicking (and is written back the
//! same way); with the first byte odd, a random session made from the input is recorded (with per-step hashes when
//! its ninth byte says so; strokes whole and live, 2c1; filters applied and previewed, 2e; merges, groups and
//! ungroups, 5a3), and its script read back plays to the same document.
#[path = "../../tests/support/doc_fix.rs"]
mod doc_fix;

use brightkiln::imaging::batch::LoadOptions;
use brightkiln::imaging::doc::{Command, History, HistoryLimits, Script};
use brightkiln::imaging::{Depth, Limits, OpenOptions};
use libfuzzer_sys::fuzz_target;

fn options() -> LoadOptions {
    let limits = Limits { max_pixels: 1 << 16, ..Default::default() };
    LoadOptions { open: OpenOptions { limits, ..Default::default() }, ..Default::default() }
}

fuzz_target!(|data: &[u8]| {
    let Some((&flag, rest)) = data.split_first() else { return };
    if flag & 1 == 0 {
        let text = String::from_utf8_lossy(rest);
        let Ok(s) = Script::from_text(&text, &options()) else { return };
        let again = s.to_text().expect("a script read is written");
        let back = Script::from_text(&again, &options()).expect("a script written is read");
        assert_eq!(back.to_text().unwrap(), again);
        let mut doc = doc_fix::random_doc(1, 48, 32, Depth::U8, 3);
        let _ = s.play_document(&mut doc, &Default::default());
        return;
    }
    if rest.len() < 10 {
        return;
    }
    let seed = u64::from_le_bytes(rest[..8].try_into().unwrap());
    let depth = if rest[8] & 1 == 1 { Depth::U16 } else { Depth::U8 };
    let start = doc_fix::random_doc(seed, 40, 30, depth, 1 + (rest[9] % 4) as u32);
    let mut h = History::new(start.clone(), HistoryLimits { max_bytes: u64::MAX, max_steps: 1000 });
    if rest[8] & 2 == 2 {
        h.record_hashed();
    } else {
        h.record();
    }
    let mut rng = doc_fix::Lcg(seed ^ 0x5eed);
    for &b in &rest[10..rest.len().min(40)] {
        match b % 8 {
            0 => drop(h.undo()),
            1 => drop(h.redo()),
            2 => h.begin("step"),
            3 => drop(h.end()),
            4 => drop(h.cancel()),
            7 => {
                // a live stroke in two parts, ended or cancelled
                if let Some(s) = doc_fix::stroke(&mut rng, h.document()) {
                    if h.stroke_begin(s.id, s.mask, s.tool.clone(), s.brush.clone()).is_ok() {
                        let k = s.points.len() / 2;
                        let _ = h.stroke_add(&s.points[..k]);
                        let _ = h.stroke_add(&s.points[k..]);
                        if b & 8 == 0 {
                            h.stroke_end().unwrap();
                        } else {
                            h.stroke_cancel().unwrap();
                        }
                    }
                }
            }
            6 => {
                // a filter (2e): applied, or previewed and the preview applied
                if let Some(f) = doc_fix::filter(&mut rng, h.document()) {
                    if b & 8 == 0 {
                        let _ = h.filter(f);
                    } else if let Ok(p) = h.preview(f, None) {
                        let _ = h.apply_preview(&p);
                    }
                }
            }
            5 if b & 0x30 == 0x30 => {
                // merges and groups (5a3): of two or three layers, or a group taken apart
                let ids = h.document().ids();
                if ids.is_empty() {
                    continue;
                }
                let pick = |rng: &mut doc_fix::Lcg| ids[rng.below(ids.len() as u32) as usize];
                let layers: Vec<_> = (0..2 + rng.below(2)).map(|_| pick(&mut rng)).collect();
                let c = match b >> 6 {
                    0 => Command::Merge { layers, name: "merged".into() },
                    1 => Command::Group { layers, name: "group".into() },
                    _ => Command::Ungroup(pick(&mut rng)),
                };
                let _ = h.apply(c);
            }
            _ => {
                let c = doc_fix::command(&mut rng, h.document());
                let _ = h.apply(c);
            }
        }
    }
    while h.in_step() {
        h.end().unwrap();
    }
    let text = h.take_script().unwrap().to_text().unwrap();
    let s = Script::from_text(&text, &Default::default()).unwrap();
    let mut doc = start;
    s.play_document(&mut doc, &Default::default()).unwrap();
    assert!(doc == *h.document());
});

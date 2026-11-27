#![no_main]
//! A document OpenRaster holds, built from the input, saves with no warning and reads back equal, with the same
//! bytes on 1 and 3 threads; any document (masks, clipping, adjustments, every blend mode) bakes into a file that
//! draws the same pixels (masks multiplied into alpha within one level).
#[path = "../../tests/support/doc_fix.rs"]
mod doc_fix;

use brightkiln::imaging::doc::{self, LoadOptions, OraOptions};
use brightkiln::imaging::Depth;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if data.len() < 12 {
        return;
    }
    let seed = u64::from_le_bytes(data[..8].try_into().unwrap());
    let (w, h) = (1 + data[8] as u32 % 96, 1 + data[9] as u32 % 96);
    let depth = if data[10] & 1 == 1 { Depth::U16 } else { Depth::U8 };
    let layers = 1 + (data[11] % 5) as u32;
    let o = |threads| OraOptions { level: data[11] % 10, threads, cancel: None };
    if data[10] & 2 == 0 {
        let d = doc_fix::ora_doc(seed, w, h, depth, layers);
        let f = d.to_ora(&o(1)).unwrap();
        assert!(f.warnings.is_empty(), "{:?}", f.warnings);
        assert_eq!(f.data, d.to_ora(&o(3)).unwrap().data);
        let back = doc::load(&f.data, &LoadOptions::default()).unwrap();
        assert!(back.warnings.is_empty());
        assert!(back.document == d);
    } else {
        let d = doc_fix::random_doc(seed, w, h, depth, layers);
        let f = d.to_ora(&o(1)).unwrap();
        assert_eq!(f.data, d.to_ora(&o(3)).unwrap().data);
        let back = doc::load(&f.data, &LoadOptions::default()).unwrap();
        let masks = f.warnings.iter().any(|w| w.message.contains("mask"));
        let (a, b) = (d.flatten(&Default::default()).unwrap(), back.document.flatten(&Default::default()).unwrap());
        let (a, b) = (a.to_bytes(), b.to_bytes());
        let wide = depth == Depth::U16;
        let px =
            |v: &[u8], i: usize| if wide { u16::from_ne_bytes([v[2 * i], v[2 * i + 1]]) as u32 } else { v[i] as u32 };
        let n = (w * h) as usize;
        let tol = if !masks {
            0
        } else if wide {
            257
        } else {
            1
        };
        for p in 0..n {
            if px(&a, 4 * p + 3) == 0 && px(&b, 4 * p + 3) == 0 {
                continue;
            }
            for c in 0..4 {
                let k = px(&a, 4 * p + c).abs_diff(px(&b, 4 * p + c));
                assert!(k <= tol, "pixel {p} channel {c} off by {k}: {:?}", f.warnings);
            }
        }
    }
});

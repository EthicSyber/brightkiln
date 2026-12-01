#![no_main]
//! A document built from the input (layers, groups, masks, adjustments, metadata) saves and reads back equal,
//! with the same bytes on 1 and 3 threads; drawn in linear light too (0.34 4a3: version 3 files).
#[path = "../../tests/support/doc_fix.rs"]
mod doc_fix;

use brightkiln::imaging::doc::{self, LoadOptions, Preview, SaveOptions};
use brightkiln::imaging::Depth;
use libfuzzer_sys::fuzz_target;

fuzz_target!(|data: &[u8]| {
    if data.len() < 12 {
        return;
    }
    let seed = u64::from_le_bytes(data[..8].try_into().unwrap());
    let (w, h) = (1 + data[8] as u32 % 160, 1 + data[9] as u32 % 160);
    let depth = if data[10] & 1 == 1 { Depth::U16 } else { Depth::U8 };
    let mut d = doc_fix::random_doc(seed, w, h, depth, 1 + (data[11] % 5) as u32);
    d.set_linear_light(data[11] & 0x80 != 0);
    let preview = [Preview::None, Preview::Thumbnail(1 + data[10] as u32 / 2), Preview::Full][data[10] as usize % 3];
    let so = |threads| SaveOptions { preview, level: data[11] % 10, threads, cancel: None };
    let file = d.to_bkimage(&so(1)).unwrap();
    assert_eq!(file, d.to_bkimage(&so(3)).unwrap());
    let back = doc::load(&file, &LoadOptions::default()).unwrap();
    assert!(back.warnings.is_empty() || (d.linear_light() && d.profile().is_err()));
    assert!(back.document == d);
});

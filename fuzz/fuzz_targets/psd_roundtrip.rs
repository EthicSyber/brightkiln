#![no_main]
//! A document PSD holds, built from the input, saves with only notes on Photoshop's formulas and reads back equal,
//! with the same bytes on 1 and 3 threads and in every compression; any document (opacity put on PSD's 1/255 grid)
//! bakes into a file that draws the same pixels within one level.
#[path = "../../tests/support/doc_fix.rs"]
mod doc_fix;

use brightkiln::imaging::doc::{self, Content, Document, Layer, LoadOptions, PsdCompression, PsdOptions};
use brightkiln::imaging::Depth;
use libfuzzer_sys::fuzz_target;

fn snap(s: &mut [Layer]) {
    for l in s {
        l.opacity = (l.opacity * 255.0).round() / 255.0;
        if let Content::Group { children, .. } = &mut l.content {
            snap(children);
        }
    }
}

fuzz_target!(|data: &[u8]| {
    if data.len() < 12 {
        return;
    }
    let seed = u64::from_le_bytes(data[..8].try_into().unwrap());
    let (w, h) = (1 + data[8] as u32 % 96, 1 + data[9] as u32 % 96);
    let depth = if data[10] & 1 == 1 { Depth::U16 } else { Depth::U8 };
    let layers = 1 + (data[11] % 5) as u32;
    let compression = [PsdCompression::Rle, PsdCompression::Raw, PsdCompression::Zip][(data[11] / 5 % 3) as usize];
    let o = |threads| PsdOptions { compression, threads, ..Default::default() };
    if data[10] & 2 == 0 {
        let d = doc_fix::psd_doc(seed, w, h, depth, layers);
        let f = d.to_psd(&o(1)).unwrap();
        assert!(f.warnings.iter().all(|w| w.message.contains("Photoshop")), "{:?}", f.warnings);
        assert_eq!(f.data, d.to_psd(&o(3)).unwrap().data);
        let back = doc::load(&f.data, &LoadOptions::default()).unwrap();
        assert!(back.document == d);
    } else {
        let r = doc_fix::random_doc(seed, w, h, depth, layers);
        let mut ls = r.layers().to_vec();
        snap(&mut ls);
        let mut d = Document::new(w, h, depth).unwrap();
        for l in ls {
            d.push(l).unwrap();
        }
        let f = d.to_psd(&o(1)).unwrap();
        assert_eq!(f.data, d.to_psd(&o(3)).unwrap().data);
        let back = doc::load(&f.data, &LoadOptions::default()).unwrap();
        let (a, b) = (d.flatten(&Default::default()).unwrap(), back.document.flatten(&Default::default()).unwrap());
        let (a, b) = (a.to_bytes(), b.to_bytes());
        let wide = depth == Depth::U16;
        let px =
            |v: &[u8], i: usize| if wide { u16::from_ne_bytes([v[2 * i], v[2 * i + 1]]) as u32 } else { v[i] as u32 };
        let tol = if wide { 257 } else { 1 };
        for p in 0..(w * h) as usize {
            // a transparent pixel's colour is not drawn (a baked layer is trimmed to what shows)
            if px(&a, 4 * p + 3) == 0 && px(&b, 4 * p + 3) == 0 {
                continue;
            }
            for i in 4 * p..4 * p + 4 {
                assert!(px(&a, i).abs_diff(px(&b, i)) <= tol, "sample {i}: {:?}", f.warnings);
            }
        }
    }
});

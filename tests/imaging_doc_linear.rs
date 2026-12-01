//! Linear light per document (0.34 4a3), outside drawing (which `imaging_doc.rs`, `imaging_doc_cache.rs` and
//! `imaging_doc_view.rs` check against the reference): the history command and its undo, session scripts, the
//! `.bkimage` version 3 only when it is on, OpenRaster and PSD warnings, and profiles brightkiln cannot apply.

#[path = "support/doc_fix.rs"]
mod doc_fix;

use brightkiln::imaging::color::Profile;
use brightkiln::imaging::doc::{
    self, Command, DocFormat, Document, History, HistoryLimits, Layer, PlayOptions, RenderOptions, Script,
};
use brightkiln::imaging::{Depth, IccProfile, PixelFormat, Raster};
use doc_fix::random_doc;

fn flat(d: &Document) -> Vec<u8> {
    d.flatten(&RenderOptions::default()).unwrap().to_bytes()
}

/// The `HEAD` chunk's version of a `.bkimage` file.
fn version(file: &[u8]) -> u16 {
    assert_eq!(&file[8..12], b"HEAD");
    u16::from_le_bytes([file[20], file[21]])
}

fn half_white() -> Document {
    let mut d = Document::new(4, 4, Depth::U8).unwrap();
    d.push(Layer::pixels("black", Raster::from_bytes(1, 1, PixelFormat::RGBA8, &[0, 0, 0, 255]).unwrap())).unwrap();
    let mut white = Layer::pixels("white", Raster::from_bytes(1, 1, PixelFormat::RGBA8, &[255; 4]).unwrap());
    white.opacity = 0.5;
    d.push(white).unwrap();
    d
}

#[test]
fn the_history_command_undoes_and_redoes() {
    let start = half_white();
    let stored = flat(&start);
    let mut h = History::new(start, HistoryLimits::default());
    h.set_linear_light(false).unwrap();
    assert_eq!(h.undo_count(), 0, "no step when nothing changes");
    let s = h.document().stamp();
    h.set_linear_light(true).unwrap();
    assert_eq!(h.undo_count(), 1);
    assert!(h.document().linear_light());
    assert!(!h.document().changed_since(s).is_empty());
    let lin = flat(h.document());
    assert!(lin != stored);
    h.undo().unwrap();
    assert!(!h.document().linear_light());
    assert_eq!(flat(h.document()), stored);
    h.redo().unwrap();
    assert_eq!(flat(h.document()), lin);
    // assigning in linear light is a step whose undo puts the curves back
    h.assign_profile(Some(&Profile::linear_srgb())).unwrap();
    assert!(flat(h.document()) != lin);
    h.undo().unwrap();
    assert_eq!(flat(h.document()), lin);
}

#[test]
fn scripts_record_and_play_linear_light() {
    let start = random_doc(8, 60, 40, Depth::U16, 3);
    let mut h = History::new(start.clone(), HistoryLimits::default());
    h.record();
    h.set_linear_light(true).unwrap();
    h.apply(Command::AssignProfile(Some(Profile::display_p3()))).unwrap();
    h.set_linear_light(false).unwrap();
    h.undo().unwrap();
    let text = h.take_script().unwrap().to_text().unwrap();
    let squeezed: String = text.chars().filter(|c| !c.is_whitespace()).collect();
    assert!(squeezed.contains(r#"{"linear_light":{"on":true}}"#), "{text}");
    assert!(squeezed.contains(r#"{"linear_light":{"on":false}}"#), "{text}");
    let back = Script::from_text(&text, &Default::default()).unwrap();
    let mut d = start.clone();
    back.play_document(&mut d, &PlayOptions::default()).unwrap();
    assert!(d == *h.document() && d.linear_light());
    assert_eq!(back.to_text().unwrap(), text);
    // "on" is required
    let bad = text.replace(r#""on": true"#, r#""of": true"#);
    let e = Script::from_text(&bad, &Default::default()).unwrap_err().to_string();
    assert!(e.contains("\"on\""), "{e}");
}

#[test]
fn bkimage_is_version_3_only_in_linear_light() {
    let mut d = half_white();
    let file = d.to_bkimage(&Default::default()).unwrap();
    assert_eq!(version(&file), 1);
    assert!(!String::from_utf8_lossy(&file).contains("linear_light"));
    d.set_linear_light(true);
    let file = d.to_bkimage(&Default::default()).unwrap();
    assert_eq!(version(&file), 3);
    let back = doc::load(&file, &Default::default()).unwrap();
    assert_eq!(back.format, DocFormat::BkImage);
    assert!(back.warnings.is_empty());
    assert!(back.document.linear_light() && back.document == d);
    assert_eq!(flat(&back.document), flat(&d));
    // off again: version 1 again
    d.set_linear_light(false);
    assert_eq!(version(&d.to_bkimage(&Default::default()).unwrap()), 1);
}

#[test]
fn linear_light_in_an_older_version_is_refused() {
    let mut d = half_white();
    d.set_linear_light(true);
    let file = d.to_bkimage(&Default::default()).unwrap();
    // the manifest's version 3 changed to 2 (same length), the CRC fixed
    let key = b"\"version\": 3";
    let at = file.windows(key.len()).position(|w| w == key).expect("the manifest's version") + 11;
    let mut f = file.clone();
    f[at] = b'2';
    fix_crc(&mut f, at);
    let e = doc::load(&f, &Default::default()).unwrap_err();
    assert!(e.message.contains("linear light in a version 1 or 2 file"), "{}", e.message);
}

/// Fixes the CRC of the chunk holding byte `at`.
fn fix_crc(f: &mut [u8], at: usize) {
    let mut p = 8;
    loop {
        let len = u32::from_le_bytes([f[p + 8], f[p + 9], f[p + 10], f[p + 11]]) as usize;
        let end = p + 12 + len;
        if at < end {
            let crc = brightkiln::compress::crc32_update(0, &f[p..end]);
            f[end..end + 4].copy_from_slice(&crc.to_le_bytes());
            return;
        }
        p = end + 4;
    }
}

#[test]
fn a_profile_brightkiln_cannot_apply_reads_with_srgbs_curve() {
    let mut d = half_white();
    d.set_linear_light(true);
    let srgb = flat(&d);
    let mut m = d.meta().clone();
    // a CMYK output profile's header: recognised, not applied
    let mut icc = Profile::srgb().icc().to_vec();
    icc[12..16].copy_from_slice(b"prtr");
    icc[16..20].copy_from_slice(b"CMYK");
    m.icc = Some(IccProfile { name: "press".into(), data: icc });
    d.set_meta(m);
    assert!(d.profile().is_err());
    assert_eq!(flat(&d), srgb);
    let back = doc::load(&d.to_bkimage(&Default::default()).unwrap(), &Default::default()).unwrap();
    assert!(back.warnings.iter().any(|w| w.message.contains("sRGB's curve")), "{:?}", back.warnings);
    assert_eq!(flat(&back.document), srgb);
}

#[test]
fn openraster_and_psd_warn_that_linear_light_is_not_kept() {
    let mut d = half_white();
    let ora = d.to_ora(&Default::default()).unwrap();
    assert!(!ora.warnings.iter().any(|w| w.message.contains("linear light")));
    let psd = d.to_psd(&Default::default()).unwrap();
    assert!(!psd.warnings.iter().any(|w| w.message.contains("linear light")));
    d.set_linear_light(true);
    let ora = d.to_ora(&Default::default()).unwrap();
    assert!(ora.warnings[0].message.contains("linear light: not kept"), "{:?}", ora.warnings);
    let psd = d.to_psd(&Default::default()).unwrap();
    assert!(psd.warnings[0].message.contains("linear light: not kept"), "{:?}", psd.warnings);
    // read back: stored values again (the files hold no such setting)
    let back = doc::load(&ora.data, &Default::default()).unwrap();
    assert!(!back.document.linear_light());
}

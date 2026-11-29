//! Session scripts (`imaging::doc::Script`, 0.34 2a2): random sessions on random documents recorded and played back
//! give the same document (and the same steps), through the text, the binary form and pixel files, whatever the
//! thread count; strokes are joined; hostile and damaged scripts fail cleanly, with where they are.

#[path = "support/doc_fix.rs"]
mod doc_fix;

use brightkiln::data::Document as DataDoc;
use brightkiln::imaging::batch::LoadOptions;
use brightkiln::imaging::doc::{
    Command, Content, Document, History, HistoryLimits, Layer, LayerMask, PlayOptions, Script, ScriptSaveOptions,
};
use brightkiln::imaging::{Depth, Limits, OpenOptions, PixelFormat, Raster};
use brightkiln::Rect;
use doc_fix::{command, picture, random_doc, Lcg};
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::sync::Arc;

struct Tmp(PathBuf);

impl Tmp {
    fn new(tag: &str) -> Tmp {
        static N: AtomicUsize = AtomicUsize::new(0);
        let n = N.fetch_add(1, Ordering::Relaxed);
        let p = std::env::temp_dir().join(format!("bk_doc_script_{tag}_{}_{n}", std::process::id()));
        let _ = std::fs::remove_dir_all(&p);
        std::fs::create_dir_all(&p).unwrap();
        Tmp(p)
    }
}

impl Drop for Tmp {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

fn threads(n: usize) -> LoadOptions {
    LoadOptions { open: OpenOptions { threads: n, ..Default::default() }, ..Default::default() }
}

/// A random session on a history that records: commands, steps, strokes, merges, cancels, undos and redos.
fn session(h: &mut History, rng: &mut Lcg, n: usize) {
    for k in 0..n {
        match rng.below(9) {
            0 => {
                h.begin(&format!("step {k}"));
                for _ in 0..1 + rng.below(3) {
                    let c = command(rng, h.document());
                    let _ = h.apply(c);
                }
                h.end().unwrap();
            }
            1 => {
                h.begin("cancelled");
                let c = command(rng, h.document());
                let _ = h.apply(c);
                h.cancel().unwrap();
            }
            2 => {
                if let Some(&id) = h.document().ids().first() {
                    h.begin_merging("opacity", "slider");
                    let _ = h.edit(id, |l| l.opacity = rng.below(101) as f32 / 100.0);
                    h.end().unwrap();
                }
            }
            3 => {
                // a stroke through edit_pixels and through write commands, in one step
                let ids = h.document().ids();
                let px: Vec<_> = ids
                    .into_iter()
                    .filter(|&i| {
                        matches!(
                            h.document().layer(i).unwrap().content,
                            brightkiln::imaging::doc::Content::Pixels { .. }
                        )
                    })
                    .collect();
                if let Some(&id) = px.first() {
                    let b = match &h.document().layer(id).unwrap().content {
                        brightkiln::imaging::doc::Content::Pixels { raster, .. } => raster.bounds(),
                        _ => unreachable!(),
                    };
                    h.begin("stroke");
                    for d in 0..1 + rng.below(8) {
                        let (x, y) = (rng.below(b.w as u32) as i32, rng.below(b.h as u32) as i32);
                        let r = Rect { x, y, w: 1, h: 1 };
                        if d % 2 == 0 {
                            let v = rng.unit();
                            let _ = h.edit_pixels(id, r, |p| {
                                p.set_pixel(x as u32, y as u32, [v, 0.5, 0.25, 1.0]);
                                Ok(())
                            });
                        } else {
                            let p = picture(rng, 1, 1, h.document().depth(), false);
                            let _ = h.apply(Command::WritePixels { id, x, y, pixels: p });
                        }
                    }
                    h.end().unwrap();
                }
            }
            4 => {
                let _ = h.undo();
            }
            5 => {
                let _ = h.redo();
            }
            _ => {
                let c = command(rng, h.document());
                let _ = h.apply(c);
            }
        }
    }
}

fn names(h: &History) -> Vec<String> {
    h.steps().into_iter().map(|s| s.name).collect()
}

#[test]
fn recorded_sessions_play_back_to_the_same_document() {
    for seed in 0..16u64 {
        let depth = if seed % 3 == 2 { Depth::U16 } else { Depth::U8 };
        let start = random_doc(seed, 120, 90, depth, 4);
        let mut h = History::new(start.clone(), HistoryLimits { max_bytes: u64::MAX, max_steps: 1000 });
        h.record();
        let mut rng = Lcg(seed * 13 + 5);
        session(&mut h, &mut rng, 20);
        let script = h.take_script().unwrap();
        assert!(!h.recording());
        let text = script.to_text().unwrap();
        for t in [1, 3] {
            let back = Script::from_text(&text, &threads(t)).unwrap();
            let mut doc = start.clone();
            back.play_document(&mut doc, &PlayOptions::default()).unwrap();
            assert!(doc == *h.document(), "seed {seed}, {t} threads: another document");
            // into a history: the same steps, and they undo to the start
            let mut p = History::new(start.clone(), HistoryLimits { max_bytes: u64::MAX, max_steps: 1000 });
            back.play(&mut p, &PlayOptions::default()).unwrap();
            assert_eq!(names(&p), names(&h), "seed {seed}");
            assert_eq!((p.undo_count(), p.redo_count()), (h.undo_count(), h.redo_count()));
            while p.undo().unwrap() {}
            assert!(*p.document() == start, "seed {seed}: the played steps do not undo to the start");
            // written again, the same text
            assert_eq!(back.to_text().unwrap(), text, "seed {seed}");
        }
        // the binary form
        let data = script.to_data().unwrap();
        let bin = data.to_binary(data.root(), &Default::default()).unwrap();
        let tree = DataDoc::read_binary(&bin, &Default::default()).unwrap();
        let back = Script::from_data(&tree, tree.root(), &Default::default()).unwrap();
        let mut doc = start.clone();
        back.play_document(&mut doc, &Default::default()).unwrap();
        assert!(doc == *h.document(), "seed {seed}: the binary form plays another document");
    }
}

#[test]
fn pixels_can_be_files_beside_the_script() {
    let tmp = Tmp::new("files");
    let start = random_doc(3, 100, 80, Depth::U8, 3);
    let mut h = History::new(start.clone(), Default::default());
    h.record();
    session(&mut h, &mut Lcg(77), 12);
    let s = h.take_script().unwrap();
    let path = tmp.0.join("session.json");
    s.save(&path, &ScriptSaveOptions { files: true }).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(!text.contains("\"png\""), "every picture is a file");
    assert!(text.contains("\"file\": \"pixels/0001.png\""));
    assert!(tmp.0.join("pixels/0001.png").exists());
    let back = Script::load(&path, &Default::default()).unwrap();
    let mut doc = start.clone();
    back.play_document(&mut doc, &Default::default()).unwrap();
    assert!(doc == *h.document());
    s.save(tmp.0.join("inline.json"), &Default::default()).unwrap();
    assert_eq!(std::fs::read_to_string(tmp.0.join("inline.json")).unwrap(), s.to_text().unwrap());
}

#[test]
fn a_stroke_is_one_write() {
    let start = Document::new(600, 300, Depth::U8).unwrap();
    let mut h = History::new(start.clone(), Default::default());
    let id = h.push(Layer::pixels("p", Raster::new(600, 300, PixelFormat::RGBA8).unwrap())).unwrap();
    h.record();
    h.begin("stroke");
    for k in 0..40 {
        let r = Rect { x: 100 + k, y: 50 + k / 2, w: 3, h: 3 };
        h.edit_pixels(id, r, |p| p.write_rect(r, PixelFormat::RGBA8, &[255; 36], 12)).unwrap();
    }
    h.end().unwrap();
    let text = h.take_script().unwrap().to_text().unwrap();
    assert_eq!(text.matches("write_pixels").count(), 1, "{text}");
    assert!(text.contains("\"x\": 100,\n") && text.contains("\"y\": 50,\n"), "{text}");
}

fn script_of(entries: &str) -> String {
    format!(
        r#"{{"format": "brightkiln_session", "version": 1, "canvas": {{"width": 8, "height": 8, "depth": 8}},
"entries": [{entries}]}}"#
    )
}

fn err(text: &str) -> String {
    match Script::from_text(text, &Default::default()) {
        Err(e) => e.to_string(),
        Ok(s) => {
            let mut d = Document::new(8, 8, Depth::U8).unwrap();
            s.play_document(&mut d, &Default::default()).unwrap_err().to_string()
        }
    }
}

#[test]
fn errors_say_where_they_are() {
    let e = err(&script_of(r#""undo""#));
    assert_eq!(e, "line 2, column 13: entries[0]: undo: there is no step to undo");
    let e = err(&script_of(r#"{"step": {"name": "x", "commands": [{"remove": {"id": 9}}]}}"#));
    assert_eq!(e, "line 2, column 49: entries[0].step.commands[0]: remove layer: the document has no layer 9");
    let e = err(&script_of(r#"{"step": {"name": "x", "commands": [{"remove": {"id": 0}}]}}"#));
    assert!(e.contains("entries[0].step.commands[0].remove.id: a layer id is at least 1"), "{e}");
    let e = err(&script_of(r#"{"step": {"name": "x", "commands": [{"paint": {}}]}}"#));
    assert!(e.contains("unknown command \"paint\""), "{e}");
    let e = err(&script_of(r#"{"step": {"name": "x", "commands": [{"pixels": {"id": 1, "data": {"png": "@@"}}}]}}"#));
    assert!(e.contains("commands[0].pixels.data.png"), "{e}");
    let e = err(&script_of(r#"{"step": {"name": "x", "commands": [{"pixels": {"id": 1, "data": {"png": "AAAA"}}}]}}"#));
    assert!(e.contains("the PNG data"), "{e}");
    let e = err(&script_of(r#""redo", "jump""#));
    assert!(e.contains("entries[1]: unknown entry \"jump\""), "{e}");
    let e = err(r#"{"format": "brightkiln_session", "version": 2}"#);
    assert!(e.contains("unknown brightkiln_session version 2"), "{e}");
    let e = err(r#"{"format": "brightkiln_session", "version": 1, "canvas": {"width": 0, "height": 8, "depth": 8}}"#);
    assert!(e.contains("canvas: a canvas has at least one pixel"), "{e}");
    let e = err(r#"{"format": "brightkiln_session", "version": 1, "canvas": {"width": 8, "height": 8, "depth": 12}}"#);
    assert!(e.contains("a depth is 8 or 16"), "{e}");
    // another canvas
    let s = Script::from_text(&script_of(""), &Default::default()).unwrap();
    let mut d = Document::new(9, 8, Depth::U8).unwrap();
    let e = s.play_document(&mut d, &Default::default()).unwrap_err().to_string();
    assert!(e.contains("canvas: the script was recorded on a 8 x 8 canvas at 8 bits"), "{e}");
    assert_eq!(s.canvas(), (8, 8, Depth::U8));
    assert!(s.is_empty() && s.new_document().unwrap().width() == 8);
}

#[test]
fn a_failing_script_changes_nothing() {
    let start = random_doc(5, 64, 48, Depth::U8, 3);
    let mut h = History::new(start.clone(), Default::default());
    let id = h.push(Layer::group("kept")).unwrap();
    let before = h.document().clone();
    let id_text = id.get();
    let text =
        script_of(&format!(r#"{{"step": {{"name": "a", "commands": [{{"remove": {{"id": {id_text}}}}}]}}}}, "redo""#))
            .replace("\"width\": 8, \"height\": 8", "\"width\": 64, \"height\": 48");
    let s = Script::from_text(&text, &Default::default()).unwrap();
    assert!(s.play(&mut h, &Default::default()).is_err());
    assert!(*h.document() == before);
    assert_eq!(h.undo_count(), 1);
    // cancelled
    let cancel = Arc::new(AtomicBool::new(true));
    let e = s.play(&mut h, &PlayOptions { cancel: Some(cancel) }).unwrap_err();
    assert!(e.to_string().contains("entries[0]: cancelled"), "{e}");
    // with a step open
    h.begin("open");
    assert!(s.play(&mut h, &Default::default()).is_err());
    h.end().unwrap();
}

#[test]
fn hostile_scripts_fail_cleanly() {
    let start = random_doc(8, 40, 30, Depth::U8, 3);
    let mut h = History::new(start.clone(), Default::default());
    h.record();
    session(&mut h, &mut Lcg(2), 10);
    let text = h.take_script().unwrap().to_text().unwrap();
    let b = text.as_bytes();
    let step = (b.len() / 300).max(1);
    for cut in (0..b.len()).step_by(step) {
        if b[cut..].iter().all(|c| c.is_ascii_whitespace()) {
            continue; // only the closing newline cut away: still the whole script
        }
        let t = String::from_utf8_lossy(&b[..cut]);
        assert!(Script::from_text(&t, &Default::default()).is_err(), "cut at {cut} was read");
    }
    let mut rng = Lcg(9);
    for _ in 0..300 {
        let mut x = b.to_vec();
        let i = rng.below(x.len() as u32) as usize;
        x[i] = b"0123456789{}[]\",:aez-. "[rng.below(23) as usize];
        let t = String::from_utf8_lossy(&x);
        if let Ok(s) = Script::from_text(&t, &Default::default()) {
            let mut d = start.clone();
            let _ = s.play_document(&mut d, &Default::default());
        }
    }
    // a picture over the limits
    let big = {
        let r = Raster::new(300, 300, PixelFormat::RGBA8).unwrap();
        let s = brightkiln::imaging::encode(
            &r,
            &Default::default(),
            &brightkiln::imaging::EncodeOptions::Png(Default::default()),
        )
        .unwrap();
        brightkiln::data::base64_encode(&s)
    };
    let t = script_of(&format!(
        r#"{{"step": {{"name": "x", "commands": [{{"pixels": {{"id": 1, "data": {{"png": "{big}"}}}}}}]}}}}"#
    ));
    let o = LoadOptions {
        open: OpenOptions { limits: Limits { max_pixels: 1000, ..Default::default() }, ..Default::default() },
        ..Default::default()
    };
    let e = Script::from_text(&t, &o).unwrap_err().to_string();
    assert!(e.contains("the PNG data"), "{e}");
    // deep groups are refused by the document, not by a stack overflow
    let mut layer = String::from(r#"{"group": {}}"#);
    for _ in 0..70 {
        layer = format!(r#"{{"group": {{"layers": [{layer}]}}}}"#);
    }
    let t = script_of(&format!(
        r#"{{"step": {{"name": "x", "commands": [{{"insert": {{"index": 0, "layer": {layer}, "ids": [1]}}}}]}}}}"#
    ));
    assert!(err(&t).contains("nest"), "{}", err(&t));
    // a mask on a layer and its values written, then a missing mask written
    let mut h = History::new(Document::new(8, 8, Depth::U8).unwrap(), Default::default());
    h.record();
    let id = h.push(Layer::pixels("p", Raster::new(4, 4, PixelFormat::RGBA8).unwrap())).unwrap();
    let m = Raster::new(4, 4, PixelFormat::GREY8).unwrap();
    h.edit(id, |l| l.mask = Some(LayerMask::new(m, 0, 0))).unwrap();
    h.edit_mask(id, Rect { x: 1, y: 1, w: 1, h: 1 }, |r| {
        r.set_pixel(1, 1, [1.0; 4]);
        Ok(())
    })
    .unwrap();
    let text = h.take_script().unwrap().to_text().unwrap();
    assert!(text.contains("write_mask"), "{text}");
    let s = Script::from_text(&text, &Default::default()).unwrap();
    let mut d = Document::new(8, 8, Depth::U8).unwrap();
    s.play_document(&mut d, &Default::default()).unwrap();
    assert!(d == *h.document());
}

#[test]
fn replaced_layers_keep_their_ids_when_played_from_text() {
    // a replace keeps the ids of the layers it held (a group edited through History::edit); read back from text,
    // the script plays them the same (a fix in 2d3: text gave them new ids, a script played from memory kept them)
    let mut d = Document::new(8, 8, Depth::U8).unwrap();
    let px = Raster::new(2, 2, PixelFormat::RGBA8).unwrap();
    let mut g = Layer::group("g");
    g.content = Content::Group { children: vec![Layer::pixels("a", px.clone())], pass_through: false };
    let gid = d.push(g).unwrap();
    d.push(Layer::group("gone")).unwrap();
    let last = d.ids()[2];
    d.remove(last).unwrap();
    let mut h = History::new(d.clone(), Default::default());
    h.record();
    h.edit(gid, |l| {
        if let Content::Group { children, .. } = &mut l.content {
            children.push(Layer::pixels("b", px.clone()));
        }
    })
    .unwrap();
    let text = h.take_script().unwrap().to_text().unwrap();
    assert!(text.contains("\"replace\""), "{text}");
    let mut e = d.clone();
    Script::from_text(&text, &Default::default()).unwrap().play_document(&mut e, &Default::default()).unwrap();
    assert_eq!(e.ids(), h.document().ids());
    assert!(e == *h.document());
}

#[test]
fn a_script_played_while_recording_is_recorded() {
    for seed in 0..6u64 {
        let start = random_doc(seed, 60, 40, Depth::U8, 3);
        let mut a = History::new(start.clone(), Default::default());
        a.record();
        session(&mut a, &mut Lcg(31 + seed), 8);
        let inner = a.take_script().unwrap();
        // a recording that skips an id (a cancelled step), plays the script, and goes on
        let mut h = History::new(start.clone(), Default::default());
        h.record();
        h.begin("gone");
        h.push(Layer::group("gone")).unwrap();
        h.cancel().unwrap();
        inner.play(&mut h, &Default::default()).unwrap();
        session(&mut h, &mut Lcg(40 + seed), 6);
        let outer = h.take_script().unwrap();
        let text = outer.to_text().unwrap();
        let mut d = start.clone();
        Script::from_text(&text, &Default::default()).unwrap().play_document(&mut d, &Default::default()).unwrap();
        assert!(d == *h.document(), "seed {seed}");
    }
}

#[test]
fn scripts_hold_layers_without_pixels() {
    // 0.34 2c1 fix: a raster of no pixels could not be written (PNG needs one); it is now {"empty": [w, h]}
    let start = Document::new(8, 8, Depth::U8).unwrap();
    let mut h = History::new(start.clone(), Default::default());
    h.record();
    let id = h.push(Layer::pixels_at("empty", Raster::new(0, 3, PixelFormat::RGBA8).unwrap(), 2, 2)).unwrap();
    h.apply(Command::SetPixels { id, raster: Raster::new(5, 0, PixelFormat::RGBA8).unwrap() }).unwrap();
    let s = h.take_script().unwrap();
    let text = s.to_text().unwrap();
    assert!(text.contains("\"empty\": [\n") || text.contains("\"empty\": ["), "{text}");
    let back = Script::from_text(&text, &Default::default()).unwrap();
    let mut doc = start.clone();
    back.play_document(&mut doc, &Default::default()).unwrap();
    assert_eq!(doc, *h.document());
    let dir = std::env::temp_dir().join(format!("bk_empty_script_{}", std::process::id()));
    std::fs::create_dir_all(&dir).unwrap();
    s.save(dir.join("s.json"), &ScriptSaveOptions { files: true }).unwrap();
    let mut doc = start.clone();
    Script::load(dir.join("s.json"), &Default::default())
        .unwrap()
        .play_document(&mut doc, &Default::default())
        .unwrap();
    assert_eq!(doc, *h.document());
    std::fs::remove_dir_all(&dir).unwrap();
    // a picture that says it is empty must be
    let at = text.find("\"empty\": ").unwrap();
    let end = at + text[at..].find(']').unwrap() + 1;
    for bad in ["\"empty\": [2, 2]", "\"empty\": [0]", "\"empty\": [0, 1], \"png\": \"\""] {
        let t = format!("{}{bad}{}", &text[..at], &text[end..]);
        assert!(Script::from_text(&t, &Default::default()).is_err(), "{bad}");
    }
}

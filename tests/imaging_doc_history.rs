//! Commands and history (`imaging::doc::History`, 0.34 2a1): random edit sequences on random documents undone all
//! the way give the original document and redone give the final one, with the canvas tiles that change marked;
//! steps, merging, cancelling and the limits.

#[path = "support/doc_fix.rs"]
mod doc_fix;

use brightkiln::imaging::composite::BlendMode;
use brightkiln::imaging::doc::{Command, Document, History, HistoryLimits, Layer, LayerSettings, Renderer};
use brightkiln::imaging::{Depth, PixelFormat, Raster};
use brightkiln::Rect;
use doc_fix::{command, layer, picture, random_doc, Lcg};

const TILE: i32 = 256;

/// Checks the tiles whose pixels differ between `a` and `b` (two flattenings) are among `marked`.
fn covered(a: &Raster, b: &Raster, marked: &[Rect], what: &str) {
    let fmt = a.format();
    let bpp = fmt.bytes_per_pixel();
    for ty in 0..(a.height() as i32 + TILE - 1) / TILE {
        for tx in 0..(a.width() as i32 + TILE - 1) / TILE {
            let r = Rect {
                x: tx * TILE,
                y: ty * TILE,
                w: (a.width() as i32 - tx * TILE).min(TILE),
                h: (a.height() as i32 - ty * TILE).min(TILE),
            };
            let n = r.w as usize * r.h as usize * bpp;
            let (mut x, mut y) = (vec![0; n], vec![0; n]);
            a.read_rect(r, fmt, &mut x, r.w as usize * bpp).unwrap();
            b.read_rect(r, fmt, &mut y, r.w as usize * bpp).unwrap();
            if x != y {
                assert!(marked.contains(&r), "{what}: tile {tx},{ty} changed but is not marked");
            }
        }
    }
}

/// Undoes (or redoes) one step, checking the marks and a renderer that keeps its tiles.
fn step_back(h: &mut History, view: &mut Renderer, redo: bool, what: &str) {
    let before = h.document().flatten(&Default::default()).unwrap();
    let s = h.document().stamp();
    let done = if redo { h.redo() } else { h.undo() };
    assert!(done.unwrap(), "{what}");
    let d = h.document();
    let after = d.flatten(&Default::default()).unwrap();
    if after.format() == before.format() && after.bounds() == before.bounds() {
        covered(&before, &after, &d.changed_since(s), what);
    } else if after.bounds() != before.bounds() {
        // a new canvas size marks every tile
        let tiles = (d.width().div_ceil(TILE as u32) * d.height().div_ceil(TILE as u32)) as usize;
        assert_eq!(d.changed_since(s).len(), tiles, "{what}: a new canvas size marks every tile");
    }
    let seen = view.render(d, d.bounds(), &Default::default()).unwrap();
    assert!(seen == after, "{what}: the renderer's tiles differ from the flattened document");
}

#[test]
fn random_edits_undo_to_the_start_and_redo_to_the_end() {
    for seed in 0..12u64 {
        let depth = if seed % 3 == 2 { Depth::U16 } else { Depth::U8 };
        let start = random_doc(seed, 300, 140, depth, 4);
        let mut h = History::new(start.clone(), HistoryLimits { max_bytes: u64::MAX, max_steps: 1000 });
        let mut rng = Lcg(seed * 7 + 1);
        let mut states = vec![start.clone()];
        let mut view = Renderer::new();
        for k in 0..24 {
            let n0 = h.undo_count();
            let kind = rng.below(6);
            match kind {
                0 => {
                    // several commands in one step (some may fail: they change nothing)
                    h.begin(&format!("step {k}"));
                    for _ in 0..1 + rng.below(4) {
                        let c = command(&mut rng, h.document());
                        let _ = h.apply(c);
                    }
                    h.end().unwrap();
                }
                1 => {
                    // a step that is cancelled leaves the document as it was
                    let before = h.document().clone();
                    h.begin("cancelled");
                    for _ in 0..1 + rng.below(3) {
                        let c = command(&mut rng, h.document());
                        let _ = h.apply(c);
                    }
                    h.cancel().unwrap();
                    assert!(*h.document() == before, "seed {seed}: a cancelled step changed the document");
                }
                2 => {
                    // a slider: steps with the same merge key continue the newest one
                    let ids = h.document().ids();
                    if let Some(&id) = ids.first() {
                        h.begin_merging("opacity", "slider");
                        let _ = h.edit(id, |l| l.opacity = rng.below(101) as f32 / 100.0);
                        h.end().unwrap();
                    }
                }
                _ => {
                    let c = command(&mut rng, h.document());
                    let _ = h.apply(c);
                }
            }
            let n = h.undo_count();
            if n > n0 {
                states.push(h.document().clone());
            } else if *h.document() != *states.last().unwrap() {
                // a merged step continued: the newest state changes
                assert_eq!(n, n0, "seed {seed}");
                *states.last_mut().unwrap() = h.document().clone();
            }
            assert_eq!(n + 1, states.len(), "seed {seed} step {k}");
        }
        let end = h.document().clone();
        view.render(h.document(), h.document().bounds(), &Default::default()).unwrap();
        for i in (0..h.undo_count()).rev() {
            step_back(&mut h, &mut view, false, &format!("seed {seed}, undo to {i}"));
            assert!(*h.document() == states[i], "seed {seed}: undo to {i} gave another document");
        }
        assert!(!h.undo().unwrap());
        assert!(*h.document() == start, "seed {seed}: undone all the way is not the original");
        for (i, s) in states.iter().enumerate().skip(1) {
            step_back(&mut h, &mut view, true, &format!("seed {seed}, redo to {i}"));
            assert!(h.document() == s, "seed {seed}: redo to {i} gave another document");
        }
        assert!(*h.document() == end, "seed {seed}: redone all the way is not the final document");
    }
}

fn red(w: u32, h: u32) -> Raster {
    Raster::from_bytes(w, h, PixelFormat::RGBA8, &[200, 0, 0, 255].repeat((w * h) as usize)).unwrap()
}

#[test]
fn steps_have_names_and_the_oldest_go_first() {
    let doc = Document::new(8, 8, Depth::U8).unwrap();
    let mut h = History::new(doc, HistoryLimits { max_bytes: u64::MAX, max_steps: 3 });
    let id = h.push(Layer::pixels("a", red(4, 4))).unwrap();
    for k in 0..4 {
        h.begin(&format!("s{k}"));
        h.edit(id, |l| l.opacity = k as f32 / 10.0).unwrap();
        h.begin("inner"); // nested: joins the outer step
        h.edit(id, |l| l.name = format!("n{k}")).unwrap();
        h.end().unwrap();
        h.end().unwrap();
    }
    let names: Vec<String> = h.steps().into_iter().map(|s| s.name).collect();
    assert_eq!(names, ["s1", "s2", "s3"]);
    assert!(h.undo().unwrap());
    assert_eq!((h.undo_name(), h.redo_name()), (Some("s2"), Some("s3")));
    let names: Vec<String> = h.steps().into_iter().map(|s| s.name).collect();
    assert_eq!(names, ["s1", "s2", "s3"]);
    assert_eq!((h.undo_count(), h.redo_count()), (2, 1));
    // a new change drops what was left to redo
    h.edit(id, |l| l.visible = false).unwrap();
    assert!(!h.can_redo());
    assert_eq!(h.undo_name(), Some("edit layer"));
    assert!(h.end().is_err() && h.cancel().is_err());
}

#[test]
fn changes_that_change_nothing_make_no_step() {
    let doc = Document::new(8, 8, Depth::U8).unwrap();
    let mut h = History::new(doc, Default::default());
    let id = h.push(Layer::pixels("a", red(4, 4))).unwrap();
    assert_eq!(h.undo_count(), 1);
    h.edit(id, |l| l.opacity = 1.0).unwrap();
    h.apply(Command::SetPixels { id, raster: red(4, 4) }).unwrap();
    let s = LayerSettings::of(h.document().layer(id).unwrap());
    h.apply(Command::SetSettings { id, settings: s }).unwrap();
    h.move_layer(id, None, 0).unwrap();
    h.begin("nothing");
    h.end().unwrap();
    assert_eq!(h.undo_count(), 1);
}

#[test]
fn undo_ends_an_open_step_first() {
    let doc = Document::new(8, 8, Depth::U8).unwrap();
    let mut h = History::new(doc.clone(), Default::default());
    h.begin("two layers");
    h.push(Layer::pixels("a", red(4, 4))).unwrap();
    h.push(Layer::group("g")).unwrap();
    assert_eq!(h.undo_name(), Some("two layers"));
    assert!(h.undo().unwrap());
    assert!(!h.in_step());
    assert!(*h.document() == doc);
    assert_eq!(h.redo_name(), Some("two layers"));
}

#[test]
fn a_failing_command_changes_nothing() {
    let doc = Document::new(8, 8, Depth::U8).unwrap();
    let mut h = History::new(doc, Default::default());
    let id = h.push(Layer::pixels("a", red(4, 4))).unwrap();
    let before = h.document().clone();
    let bad = vec![
        Command::SetOffset { id, x: 3, y: 3 },
        Command::WritePixels { id, x: 2, y: 2, pixels: red(3, 3) }, // past the raster's edge
    ];
    assert!(h.apply_all("two", bad).is_err());
    assert!(*h.document() == before);
    assert_eq!(h.undo_count(), 1);
    let g = h.push(Layer::group("g")).unwrap();
    assert!(h.apply(Command::SetOffset { id: g, x: 1, y: 1 }).is_err());
    assert!(h.edit(id, |l| l.opacity = 2.0).is_err());
    assert_eq!(h.undo_count(), 2);
}

#[test]
fn painting_marks_and_keeps_only_what_it_touched() {
    let mut rng = Lcg(3);
    let mut doc = Document::new(1000, 600, Depth::U8).unwrap();
    let id = doc.push(Layer::pixels("big", picture(&mut rng, 1000, 600, Depth::U8, false))).unwrap();
    let mut h = History::new(doc, Default::default());
    h.begin("stroke");
    for k in 0..24 {
        let r = Rect { x: 300 + k * 3, y: 300, w: 5, h: 5 };
        h.edit_pixels(id, r, |px| {
            px.set_pixel(r.x as u32, r.y as u32, [1.0, 1.0, 1.0, 1.0]);
            Ok(())
        })
        .unwrap();
    }
    h.end().unwrap();
    // the stroke stays inside two tiles (256 to 512 across, 256 to 512 down... and one more to the right)
    assert!(h.bytes() <= 2 * 256 * 256 * 4 + 64, "{}", h.bytes());
    let s = h.document().stamp();
    h.undo().unwrap();
    assert_eq!(h.document().changed_since(s).len(), 1);
    // a whole-layer edit through `edit` becomes a write of the tiles that changed
    let mut p = match &h.document().layer(id).unwrap().content {
        brightkiln::imaging::doc::Content::Pixels { raster, .. } => raster.clone(),
        _ => unreachable!(),
    };
    p.set_pixel(10, 10, [0.0; 4]);
    h.edit(id, |l| {
        if let brightkiln::imaging::doc::Content::Pixels { raster, .. } = &mut l.content {
            *raster = p;
        }
    })
    .unwrap();
    assert!(h.bytes() <= 256 * 256 * 4 + 64);
}

#[test]
fn the_byte_limit_drops_old_steps_and_too_big_ones() {
    let mut rng = Lcg(4);
    let doc = Document::new(512, 512, Depth::U8).unwrap();
    let mut h = History::new(doc, HistoryLimits { max_bytes: 600_000, max_steps: 100 });
    let mut ids = Vec::new();
    for _ in 0..4 {
        ids.push(h.push(Layer::pixels("l", picture(&mut rng, 256, 256, Depth::U8, false))).unwrap());
    }
    for &id in &ids {
        h.remove(id).unwrap(); // each keeps 256 KiB
        assert!(h.bytes() <= 600_000);
    }
    assert_eq!(h.steps().iter().filter(|s| s.name == "remove layer").count(), 2);
    assert_eq!(h.undo_count(), 2);
    h.set_limits(HistoryLimits { max_bytes: 100_000, max_steps: 100 });
    assert_eq!((h.undo_count(), h.oversize()), (0, 1));
    assert_eq!(h.limits().max_bytes, 100_000);
}

#[test]
fn document_changes_mark_every_tile_they_change() {
    // the document's own marks, which undo and redo rely on (clipping a layer once left its base unmarked)
    for seed in 0..160u64 {
        let mut d = random_doc(seed, 300, 140, Depth::U8, 5);
        let mut rng = Lcg(seed);
        let ids = d.ids();
        let id = ids[rng.below(ids.len() as u32) as usize];
        let (parent, index) = d.location(id).unwrap();
        let a = d.flatten(&Default::default()).unwrap();
        let s = d.stamp();
        match rng.below(7) {
            0 => d.edit(id, |l| l.clip = !l.clip).unwrap(),
            1 => d.edit(id, |l| l.visible = !l.visible).unwrap(),
            2 => d.edit(id, |l| l.blend = BlendMode::ColorBurn).unwrap(),
            3 => d.edit(id, |l| l.opacity = 0.3).unwrap(),
            4 => drop(d.remove(id).unwrap()),
            5 => drop(d.move_layer(id, None, rng.below(3) as usize)),
            _ => drop(d.insert(parent, index, layer(&mut rng, 300, 140, Depth::U8, 1))),
        }
        let b = d.flatten(&Default::default()).unwrap();
        covered(&a, &b, &d.changed_since(s), &format!("seed {seed}"));
    }
}

#[test]
fn a_cancelled_step_keeps_what_was_left_to_redo() {
    let doc = Document::new(8, 8, Depth::U8).unwrap();
    let mut h = History::new(doc, Default::default());
    let id = h.push(Layer::pixels("a", red(4, 4))).unwrap();
    h.edit(id, |l| l.opacity = 0.5).unwrap();
    h.undo().unwrap();
    h.begin("tried");
    h.edit(id, |l| l.visible = false).unwrap();
    assert!(!h.can_redo());
    h.cancel().unwrap();
    assert_eq!(h.redo_name(), Some("edit layer"));
    assert!(h.redo().unwrap());
    assert_eq!(h.document().layer(id).unwrap().opacity, 0.5);
    // a step that ends drops it, as any change does
    h.undo().unwrap();
    h.begin("done");
    h.edit(id, |l| l.visible = false).unwrap();
    h.end().unwrap();
    assert!(!h.can_redo());
}

#[test]
fn replacing_keeps_only_ids_the_document_gave() {
    let doc = Document::new(8, 8, Depth::U8).unwrap();
    let mut h = History::new(doc, Default::default());
    let g = h.push(Layer::group("g")).unwrap();
    let mut new = Layer::group("g");
    let mut c = Layer::pixels("c", red(2, 2));
    // an id the document has not given yet is not kept (a later layer would get it too)
    c = {
        let mut d = Document::new(8, 8, Depth::U8).unwrap();
        for _ in 0..5 {
            d.push(Layer::group("x")).unwrap();
        }
        let i = d.push(c).unwrap();
        d.layer(i).unwrap().clone()
    };
    assert_eq!(c.id().get(), 6);
    new.content = brightkiln::imaging::doc::Content::Group { children: vec![c], pass_through: false };
    h.apply(Command::Replace { id: g, layer: new }).unwrap();
    let kid = h.document().layer(g).unwrap().children()[0].id();
    assert_eq!(kid.get(), 2);
    let next = h.push(Layer::group("next")).unwrap();
    assert_eq!(next.get(), 3);
    assert_eq!(h.document().ids().len(), 3);
}

#[test]
fn pixel_edits_that_change_nothing_make_no_step() {
    // a fix (2d1): an `edit_pixels` or `edit_mask` whose closure changed no pixel kept a step, which a script of
    // the session (recording only what changed) then lacked
    let mut doc = Document::new(8, 8, Depth::U8).unwrap();
    let id = doc.push(Layer::pixels("p", red(4, 4))).unwrap();
    let empty = doc.push(Layer::pixels("empty", Raster::new(0, 0, PixelFormat::RGBA8).unwrap())).unwrap();
    let m = brightkiln::imaging::doc::LayerMask::new(Raster::new(4, 4, PixelFormat::GREY8).unwrap(), 0, 0);
    doc.edit(id, |l| l.mask = Some(m)).unwrap();
    let mut h = History::new(doc.clone(), Default::default());
    h.record();
    let r = Rect { x: 0, y: 0, w: 1, h: 1 };
    h.edit_pixels(id, r, |p| {
        let same = p.get_pixel(0, 0).unwrap();
        p.set_pixel(0, 0, same);
        Ok(())
    })
    .unwrap();
    h.edit_pixels(empty, r, |p| {
        p.set_pixel(0, 0, [1.0, 0.0, 0.0, 1.0]);
        Ok(())
    })
    .unwrap();
    h.edit_mask(id, r, |_| Ok(())).unwrap();
    assert_eq!(h.undo_count(), 0);
    h.edit_pixels(id, r, |p| {
        p.set_pixel(0, 0, [0.0, 1.0, 0.0, 1.0]);
        Ok(())
    })
    .unwrap();
    assert_eq!(h.undo_count(), 1);
    let script = h.take_script().unwrap();
    let mut p = History::new(doc, Default::default());
    script.play(&mut p, &Default::default()).unwrap();
    assert_eq!(p.steps(), h.steps());
}

/// `History::state` (0.34 5a2): each change a new number, undo and redo back to the numbers they return to.
#[test]
fn state_names_the_document_as_it_is() {
    let dot = || Layer::pixels("dot", Raster::new(1, 1, PixelFormat::RGBA8).unwrap());
    let mut h = History::new(Document::new(8, 8, Depth::U8).unwrap(), HistoryLimits::default());
    let s0 = h.state();
    let id = h.push(dot()).unwrap();
    let s1 = h.state();
    assert_ne!(s1, s0);
    // a change to nothing keeps it; a step that changes nothing too
    h.edit(id, |l| l.opacity = 1.0).unwrap();
    h.begin("nothing");
    h.end().unwrap();
    assert_eq!(h.state(), s1);
    // a step of several changes is one state once ended (and new ones while it is open)
    h.begin("two");
    h.edit(id, |l| l.opacity = 0.5).unwrap();
    let mid = h.state();
    h.edit(id, |l| l.name = "half".into()).unwrap();
    h.end().unwrap();
    let s2 = h.state();
    assert!(mid != s1 && s2 != mid);
    assert!(h.undo().unwrap());
    assert_eq!(h.state(), s1);
    assert!(h.undo().unwrap());
    assert_eq!(h.state(), s0);
    assert!(h.redo().unwrap() && h.redo().unwrap());
    assert_eq!(h.state(), s2);
    // a cancelled step puts the state back
    h.begin("gone");
    h.edit(id, |l| l.opacity = 0.25).unwrap();
    h.cancel().unwrap();
    assert_eq!(h.state(), s2);
    // a merged step continued: a new state, and undone it goes back before the whole step
    h.begin_merging("slide", "opacity");
    h.edit(id, |l| l.opacity = 0.3).unwrap();
    h.end().unwrap();
    let m1 = h.state();
    h.begin_merging("slide", "opacity");
    h.edit(id, |l| l.opacity = 0.4).unwrap();
    h.end().unwrap();
    let m2 = h.state();
    assert_ne!(m1, m2);
    h.begin_merging("slide", "opacity");
    h.edit(id, |l| l.opacity = 0.6).unwrap();
    h.cancel().unwrap();
    assert_eq!(h.state(), m2);
    assert!(h.undo().unwrap());
    assert_eq!(h.state(), s2);
    // a new change after an undo is a new state, never an old one
    h.edit(id, |l| l.opacity = 0.4).unwrap();
    assert!(![s0, s1, s2, m1, m2].contains(&h.state()));
    // two histories never share a number
    let other = History::new(Document::new(8, 8, Depth::U8).unwrap(), HistoryLimits::default());
    assert!(![s0, s1, s2, m1, m2, h.state()].contains(&other.state()));
}

#[test]
fn state_holds_when_steps_are_dropped_and_scripts_played() {
    let dot = || Layer::pixels("dot", Raster::new(1, 1, PixelFormat::RGBA8).unwrap());
    let limits = HistoryLimits { max_steps: 2, ..HistoryLimits::default() };
    let mut h = History::new(Document::new(8, 8, Depth::U8).unwrap(), limits);
    let mut states = vec![h.state()];
    for _ in 0..4 {
        h.push(dot()).unwrap();
        states.push(h.state());
    }
    // only two steps are kept: undoing them gives the states they return to, which are not the first
    assert!(h.undo().unwrap() && h.undo().unwrap() && !h.undo().unwrap());
    assert_eq!(h.state(), states[2]);
    h.clear();
    assert_eq!(h.state(), states[2]);

    // a script played into a history: its steps keep this history's state below them
    let mut rec = History::new(Document::new(8, 8, Depth::U8).unwrap(), HistoryLimits::default());
    rec.record();
    rec.push(dot()).unwrap();
    rec.push(dot()).unwrap();
    let script = rec.take_script().unwrap();
    let mut target = History::new(Document::new(8, 8, Depth::U8).unwrap(), HistoryLimits::default());
    let before = target.state();
    script.play(&mut target, &Default::default()).unwrap();
    let after = target.state();
    assert_ne!(after, before);
    assert!(target.undo().unwrap() && target.undo().unwrap());
    assert_eq!(target.state(), before);
    assert!(target.redo().unwrap() && target.redo().unwrap());
    assert_eq!(target.state(), after);
}

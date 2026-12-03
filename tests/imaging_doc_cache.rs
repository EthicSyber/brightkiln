//! Render caches and the tile pyramid (`imaging::doc::RenderCache`, `Renderer::with_cache`, `render_level`, 0.34
//! 3a1): renders through a cache against fresh ones after random sessions of every command (undo and redo too), with
//! the canvas and level tiles drawn counted against the stamps that changed; the levels against a slow reference of
//! the halving rule and 0.33's box resize; group tiles kept across changes elsewhere; threads, cancelling, budgets,
//! large canvases and bad values; the tools reading the merged image through a history's cache.

#[path = "support/doc_fix.rs"]
mod doc_fix;
#[path = "support/icc_ref.rs"]
mod icc_ref;
#[path = "support/lin_ref.rs"]
mod lin_ref;
#[path = "support/pyramid_ref.rs"]
mod pyramid_ref;

use brightkiln::imaging::doc::{
    Combine, Command, Document, History, HistoryLimits, Layer, RenderCache, RenderOptions, Renderer, Sample, SelectOp,
    Wand,
};
use brightkiln::imaging::filter::Light;
use brightkiln::imaging::resample::{resize, Resize, Sampler};
use brightkiln::imaging::{Depth, ErrorKind, PixelFormat, Raster};
use brightkiln::Rect;
use doc_fix::{command, picture, random_doc, Lcg};
use std::collections::HashSet;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

const TILE: u32 = 256;

fn whole(r: &Raster) -> Rect {
    Rect { x: 0, y: 0, w: r.width() as i32, h: r.height() as i32 }
}

fn level_rect(d: &Document, level: u32) -> Rect {
    let (w, h) = Renderer::level_size(d, level).unwrap();
    Rect { x: 0, y: 0, w: w as i32, h: h as i32 }
}

/// The part `r` of `img`.
fn part(img: &Raster, r: Rect) -> Raster {
    let fmt = img.format();
    let row = r.w as usize * fmt.bytes_per_pixel();
    let mut buf = vec![0u8; row * r.h as usize];
    img.read_rect(r, fmt, &mut buf, row).unwrap();
    Raster::from_bytes(r.w as u32, r.h as u32, fmt, &buf).unwrap()
}

/// The newest stamp of the canvas tiles under each tile of each level, as the keys the cache keeps them by.
fn level_keys(d: &Document) -> Vec<(u32, u32, u32, u64)> {
    let tx = d.width().div_ceil(TILE);
    let ty = d.height().div_ceil(TILE);
    assert_eq!(d.changed_since(0).len() as u32, tx * ty);
    let mut keys = Vec::new();
    for level in 0..Renderer::level_count(d) {
        let (w, h) = Renderer::level_size(d, level).unwrap();
        for j in 0..h.div_ceil(TILE) {
            for i in 0..w.div_ceil(TILE) {
                keys.push((level, i, j, stamp_under(d, level, i, j)));
            }
        }
    }
    keys
}

/// The newest stamp of the canvas tiles under tile (i, j) of a level, found through `changed_since` alone.
fn stamp_under(d: &Document, level: u32, i: u32, j: u32) -> u64 {
    // a tile's stamp is the largest s for which it is still listed as changed since s - 1
    let tx = d.width().div_ceil(TILE) as u64;
    let ty = d.height().div_ceil(TILE) as u64;
    let (x0, y0) = ((i as u64) << level, (j as u64) << level);
    let (x1, y1) = (((i as u64 + 1) << level).min(tx), ((j as u64 + 1) << level).min(ty));
    let inside = |r: &Rect| {
        let (cx, cy) = (r.x as u64 / TILE as u64, r.y as u64 / TILE as u64);
        cx >= x0 && cx < x1 && cy >= y0 && cy < y1
    };
    let (mut lo, mut hi) = (0u64, d.stamp());
    // the newest stamp m: tiles under it are changed since m - 1 but none since m
    while lo < hi {
        let mid = lo + (hi - lo).div_ceil(2);
        if d.changed_since(mid - 1).iter().any(inside) {
            lo = mid;
        } else {
            hi = mid - 1;
        }
    }
    lo
}

#[test]
fn levels_follow_the_halving_rule_and_match_the_box_resize() {
    for seed in 0..10u64 {
        let depth = if seed % 2 == 1 { Depth::U16 } else { Depth::U8 };
        let (w, h) = (300 + seed as u32 * 37, 140 + seed as u32 * 53);
        let doc = random_doc(seed, w, h, depth, 5);
        let flat = doc.flatten(&Default::default()).unwrap();
        let want = pyramid_ref::levels(&flat);
        assert_eq!(want.len() as u32, Renderer::level_count(&doc), "seed {seed}");
        let mut r = Renderer::with_cache(RenderCache::default());
        for (level, lv) in want.iter().enumerate() {
            let got = r.render_level(&doc, level as u32, whole(lv), &Default::default()).unwrap();
            assert!(got == *lv, "seed {seed} level {level}");
            // parts of a level: the same bytes as that part of the whole
            let q = Rect { x: lv.width() as i32 / 3, y: lv.height() as i32 / 4, w: lv.width() as i32 / 2, h: 1 };
            let got = r.render_level(&doc, level as u32, q, &Default::default()).unwrap();
            assert!(got == part(lv, q), "seed {seed} level {level} part");
            if level > 0 {
                // the whole blocks: 0.33's box resize by 2 on stored values
                let below = &want[level - 1];
                let (ew, eh) = (below.width() & !1, below.height() & !1);
                if ew > 0 && eh > 0 {
                    let mut o = Resize { sampler: Sampler::Box, ..Default::default() };
                    o.base.light = Light::Stored;
                    let even = part(below, Rect { x: 0, y: 0, w: ew as i32, h: eh as i32 });
                    let boxed = resize(&even, ew / 2, eh / 2, &o).unwrap();
                    let mine = part(lv, Rect { x: 0, y: 0, w: (ew / 2) as i32, h: (eh / 2) as i32 });
                    assert!(boxed == mine, "seed {seed} level {level}: box resize");
                }
            }
        }
        // level 0 is the canvas
        let l0 = r.render_level(&doc, 0, doc.bounds(), &Default::default()).unwrap();
        assert!(l0 == flat);
    }
}

#[test]
fn halving_rounds_halves_up_and_clears_clear_blocks() {
    // two opaque pixels 1 and 2 give 2 (1.5 rounded up); a clear block is all 0 whatever its colour
    let mut doc = Document::new(4, 1, Depth::U8).unwrap();
    let px = [1, 0, 0, 255, 2, 0, 0, 255, 9, 9, 9, 0, 7, 7, 7, 0];
    doc.push(Layer::pixels("p", Raster::from_bytes(4, 1, PixelFormat::RGBA8, &px).unwrap())).unwrap();
    let mut r = Renderer::with_cache(RenderCache::default());
    let got = r.render_level(&doc, 1, Rect { x: 0, y: 0, w: 2, h: 1 }, &Default::default()).unwrap();
    assert_eq!(got.to_bytes(), [2, 0, 0, 255, 0, 0, 0, 0]);
    // alpha 255 and 0: alpha 128 (127.5 up), colour the opaque one's
    let px = [10, 20, 30, 255, 200, 200, 200, 0];
    let mut doc = Document::new(2, 1, Depth::U8).unwrap();
    doc.push(Layer::pixels("p", Raster::from_bytes(2, 1, PixelFormat::RGBA8, &px).unwrap())).unwrap();
    let got = r.render_level(&doc, 1, Rect { x: 0, y: 0, w: 1, h: 1 }, &Default::default()).unwrap();
    assert_eq!(got.to_bytes(), [10, 20, 30, 128]);
}

/// The levels by the reference: halved on stored values, or in linear light.
fn levels_of(d: &Document, flat: &Raster) -> Vec<Raster> {
    if d.linear_light() {
        let p = d.profile().unwrap_or_else(|_| brightkiln::imaging::color::Profile::srgb());
        lin_ref::LinRef::new(&p).levels(flat)
    } else {
        pyramid_ref::levels(flat)
    }
}

/// Renders the whole canvas and every level through `r`, checking them against fresh renders, and the tiles drawn
/// against the keys not seen before (`seen`, updated).
fn check_cached(r: &mut Renderer, d: &Document, seen: &mut HashSet<(u32, u32, u32, u32, u64)>, what: &str) {
    let cache = r.cache().unwrap().clone();
    let size = (d.width(), d.height());
    let keys = level_keys(d);
    let new0 = keys.iter().filter(|k| k.0 == 0 && !seen.contains(&(size.0, size.1, k.1, k.2, k.3))).count() as u64;
    let s0 = cache.stats();
    let drawn0 = r.tiles_drawn();
    let flat = d.flatten(&Default::default()).unwrap();
    let got = r.render(d, d.bounds(), &Default::default()).unwrap();
    assert!(got == flat, "{what}: the cached render differs from the flattened document");
    let s1 = cache.stats();
    assert_eq!(r.tiles_drawn() - drawn0, new0, "{what}: canvas tiles drawn");
    assert_eq!(s1.tiles_drawn - s0.tiles_drawn, new0, "{what}: canvas tiles drawn (cache)");
    for k in keys.iter().filter(|k| k.0 == 0) {
        seen.insert((size.0, size.1, k.1, k.2, k.3));
    }
    // the levels: only the tiles over changed canvas tiles are made
    let want = levels_of(d, &flat);
    let new = keys.iter().filter(|k| k.0 > 0 && !seen.contains(&(size.0, size.1, (k.0 << 24) | k.1, k.2, k.3))).count();
    let before = cache.stats().levels_drawn;
    for (level, lv) in want.iter().enumerate().skip(1) {
        let got = r.render_level(d, level as u32, level_rect(d, level as u32), &Default::default()).unwrap();
        assert!(got == *lv, "{what}: level {level}");
    }
    assert_eq!(cache.stats().levels_drawn - before, new as u64, "{what}: level tiles made");
    assert_eq!(r.tiles_drawn() - drawn0, new0, "{what}: the levels drew no canvas tile again");
    for k in keys.iter().filter(|k| k.0 > 0) {
        seen.insert((size.0, size.1, (k.0 << 24) | k.1, k.2, k.3));
    }
}

#[test]
fn cached_renders_and_levels_match_fresh_ones_after_random_sessions() {
    let mut reused = 0;
    for seed in 0..8u64 {
        let depth = if seed % 3 == 2 { Depth::U16 } else { Depth::U8 };
        let start = random_doc(seed + 100, 300 + seed as u32 * 40, 270, depth, 5);
        let mut h = History::new(start, HistoryLimits { max_bytes: u64::MAX, max_steps: 1000 });
        h.set_threads(1 + seed as usize % 3);
        let mut r = Renderer::with_cache(RenderCache::new(u64::MAX));
        let mut seen = HashSet::new();
        let mut rng = Lcg(seed * 31 + 5);
        check_cached(&mut r, h.document(), &mut seen, &format!("seed {seed} start"));
        for k in 0..16 {
            match rng.below(5) {
                0 => {
                    let _ = h.undo();
                }
                1 => {
                    let _ = h.redo();
                }
                _ => {
                    let c = command(&mut rng, h.document());
                    let _ = h.apply(c);
                }
            }
            check_cached(&mut r, h.document(), &mut seen, &format!("seed {seed} step {k}"));
        }
        reused += r.cache().unwrap().stats().groups_reused;
    }
    assert!(reused > 0, "no group tile was ever reused");
}

/// Two side-by-side isolated groups of two layers each, over the same canvas tiles, and a layer above.
fn two_groups(depth: Depth) -> (Document, Vec<brightkiln::imaging::doc::LayerId>) {
    let mut rng = Lcg(9);
    let mut doc = Document::new(600, 300, depth).unwrap();
    let mut ids = Vec::new();
    for _ in 0..2 {
        let g = doc.push(Layer::group("g")).unwrap();
        for k in 0..2 {
            let p = picture(&mut rng, 600, 300, depth, false);
            ids.push(doc.insert(Some(g), k, Layer::pixels("p", p)).unwrap());
        }
        ids.push(g);
    }
    ids.push(doc.push(Layer::pixels("top", picture(&mut rng, 600, 300, depth, true))).unwrap());
    (doc, ids)
}

#[test]
fn a_change_in_one_group_composes_no_other_group_again() {
    for depth in [Depth::U8, Depth::U16] {
        let (mut doc, ids) = two_groups(depth);
        let cache = RenderCache::default();
        let mut r = Renderer::with_cache(cache.clone());
        r.render(&doc, doc.bounds(), &Default::default()).unwrap();
        let s = cache.stats();
        assert_eq!((s.groups_drawn, s.groups_reused, s.groups), (12, 0, 12)); // 2 groups x 6 canvas tiles
                                                                              // paint one pixel in the first group: one canvas tile drawn again, its first group composed again
        doc.edit_pixels(ids[0], Rect { x: 10, y: 10, w: 1, h: 1 }, |p| {
            p.set_pixel(10, 10, [0.5; 4]);
            Ok(())
        })
        .unwrap();
        let got = r.render(&doc, doc.bounds(), &Default::default()).unwrap();
        assert!(got == doc.flatten(&Default::default()).unwrap());
        let s = cache.stats();
        assert_eq!((s.tiles_drawn, s.groups_drawn, s.groups_reused), (7, 13, 1));
        // a group's own settings: both tiles drawn, no group composed
        doc.edit(ids[2], |l| l.opacity = 0.25).unwrap();
        doc.edit(ids[5], |l| l.blend = brightkiln::imaging::composite::BlendMode::Multiply).unwrap();
        let got = r.render(&doc, doc.bounds(), &Default::default()).unwrap();
        assert!(got == doc.flatten(&Default::default()).unwrap());
        let s = cache.stats();
        assert_eq!((s.tiles_drawn, s.groups_drawn, s.groups_reused), (13, 13, 13));
        // hiding a layer inside a group composes that group again
        doc.edit(ids[4], |l| l.visible = false).unwrap();
        let got = r.render(&doc, doc.bounds(), &Default::default()).unwrap();
        assert!(got == doc.flatten(&Default::default()).unwrap());
        assert_eq!(cache.stats().groups_drawn, 19);
    }
}

#[test]
fn undo_and_previews_reuse_group_tiles() {
    let (doc, ids) = two_groups(Depth::U8);
    let mut h = History::new(doc, Default::default());
    let mut r = Renderer::with_cache(h.render_cache().clone());
    r.render(h.document(), h.document().bounds(), &Default::default()).unwrap();
    h.edit(ids[1], |l| l.opacity = 0.5).unwrap();
    r.render(h.document(), h.document().bounds(), &Default::default()).unwrap();
    let before = r.cache().unwrap().stats();
    h.undo().unwrap();
    let got = r.render(h.document(), h.document().bounds(), &Default::default()).unwrap();
    assert!(got == h.document().flatten(&Default::default()).unwrap());
    let after = r.cache().unwrap().stats();
    // undo restamps the tiles (drawn again), but every group tile is the one kept from before the change
    assert_eq!(after.tiles_drawn - before.tiles_drawn, 6);
    assert_eq!(after.groups_drawn, before.groups_drawn);
}

#[test]
fn thread_counts_give_the_same_bytes() {
    for seed in 0..4u64 {
        let doc = random_doc(seed + 40, 700, 520, if seed % 2 == 0 { Depth::U8 } else { Depth::U16 }, 6);
        let mut outs = Vec::new();
        for threads in [1, 2, 9] {
            let mut r = Renderer::with_cache(RenderCache::default());
            let o = RenderOptions { threads, ..Default::default() };
            let mut v = vec![r.render(&doc, doc.bounds(), &o).unwrap()];
            for level in 1..Renderer::level_count(&doc) {
                v.push(r.render_level(&doc, level, level_rect(&doc, level), &o).unwrap());
            }
            outs.push(v);
        }
        assert!(outs[0] == outs[1] && outs[1] == outs[2], "seed {seed}");
    }
}

#[test]
fn cancelling_keeps_nothing_wrong() {
    let doc = random_doc(77, 900, 700, Depth::U8, 6);
    let flat = doc.flatten(&Default::default()).unwrap();
    let want = pyramid_ref::levels(&flat);
    let cache = RenderCache::default();
    let mut r = Renderer::with_cache(cache.clone());
    // cancelled before it starts
    let stop = Arc::new(AtomicBool::new(true));
    let o = RenderOptions { threads: 2, cancel: Some(stop.clone()) };
    assert_eq!(r.render_level(&doc, 2, level_rect(&doc, 2), &o).unwrap_err().kind, ErrorKind::Cancelled);
    // cancelled at points along the way
    for k in 0..12u64 {
        let stop = Arc::new(AtomicBool::new(false));
        let o = RenderOptions { threads: 2, cancel: Some(stop.clone()) };
        let s2 = stop.clone();
        let t = std::thread::spawn(move || {
            std::thread::sleep(std::time::Duration::from_micros(k * k * 300));
            s2.store(true, Ordering::Relaxed);
        });
        let res = r.render_level(&doc, 3, level_rect(&doc, 3), &o);
        t.join().unwrap();
        match res {
            Ok(got) => assert!(got == want[3]),
            Err(e) => assert_eq!(e.kind, ErrorKind::Cancelled),
        }
        if k % 3 == 0 {
            cache.clear();
        }
    }
    for (level, lv) in want.iter().enumerate() {
        let got = r.render_level(&doc, level as u32, whole(lv), &Default::default()).unwrap();
        assert!(got == *lv, "level {level} after cancelling");
    }
}

#[test]
fn budgets_hold_and_eviction_changes_nothing() {
    let doc = random_doc(5, 600, 400, Depth::U16, 6);
    let flat = doc.flatten(&Default::default()).unwrap();
    let want = pyramid_ref::levels(&flat);
    for budget in [0u64, 300_000, 1 << 20, 3 << 20] {
        let cache = RenderCache::new(budget);
        let mut r = Renderer::with_cache(cache.clone());
        for round in 0..2 {
            for (level, lv) in want.iter().enumerate().rev() {
                let got = r.render_level(&doc, level as u32, whole(lv), &Default::default()).unwrap();
                assert!(got == *lv, "budget {budget} round {round} level {level}");
                assert!(cache.stats().bytes <= budget, "budget {budget}: {:?}", cache.stats());
            }
        }
        if budget == 0 {
            let s = cache.stats();
            assert_eq!((s.tiles, s.level_tiles, s.groups, s.bytes), (0, 0, 0, 0));
        }
    }
    // a lower budget drops what is past it
    let cache = RenderCache::default();
    let mut r = Renderer::with_cache(cache.clone());
    r.render(&doc, doc.bounds(), &Default::default()).unwrap();
    assert!(cache.stats().bytes > 1 << 20);
    cache.set_budget(1 << 20);
    assert!(cache.stats().bytes <= 1 << 20);
    assert!(r.render(&doc, doc.bounds(), &Default::default()).unwrap() == flat);
}

#[test]
fn renderers_without_a_cache_draw_levels_too() {
    let doc = random_doc(3, 520, 300, Depth::U8, 4);
    let flat = doc.flatten(&Default::default()).unwrap();
    let want = pyramid_ref::levels(&flat);
    let mut r = Renderer::new();
    assert!(r.cache().is_none());
    for (level, lv) in want.iter().enumerate() {
        assert!(r.render_level(&doc, level as u32, whole(lv), &Default::default()).unwrap() == *lv);
    }
    // its canvas renders still keep their own tiles
    r.render(&doc, doc.bounds(), &Default::default()).unwrap();
    assert_eq!(r.tiles_kept(), 6);
}

#[test]
fn bad_levels_and_rectangles_fail() {
    let doc = Document::new(300, 100, Depth::U8).unwrap();
    let mut r = Renderer::with_cache(RenderCache::default());
    assert_eq!(Renderer::level_count(&doc), 10); // 300, 150, 75, 38, 19, 10, 5, 3, 2, 1
    assert_eq!(Renderer::level_size(&doc, 9), Some((1, 1)));
    assert_eq!(Renderer::level_size(&doc, 10), None);
    assert_eq!(Renderer::level_size(&doc, u32::MAX), None);
    let o = RenderOptions::default();
    assert!(r.render_level(&doc, 10, Rect { x: 0, y: 0, w: 1, h: 1 }, &o).is_err());
    assert!(r.render_level(&doc, 1, Rect { x: 0, y: 0, w: 151, h: 1 }, &o).is_err());
    assert!(r.render_level(&doc, 1, Rect { x: -1, y: 0, w: 1, h: 1 }, &o).is_err());
    assert!(r.render_level(&doc, 1, Rect { x: 0, y: 0, w: -1, h: 1 }, &o).is_err());
    assert!(r.render_level(&doc, 1, Rect { x: i32::MAX, y: 0, w: i32::MAX, h: 1 }, &o).is_err());
    let empty = r.render_level(&doc, 2, Rect { x: 5, y: 5, w: 0, h: 0 }, &o).unwrap();
    assert_eq!((empty.width(), empty.height()), (0, 0));
    assert!(r.render(&doc, Rect { x: 0, y: 0, w: 301, h: 1 }, &o).is_err());
    let one = Document::new(1, 1, Depth::U16).unwrap();
    assert_eq!(Renderer::level_count(&one), 1);
}

#[test]
fn a_long_thin_canvas_streams_through_a_small_budget() {
    let mut doc = Document::new(65536, 70, Depth::U8).unwrap();
    let mut rng = Lcg(4);
    doc.push(Layer::pixels_at("p", picture(&mut rng, 900, 60, Depth::U8, false), 40_000, 5)).unwrap();
    let cache = RenderCache::new(2 << 20);
    let mut r = Renderer::with_cache(cache.clone());
    let top = Renderer::level_count(&doc) - 1;
    let o = RenderOptions { threads: 2, ..Default::default() };
    let got = r.render_level(&doc, top, level_rect(&doc, top), &o).unwrap();
    assert_eq!((got.width(), got.height()), (1, 1));
    assert!(cache.stats().bytes <= 2 << 20);
    let l8 = r.render_level(&doc, 8, level_rect(&doc, 8), &o).unwrap();
    assert_eq!((l8.width(), l8.height()), (256, 1));
    // the layer's part of level 8 against the reference from the flattened strip around it
    let strip = doc.render(Rect { x: 39_936, y: 0, w: 1024, h: 70 }, &Default::default()).unwrap();
    let mut lv = strip;
    for _ in 0..8 {
        lv = pyramid_ref::halve(&lv);
    }
    assert!(part(&l8, Rect { x: 156, y: 0, w: 4, h: 1 }) == lv);
}

#[test]
#[cfg_attr(debug_assertions, ignore = "slow in debug builds: run in release")]
fn the_largest_canvas_fits_a_small_budget() {
    let mut doc = Document::new(16384, 16384, Depth::U8).unwrap();
    let mut rng = Lcg(8);
    doc.push(Layer::pixels_at("p", picture(&mut rng, 300, 300, Depth::U8, false), 9000, 12000)).unwrap();
    let cache = RenderCache::new(16 << 20);
    let mut r = Renderer::with_cache(cache.clone());
    let got = r.render_level(&doc, 7, level_rect(&doc, 7), &Default::default()).unwrap();
    assert_eq!((got.width(), got.height()), (128, 128));
    assert!(cache.stats().bytes <= 16 << 20);
    assert_eq!(cache.stats().tiles_drawn, 4096);
}

#[test]
fn the_tools_read_the_merged_image_through_the_historys_cache() {
    for seed in 0..6u64 {
        let doc = random_doc(seed + 60, 330, 280, if seed % 2 == 0 { Depth::U8 } else { Depth::U16 }, 5);
        let mut a = History::new(doc.clone(), Default::default());
        let mut b = History::new(doc, Default::default());
        b.set_render_cache(RenderCache::new(0));
        let mut rng = Lcg(seed);
        for _ in 0..3 {
            let mut wd = Wand::at(rng.below(330) as i32, rng.below(280) as i32);
            wd.tolerance = rng.below(80) as f32;
            wd.sample = Sample::Merged;
            a.select(SelectOp::Wand(wd.clone()), Combine::Replace).unwrap();
            b.select(SelectOp::Wand(wd.clone()), Combine::Replace).unwrap();
            assert!(a.document() == b.document(), "seed {seed}");
            // a second read of the unchanged canvas comes from the cache
            let reused = a.render_cache().stats().tiles_reused;
            wd.x = (wd.x + 97) % 330;
            a.select(SelectOp::Wand(wd.clone()), Combine::Add).unwrap();
            b.select(SelectOp::Wand(wd), Combine::Add).unwrap();
            assert!(a.document() == b.document(), "seed {seed}");
            assert_eq!(a.render_cache().stats().tiles_reused, reused + 4, "seed {seed}"); // 2 x 2 canvas tiles
            let c = loop {
                // a change that keeps the canvas (the wand's points and the tile counts above assume it)
                let c = command(&mut rng, a.document());
                let canvas = matches!(
                    c,
                    Command::Crop { .. }
                        | Command::CanvasSize { .. }
                        | Command::ImageSize { .. }
                        | Command::Orient(_)
                        | Command::Rotate { .. }
                );
                if !canvas {
                    break c;
                }
            };
            let ok = a.apply(c.clone()).is_ok();
            assert_eq!(ok, b.apply(c).is_ok());
            assert!(a.document() == b.document(), "seed {seed}");
        }
        assert_eq!(b.render_cache().stats().bytes, 0);
        assert!(!a.render_cache().same(b.render_cache()));
    }
}

// ------------------------------------------------------------------ linear light (0.34 4a3)

#[test]
fn levels_halve_in_linear_light() {
    for seed in 0..8u64 {
        let depth = if seed % 2 == 1 { Depth::U16 } else { Depth::U8 };
        let (w, h) = (300 + seed as u32 * 37, 140 + seed as u32 * 53);
        let mut doc = random_doc(seed + 40, w, h, depth, 5);
        let mut rng = icc_ref::Rng(seed + 9);
        doc.assign_profile(Some(&lin_ref::random_profile(&mut rng))).unwrap();
        doc.set_linear_light(true);
        let flat = doc.flatten(&Default::default()).unwrap();
        let want = levels_of(&doc, &flat);
        let mut r = Renderer::with_cache(RenderCache::default());
        for (level, lv) in want.iter().enumerate() {
            let got = r.render_level(&doc, level as u32, whole(lv), &Default::default()).unwrap();
            assert!(got == *lv, "seed {seed} level {level}");
        }
        // a renderer without a cache too
        let top = want.len() as u32 - 1;
        let got = Renderer::new().render_level(&doc, top, whole(&want[top as usize]), &Default::default()).unwrap();
        assert!(got == want[top as usize], "seed {seed}");
    }
}

#[test]
fn linear_halving_differs_from_stored_where_colours_mix() {
    // black and white opaque side by side: the stored mean is code 128, the linear one sRGB's half light
    let mut doc = Document::new(2, 1, Depth::U8).unwrap();
    let px = [0, 0, 0, 255, 255, 255, 255, 255];
    doc.push(Layer::pixels("p", Raster::from_bytes(2, 1, PixelFormat::RGBA8, &px).unwrap())).unwrap();
    let mut r = Renderer::with_cache(RenderCache::default());
    let one = Rect { x: 0, y: 0, w: 1, h: 1 };
    assert_eq!(r.render_level(&doc, 1, one, &Default::default()).unwrap().to_bytes(), [128, 128, 128, 255]);
    doc.set_linear_light(true);
    let got = r.render_level(&doc, 1, one, &Default::default()).unwrap().to_bytes();
    let l = brightkiln::imaging::color::Curve::srgb();
    let k = got[0] as f64;
    assert!(l.eval((k - 0.5) / 255.0) <= 0.5 && l.eval((k + 0.5) / 255.0) > 0.5, "{got:?}");
}

#[test]
fn cached_renders_follow_linear_light_through_sessions() {
    use brightkiln::imaging::doc::Command;
    for seed in 0..6u64 {
        let depth = if seed % 3 == 2 { Depth::U16 } else { Depth::U8 };
        let start = random_doc(seed + 200, 300 + seed as u32 * 40, 270, depth, 5);
        let mut h = History::new(start, HistoryLimits { max_bytes: u64::MAX, max_steps: 1000 });
        let mut r = Renderer::with_cache(RenderCache::new(u64::MAX));
        let mut seen = HashSet::new();
        let mut rng = Lcg(seed * 17 + 3);
        let mut prng = icc_ref::Rng(seed + 77);
        for k in 0..14 {
            match rng.below(7) {
                0 => {
                    let _ = h.undo();
                }
                1 => {
                    let _ = h.redo();
                }
                2 => h.set_linear_light(!h.document().linear_light()).unwrap(),
                3 => h.apply(Command::AssignProfile(Some(lin_ref::random_profile(&mut prng)))).map(|_| ()).unwrap(),
                _ => {
                    let c = command(&mut rng, h.document());
                    let _ = h.apply(c);
                }
            }
            check_cached(&mut r, h.document(), &mut seen, &format!("seed {seed} step {k}"));
        }
    }
}

//! Unit tests of the history internals: what it counts against what it really holds (the behaviour is tested
//! in `tests/imaging_doc_history.rs`).

use super::*;
use crate::imaging::adjust::AdjustOptions;

struct Lcg(u64);

impl Lcg {
    fn below(&mut self, n: u32) -> u32 {
        self.0 = self.0.wrapping_mul(6364136223846793005).wrapping_add(1442695040888963407);
        ((self.0 >> 33) % n.max(1) as u64) as u32
    }
}

const W: u32 = 600;
const H: u32 = 300;

fn picture(rng: &mut Lcg, w: u32, h: u32) -> Raster {
    let mut r = Raster::new(w, h, PixelFormat::RGBA8).unwrap();
    let c = [rng.below(256) as f32 / 255.0, rng.below(256) as f32 / 255.0, 0.5, 1.0];
    r.fill(c);
    r
}

fn mask(rng: &mut Lcg) -> LayerMask {
    let mut r = Raster::new(1 + rng.below(400), 1 + rng.below(200), PixelFormat::GREY8).unwrap();
    r.fill([rng.below(256) as f32 / 255.0; 4]);
    LayerMask::new(r, rng.below(100) as i32, rng.below(100) as i32)
}

fn pixel_ids(d: &Document) -> Vec<LayerId> {
    d.ids().into_iter().filter(|&i| matches!(d.layer(i).unwrap().content, Content::Pixels { .. })).collect()
}

fn pick(rng: &mut Lcg, v: &[LayerId]) -> Option<LayerId> {
    (!v.is_empty()).then(|| v[rng.below(v.len() as u32) as usize])
}

/// One random change (errors are fine: they change nothing).
fn change(h: &mut History, rng: &mut Lcg) {
    let d = h.document().clone();
    let ids = d.ids();
    let px = pixel_ids(&d);
    let groups: Vec<LayerId> =
        ids.iter().copied().filter(|&i| matches!(d.layer(i).unwrap().content, Content::Group { .. })).collect();
    let _ = match rng.below(13) {
        0 | 1 => {
            let (w, hh) = (1 + rng.below(W), 1 + rng.below(H));
            let l = Layer::pixels_at("p", picture(rng, w, hh), rng.below(50) as i32, rng.below(50) as i32);
            let parent = if rng.below(3) == 0 { pick(rng, &groups) } else { None };
            let n = parent.map_or(d.layers().len(), |p| d.layer(p).unwrap().children().len());
            h.insert(parent, rng.below(n as u32 + 1) as usize, l).map(|_| ())
        }
        2 => h.push(Layer::group("g")).map(|_| ()),
        3 => h.push(Layer::adjustment("a", Step::Invert(AdjustOptions::default()))).map(|_| ()),
        4 => pick(rng, &ids).map_or(Ok(()), |i| h.remove(i)),
        5 => pick(rng, &ids).map_or(Ok(()), |i| {
            let p = pick(rng, &groups).filter(|_| rng.below(2) == 0);
            h.move_layer(i, p, rng.below(3) as usize)
        }),
        6 => pick(rng, &ids).map_or(Ok(()), |i| h.duplicate(i).map(|_| ())),
        7 => pick(rng, &ids).map_or(Ok(()), |i| {
            let v = rng.below(4);
            h.edit(i, |l| match v {
                0 => l.visible = !l.visible,
                1 => l.opacity = 0.5,
                2 => l.clip = !l.clip,
                _ => l.blend = BlendMode::Multiply,
            })
        }),
        8 => pick(rng, &px).map_or(Ok(()), |i| {
            // a stroke: several small writes in one step
            let r = match &d.layer(i).unwrap().content {
                Content::Pixels { raster, .. } => raster.bounds(),
                _ => unreachable!(),
            };
            h.begin("stroke");
            for _ in 0..1 + rng.below(6) {
                let (x, y) = (rng.below(r.w as u32) as i32, rng.below(r.h as u32) as i32);
                let w = (1 + rng.below(40)).min((r.w - x) as u32);
                let hh = (1 + rng.below(40)).min((r.h - y) as u32);
                let p = picture(rng, w, hh);
                let _ = h.apply(Command::WritePixels { id: i, x, y, pixels: p });
            }
            h.end()
        }),
        9 => pick(rng, &ids).map_or(Ok(()), |i| {
            let m = (rng.below(3) != 0).then(|| mask(rng));
            h.apply(Command::SetMask { id: i, mask: m }).map(|_| ())
        }),
        10 => pick(rng, &px).map_or(Ok(()), |i| h.apply(Command::SetOffset { id: i, x: 7, y: -3 }).map(|_| ())),
        11 => {
            let dd = if d.depth() == Depth::U8 { Depth::U16 } else { Depth::U8 };
            h.set_depth(dd)
        }
        _ => pick(rng, &px).map_or(Ok(()), |i| {
            h.begin_merging("slide", "opacity");
            let r = h.edit(i, |l| l.opacity = rng.below(100) as f32 / 100.0);
            h.end().and(r)
        }),
    };
}

#[test]
fn counted_bytes_cover_what_is_held_and_fit_the_limit() {
    for seed in 0..12u64 {
        let mut rng = Lcg(seed);
        let mut doc = Document::new(W, H, Depth::U8).unwrap();
        for _ in 0..3 {
            doc.push(Layer::pixels("base", picture(&mut rng, W, H))).unwrap();
        }
        let max = [u64::MAX, 3_000_000, 600_000, 100_000][seed as usize % 4];
        let mut h = History::new(doc, HistoryLimits { max_bytes: max, max_steps: 20 });
        for _ in 0..40 {
            if rng.below(5) == 0 {
                h.undo().unwrap();
            } else if rng.below(6) == 0 {
                h.redo().unwrap();
            } else {
                change(&mut h, &mut rng);
            }
            assert!(h.held_exact() <= h.bytes(), "seed {seed}: held {} > counted {}", h.held_exact(), h.bytes());
            assert!(h.bytes() <= max, "seed {seed}");
            assert!(h.undo_count() + h.redo_count() <= 20);
        }
    }
}

#[test]
fn a_stroke_keeps_each_tile_once() {
    let mut rng = Lcg(5);
    let mut doc = Document::new(W, H, Depth::U8).unwrap();
    let id = doc.push(Layer::pixels("base", picture(&mut rng, W, H))).unwrap();
    let mut h = History::new(doc, HistoryLimits::default());
    h.begin("stroke");
    for k in 0..50 {
        let p = picture(&mut rng, 4, 4);
        h.apply(Command::WritePixels { id, x: k * 2, y: 10, pixels: p }).unwrap();
    }
    h.end().unwrap();
    assert_eq!(h.undo.back().unwrap().recs.len(), 1);
    // the stroke stays inside the first tile: one 256 x 256 RGBA tile kept, plus one record
    assert_eq!(h.bytes(), 256 * 256 * 4 + REC_BYTES);
}

#[test]
fn an_oversize_step_is_dropped_with_the_rest() {
    let mut rng = Lcg(9);
    let doc = Document::new(W, H, Depth::U8).unwrap();
    let mut h = History::new(doc, HistoryLimits { max_bytes: 10_000, max_steps: 100 });
    let id = h.push(Layer::pixels("a", picture(&mut rng, 100, 100))).unwrap();
    assert_eq!(h.undo_count(), 1);
    h.remove(id).unwrap(); // keeps a whole layer: over the limit on its own
    assert_eq!((h.undo_count(), h.redo_count(), h.oversize()), (0, 0, 1));
    assert_eq!(h.bytes(), 0);
}

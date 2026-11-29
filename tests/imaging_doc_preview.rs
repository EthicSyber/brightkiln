//! Filter previews on a thread (0.34 2e): the same pixels as the step on 1, 2 and many threads, cancelled at
//! random points (nothing changed), progress rising to the end, previews of a changed document refused, many
//! previews started and cancelled in turn, a region's preview applied.

#[path = "support/doc_fix.rs"]
mod doc_fix;

use brightkiln::imaging::batch::{Pipeline, Step};
use brightkiln::imaging::doc::{
    Combine, Document, Filter, FilterPreview, History, Layer, LayerMask, PreviewState, SelectOp,
};
use brightkiln::imaging::filter::{GaussianBlur, Median};
use brightkiln::imaging::{Depth, ErrorKind};
use brightkiln::Rect;
use doc_fix::Lcg;
use std::time::Duration;

fn doc(seed: u64, w: u32, h: u32, depth: Depth) -> (Document, brightkiln::imaging::doc::LayerId) {
    let mut rng = Lcg(seed);
    let mut d = doc_fix::random_doc(seed, w, h, depth, 1 + rng.below(2));
    let pic = doc_fix::picture(&mut rng, w - 10, h + 20, depth, false);
    let id = d.push(Layer::pixels_at("photo", pic, 5, -10)).unwrap();
    let g = doc_fix::grey(&mut rng, w / 2, h / 2, depth);
    d.edit(id, |l| l.mask = Some(LayerMask::new(g, 3, 4))).unwrap();
    for l in d.ids() {
        d.edit(l, |x| x.locked = false).unwrap();
    }
    (d, id)
}

fn slow_blur() -> Step {
    Step::Median(Median { radius: 6, ..Median::default() })
}

#[test]
fn a_preview_holds_the_steps_pixels_on_every_thread_count() {
    for seed in 0..6u64 {
        let depth = if seed % 2 == 0 { Depth::U8 } else { Depth::U16 };
        let (mut d, id) = doc(seed, 300, 520, depth);
        let mut rng = Lcg(seed + 40);
        if seed % 3 != 0 {
            let mut h = History::new(d, Default::default());
            h.select(SelectOp::Ellipse { x: 20.0, y: 30.0, w: 250.0, h: 400.0, antialias: true }, Combine::Replace)
                .unwrap();
            d = h.into_document();
        }
        let mut f = doc_fix::filter(&mut rng, &d).unwrap();
        f.id = id;
        let mut want = History::new(d.clone(), Default::default());
        want.set_threads(1);
        let ok = want.filter(f.clone());
        for threads in [1, 2, 9] {
            for region in [None, Some(Rect { x: 0, y: 260, w: 300, h: 10 })] {
                let mut h = History::new(d.clone(), Default::default());
                h.set_threads(threads);
                let p = h.preview(f.clone(), region).unwrap();
                let st = p.wait();
                match &ok {
                    Ok(()) => assert_eq!(st, PreviewState::Done, "seed {seed}: {:?}", p.error()),
                    Err(_) => {
                        assert_eq!(st, PreviewState::Failed, "seed {seed}");
                        continue;
                    }
                }
                let (done, total) = p.progress();
                assert_eq!(done, total, "seed {seed}");
                let shown = p.document(h.document()).unwrap();
                if region.is_none() {
                    assert!(
                        shown.layers() == want.document().layers(),
                        "seed {seed} threads {threads}: preview differs"
                    );
                }
                assert!(p.is_current(h.document()));
                h.apply_preview(&p).unwrap();
                assert!(h.document() == want.document(), "seed {seed} threads {threads} {region:?}: step differs");
                assert_eq!(h.undo_count(), want.undo_count());
            }
        }
    }
}

#[test]
fn progress_rises_to_the_end() {
    let (d, id) = doc(3, 700, 900, Depth::U8);
    let f = Filter::step(id, slow_blur());
    let p = FilterPreview::start(&d, &f, None, 2).unwrap();
    let mut last = 0;
    loop {
        let (done, total) = p.progress();
        assert!(done >= last && (total == 0 || done <= total), "{done} of {total} after {last}");
        last = done;
        if p.wait_for(Duration::from_millis(2)) != PreviewState::Running {
            break;
        }
    }
    assert_eq!(p.state(), PreviewState::Done);
    assert_eq!(p.progress(), (12, 12));
}

#[test]
fn cancelled_previews_change_nothing() {
    let (d, id) = doc(5, 600, 600, Depth::U16);
    let mut h = History::new(d.clone(), Default::default());
    let mut rng = Lcg(77);
    for i in 0..12 {
        let f = Filter::step(id, if i % 2 == 0 { slow_blur() } else { Step::GaussianBlur(GaussianBlur::new(20.0)) });
        let p = h.preview(f, None).unwrap();
        std::thread::sleep(Duration::from_micros(rng.below(30_000) as u64));
        p.cancel();
        let st = p.wait();
        assert!(matches!(st, PreviewState::Cancelled | PreviewState::Done), "{st:?}");
        if st == PreviewState::Cancelled {
            assert_eq!(p.error().unwrap().kind, ErrorKind::Cancelled);
            assert!(p.document(h.document()).is_err());
            assert!(h.apply_preview(&p).is_err());
        }
        assert_eq!(h.document(), &d);
        assert_eq!(h.undo_count(), 0);
    }
    // dropped while running: cancelled and joined
    for _ in 0..8 {
        let p = FilterPreview::start(&d, &Filter::step(id, slow_blur()), None, 2).unwrap();
        drop(p);
    }
}

#[test]
fn a_newer_preview_cancels_the_older() {
    let (d, id) = doc(6, 600, 600, Depth::U8);
    let mut h = History::new(d, Default::default());
    let mut old = Vec::new();
    for i in 0..10 {
        let f = Filter::step(id, Step::Median(Median { radius: 4 + i % 3, ..Median::default() }));
        old.push(h.preview(f, None).unwrap());
    }
    let last = old.pop().unwrap();
    for p in &old {
        assert!(matches!(p.wait(), PreviewState::Cancelled | PreviewState::Done));
    }
    assert!(old.iter().any(|p| p.state() == PreviewState::Cancelled));
    assert_eq!(last.wait(), PreviewState::Done);
    h.apply_preview(&last).unwrap();
    assert_eq!(h.undo_count(), 1);
}

#[test]
fn a_preview_of_a_changed_document_is_refused() {
    let (d, id) = doc(8, 120, 90, Depth::U8);
    let other = d.layers()[0].id();
    let f = Filter::step(id, Step::GaussianBlur(GaussianBlur::new(2.0)));
    // the target changed
    let mut h = History::new(d.clone(), Default::default());
    let p = h.preview(f.clone(), None).unwrap();
    p.wait();
    h.filter(Filter::step(id, Step::Invert(Default::default()))).unwrap();
    assert!(!p.is_current(h.document()));
    assert!(p.document(h.document()).is_err());
    let e = h.apply_preview(&p).unwrap_err();
    assert!(e.message.contains("changed"), "{e}");
    // the selection changed
    let mut h = History::new(d.clone(), Default::default());
    let p = h.preview(f.clone(), None).unwrap();
    h.select(SelectOp::All, Combine::Replace).unwrap();
    assert!(h.apply_preview(&p).is_err());
    // the canvas changed
    let mut h = History::new(d.clone(), Default::default());
    let p = h.preview(f.clone(), None).unwrap();
    h.crop(Rect { x: 1, y: 1, w: 100, h: 80 }, false).unwrap();
    assert!(h.apply_preview(&p).is_err());
    // another layer's settings changed: still fits
    let mut h = History::new(d, Default::default());
    let p = h.preview(f, None).unwrap();
    if other != id {
        h.edit(other, |l| l.visible = !l.visible).unwrap();
    }
    assert!(p.is_current(h.document()));
    h.apply_preview(&p).unwrap();
}

#[test]
fn previews_refuse_what_the_filter_refuses_at_once() {
    let (d, id) = doc(9, 60, 40, Depth::U8);
    assert!(FilterPreview::start(&d, &Filter::new(id, Pipeline::default()), None, 1).is_err());
    assert!(FilterPreview::start(&d, &Filter::step(id, Step::AutoOrient), None, 1).is_err());
    let mut locked = d.clone();
    locked.edit(id, |l| l.locked = true).unwrap();
    assert!(FilterPreview::start(&locked, &Filter::step(id, slow_blur()), None, 1).is_err());
}

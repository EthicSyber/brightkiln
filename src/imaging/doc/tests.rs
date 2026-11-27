//! Unit tests of the document internals (the behaviour is tested in `tests/imaging_doc.rs`).

use super::*;

#[test]
fn stamps_differ_between_clones() {
    let mut a = Document::new(10, 10, Depth::U8).unwrap();
    let mut b = a.clone();
    let s0 = a.stamp();
    a.push(Layer::group("a")).unwrap(); // an empty group changes no pixels
    assert_eq!(a.stamp(), s0);
    let r = Raster::new(2, 2, PixelFormat::RGBA8).unwrap();
    a.push(Layer::pixels("a", r.clone())).unwrap();
    b.push(Layer::pixels("b", r)).unwrap();
    assert_ne!(a.tile_stamps()[0], b.tile_stamps()[0]);
    assert!(a.stamp() > s0 && b.stamp() > a.stamp());
}

#[test]
fn marking_covers_the_tiles_a_rectangle_meets() {
    let mut d = Document::new(600, 300, Depth::U8).unwrap();
    let s = d.stamp();
    d.mark(vec![Some(Rect64::new(255, 255, 2, 2))]);
    assert_eq!(d.changed_since(s).len(), 4);
    let s = d.stamp();
    d.mark(vec![Some(Rect64::new(-100, -100, 50, 50))]);
    assert!(d.changed_since(s).is_empty());
    d.mark(vec![Some(Rect64::new(i32::MAX as i64, 0, i32::MAX as i64, 10))]);
    assert!(d.changed_since(s).is_empty());
    d.mark(vec![None]);
    assert_eq!(d.changed_since(s).len(), 6);
}

#[test]
fn edit_keeps_child_ids_and_renumbers_copies() {
    let mut d = Document::new(4, 4, Depth::U8).unwrap();
    let g = d.push(Layer::group("g")).unwrap();
    let r = Raster::new(1, 1, PixelFormat::RGBA8).unwrap();
    let c = d.insert(Some(g), 0, Layer::pixels("c", r)).unwrap();
    d.edit(g, |l| {
        if let Content::Group { children, .. } = &mut l.content {
            let copy = children[0].clone();
            children.push(copy);
        }
    })
    .unwrap();
    let kids: Vec<LayerId> = d.layer(g).unwrap().children().iter().map(Layer::id).collect();
    assert_eq!(kids[0], c);
    assert!(kids[1] != c && kids[1] != g);
    assert_eq!(d.ids().len(), 3);
}

#[test]
fn clipping_a_layer_marks_its_base() {
    // a pass-through group draws isolated while a layer is clipped to it: (un)clipping the layer changes the whole
    // group, far from the clipped layer (found by the history tests in 0.34 2a1)
    let mut d = Document::new(600, 300, Depth::U8).unwrap();
    let fill = |w, h, c: [f32; 4]| {
        let mut r = Raster::new(w, h, PixelFormat::RGBA8).unwrap();
        r.fill(c);
        r
    };
    d.push(Layer::pixels("paper", fill(600, 300, [0.8, 0.7, 0.2, 1.0]))).unwrap();
    let mut g = Layer::group("g");
    let mut shade = Layer::pixels("shade", fill(600, 300, [0.5, 0.5, 0.9, 1.0]));
    shade.blend = BlendMode::Multiply;
    g.content = Content::Group { children: vec![shade], pass_through: true };
    d.push(g).unwrap();
    let id = d.push(Layer::pixels_at("dot", fill(4, 4, [0.0, 1.0, 0.0, 1.0]), 500, 250)).unwrap();
    for clip in [true, false] {
        let a = d.flatten(&Default::default()).unwrap().to_bytes();
        let s = d.stamp();
        d.edit(id, |l| l.clip = clip).unwrap();
        assert_ne!(a[..4], d.flatten(&Default::default()).unwrap().to_bytes()[..4]);
        assert!(d.changed_since(s).iter().any(|t| t.x == 0 && t.y == 0), "clip {clip}: the base is not marked");
    }
}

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

//! Merging and grouping layers (0.34 5a3): `Document::merge`, `group_layers`, `ungroup`, their history steps and
//! session scripts.

use brightkiln::imaging::composite::BlendMode;
use brightkiln::imaging::doc::{Command, Content, Document, History, Layer, LayerId, LayerMask, RenderOptions, Script};
use brightkiln::imaging::{Depth, PixelFormat, Raster};

fn px(w: u32, h: u32, c: [f32; 4], depth: Depth) -> Raster {
    let f = if depth == Depth::U16 { PixelFormat::RGBA16 } else { PixelFormat::RGBA8 };
    let mut r = Raster::new(w, h, f).unwrap();
    r.fill(c);
    r
}

fn flat(d: &Document) -> Vec<u8> {
    let f = d.flatten(&RenderOptions::default()).unwrap();
    f.convert(PixelFormat::RGBA8, &Default::default()).unwrap().to_bytes()
}

/// Equal to within one level (a merged layer is stored at the document's depth before it is drawn again).
fn near(a: &[u8], b: &[u8]) -> bool {
    a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.abs_diff(*y) <= 1)
}

/// Three layers: a background, a half-covering red one and a blue one at half opacity.
fn three(depth: Depth) -> (Document, [LayerId; 3]) {
    let mut d = Document::new(8, 6, depth).unwrap();
    let a = d.push(Layer::pixels("bg", px(8, 6, [1.0, 1.0, 1.0, 1.0], depth))).unwrap();
    let b = d.push(Layer::pixels_at("red", px(4, 3, [1.0, 0.0, 0.0, 1.0], depth), 1, 1)).unwrap();
    let mut blue = Layer::pixels_at("blue", px(3, 3, [0.0, 0.0, 1.0, 1.0], depth), 4, 2);
    blue.opacity = 0.5;
    let c = d.push(blue).unwrap();
    (d, [a, b, c])
}

#[test]
fn merging_normal_layers_keeps_the_picture() {
    for depth in [Depth::U8, Depth::U16] {
        let (mut d, [a, b, c]) = three(depth);
        let before = flat(&d);
        let m = d.merge(&[c, b], "merged").unwrap();
        assert!(near(&flat(&d), &before), "{depth:?}");
        let ids: Vec<LayerId> = d.layers().iter().map(Layer::id).collect();
        assert_eq!(ids, [a, m]);
        let l = d.layer(m).unwrap();
        assert_eq!((l.name.as_str(), l.opacity, l.blend), ("merged", 1.0, BlendMode::Normal));
        // trimmed to the pixels the two cover
        let Content::Pixels { raster, x, y } = &l.content else { panic!("pixels") };
        assert_eq!((*x, *y, raster.width(), raster.height()), (1, 1, 6, 4));
    }
}

#[test]
fn merging_everything_gives_one_layer_and_an_empty_merge_one_clear_pixel() {
    let (mut d, ids) = three(Depth::U8);
    let before = flat(&d);
    let m = d.merge(&ids, "all").unwrap();
    assert_eq!(d.layers().len(), 1);
    assert!(near(&flat(&d), &before));
    assert_eq!(d.layer(m).unwrap().name, "all");

    let mut e = Document::new(4, 4, Depth::U8).unwrap();
    let mut hidden = Layer::pixels("h", px(4, 4, [1.0, 0.0, 0.0, 1.0], Depth::U8));
    hidden.visible = false;
    let h = e.push(hidden).unwrap();
    let m = e.merge(&[h], "nothing").unwrap();
    let Content::Pixels { raster, x, y } = &e.layer(m).unwrap().content else { panic!("pixels") };
    assert_eq!((*x, *y, raster.width(), raster.height()), (0, 0, 1, 1));
    assert_eq!(raster.to_bytes(), [0, 0, 0, 0]);
}

#[test]
fn merging_applies_masks_clipping_and_skips_layers_inside_groups_given() {
    let mut d = Document::new(6, 6, Depth::U8).unwrap();
    let base = d.push(Layer::pixels_at("base", px(2, 2, [0.0, 1.0, 0.0, 1.0], Depth::U8), 2, 2)).unwrap();
    let mut over = Layer::pixels("over", px(6, 6, [1.0, 0.0, 0.0, 1.0], Depth::U8));
    over.clip = true;
    let over = d.push(over).unwrap();
    let mut masked = Layer::pixels("masked", px(6, 6, [0.0, 0.0, 1.0, 1.0], Depth::U8));
    let mut m = Raster::new(6, 6, d.mask_format()).unwrap();
    m.fill([0.0; 4]);
    masked.mask = Some(LayerMask::new(m, 0, 0));
    let masked = d.push(masked).unwrap();
    let before = flat(&d);
    let all = d.merge(&[base, over, masked], "m").unwrap();
    assert_eq!(flat(&d), before);
    let Content::Pixels { x, y, raster } = &d.layer(all).unwrap().content else { panic!("pixels") };
    // the clipped red only over the base's 2 x 2, the masked blue not at all
    assert_eq!((*x, *y, raster.width(), raster.height()), (2, 2, 2, 2));
    assert_eq!(&raster.to_bytes()[..4], &[255, 0, 0, 255]);

    // a clipped layer merged without its base is drawn unclipped
    let mut d = Document::new(4, 4, Depth::U8).unwrap();
    d.push(Layer::pixels_at("base", px(1, 1, [0.0, 1.0, 0.0, 1.0], Depth::U8), 0, 0)).unwrap();
    let mut c = Layer::pixels("c", px(4, 4, [1.0, 0.0, 0.0, 1.0], Depth::U8));
    c.clip = true;
    let c = d.push(c).unwrap();
    let m = d.merge(&[c], "c").unwrap();
    let Content::Pixels { raster, .. } = &d.layer(m).unwrap().content else { panic!("pixels") };
    assert_eq!((raster.width(), raster.height()), (4, 4));

    // a group and a layer inside it: the layer goes with the group
    let mut d = Document::new(4, 4, Depth::U8).unwrap();
    let g = d.push(Layer::group("g")).unwrap();
    let inner = d.insert(Some(g), 0, Layer::pixels("i", px(4, 4, [1.0, 1.0, 0.0, 1.0], Depth::U8))).unwrap();
    let before = flat(&d);
    let m = d.merge(&[inner, g], "g").unwrap();
    assert_eq!(d.ids(), [m]);
    assert_eq!(flat(&d), before);
}

#[test]
fn merge_refuses_none_missing_and_twice_changing_nothing() {
    let (mut d, [a, b, _]) = three(Depth::U8);
    let ids = d.ids();
    assert!(d.merge(&[], "x").is_err());
    assert!(d.merge(&[a, LayerId::from_u64(99)], "x").is_err());
    assert!(d.merge(&[a, b, a], "x").unwrap_err().message.contains("twice"));
    assert!(d.group_layers(&[], "x").is_err());
    assert!(d.ungroup(a).unwrap_err().message.contains("not a group"));
    assert_eq!(d.ids(), ids);
}

#[test]
fn grouping_keeps_order_and_picture_and_ungrouping_puts_them_back() {
    let (mut d, [a, b, c]) = three(Depth::U8);
    let mut c2 = d.layer(c).unwrap().clone();
    c2.blend = BlendMode::Multiply;
    d.edit(c, |l| *l = c2).unwrap();
    let before = flat(&d);
    let g = d.group_layers(&[c, b], "g").unwrap();
    assert_eq!(flat(&d), before, "a pass-through group draws as its layers did");
    d.ungroup(g).unwrap();
    assert_eq!(d.ids(), [a, b, c]);
    // layers apart: the group takes the topmost's place; the layers keep their order inside
    let g = d.group_layers(&[c, a], "g").unwrap();
    let top: Vec<LayerId> = d.layers().iter().map(Layer::id).collect();
    assert_eq!(top, [b, g]);
    let inside: Vec<LayerId> = d.layer(g).unwrap().children().iter().map(Layer::id).collect();
    assert_eq!(inside, [a, c]);
    d.ungroup(g).unwrap();
    let top: Vec<LayerId> = d.layers().iter().map(Layer::id).collect();
    assert_eq!(top, [b, a, c]);
}

#[test]
fn history_steps_undo_and_redo_merges_and_groups() {
    let (d, [a, b, c]) = three(Depth::U8);
    let start = d.clone();
    let mut h = History::new(d, Default::default());
    let m = h.merge_down(c).unwrap();
    assert_eq!(h.undo_name(), Some("merge layers"));
    assert_eq!(h.document().layer(m).unwrap().name, "red");
    let after = h.document().clone();
    h.undo().unwrap();
    assert_eq!(*h.document(), start);
    h.redo().unwrap();
    assert_eq!(*h.document(), after);
    h.undo().unwrap();

    assert!(h.merge_down(a).unwrap_err().message.contains("below"));
    let g = h.group_layers(&[a, b], "g").unwrap();
    assert_eq!(h.undo_name(), Some("group layers"));
    h.ungroup(g).unwrap();
    assert_eq!(h.undo_name(), Some("ungroup"));
    h.undo().unwrap();
    h.undo().unwrap();
    assert_eq!(*h.document(), start);

    let flat_before = flat(h.document());
    h.edit(b, |l| l.visible = false).unwrap();
    let shown = flat(h.document());
    let f = h.flatten().unwrap();
    assert_eq!(h.undo_name(), Some("flatten"));
    assert_eq!(h.document().ids(), [f]);
    assert_eq!(h.document().layer(f).unwrap().name, "Background");
    assert!(near(&flat(h.document()), &shown));
    h.undo().unwrap();
    h.undo().unwrap();
    assert_eq!(flat(h.document()), flat_before);

    let v = h.merge_visible().unwrap();
    assert_eq!(h.document().layer(v).unwrap().name, "bg");
    assert_eq!(h.document().layers().len(), 1);
}

#[test]
fn a_failed_merge_or_group_changes_nothing_in_the_history() {
    let (d, [a, _, _]) = three(Depth::U8);
    let mut h = History::new(d.clone(), Default::default());
    assert!(h.apply(Command::Merge { layers: vec![a, a], name: "x".into() }).is_err());
    assert!(h.apply(Command::Group { layers: vec![LayerId::from_u64(77)], name: "x".into() }).is_err());
    assert!(h.apply(Command::Ungroup(a)).is_err());
    assert_eq!(*h.document(), d);
    assert_eq!(h.undo_count(), 0);
}

#[test]
fn scripts_record_and_play_merges_and_groups() {
    let (d, [a, b, c]) = three(Depth::U8);
    let mut h = History::new(d.clone(), Default::default());
    h.record();
    let g = h.group_layers(&[b, c], "pair").unwrap();
    let m = h.merge(&[g], "pair merged").unwrap();
    h.edit(m, |l| l.opacity = 0.5).unwrap();
    let g2 = h.group_layers(&[a, m], "all").unwrap();
    h.ungroup(g2).unwrap();
    let script = h.take_script().unwrap();
    let text = script.to_text().unwrap();
    assert!(text.contains("\"merge\"") && text.contains("\"group\"") && text.contains("\"ungroup\""), "{text}");
    let back = Script::from_text(&text, &Default::default()).unwrap();
    let mut p = History::new(d, Default::default());
    back.play(&mut p, &Default::default()).unwrap();
    assert_eq!(p.document(), h.document());
    let names: Vec<String> = p.steps().into_iter().map(|s| s.name).collect();
    assert_eq!(names, ["group layers", "merge layers", "edit layer", "group layers", "ungroup"]);
}

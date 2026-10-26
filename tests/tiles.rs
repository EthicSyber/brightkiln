//! Tile layer properties on random settings: the text format round-trips, and a full layer covers exactly its screen
//! rectangle inside the viewport, every pixel once (no seams, no overlaps), at any zoom and offset.
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

use brightkiln::camera::Camera2D;
use brightkiln::collide::Vec2;
use brightkiln::tiles::{TileLayer, TileSet};
use brightkiln::{Color, Rect, SpriteSheet, Surface};
use proptest::prelude::*;

fn layer() -> impl Strategy<Value = TileLayer> {
    (1u32..12, 1u32..12, 0.25f32..40.0, 0.25f32..40.0, -100.0f32..100.0, -100.0f32..100.0, any::<u8>(), any::<bool>())
        .prop_flat_map(|(w, h, tw, th, ox, oy, op, vis)| {
            proptest::collection::vec(any::<u32>(), (w * h) as usize).prop_map(move |cells| {
                let mut l = TileLayer::new(w, h, tw, th).unwrap();
                l.set_offset(Vec2::new(ox, oy)).unwrap();
                l.set_opacity(op);
                l.set_visible(vis);
                l.tiles_mut().copy_from_slice(&cells);
                l
            })
        })
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 200, ..ProptestConfig::default() })]

    #[test]
    fn text_round_trips(l in layer()) {
        let mut expect = l.clone();
        // Ids with empty frame bits are all written as "." and come back as 0.
        for t in expect.tiles_mut() {
            if *t & brightkiln::tiles::BK_TILE_FRAME_MASK == 0 {
                *t = 0;
            }
        }
        let back = TileLayer::from_text(&l.to_text()).unwrap();
        prop_assert_eq!(&back, &expect);
        prop_assert_eq!(back.to_text(), l.to_text());
    }

    #[test]
    fn full_layer_covers_its_rectangle_once(
        (w, h, tw, th) in (1u32..30, 1u32..30, 0.3f32..20.0, 0.3f32..20.0),
        (ox, oy) in (-60.0f32..60.0, -60.0f32..60.0),
        (vx, vy, vw, vh) in (0i32..40, 0i32..40, 1i32..120, 1i32..120),
        (cx, cy, zoom, snap) in (-50.0f32..250.0, -50.0f32..250.0, 0.1f32..6.0, any::<bool>()),
        turn in 0u32..8,
    ) {
        let mut img = Surface::new(3, 2);
        img.fill(Color::new(200, 100, 50, 128));
        let set = TileSet::new(img, SpriteSheet::grid(3, 2, 3, 2).unwrap());
        let mut l = TileLayer::new(w, h, tw, th).unwrap();
        l.set_offset(Vec2::new(ox, oy)).unwrap();
        l.fill_rect(0, 0, w, h, 1 | (turn << 29));
        let mut cam = Camera2D::new(Rect { x: vx, y: vy, w: vw, h: vh }).unwrap();
        cam.set_zoom(zoom).unwrap();
        cam.set_center(Vec2::new(cx, cy)).unwrap();
        cam.set_pixel_snap(snap);
        let mut s = Surface::new(160, 160);
        s.draw_tiles(&l, &set, &cam);

        let mut once = Surface::new(1, 1);
        once.rect(Rect { x: 0, y: 0, w: 1, h: 1 }, Color::new(200, 100, 50, 128));
        let once = once.get(0, 0).unwrap();
        let r = cam.world_rect_to_screen(l.world_bounds());
        for y in 0..160 {
            for x in 0..160 {
                let in_layer = x >= r.x && x < r.x + r.w && y >= r.y && y < r.y + r.h;
                let in_view = x >= vx && x < vx + vw && y >= vy && y < vy + vh;
                let want = if in_layer && in_view { once } else { Color::new(0, 0, 0, 0) };
                prop_assert_eq!(s.get(x, y).unwrap(), want, "pixel {},{}", x, y);
            }
        }
    }
}

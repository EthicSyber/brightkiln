//! Camera properties on random settings: screen and world round trips, bounds always covering the view, edges shared
//! between neighbouring rectangles, and following that never overshoots.
#![allow(unknown_lints, clippy::chunks_exact_to_as_chunks)]

use brightkiln::camera::Camera2D;
use brightkiln::collide::{Aabb, Vec2};
use brightkiln::Rect;
use proptest::prelude::*;

fn viewport() -> impl Strategy<Value = Rect> {
    (-500i32..500, -500i32..500, 1i32..800, 1i32..600).prop_map(|(x, y, w, h)| Rect { x, y, w, h })
}

fn camera() -> impl Strategy<Value = Camera2D> {
    (viewport(), -5000.0f32..5000.0, -5000.0f32..5000.0, 0.05f32..16.0, any::<bool>()).prop_map(
        |(r, cx, cy, z, snap)| {
            let mut c = Camera2D::new(r).unwrap();
            c.set_zoom(z).unwrap();
            c.set_center(Vec2::new(cx, cy)).unwrap();
            c.set_pixel_snap(snap);
            c
        },
    )
}

fn close(a: Vec2, b: Vec2, tol: f32) -> bool {
    (a.x - b.x).abs() <= tol && (a.y - b.y).abs() <= tol
}

proptest! {
    #![proptest_config(ProptestConfig { cases: 2000, ..ProptestConfig::default() })]

    #[test]
    fn screen_world_round_trip(c in camera(), sx in -1000.0f32..1000.0, sy in -1000.0f32..1000.0) {
        let s = Vec2::new(sx, sy);
        let w = c.screen_to_world(s);
        let back = c.world_to_screen(w);
        let tol = 1e-3 * (1.0 + s.x.abs().max(s.y.abs()) + c.origin().x.abs().max(c.origin().y.abs()));
        prop_assert!(close(back, s, tol), "{back:?} {s:?}");
    }

    #[test]
    fn center_shows_at_viewport_middle(c in camera()) {
        let r = c.viewport();
        let mid = Vec2::new(r.x as f32 + r.w as f32 / 2.0, r.y as f32 + r.h as f32 / 2.0);
        let tol = if c.pixel_snap() { 0.5 + 1e-3 * mid.x.abs().max(mid.y.abs()) } else { 1e-2 };
        let tol = tol + 1e-6 * c.center().x.abs().max(c.center().y.abs()) * c.zoom();
        prop_assert!(close(c.world_to_screen(c.center()), mid, tol));
    }

    #[test]
    fn bounds_cover_the_view(
        mut c in camera(),
        bx in -3000.0f32..3000.0, by in -3000.0f32..3000.0, bw in 1.0f32..6000.0, bh in 1.0f32..6000.0,
    ) {
        let b = Aabb::new(bx, by, bw, bh);
        c.set_bounds(Some(b)).unwrap();
        let view = c.visible_world();
        let r = c.viewport();
        let sb = c.world_rect_to_screen(b);
        let tol = 1e-3 * (1.0 + bx.abs().max(by.abs()) + bw.max(bh));
        for (lo, hi, vlo, vhi, s0, s1, start, len) in [
            (b.min.x, b.max.x, view.min.x, view.max.x, sb.x, sb.x + sb.w, r.x, r.w),
            (b.min.y, b.max.y, view.min.y, view.max.y, sb.y, sb.y + sb.h, r.y, r.h),
        ] {
            if hi - lo >= vhi - vlo + tol {
                // Wide enough: the view stays inside, and on screen the bounds reach past the viewport.
                prop_assert!(vlo >= lo - tol && vhi <= hi + tol, "{vlo} {vhi} {lo} {hi}");
                if c.pixel_snap() {
                    prop_assert!(s0 <= start && s1 >= start + len, "{s0} {s1} {start} {len}");
                }
            } else {
                // Narrower: centred.
                prop_assert!(((vlo + vhi) - (lo + hi)).abs() <= tol + 2.0 / c.zoom());
            }
        }
    }

    #[test]
    fn neighbouring_rects_share_edges(c in camera(), x in -2000i32..2000, y in -2000i32..2000, t in 1u32..64) {
        let t = t as f32;
        let a = c.world_rect_to_screen(Aabb::new(x as f32 * t, y as f32 * t, t, t));
        let right = c.world_rect_to_screen(Aabb::new((x + 1) as f32 * t, y as f32 * t, t, t));
        let below = c.world_rect_to_screen(Aabb::new(x as f32 * t, (y + 1) as f32 * t, t, t));
        prop_assert_eq!(a.x + a.w, right.x);
        prop_assert_eq!(a.y + a.h, below.y);
        prop_assert_eq!((a.y, a.h), (right.y, right.h));
    }

    #[test]
    fn follow_never_overshoots(
        mut c in camera(),
        tx in -5000.0f32..5000.0, ty in -5000.0f32..5000.0,
        dz in 0.0f32..200.0, speed in 0.0f32..30.0, steps in 1usize..40,
    ) {
        c.set_dead_zone(Vec2::new(dz, dz * 0.5)).unwrap();
        c.set_follow_speed(speed).unwrap();
        c.follow(Vec2::new(tx, ty)).unwrap();
        let mut prev = (c.center() - Vec2::new(tx, ty)).length();
        for _ in 0..steps {
            let before = c.center();
            c.update(1.0 / 60.0);
            let d = c.center() - Vec2::new(tx, ty);
            // Never past the target, never further from it, never moving the wrong way.
            prop_assert!(d.length() <= prev * (1.0 + 1e-6) + 1e-3);
            prop_assert!(d.x.abs() <= (before.x - tx).abs() + 1e-3 && d.y.abs() <= (before.y - ty).abs() + 1e-3);
            prop_assert!(d.x * (before.x - tx) >= 0.0 && d.y * (before.y - ty) >= 0.0);
            prev = d.length();
        }
        if speed == 0.0 {
            let d = c.center() - Vec2::new(tx, ty);
            prop_assert!(d.x.abs() <= dz * 0.5 * 1.0001 + 1e-3 && d.y.abs() <= dz * 0.25 * 1.0001 + 1e-3);
        }
    }

    #[test]
    fn same_inputs_same_results(c in camera(), seed in any::<u32>(), amp in 0.0f32..20.0, freq in 0.0f32..60.0) {
        let run = |mut c: Camera2D| {
            c.set_shake_seed(seed);
            c.shake(amp, 0.7, freq).unwrap();
            c.follow(Vec2::new(10.0, -20.0)).unwrap();
            c.set_follow_speed(3.0).unwrap();
            let mut out = Vec::new();
            for _ in 0..50 {
                c.update(1.0 / 60.0);
                out.push((c.origin().x.to_bits(), c.origin().y.to_bits(), c.center().x.to_bits()));
            }
            out
        };
        prop_assert_eq!(run(c.clone()), run(c));
    }
}

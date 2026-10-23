//! Property tests: no panics on arbitrary input, drawing stays inside its bounding box,
//! and basic algebraic laws hold.
use brightkiln::{imageio, Color, Rect, Surface};
use proptest::prelude::*;

const W: u32 = 48;
const H: u32 = 40;

fn color() -> impl Strategy<Value = Color> {
    any::<[u8; 4]>().prop_map(|[r, g, b, a]| Color::new(r, g, b, a))
}

fn base() -> Surface {
    let mut s = Surface::new(W, H);
    s.fill(Color::new(7, 11, 13, 255));
    s
}

/// Every pixel outside the (inclusive) box must be untouched.
fn untouched_outside(before: &Surface, after: &Surface, x0: i64, y0: i64, x1: i64, y1: i64) -> bool {
    for y in 0..H as i64 {
        for x in 0..W as i64 {
            if (x < x0 || x > x1 || y < y0 || y > y1) && before.get(x as i32, y as i32) != after.get(x as i32, y as i32)
            {
                return false;
            }
        }
    }
    true
}

proptest! {
    #[test]
    fn arbitrary_ops_never_panic(
        a in any::<i32>(), b in any::<i32>(), c2 in any::<i32>(), d in any::<i32>(),
        r in any::<i32>(), t in any::<i32>(), wd in any::<f32>(), col in color(),
        pts in proptest::collection::vec((any::<i32>(), any::<i32>()), 0..8),
    ) {
        let mut s = base();
        s.rect(Rect { x: a, y: b, w: c2, h: d }, col);
        s.rect_outline(Rect { x: a, y: b, w: c2, h: d }, t, col);
        s.line(a, b, c2, d, col);
        s.line_thick(a, b, c2, d, wd, col);
        s.circle(a, b, r, col);
        s.circle_outline(a, b, r, col);
        s.polygon(&pts, col);
        s.set(a, b, col);
        s.blit(&Surface::new(5, 5), a, b);
        prop_assert_eq!(s.as_bytes().len(), (W * H * 4) as usize);
    }

    #[test]
    fn rect_is_local(x in -60i32..80, y in -60i32..80, w in 0i32..70, h in 0i32..70, col in color()) {
        let before = base(); let mut after = before.clone();
        after.rect(Rect { x, y, w, h }, col);
        prop_assert!(untouched_outside(&before, &after, x as i64, y as i64, (x + w - 1) as i64, (y + h - 1) as i64));
    }

    #[test]
    fn rect_outline_stays_in_rect(x in -30i32..60, y in -30i32..60, w in 0i32..50, h in 0i32..50, t in -2i32..20, col in color()) {
        let before = base(); let mut after = before.clone();
        after.rect_outline(Rect { x, y, w, h }, t, col);
        prop_assert!(untouched_outside(&before, &after, x as i64, y as i64, (x + w - 1) as i64, (y + h - 1) as i64));
    }

    #[test]
    fn circle_is_local(cx in -40i32..90, cy in -40i32..90, r in 0i32..50, col in color(), outline in any::<bool>()) {
        let before = base(); let mut after = before.clone();
        if outline { after.circle_outline(cx, cy, r, col) } else { after.circle(cx, cy, r, col) }
        prop_assert!(untouched_outside(&before, &after, (cx - r) as i64, (cy - r) as i64, (cx + r) as i64, (cy + r) as i64));
    }

    #[test]
    fn line_stays_in_endpoint_box(x0 in -80i32..120, y0 in -80i32..120, x1 in -80i32..120, y1 in -80i32..120, col in color()) {
        let before = base(); let mut after = before.clone();
        after.line(x0, y0, x1, y1, col);
        prop_assert!(untouched_outside(&before, &after, x0.min(x1) as i64, y0.min(y1) as i64, x0.max(x1) as i64, y0.max(y1) as i64));
    }

    #[test]
    fn opaque_line_hits_visible_endpoints(x0 in 0i32..48, y0 in 0i32..40, x1 in 0i32..48, y1 in 0i32..40) {
        let mut s = base(); let red = Color::new(255, 0, 0, 255);
        s.line(x0, y0, x1, y1, red);
        prop_assert_eq!(s.get(x0, y0), Some(red));
        prop_assert_eq!(s.get(x1, y1), Some(red));
    }

    #[test]
    fn polygon_is_local(pts in proptest::collection::vec((-30i32..80, -30i32..80), 3..9), col in color()) {
        let before = base(); let mut after = before.clone();
        after.polygon(&pts, col);
        let (x0, x1) = (pts.iter().map(|p| p.0).min().unwrap(), pts.iter().map(|p| p.0).max().unwrap());
        let (y0, y1) = (pts.iter().map(|p| p.1).min().unwrap(), pts.iter().map(|p| p.1).max().unwrap());
        prop_assert!(untouched_outside(&before, &after, x0 as i64, y0 as i64, x1 as i64, y1 as i64));
    }

    #[test]
    fn opaque_set_replaces_and_transparent_set_is_noop(x in 0i32..48, y in 0i32..40, col in color()) {
        let mut s = base();
        s.set(x, y, Color::new(col.r, col.g, col.b, 255));
        prop_assert_eq!(s.get(x, y), Some(Color::new(col.r, col.g, col.b, 255)));
        let snap = s.clone();
        s.set(x, y, Color::new(col.r, col.g, col.b, 0));
        prop_assert_eq!(s, snap);
    }

    #[test]
    fn opaque_blit_copies_exactly(dx in -10i32..50, dy in -10i32..40, col in color()) {
        let mut src = Surface::new(8, 6);
        src.fill(Color::new(col.r, col.g, col.b, 255));
        let mut dst = base();
        dst.blit(&src, dx, dy);
        for sy in 0..6 { for sx in 0..8 {
            if let Some(got) = dst.get(dx + sx, dy + sy) {
                prop_assert_eq!(got, Color::new(col.r, col.g, col.b, 255));
            }
        }}
    }

    #[test]
    fn png_roundtrip(w in 1u32..20, h in 1u32..20, seed in any::<u64>()) {
        let mut data = vec![0u8; (w * h * 4) as usize];
        let mut x = seed | 1;
        for b in data.iter_mut() { x ^= x << 13; x ^= x >> 7; x ^= x << 17; *b = x as u8; }
        let s = Surface::from_rgba(w, h, data).unwrap();
        prop_assert_eq!(imageio::decode(&imageio::encode_png(&s).unwrap()).unwrap(), s);
    }

    #[test]
    fn color_u32_roundtrip(v in any::<u32>()) {
        prop_assert_eq!(Color::from_u32(v).to_u32(), v);
    }
}

// ---------------------------------------------------------------------------------------------------------
// Timers: the scheduler must agree with a deliberately simple model for any sequence of operations.

mod timers {
    use brightkiln::Timers;
    use proptest::prelude::*;

    #[derive(Debug, Clone)]
    enum Op {
        Add { delay: u64, repeat: u64 },
        Cancel(usize),
        Advance(u64),
        Poll(usize),
    }

    fn op() -> impl Strategy<Value = Op> {
        prop_oneof![
            3 => (0u64..200, prop_oneof![Just(0u64), 5u64..60]).prop_map(|(delay, repeat)| Op::Add { delay, repeat }),
            2 => (0usize..20).prop_map(Op::Cancel),
            3 => (0u64..120).prop_map(Op::Advance),
            3 => (1usize..5).prop_map(Op::Poll),
        ]
    }

    /// The obvious implementation: a list, scanned each time.
    #[derive(Default)]
    struct Model {
        now: u64,
        timers: Vec<(u32, u64, u64)>, // id, due, interval
    }

    impl Model {
        fn poll(&mut self, max: usize) -> Vec<u32> {
            let mut fired = Vec::new();
            while fired.len() < max {
                let Some(i) = (0..self.timers.len())
                    .filter(|&i| self.timers[i].1 <= self.now)
                    .min_by_key(|&i| (self.timers[i].1, self.timers[i].0))
                else {
                    break;
                };
                let (id, due, interval) = self.timers[i];
                fired.push(id);
                if interval == 0 {
                    self.timers.remove(i);
                } else {
                    self.timers[i].1 = due + interval * (1 + (self.now - due) / interval);
                }
            }
            fired
        }
    }

    proptest! {
        #[test]
        fn the_scheduler_matches_a_simple_model(ops in proptest::collection::vec(op(), 0..80)) {
            let mut real = Timers::new(true);
            let mut model = Model::default();
            let mut ids: Vec<u32> = Vec::new();
            for op in ops {
                match op {
                    Op::Add { delay, repeat } => {
                        let id = real.add(delay, repeat).unwrap();
                        ids.push(id);
                        model.timers.push((id, model.now + delay, repeat));
                    }
                    Op::Cancel(i) => {
                        if let Some(&id) = ids.get(i) {
                            let was = model.timers.iter().any(|t| t.0 == id);
                            prop_assert_eq!(real.cancel(id), was);
                            model.timers.retain(|t| t.0 != id);
                        }
                    }
                    Op::Advance(ms) => {
                        real.advance(ms).unwrap();
                        model.now += ms;
                    }
                    Op::Poll(max) => {
                        let got = real.poll(max);
                        let mut seen = got.clone();
                        seen.sort_unstable();
                        seen.dedup();
                        prop_assert_eq!(seen.len(), got.len(), "a timer appeared twice in one poll");
                        prop_assert_eq!(got, model.poll(max));
                    }
                }
                prop_assert_eq!(real.len(), model.timers.len());
                for &id in &ids {
                    prop_assert_eq!(real.is_active(id), model.timers.iter().any(|t| t.0 == id));
                }
                let want_next = model.timers.iter().map(|t| t.1).min().map(|due| due.saturating_sub(model.now));
                prop_assert_eq!(real.next_due_in_ms(), want_next);
            }
        }
    }
}

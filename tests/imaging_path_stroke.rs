//! Stroke outlines (0.34, `Path::stroked`): against exact areas where the outline does not overlap itself
//! (rectangles with mitered corners, straight lines with every cap, rotated), and against a supersampled
//! reference of the stroke's definition (every point within half the width of the line, for round joins and
//! caps) elsewhere; degenerate and hostile paths.

use brightkiln::imaging::path::{coverage, Cap, Join, LineStyle, Path};
use brightkiln::Rect;

/// The area of a convex polygon inside the unit pixel at `(px, py)` (Sutherland–Hodgman, then the shoelace).
fn area_in_pixel(poly: &[[f64; 2]], px: f64, py: f64) -> f64 {
    let mut pts = poly.to_vec();
    let clip = |pts: Vec<[f64; 2]>, inside: &dyn Fn([f64; 2]) -> bool, cut: &dyn Fn([f64; 2], [f64; 2]) -> [f64; 2]| {
        let mut out = Vec::new();
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            match (inside(a), inside(b)) {
                (true, true) => out.push(b),
                (true, false) => out.push(cut(a, b)),
                (false, true) => {
                    out.push(cut(a, b));
                    out.push(b);
                }
                _ => {}
            }
        }
        out
    };
    let at_x = |x: f64| move |a: [f64; 2], b: [f64; 2]| [x, a[1] + (b[1] - a[1]) * (x - a[0]) / (b[0] - a[0])];
    let at_y = |y: f64| move |a: [f64; 2], b: [f64; 2]| [a[0] + (b[0] - a[0]) * (y - a[1]) / (b[1] - a[1]), y];
    pts = clip(pts, &|p| p[0] >= px, &at_x(px));
    pts = clip(pts, &|p| p[0] <= px + 1.0, &at_x(px + 1.0));
    pts = clip(pts, &|p| p[1] >= py, &at_y(py));
    pts = clip(pts, &|p| p[1] <= py + 1.0, &at_y(py + 1.0));
    let mut a = 0.0;
    for i in 0..pts.len() {
        let (p, q) = (pts[i], pts[(i + 1) % pts.len()]);
        a += p[0] * q[1] - q[0] * p[1];
    }
    (a / 2.0).abs()
}

fn cov(p: &Path, r: Rect, aa: bool) -> Vec<f32> {
    coverage(p, r, aa).unwrap().to_bytes().as_chunks::<4>().0.iter().map(|c| f32::from_ne_bytes(*c)).collect()
}

fn style(width: f32, join: Join, cap: Cap) -> LineStyle {
    let mut s = LineStyle::new(width);
    (s.join, s.cap) = (join, cap);
    s
}

#[test]
fn rectangles_stroked_with_miters_are_exact_rings() {
    for (x, y, w, h, width) in [(4.0, 5.0, 20.0, 12.0, 2.0), (3.25, 4.5, 17.5, 9.75, 3.5), (6.0, 6.0, 4.0, 4.0, 7.0)] {
        let mut p = Path::new();
        p.rect(x, y, w, h);
        let s = p.stroked(&style(width, Join::Miter(4.0), Cap::Butt));
        let r = Rect { x: 0, y: 0, w: 40, h: 32 };
        let c = cov(&s, r, true);
        let hw = width as f64 / 2.0;
        let (x, y, w, h) = (x as f64, y as f64, w as f64, h as f64);
        let outer = [[x - hw, y - hw], [x + w + hw, y - hw], [x + w + hw, y + h + hw], [x - hw, y + h + hw]];
        let inner = if w > width as f64 && h > width as f64 {
            vec![[x + hw, y + hw], [x + w - hw, y + hw], [x + w - hw, y + h - hw], [x + hw, y + h - hw]]
        } else {
            Vec::new()
        };
        for py in 0..32 {
            for px in 0..40 {
                let a = area_in_pixel(&outer, px as f64, py as f64)
                    - if inner.is_empty() { 0.0 } else { area_in_pixel(&inner, px as f64, py as f64) };
                let got = c[py * 40 + px] as f64;
                assert!((got - a).abs() < 1e-4, "rect {x},{y} {w}x{h} width {width}: pixel ({px}, {py}) {got} vs {a}");
            }
        }
    }
}

#[test]
fn straight_lines_with_every_cap_are_exact() {
    let lines = [([3.0f32, 10.0], [30.0f32, 10.0]), ([5.5, 4.25], [27.0, 25.5]), ([30.0, 6.0], [8.0, 20.0])];
    for (a, b) in lines {
        for cap in [Cap::Butt, Cap::Square] {
            for width in [1.0f32, 2.5, 6.0] {
                let mut p = Path::new();
                p.move_to(a[0], a[1]);
                p.line_to(b[0], b[1]);
                let s = p.stroked(&style(width, Join::Bevel, cap));
                let c = cov(&s, Rect { x: 0, y: 0, w: 36, h: 32 }, true);
                let (ax, ay, bx, by) = (a[0] as f64, a[1] as f64, b[0] as f64, b[1] as f64);
                let l = ((bx - ax).powi(2) + (by - ay).powi(2)).sqrt();
                let (dx, dy) = ((bx - ax) / l, (by - ay) / l);
                let h = width as f64 / 2.0;
                let e = if cap == Cap::Square { h } else { 0.0 };
                let (nx, ny) = (-dy * h, dx * h);
                let (sx, sy, ex, ey) = (ax - dx * e, ay - dy * e, bx + dx * e, by + dy * e);
                let quad = [[sx + nx, sy + ny], [ex + nx, ey + ny], [ex - nx, ey - ny], [sx - nx, sy - ny]];
                for py in 0..32 {
                    for px in 0..36 {
                        let want = area_in_pixel(&quad, px as f64, py as f64);
                        let got = c[py * 36 + px] as f64;
                        assert!((got - want).abs() < 1e-4, "{a:?}-{b:?} {cap:?} {width}: ({px}, {py}) {got} vs {want}");
                    }
                }
            }
        }
    }
}

/// The distance from a point to a segment.
fn seg_dist(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 == 0.0 { 0.0 } else { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) };
    let (qx, qy) = (a[0] + t * dx - p[0], a[1] + t * dy - p[1]);
    (qx * qx + qy * qy).sqrt()
}

/// The supersampled coverage of the points within `h` of a polyline (closed or not): round joins and caps.
fn round_reference(pts: &[[f64; 2]], closed: bool, h: f64, w: usize, ht: usize) -> Vec<f64> {
    let n = 16;
    let segs: Vec<([f64; 2], [f64; 2])> =
        (0..if closed { pts.len() } else { pts.len() - 1 }).map(|i| (pts[i], pts[(i + 1) % pts.len()])).collect();
    let mut out = vec![0.0; w * ht];
    for py in 0..ht {
        for px in 0..w {
            let mut k = 0;
            for j in 0..n {
                for i in 0..n {
                    let q = [px as f64 + (i as f64 + 0.5) / n as f64, py as f64 + (j as f64 + 0.5) / n as f64];
                    if segs.iter().any(|&(a, b)| seg_dist(q, a, b) <= h) {
                        k += 1;
                    }
                }
            }
            out[py * w + px] = k as f64 / (n * n) as f64;
        }
    }
    out
}

#[test]
fn round_joins_and_caps_follow_the_distance_rule() {
    let shapes: [(&[[f32; 2]], bool); 4] = [
        (&[[4.0, 6.0], [20.0, 8.5], [10.0, 22.0], [28.0, 26.0]], false),
        (&[[5.0, 5.0], [27.0, 7.0], [16.5, 26.0]], true),
        (&[[6.0, 20.0], [16.0, 4.0], [26.0, 20.0]], false),
        (&[[4.0, 4.0], [28.0, 4.0], [28.0, 26.0], [4.0, 26.0]], true),
    ];
    for (pts, closed) in shapes {
        for width in [1.5f32, 4.0, 7.0] {
            let mut p = Path::new();
            for (i, q) in pts.iter().enumerate() {
                if i == 0 {
                    p.move_to(q[0], q[1]);
                } else {
                    p.line_to(q[0], q[1]);
                }
            }
            if closed {
                p.close();
            }
            let s = p.stroked(&style(width, Join::Round, Cap::Round));
            let c = cov(&s, Rect { x: 0, y: 0, w: 34, h: 32 }, true);
            let f: Vec<[f64; 2]> = pts.iter().map(|q| [q[0] as f64, q[1] as f64]).collect();
            let want = round_reference(&f, closed, width as f64 / 2.0, 34, 32);
            let (mut sum, mut worst) = (0.0f64, 0.0f64);
            let mut big = 0;
            for (g, w) in c.iter().zip(&want) {
                let d = (*g as f64 - w).abs();
                sum += d;
                worst = worst.max(d);
                if d > 1.0 / 16.0 {
                    big += 1;
                }
            }
            // within the reference's sampling everywhere but a few pixels at the inner side of corners
            let corners = pts.len();
            assert!(big <= 2 * corners, "{pts:?} width {width}: {big} pixels off by more than 1/16 (worst {worst})");
            assert!(sum / (34.0 * 32.0) < 0.01, "{pts:?} width {width}: mean error {}", sum / (34.0 * 32.0));
        }
    }
}

/// Lines that go back over themselves: the round join at the turn once went round the wrong side, by rounding alone, and
/// cancelled what the lines cover (found by fuzzing, 0.36.1).
#[test]
fn a_line_turning_straight_back_covers_all_of_itself() {
    let r = Rect { x: 0, y: 0, w: 60, h: 60 };
    for i in 0..400 {
        // from (30, 30) out along a direction, back past the start by a third, then forward again
        let (dx, dy) = ((i % 20) as f32 * 1.0625 - 10.0, (i / 20) as f32 * 1.0625 - 10.0);
        let pts = [
            [30.0, 30.0],
            [30.0 + dx, 30.0 + dy],
            [30.0 - dx / 3.0, 30.0 - dy / 3.0],
            [30.0 + dx / 7.0, 30.0 + dy / 7.0],
        ];
        for (n, width) in [(3, 9.25f32), (4, 26.75)] {
            let mut p = Path::new();
            p.move_to(pts[0][0], pts[0][1]);
            for q in &pts[1..n] {
                p.line_to(q[0], q[1]);
            }
            let c = cov(&p.stroked(&style(width, Join::Round, Cap::Round)), r, true);
            let f: Vec<[f64; 2]> = pts[..n].iter().map(|q| [q[0] as f64, q[1] as f64]).collect();
            for (k, v) in c.iter().enumerate() {
                let q = [(k % 60) as f64 + 0.5, (k / 60) as f64 + 0.5];
                let d = f.windows(2).map(|s| seg_dist(q, s[0], s[1])).fold(f64::INFINITY, f64::min);
                let h = width as f64 / 2.0;
                assert!(d + 0.75 >= h || *v > 0.999, "{f:?} width {width}: {v} at {q:?}, {d} from the lines");
                assert!(d <= h + 0.75 || *v < 1e-6, "{f:?} width {width}: {v} at {q:?}, {d} from the lines");
            }
        }
    }
}

#[test]
fn degenerate_and_hostile_paths() {
    // a lone point: a dot for round and square caps, nothing for butt
    let mut p = Path::new();
    p.move_to(10.0, 10.0);
    let r = Rect { x: 0, y: 0, w: 20, h: 20 };
    let total = |s: &Path| cov(s, r, true).iter().map(|&v| v as f64).sum::<f64>();
    assert_eq!(total(&p.stroked(&style(4.0, Join::Round, Cap::Butt))), 0.0);
    assert!((total(&p.stroked(&style(4.0, Join::Round, Cap::Square))) - 16.0).abs() < 1e-4);
    let disc = total(&p.stroked(&style(4.0, Join::Round, Cap::Round)));
    // arcs go through points on them at most 1/64 pixel from the arc: within 1/64 of the perimeter
    let pi = std::f64::consts::PI;
    assert!(disc <= pi * 4.0 && disc >= pi * 4.0 - 4.0 * pi / 64.0, "{disc}");
    // the same point twice, and a zero width
    p.line_to(10.0, 10.0);
    assert!((total(&p.stroked(&style(4.0, Join::Round, Cap::Square))) - 16.0).abs() < 1e-4);
    assert_eq!(total(&p.stroked(&LineStyle::new(0.0))), 0.0);
    // a line turning back on itself, every join
    let mut q = Path::new();
    q.move_to(4.0, 10.0);
    q.line_to(16.0, 10.0);
    q.line_to(6.0, 10.0);
    for join in [Join::Miter(4.0), Join::Round, Join::Bevel] {
        let s = q.stroked(&style(2.0, join, Cap::Butt));
        assert!(s.check().is_ok());
        let t = total(&s);
        assert!((24.0 - 1e-3..=24.0 + 4.0).contains(&t), "{join:?}: {t}");
    }
    // a closed back-and-forth is the line with its joins as caps
    let mut z = Path::new();
    z.add_polygon(&[[4.0, 10.0], [16.0, 10.0]]);
    assert!((total(&z.stroked(&style(2.0, Join::Bevel, Cap::Butt))) - 24.0).abs() < 1e-4);
    // bad styles and paths keep their error
    for bad in [
        LineStyle::new(-1.0),
        LineStyle::new(f32::NAN),
        LineStyle::new(5000.0),
        style(1.0, Join::Miter(0.5), Cap::Butt),
    ] {
        assert!(q.stroked(&bad).check().is_err(), "{bad:?}");
    }
    let mut e = Path::new();
    e.move_to(f32::INFINITY, 0.0);
    assert!(e.stroked(&LineStyle::new(1.0)).check().is_err());
    // a huge round stroke of many points stays within the point limit or fails cleanly
    let mut many = Path::new();
    many.move_to(0.0, 0.0);
    for i in 0..200_000 {
        many.line_to((i % 2) as f32 * 1000.0, i as f32);
    }
    let s = many.stroked(&style(4096.0, Join::Round, Cap::Round));
    assert!(s.check().is_err() || s.len() <= 1 << 20);
}

#[test]
fn overlapping_parts_add_up_rather_than_cancel() {
    // found by fuzzing: a lone point's dot over a line's round cap wound the other way, leaving a hole
    let mut p = Path::new();
    p.move_to(0.0, 0.0);
    p.move_to(0.0, 0.0);
    p.line_to(-1032.5, 1723.3125);
    let s = p.stroked(&style(26.75, Join::Round, Cap::Round));
    let c = cov(&s, Rect { x: -12, y: -12, w: 24, h: 24 }, true);
    for y in 0..24 {
        for x in 0..24 {
            let (cx, cy) = (x as f64 - 11.5, y as f64 - 11.5);
            if (cx * cx + cy * cy).sqrt() + 0.75 < 13.375 {
                assert!(c[y * 24 + x] > 0.999, "({x}, {y}): {}", c[y * 24 + x]);
            }
        }
    }
    // the same for two closed outlines over each other, and a closed one wound either way
    for pts in
        [[[2.0f32, 2.0], [20.0, 2.0], [20.0, 20.0], [2.0, 20.0]], [[2.0, 2.0], [2.0, 20.0], [20.0, 20.0], [20.0, 2.0]]]
    {
        let mut q = Path::new();
        q.add_polygon(&pts);
        q.add_polygon(&[[2.0, 2.0], [20.0, 2.0], [20.0, 20.0], [2.0, 20.0]]);
        let c = cov(&q.stroked(&style(4.0, Join::Miter(4.0), Cap::Butt)), Rect { x: 0, y: 0, w: 24, h: 24 }, true);
        assert_eq!(c[24 + 10], 1.0); // on the top side
        assert_eq!(c[10 * 24 + 10], 0.0); // inside the ring
    }
}

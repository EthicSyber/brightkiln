//! The coverage rasterizer (`imaging::path`, 0.34 2b): exact areas of simple shapes, random shapes against a
//! supersampled reference of the documented rule, pixel centres, and hostile paths.

use brightkiln::imaging::path::{coverage, Path};
use brightkiln::imaging::Raster;
use brightkiln::Rect;

#[path = "support/doc_fix.rs"]
mod doc_fix;
use doc_fix::Lcg;

fn values(r: &Raster) -> Vec<f32> {
    let mut v = Vec::new();
    for y in 0..r.height() {
        for x in 0..r.width() {
            v.push(r.get_pixel(x, y).unwrap()[0]);
        }
    }
    v
}

fn cov(p: &Path, w: i32, h: i32, aa: bool) -> Vec<f32> {
    values(&coverage(p, Rect { x: 0, y: 0, w, h }, aa).unwrap())
}

/// The signed area of a polygon (shoelace).
fn area(p: &[[f64; 2]]) -> f64 {
    let mut a = 0.0;
    for i in 0..p.len() {
        let (q, r) = (p[i], p[(i + 1) % p.len()]);
        a += q[0] * r[1] - r[0] * q[1];
    }
    a / 2.0
}

/// A polygon cut to the square `[x, x + 1] x [y, y + 1]` (Sutherland–Hodgman: exact for a simple polygon).
fn clip(p: &[[f64; 2]], x: f64, y: f64) -> Vec<[f64; 2]> {
    let mut out: Vec<[f64; 2]> = p.to_vec();
    let sides: [(usize, f64, bool); 4] = [(0, x, true), (0, x + 1.0, false), (1, y, true), (1, y + 1.0, false)];
    for (axis, c, keep_above) in sides {
        let inside = |q: &[f64; 2]| if keep_above { q[axis] >= c } else { q[axis] <= c };
        let input = std::mem::take(&mut out);
        for i in 0..input.len() {
            let (a, b) = (input[i], input[(i + 1) % input.len()]);
            let cut = |a: [f64; 2], b: [f64; 2]| {
                let t = (c - a[axis]) / (b[axis] - a[axis]);
                [a[0] + t * (b[0] - a[0]), a[1] + t * (b[1] - a[1])]
            };
            match (inside(&a), inside(&b)) {
                (true, true) => out.push(b),
                (true, false) => out.push(cut(a, b)),
                (false, true) => {
                    out.push(cut(a, b));
                    out.push(b);
                }
                _ => {}
            }
        }
    }
    out
}

/// The exact coverage of a simple polygon, pixel by pixel.
fn exact(p: &[[f64; 2]], w: usize, h: usize) -> Vec<f64> {
    let mut v = Vec::with_capacity(w * h);
    for y in 0..h {
        for x in 0..w {
            v.push(area(&clip(p, x as f64, y as f64)).abs().min(1.0));
        }
    }
    v
}

/// The winding numbers along the line `y`, as sorted crossings `(x, direction)` (an edge counts for points right
/// of it; its rows are half open, as the rasterizer's).
fn crossings(p: &[[f64; 2]], y: f64) -> Vec<(f64, i32)> {
    let mut out = Vec::new();
    for i in 0..p.len() {
        let (a, b) = (p[i], p[(i + 1) % p.len()]);
        if a[1] == b[1] {
            continue;
        }
        let (lo, hi, dir) = if a[1] < b[1] { (a, b, 1) } else { (b, a, -1) };
        if y >= lo[1] && y < hi[1] {
            out.push((lo[0] + (y - lo[1]) * (hi[0] - lo[0]) / (hi[1] - lo[1]), dir));
        }
    }
    out.sort_by(|a, b| a.0.total_cmp(&b.0));
    out
}

/// The documented rule by supersampling: the winding number averaged over `n` x `n` points of each pixel, its
/// magnitude capped at 1.
fn supersampled(p: &[[f64; 2]], w: usize, h: usize, n: usize) -> Vec<f64> {
    let mut sum = vec![0f64; w * h];
    for sy in 0..h * n {
        let y = (sy as f64 + 0.5) / n as f64;
        let cr = crossings(p, y);
        let mut k = 0;
        let mut wind = 0;
        for sx in 0..w * n {
            let x = (sx as f64 + 0.5) / n as f64;
            while k < cr.len() && cr[k].0 < x {
                wind += cr[k].1;
                k += 1;
            }
            sum[(sy / n) * w + sx / n] += wind as f64;
        }
    }
    sum.iter().map(|s| (s / (n * n) as f64).abs().min(1.0)).collect()
}

/// The rule without antialiasing: the winding number at each pixel's centre is not 0.
fn centres(p: &[[f64; 2]], w: usize, h: usize) -> Vec<f32> {
    let mut v = vec![0f32; w * h];
    for y in 0..h {
        let cr = crossings(p, y as f64 + 0.5);
        for x in 0..w {
            let wind: i32 = cr.iter().filter(|c| c.0 < x as f64 + 0.5).map(|c| c.1).sum();
            v[y * w + x] = if wind != 0 { 1.0 } else { 0.0 };
        }
    }
    v
}

fn as_f64(p: &[[f32; 2]]) -> Vec<[f64; 2]> {
    p.iter().map(|q| [q[0] as f64, q[1] as f64]).collect()
}

#[test]
fn rectangles_cover_their_exact_area() {
    let mut rng = Lcg(3);
    for _ in 0..40 {
        let x = rng.below(400) as f32 / 37.0;
        let y = rng.below(400) as f32 / 41.0;
        let (w, h) = (rng.below(300) as f32 / 23.0 + 0.01, rng.below(300) as f32 / 29.0 + 0.01);
        let mut p = Path::new();
        p.rect(x, y, w, h);
        let got = cov(&p, 28, 26, true);
        for py in 0..26 {
            for px in 0..28 {
                let ox = ((x + w).min(px as f32 + 1.0) - x.max(px as f32)).max(0.0);
                let oy = ((y + h).min(py as f32 + 1.0) - y.max(py as f32)).max(0.0);
                let g = got[py * 28 + px];
                assert!((g - ox * oy).abs() < 2e-6, "rect {x},{y},{w},{h} pixel {px},{py}: {g} vs {}", ox * oy);
            }
        }
    }
}

#[test]
fn simple_polygons_cover_their_exact_area() {
    let mut rng = Lcg(11);
    for _ in 0..30 {
        // a star-shaped polygon around a centre never crosses itself
        let (cx, cy) = (8.0 + rng.unit() * 8.0, 8.0 + rng.unit() * 8.0);
        let n = 3 + rng.below(9);
        let pts: Vec<[f32; 2]> = (0..n)
            .map(|i| {
                let t = (i as f32 + rng.unit() * 0.8) / n as f32;
                // points on a square's outline around the centre, by its parameter (no trigonometry needed)
                let r = 2.0 + rng.unit() * 9.0;
                let s = t * 4.0;
                let (u, v) = match s as u32 {
                    0 => (1.0, s * 2.0 - 1.0),
                    1 => (1.0 - (s - 1.0) * 2.0, 1.0),
                    2 => (-1.0, 1.0 - (s - 2.0) * 2.0),
                    _ => (-1.0 + (s - 3.0) * 2.0, -1.0),
                };
                [cx + r * u, cy + r * v]
            })
            .collect();
        let p = Path::polygon(&pts);
        let got = cov(&p, 26, 26, true);
        let want = exact(&as_f64(&pts), 26, 26);
        for (i, (g, e)) in got.iter().zip(&want).enumerate() {
            assert!((*g as f64 - e).abs() < 2e-5, "pixel {i}: {g} vs {e}, {pts:?}");
        }
        // inside the rectangle, the whole area
        let q = Path::polygon(&pts);
        let big = values(&coverage(&q, Rect { x: -20, y: -20, w: 70, h: 70 }, true).unwrap());
        let total: f64 = big.iter().map(|&v| v as f64).sum();
        assert!((total - area(&as_f64(&pts)).abs()).abs() < 1e-3);
    }
}

#[test]
fn ellipses_are_within_their_flattening_bound() {
    let mut rng = Lcg(5);
    for _ in 0..12 {
        let (rx, ry) = (1.0 + rng.unit() * 40.0, 1.0 + rng.unit() * 30.0);
        let (x, y) = (rng.unit() * 3.0, rng.unit() * 3.0);
        let mut p = Path::new();
        p.ellipse(x, y, 2.0 * rx, 2.0 * ry);
        let (w, h) = ((2.0 * rx + 5.0) as i32, (2.0 * ry + 5.0) as i32);
        let total: f64 = cov(&p, w, h, true).iter().map(|&v| v as f64).sum();
        let truth = std::f64::consts::PI * rx as f64 * ry as f64;
        // Ramanujan's perimeter, generously
        let per = std::f64::consts::PI * (3.0 * (rx + ry) as f64);
        assert!(total <= truth + 1e-3 && truth - total <= per / 64.0, "{rx} x {ry}: {total} vs {truth}");
    }
}

#[test]
fn random_shapes_match_the_supersampled_rule() {
    let mut rng = Lcg(99);
    let (w, h, n) = (24usize, 20usize, 128usize);
    let mut worst = 0f64;
    let mut sum = 0f64;
    let mut count = 0usize;
    for k in 0..16 {
        let m = 3 + rng.below(8);
        // corners on a fine grid (kept away from sample lines), some outside the rectangle; outlines may cross
        let pts: Vec<[f32; 2]> = (0..m)
            .map(|_| {
                let q = |rng: &mut Lcg, side: usize| (rng.below((side as u32 + 8) * 64) as f32 + 0.3) / 64.0 - 4.0;
                [q(&mut rng, w), q(&mut rng, h)]
            })
            .collect();
        let mut p = Path::polygon(&pts);
        if k % 4 == 3 {
            p.add_polygon(&[[3.1, 2.2], [9.7, 3.3], [5.5, 9.9]]);
        }
        let mut all = as_f64(&pts);
        let got = cov(&p, w as i32, h as i32, true);
        let want = if k % 4 == 3 {
            // two subpaths: winding numbers add up
            let tri = as_f64(&[[3.1, 2.2], [9.7, 3.3], [5.5, 9.9]]);
            let a = supersampled_signed(&all, w, h, n);
            let b = supersampled_signed(&tri, w, h, n);
            a.iter().zip(&b).map(|(x, y)| (x + y).abs().min(1.0)).collect::<Vec<_>>()
        } else {
            supersampled(&all, w, h, n)
        };
        for (g, e) in got.iter().zip(&want) {
            let d = (*g as f64 - e).abs();
            worst = worst.max(d);
            sum += d;
            count += 1;
        }
        // centres
        if k % 4 != 3 {
            assert_eq!(cov(&p, w as i32, h as i32, false), centres(&all, w, h), "shape {k}");
        }
        all.clear();
    }
    assert!(worst <= 1.0 / 32.0, "largest difference {worst}");
    assert!(sum / count as f64 <= 1.0 / 1000.0, "mean difference {}", sum / count as f64);
}

/// [`supersampled`] before the magnitude is taken.
fn supersampled_signed(p: &[[f64; 2]], w: usize, h: usize, n: usize) -> Vec<f64> {
    let mut sum = vec![0f64; w * h];
    for sy in 0..h * n {
        let y = (sy as f64 + 0.5) / n as f64;
        let cr = crossings(p, y);
        let (mut k, mut wind) = (0, 0);
        for sx in 0..w * n {
            let x = (sx as f64 + 0.5) / n as f64;
            while k < cr.len() && cr[k].0 < x {
                wind += cr[k].1;
                k += 1;
            }
            sum[(sy / n) * w + sx / n] += wind as f64;
        }
    }
    sum.iter().map(|s| s / (n * n) as f64).collect()
}

#[test]
fn curves_flatten_close_to_the_curve() {
    // a quadratic bulge: the area under (0,0)-(c)-(16,0) is 2/3 of its triangle with the control point
    let mut p = Path::new();
    p.move_to(0.0, 0.0);
    p.quad_to(8.0, 12.0, 16.0, 0.0);
    p.close();
    let total: f64 = cov(&p, 17, 8, true).iter().map(|&v| v as f64).sum();
    let truth = 2.0 / 3.0 * 0.5 * 16.0 * 12.0;
    assert!((total - truth).abs() < 16.0 / 64.0, "{total} vs {truth}");
    // a cubic: the same curve raised to a cubic covers the same area
    let mut c = Path::new();
    c.move_to(0.0, 0.0);
    c.cubic_to([16.0 / 3.0, 8.0], [32.0 / 3.0, 8.0], 16.0, 0.0);
    c.close();
    let tc: f64 = cov(&c, 17, 8, true).iter().map(|&v| v as f64).sum();
    assert!((tc - truth).abs() < 16.0 / 64.0, "{tc} vs {truth}");
}

#[test]
fn regions_are_parts_of_the_whole() {
    let pts = [[1.3, -4.2], [30.8, 5.5], [12.1, 40.7], [-6.0, 14.4]];
    let p = Path::polygon(&pts);
    let whole = values(&coverage(&p, Rect { x: -8, y: -8, w: 48, h: 56 }, true).unwrap());
    let part = values(&coverage(&p, Rect { x: 5, y: 3, w: 17, h: 11 }, true).unwrap());
    for y in 0..11 {
        for x in 0..17 {
            let a = whole[(y + 11) * 48 + x + 13];
            assert!((a - part[y * 17 + x]).abs() < 1e-5);
        }
    }
}

#[test]
fn degenerate_and_hostile_paths_fail_cleanly() {
    let r = Rect { x: 0, y: 0, w: 8, h: 8 };
    // degenerate: nothing covered
    for pts in [vec![], vec![[1.0, 1.0]], vec![[1.0, 1.0], [5.0, 5.0]], vec![[0.0, 0.0], [2.0, 2.0], [4.0, 4.0]]] {
        let p = Path::polygon(&pts);
        assert!(cov(&p, 8, 8, true).iter().all(|&v| v == 0.0));
    }
    let mut p = Path::new();
    p.rect(1.0, 1.0, -3.0, 2.0);
    assert!(cov(&p, 8, 8, true).iter().all(|&v| v == 0.0));
    // bad numbers
    for bad in [f32::NAN, f32::INFINITY, -1e30, 2e7] {
        let p = Path::polygon(&[[0.0, 0.0], [bad, 1.0], [2.0, 3.0]]);
        assert!(coverage(&p, r, true).is_err(), "{bad}");
        let mut e = Path::new();
        e.ellipse(0.0, 0.0, bad, 3.0);
        assert!(coverage(&e, r, false).is_err(), "{bad}");
    }
    // too many points
    let mut big = Path::new();
    for i in 0..(1 << 20) + 1 {
        big.line_to((i % 7) as f32, (i % 5) as f32);
    }
    assert!(big.check().is_err());
    // too much work: tall zigzags
    let zig: Vec<[f32; 2]> = (0..1 << 19).map(|i| [(i % 2) as f32, if i % 2 == 0 { 0.0 } else { 9000.0 }]).collect();
    let z = Path::polygon(&zig);
    assert!(coverage(&z, Rect { x: 0, y: 0, w: 2, h: 9000 }, true).is_err());
    // an empty rectangle
    assert!(coverage(&Path::new(), Rect { x: 0, y: 0, w: 0, h: 3 }, true).is_err());
    // far outside: still nothing, quickly
    let far = Path::polygon(&[[-1e6, -1e6], [-1e6 + 3.0, -1e6], [-1e6, -1e6 + 3.0]]);
    assert!(cov(&far, 8, 8, true).iter().all(|&v| v == 0.0));
    // huge shapes over a small region cover it fully
    let mut huge = Path::new();
    huge.ellipse(-1e6, -1e6, 2e6, 2e6);
    assert!(cov(&huge, 8, 8, true).iter().all(|&v| (v - 1.0).abs() < 1e-6));
}

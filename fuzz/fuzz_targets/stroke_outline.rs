#![no_main]
//! Stroke outlines (0.34 2c2): any polyline made from the input (moves, lines, closes, rectangles, polygons; any
//! coordinates, NaN and huge ones included) stroked with any style fails cleanly or gives coverage from 0 to 1;
//! nothing is covered farther from the lines than the style allows (half the width, times the miter limit at
//! corners, a square cap's diagonal); and an open line stroked with round joins and caps covers fully every pixel
//! lying well within half the width of one of its lines.
use brightkiln::imaging::path::{coverage, Cap, Join, LineStyle, Path};
use brightkiln::Rect;
use libfuzzer_sys::fuzz_target;

fn num(b: &[u8]) -> f32 {
    match b[0] % 8 {
        0 => f32::from_le_bytes([b[1], b[2], b[3], b[0]]),
        _ => (i16::from_le_bytes([b[1], b[2]]) as f32) / 16.0,
    }
}

fn seg_dist(p: [f64; 2], a: [f64; 2], b: [f64; 2]) -> f64 {
    let (dx, dy) = (b[0] - a[0], b[1] - a[1]);
    let l2 = dx * dx + dy * dy;
    let t = if l2 == 0.0 { 0.0 } else { (((p[0] - a[0]) * dx + (p[1] - a[1]) * dy) / l2).clamp(0.0, 1.0) };
    ((a[0] + t * dx - p[0]).powi(2) + (a[1] + t * dy - p[1]).powi(2)).sqrt()
}

fuzz_target!(|data: &[u8]| {
    if data.len() < 10 {
        return;
    }
    let (w, h) = (1 + data[0] as i32 % 48, 1 + data[1] as i32 % 48);
    let (ox, oy) = (data[2] as i32 % 16 - 8, data[3] as i32 % 16 - 8);
    let aa = data[4] & 1 == 1;
    let mut style = LineStyle::new(match data[5] % 8 {
        0 => f32::from_le_bytes([data[6], data[7], data[8], data[9]]),
        _ => (data[6] as f32) / 8.0,
    });
    let limit = 1.0 + (data[7] % 16) as f32;
    style.join = match data[8] % 3 {
        0 => Join::Miter(limit),
        1 => Join::Round,
        _ => Join::Bevel,
    };
    style.cap = match data[9] % 3 {
        0 => Cap::Butt,
        1 => Cap::Round,
        _ => Cap::Square,
    };
    // the path, and its lines as given (closing ones included)
    let mut p = Path::new();
    let mut segs: Vec<([f64; 2], [f64; 2])> = Vec::new();
    let mut lone: Vec<[f64; 2]> = Vec::new();
    let mut sub: Vec<[f64; 2]> = Vec::new();
    let mut closed_any = false;
    let mut it = data[10..].as_chunks::<4>().0.iter();
    let mut n = || it.next().map(|c| num(c));
    let end = |sub: &mut Vec<[f64; 2]>, segs: &mut Vec<([f64; 2], [f64; 2])>, lone: &mut Vec<[f64; 2]>, close: bool| {
        for w in sub.windows(2) {
            segs.push((w[0], w[1]));
        }
        if close && sub.len() > 1 {
            segs.push((sub[sub.len() - 1], sub[0]));
        }
        lone.extend(sub.iter().copied());
        sub.clear();
    };
    while let Some(op) = n() {
        let k = op.to_bits() % 6;
        let mut v = [0f32; 6];
        for x in v.iter_mut() {
            *x = n().unwrap_or(0.0);
        }
        let f = |x: f32| x as f64;
        match k {
            0 => {
                end(&mut sub, &mut segs, &mut lone, false);
                p.move_to(v[0], v[1]);
                sub.push([f(v[0]), f(v[1])]);
            }
            1 | 2 => {
                p.line_to(v[0], v[1]);
                sub.push([f(v[0]), f(v[1])]);
            }
            3 => {
                p.close();
                closed_any = true;
                let first = sub.first().copied();
                end(&mut sub, &mut segs, &mut lone, true);
                if let Some(q) = first {
                    sub.push(q);
                }
            }
            4 => {
                p.rect(v[0], v[1], v[2], v[3]);
                // a rectangle of no area adds nothing; else lines go on from its first corner afterwards
                if v[2] > 0.0 && v[3] > 0.0 {
                    end(&mut sub, &mut segs, &mut lone, false);
                    closed_any = true;
                    let (x0, y0, x1, y1) = (f(v[0]), f(v[1]), f(v[0] + v[2]), f(v[1] + v[3]));
                    let mut r = vec![[x0, y0], [x1, y0], [x1, y1], [x0, y1]];
                    end(&mut r, &mut segs, &mut lone, true);
                    sub.push([x0, y0]);
                }
            }
            _ => {
                end(&mut sub, &mut segs, &mut lone, false);
                p.add_polygon(&[[v[0], v[1]], [v[2], v[3]], [v[4], v[5]]]);
                closed_any = true;
                let mut r = vec![[f(v[0]), f(v[1])], [f(v[2]), f(v[3])], [f(v[4]), f(v[5])]];
                end(&mut r, &mut segs, &mut lone, true);
                sub.push([f(v[0]), f(v[1])]);
            }
        }
    }
    end(&mut sub, &mut segs, &mut lone, false);
    let s = p.stroked(&style);
    let rect = Rect { x: ox, y: oy, w, h };
    let Ok(c) = coverage(&s, rect, aa) else { return };
    let hw = style.width as f64 / 2.0;
    let reach = hw * (limit as f64).max(std::f64::consts::SQRT_2) + 1.5;
    let round_open = !closed_any && matches!((style.join, style.cap), (Join::Round, Cap::Round));
    for y in 0..h {
        for x in 0..w {
            let v = c.get_pixel(x as u32, y as u32).unwrap()[0];
            assert!((0.0..=1.0).contains(&v), "{v}");
            let centre = [(ox + x) as f64 + 0.5, (oy + y) as f64 + 0.5];
            let d = segs
                .iter()
                .map(|&(a, b)| seg_dist(centre, a, b))
                .chain(lone.iter().map(|&q| seg_dist(centre, q, q)))
                .fold(f64::INFINITY, f64::min);
            assert!(d <= reach || v < 1e-6, "{v} at ({}, {}), {d} from the lines (reach {reach})", ox + x, oy + y);
            if round_open && aa && d + 0.75 < hw && segs.iter().all(|&(a, b)| a[0].abs() < 1e6 && b[0].abs() < 1e6) {
                assert!(v > 0.999, "{v} at ({}, {}), {d} inside half the width {hw}", ox + x, oy + y);
            }
        }
    }
});

#![no_main]
//! The coverage rasterizer: any path made from the input (lines, curves, rectangles, ellipses, polygons; any
//! coordinates, NaN and huge ones included) fails cleanly or gives values from 0 to 1 (0 or 1 without
//! antialiasing), and an antialiased region's coverage is that part of a larger region's.
use brightkiln::imaging::path::{coverage, Path};
use brightkiln::Rect;
use libfuzzer_sys::fuzz_target;

fn num(b: &[u8]) -> f32 {
    match b[0] % 8 {
        // mostly small coordinates in sixteenths, sometimes raw bits (NaN, infinities, huge)
        0 => f32::from_le_bytes([b[1], b[2], b[3], b[0]]),
        _ => (i16::from_le_bytes([b[1], b[2]]) as f32) / 16.0,
    }
}

fuzz_target!(|data: &[u8]| {
    if data.len() < 6 {
        return;
    }
    let (w, h) = (1 + data[0] as i32 % 40, 1 + data[1] as i32 % 40);
    let (ox, oy) = (data[2] as i32 % 16 - 8, data[3] as i32 % 16 - 8);
    let aa = data[4] & 1 == 1;
    let mut p = Path::new();
    let mut it = data[5..].chunks_exact(4);
    let mut n = || it.next().map(num);
    while let Some(op) = n() {
        let k = op.to_bits() % 9;
        let mut v = [0f32; 6];
        for x in v.iter_mut() {
            *x = n().unwrap_or(0.0);
        }
        match k {
            0 => p.move_to(v[0], v[1]),
            1 | 2 => p.line_to(v[0], v[1]),
            3 => p.quad_to(v[0], v[1], v[2], v[3]),
            4 => p.cubic_to([v[0], v[1]], [v[2], v[3]], v[4], v[5]),
            5 => p.close(),
            6 => p.rect(v[0], v[1], v[2], v[3]),
            7 => p.ellipse(v[0], v[1], v[2].min(4000.0), v[3].min(4000.0)),
            _ => p.add_polygon(&[[v[0], v[1]], [v[2], v[3]], [v[4], v[5]]]),
        }
    }
    let rect = Rect { x: ox, y: oy, w, h };
    let Ok(c) = coverage(&p, rect, aa) else { return };
    let big = coverage(&p, Rect { x: ox - 3, y: oy - 2, w: w + 7, h: h + 5 }, aa).expect("a larger region works too");
    for y in 0..h as u32 {
        for x in 0..w as u32 {
            let v = c.get_pixel(x, y).unwrap()[0];
            assert!((0.0..=1.0).contains(&v), "{v}");
            if !aa {
                assert!(v == 0.0 || v == 1.0);
            }
            // without antialiasing a centre within rounding of an edge may fall on either side
            let b = big.get_pixel(x + 3, y + 2).unwrap()[0];
            assert!(!aa || (v - b).abs() <= 1e-3, "{v} vs {b}");
        }
    }
});

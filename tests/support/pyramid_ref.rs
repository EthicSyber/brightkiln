//! A slow reference of the tile pyramid's halving rule (0.34 3a1), written from its documentation: a level's pixel
//! is the 2 x 2 block's (1 or 2 pixels at the right and bottom edges) mean alpha, and its alpha-weighted mean
//! colour (0 where the block is clear), each rounded to the nearest code, halves up. Shared by the tests and the
//! fuzz targets.
#![allow(dead_code)]

use brightkiln::imaging::{Depth, Raster};

/// Every code of an RGBA raster, row by row.
pub fn codes(r: &Raster) -> Vec<u32> {
    let b = r.to_bytes();
    if r.format().depth == Depth::U16 {
        b.chunks(2).map(|c| u16::from_ne_bytes([c[0], c[1]]) as u32).collect()
    } else {
        b.iter().map(|&v| v as u32).collect()
    }
}

/// A raster of the same format from codes.
pub fn from_codes(w: u32, h: u32, like: &Raster, c: &[u32]) -> Raster {
    let bytes: Vec<u8> = if like.format().depth == Depth::U16 {
        c.iter().flat_map(|&v| (v as u16).to_ne_bytes()).collect()
    } else {
        c.iter().map(|&v| v as u8).collect()
    };
    Raster::from_bytes(w, h, like.format(), &bytes).unwrap()
}

/// Rounds `p / q` to the nearest whole number, halves up (`q > 0`).
fn round_div(p: u128, q: u128) -> u128 {
    // the floor of p / q + 1/2
    (2 * p + q) / (2 * q)
}

/// `img` halved once by the rule.
pub fn halve(img: &Raster) -> Raster {
    let (sw, sh) = (img.width() as usize, img.height() as usize);
    let (w, h) = (sw.div_ceil(2), sh.div_ceil(2));
    let c = codes(img);
    let mut out = vec![0u32; w * h * 4];
    for y in 0..h {
        for x in 0..w {
            let mut block = Vec::new();
            for (dx, dy) in [(0, 0), (1, 0), (0, 1), (1, 1)] {
                let (px, py) = (2 * x + dx, 2 * y + dy);
                if px < sw && py < sh {
                    block.push(&c[(py * sw + px) * 4..(py * sw + px) * 4 + 4]);
                }
            }
            let n = block.len() as u128;
            let alpha: u128 = block.iter().map(|p| p[3] as u128).sum();
            let o = &mut out[(y * w + x) * 4..(y * w + x) * 4 + 4];
            o[3] = round_div(alpha, n) as u32;
            for (ch, v) in o[..3].iter_mut().enumerate() {
                let weighted: u128 = block.iter().map(|p| p[ch] as u128 * p[3] as u128).sum();
                *v = if alpha == 0 { 0 } else { round_div(weighted, alpha) as u32 };
            }
        }
    }
    from_codes(w as u32, h as u32, img, &out)
}

/// Every level of `flat` (the flattened canvas): level 0 is `flat`, each next one the one before halved, up to
/// the first 1 x 1 level.
pub fn levels(flat: &Raster) -> Vec<Raster> {
    let mut v = vec![flat.clone()];
    while v.last().unwrap().width() > 1 || v.last().unwrap().height() > 1 {
        let next = halve(v.last().unwrap());
        v.push(next);
    }
    v
}

#![forbid(unsafe_code)]
//! Converting a framebuffer into the window's 0x00RRGGBB pixel format (what `flip` does).
//! Kept separate from the windowing code so it can be tested and benchmarked headlessly.
//!
//! ```
//! use brightkiln::{present::to_xrgb_scaled, Color, Surface};
//!
//! let mut frame = Surface::new(2, 1);
//! frame.fill(Color::new(255, 128, 0, 255));
//! let mut window = vec![0u32; 4 * 2]; // 4 x 2: scaled up
//! to_xrgb_scaled(&frame, &mut window, 4);
//! assert!(window.iter().all(|&p| p == 0x00FF8000));
//! ```

use crate::surface::Surface;

#[inline(always)]
fn xrgb(p: &[u8]) -> u32 {
    ((p[0] as u32) << 16) | ((p[1] as u32) << 8) | p[2] as u32
}

/// Convert `src` (RGBA8) into `dst`, a row-major buffer of 0x00RRGGBB pixels that is `dw` pixels
/// wide (its height is `dst.len() / dw`). If the sizes differ the image is scaled with
/// nearest-neighbour sampling. Alpha is ignored. An empty source produces black.
///
/// Fast paths: identical sizes are a straight per-pixel conversion; otherwise the column lookup
/// is computed once per call and rows that sample the same source row are copied, not recomputed.
pub fn to_xrgb_scaled(src: &Surface, dst: &mut [u32], dw: usize) {
    if dw == 0 {
        return;
    }
    let dh = dst.len() / dw;
    let (fw, fh) = (src.width() as usize, src.height() as usize);
    if fw == 0 || fh == 0 {
        dst.fill(0);
        return;
    }
    let px = src.as_bytes();

    if fw == dw && fh == dh {
        for (d, s) in dst.iter_mut().zip(px.chunks_exact(4)) {
            *d = xrgb(s);
        }
        return;
    }

    let xmap: Vec<usize> = (0..dw).map(|x| (x * fw / dw) * 4).collect();
    let mut prev_sy = usize::MAX;
    for y in 0..dh {
        let sy = y * fh / dh;
        if sy == prev_sy {
            let (done, rest) = dst.split_at_mut(y * dw);
            rest[..dw].copy_from_slice(&done[(y - 1) * dw..]);
            continue;
        }
        prev_sy = sy;
        let row = &px[sy * fw * 4..(sy + 1) * fw * 4];
        for (d, &o) in dst[y * dw..(y + 1) * dw].iter_mut().zip(&xmap) {
            *d = xrgb(&row[o..o + 3]);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::surface::Color;

    #[test]
    fn identity_converts_channels() {
        let mut s = Surface::new(2, 1);
        s.set(0, 0, Color::new(1, 2, 3, 255));
        s.set(1, 0, Color::new(250, 128, 7, 255));
        let mut out = [0u32; 2];
        to_xrgb_scaled(&s, &mut out, 2);
        assert_eq!(out, [0x010203, 0xfa8007]);
    }

    #[test]
    fn empty_source_and_degenerate_destinations_do_not_panic() {
        let mut out = [9u32; 6];
        to_xrgb_scaled(&Surface::new(0, 0), &mut out, 3);
        assert_eq!(out, [0; 6]);
        let s = Surface::new(4, 4);
        to_xrgb_scaled(&s, &mut [], 3);
        to_xrgb_scaled(&s, &mut [1, 2, 3], 0);
        to_xrgb_scaled(&s, &mut [1, 2, 3, 4, 5], 2); // length not a multiple of the width
    }
}

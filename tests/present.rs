//! The optimised present path must match the original per-pixel algorithm exactly.
use brightkiln::present::to_xrgb_scaled;
use brightkiln::Surface;
use proptest::prelude::*;

/// The original `flip` loop, kept as the reference.
fn reference(src: &Surface, dw: usize, dh: usize) -> Vec<u32> {
    let (fw, fh) = (src.width() as usize, src.height() as usize);
    let bytes = src.as_bytes();
    let mut out = vec![0u32; dw * dh];
    for y in 0..dh {
        let sy = y * fh / dh;
        for x in 0..dw {
            let sx = x * fw / dw;
            let i = (sy * fw + sx) * 4;
            out[y * dw + x] = ((bytes[i] as u32) << 16) | ((bytes[i + 1] as u32) << 8) | bytes[i + 2] as u32;
        }
    }
    out
}

fn surface(fw: u32, fh: u32, seed: u64) -> Surface {
    let mut data = vec![0u8; (fw * fh * 4) as usize];
    let mut x = seed | 1;
    for b in data.iter_mut() {
        x ^= x << 13;
        x ^= x >> 7;
        x ^= x << 17;
        *b = x as u8;
    }
    Surface::from_rgba(fw, fh, data).unwrap()
}

proptest! {
    #[test]
    fn matches_reference_for_any_sizes(fw in 1u32..40, fh in 1u32..40, dw in 1usize..90, dh in 1usize..90, seed in any::<u64>()) {
        let s = surface(fw, fh, seed);
        let mut out = vec![0xdead_beefu32; dw * dh];
        to_xrgb_scaled(&s, &mut out, dw);
        prop_assert_eq!(out, reference(&s, dw, dh));
    }

    #[test]
    fn identity_size_matches_reference(fw in 1u32..60, fh in 1u32..60, seed in any::<u64>()) {
        let s = surface(fw, fh, seed);
        let mut out = vec![0u32; (fw * fh) as usize];
        to_xrgb_scaled(&s, &mut out, fw as usize);
        prop_assert_eq!(out, reference(&s, fw as usize, fh as usize));
    }
}

#[test]
fn common_real_world_ratios_match_reference() {
    // 1x, 2x (Retina), 3x, fractional upscale, downscale
    for (fw, fh, dw, dh) in
        [(64, 48, 64, 48), (64, 48, 128, 96), (64, 48, 192, 144), (64, 48, 100, 75), (64, 48, 40, 30)]
    {
        let s = surface(fw, fh, 42);
        let mut out = vec![0u32; dw * dh];
        to_xrgb_scaled(&s, &mut out, dw);
        assert_eq!(out, reference(&s, dw, dh), "{fw}x{fh} -> {dw}x{dh}");
    }
}

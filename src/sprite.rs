#![forbid(unsafe_code)]
//! Transformed blits: part of an image, scaled, rotated, flipped and faded, drawn with
//! nearest-neighbour sampling.
//!
//! This module defines exactly which destination pixels a transformed blit covers and which
//! source texel each one shows, in integer arithmetic, so the software and GPU renderers can
//! draw the same pixels. The rule:
//!
//! - The sprite is placed so that its *pivot* (a point in the shown part of the image, in pixels,
//!   default the top-left corner) lands on `(x, y)`; it is scaled by `scale_x`, `scale_y` about the
//!   pivot and turned by `angle` degrees clockwise on screen (y points down).
//! - A destination pixel is covered when its centre, mapped back into the image, falls inside the
//!   shown part. The mapping back is affine and computed in 48.16 fixed point: the four
//!   coefficients are rounded to 1/65536 once, and the value at the centre of the pixel under the
//!   position (`floor(x)`, `floor(y)`) is rounded once; every other pixel adds whole multiples of
//!   the coefficients, so there is no further rounding. The texel is the fixed-point value rounded
//!   down.
//! - Flipping mirrors the texel inside the shown part (`w - 1 - u`), so a flipped sprite is an
//!   exact mirror image and the pivot stays where it is on screen.
//! - Sines and cosines come from an in-house series, so the result is the same on every platform,
//!   and multiples of 90 degrees are exact.
//!
//! - Every 8-bit product rounds to nearest: `round(c * k / 255)` (255 is odd, so there are no
//!   ties), the same rounding the GPU blender does.
//! - A tint multiplies each texel's channels (`round(c * t / 255)`, alpha too), then the opacity
//!   multiplies the alpha the same way. [`BlendMode::Alpha`] mixes the result over the destination
//!   (straight-alpha "over": `round((s * a + d * (255 - a)) / 255)` per colour channel, alpha
//!   `a + round(da * (255 - a) / 255)`); [`BlendMode::Add`] adds `round(c * a / 255)` to each colour
//!   channel, saturating at 255, and combines alpha like "over" (so glows brighten what is under them).
//!
//! With the default options the result is identical to a plain blit at the pixel nearest `(x, y)`
//! (halves round down), so whole-number positions behave exactly like `blit`.
//!
//! ```
//! use brightkiln::{BlitOptions, Color, Surface};
//!
//! let mut image = Surface::new(4, 2);
//! image.fill(Color::new(255, 0, 0, 255));
//! let mut screen = Surface::new(8, 8);
//! let turned = BlitOptions { angle: 90.0, ..BlitOptions::default() };
//! screen.blit_ex(&image, 4.0, 2.0, &turned);
//! let red = screen.as_bytes().chunks(4).filter(|p| p[0] == 255).count();
//! assert_eq!(red, 8); // all eight pixels, now two wide and four tall
//! ```

use crate::surface::{Color, Rect};

/// How drawn pixels combine with the pixels already there.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum BlendMode {
    /// Straight-alpha "over": the usual see-through mix.
    #[default]
    Alpha,
    /// Additive: colour times alpha is added to the destination, saturating at 255. Good for fire,
    /// sparks and glows.
    Add,
}

/// Fraction bits of the fixed-point texel coordinates.
pub(crate) const FRAC: u32 = 16;
const ONE: f64 = (1u64 << FRAC) as f64;
/// The smallest scale that draws (1/1024, exactly); smaller scales, or ones that are not finite, draw nothing.
pub const BK_MIN_SCALE: f32 = 0.000_976_562_5;
/// The largest scale that draws (1024); larger scales draw nothing.
pub const BK_MAX_SCALE: f32 = 1024.0;
/// Positions and pivots must lie closer to the origin than this (2^31); anything further draws nothing.
pub const BK_MAX_COORD: f32 = 2_147_483_648.0;

/// How [`crate::Surface::blit_ex`] draws an image. `Default` draws the whole image unchanged with its
/// top-left corner at the position, exactly like a plain blit.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct BlitOptions {
    /// The part of the source to draw (clipped to the source); `None` for all of it.
    pub area: Option<Rect>,
    /// The point of the shown part, in its pixels, that lands on the position and that scaling
    /// and rotation turn about. `(0.0, 0.0)` is the top-left corner, `(w / 2, h / 2)` the centre.
    pub pivot: (f32, f32),
    /// Horizontal and vertical scale (1.0 is the image's own size).
    pub scale: (f32, f32),
    /// Rotation in degrees, clockwise on screen.
    pub angle: f32,
    /// Mirror left to right / top to bottom.
    pub flip_x: bool,
    /// Mirror top to bottom.
    pub flip_y: bool,
    /// Opacity multiplied into the image's own alpha (255 leaves it unchanged).
    pub alpha: u8,
    /// Colour multiplied into every texel, alpha included (white, the default, leaves it unchanged).
    pub tint: Color,
    /// How the pixels combine with the destination ([`BlendMode::Alpha`] by default).
    pub blend: BlendMode,
}

impl Default for BlitOptions {
    fn default() -> Self {
        Self {
            area: None,
            pivot: (0.0, 0.0),
            scale: (1.0, 1.0),
            angle: 0.0,
            flip_x: false,
            flip_y: false,
            alpha: 255,
            tint: WHITE,
            blend: BlendMode::Alpha,
        }
    }
}

/// The tint that changes nothing.
/// `round(v / 255)` for `0 <= v <= 65025` without a division (never a tie, since 255 is odd): the
/// one rounding rule every software blend uses, matching the GPU blender.
#[inline(always)]
pub(crate) fn div255(v: u32) -> u32 {
    let t = v + 128;
    (t + (t >> 8)) >> 8
}

/// `round(a * b / 255)` for 8-bit `a` and `b`.
#[inline(always)]
pub(crate) fn mul255(a: u32, b: u32) -> u32 {
    div255(a * b)
}

pub(crate) const WHITE: Color = Color::new(255, 255, 255, 255);

/// One row of covered pixels: destination `x0..x1` on row `y`; at `x0` the fixed-point texel is
/// `(u, v)`, and each step right adds `(du, dv)` (the plan's `a`, `c`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Span {
    pub y: i64,
    pub x0: i64,
    pub x1: i64,
    pub u: i64,
    pub v: i64,
}

/// A transformed blit reduced to integers: everything both renderers need.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct Plan {
    /// The shown part of the source, inside its bounds and not empty.
    pub area: (i64, i64, i64, i64), // x, y, w, h
    pub flip_x: bool,
    pub flip_y: bool,
    pub alpha: u8,
    pub tint: Color,
    pub blend: BlendMode,
    /// Fixed-point texel at the centre of the reference pixel `(ox, oy)`.
    ou: i64,
    ov: i64,
    ox: i64,
    oy: i64,
    /// d(u)/dx, d(u)/dy, d(v)/dx, d(v)/dy in fixed point.
    pub a: i64,
    pub b: i64,
    pub c: i64,
    pub d: i64,
    /// Rows to look at (`y0..y1`), already limited to the clip.
    y0: i64,
    y1: i64,
    /// Destination clip, `x0..x1`.
    cx0: i64,
    cx1: i64,
}

/// `(sin, cos)` of `deg` degrees, the same on every platform; exact at multiples of 90.
pub(crate) fn sin_cos_deg(deg: f64) -> (f64, f64) {
    let r = deg.rem_euclid(360.0);
    let q = (r / 90.0).floor();
    let t = r - q * 90.0;
    let (s, c) = if t == 0.0 {
        (0.0, 1.0)
    } else {
        // Taylor series on [0, pi/2): 30 terms leave the error far below f64 rounding.
        let x = t * (std::f64::consts::PI / 180.0);
        let x2 = x * x;
        let (mut s, mut c) = (0.0, 0.0);
        let (mut ts, mut tc) = (x, 1.0);
        for n in 0..15 {
            s += ts;
            c += tc;
            let k = (2 * n + 2) as f64;
            ts = -ts * x2 / (k * (k + 1.0));
            tc = -tc * x2 / ((k - 1.0) * k);
        }
        (s, c)
    };
    match q as i32 {
        0 => (s, c),
        1 => (c, -s),
        2 => (-s, -c),
        _ => (-c, s),
    }
}

fn fixed(v: f64) -> i64 {
    (v * ONE).round() as i64
}

impl Plan {
    /// Reduce a transformed blit of a `src_w` x `src_h` image at `(x, y)` to integers, or `None`
    /// when nothing would be drawn. `clip` is the destination's clip rectangle `(x0, y0, x1, y1)`.
    pub(crate) fn new(
        src_w: u32,
        src_h: u32,
        x: f32,
        y: f32,
        o: &BlitOptions,
        clip: (i64, i64, i64, i64),
    ) -> Option<Self> {
        let (cx0, cy0, cx1, cy1) = clip;
        if cx0 >= cx1 || cy0 >= cy1 || o.alpha == 0 || o.tint.a == 0 {
            return None;
        }
        let area = match o.area {
            None => (0, 0, src_w as i64, src_h as i64),
            Some(r) => {
                let (x0, y0) = ((r.x as i64).max(0), (r.y as i64).max(0));
                let x1 = (r.x as i64 + r.w.max(0) as i64).min(src_w as i64);
                let y1 = (r.y as i64 + r.h.max(0) as i64).min(src_h as i64);
                (x0, y0, x1 - x0, y1 - y0)
            }
        };
        if area.2 <= 0 || area.3 <= 0 {
            return None;
        }
        let ok_coord = |v: f32| v.is_finite() && v.abs() < BK_MAX_COORD;
        let ok_scale = |v: f32| v.is_finite() && (BK_MIN_SCALE..=BK_MAX_SCALE).contains(&v);
        if !(ok_coord(x) && ok_coord(y) && ok_coord(o.pivot.0) && ok_coord(o.pivot.1)) {
            return None;
        }
        if !(ok_scale(o.scale.0) && ok_scale(o.scale.1) && o.angle.is_finite()) {
            return None;
        }
        let (s, c) = sin_cos_deg(o.angle as f64);
        let (sx, sy) = (o.scale.0 as f64, o.scale.1 as f64);
        // Back from the screen into the image: u = px + (c*dx + s*dy)/sx, v = py + (-s*dx + c*dy)/sy.
        let (fa, fb, fc, fd) = (c / sx, s / sx, -s / sy, c / sy);
        let (a, b, cc, d) = (fixed(fa), fixed(fb), fixed(fc), fixed(fd));
        let (x, y) = (x as f64, y as f64);
        let (ox, oy) = (x.floor(), y.floor());
        let (dx, dy) = (ox + 0.5 - x, oy + 0.5 - y); // the reference pixel's centre, from the position
        let ou = fixed(o.pivot.0 as f64 + fa * dx + fb * dy);
        let ov = fixed(o.pivot.1 as f64 + fc * dx + fd * dy);
        let (ox, oy) = (ox as i64, oy as i64);

        // Rows the shown part can reach: invert the integer map at the area's corners (a margin of
        // two rows covers the floating point here; rows outside the shape just come out empty).
        let det = a as f64 * d as f64 - b as f64 * cc as f64;
        if det == 0.0 {
            return None;
        }
        let (wf, hf) = ((area.2 << FRAC) as f64, (area.3 << FRAC) as f64);
        let mut ymin = f64::INFINITY;
        let mut ymax = f64::NEG_INFINITY;
        for (u, v) in [(0.0, 0.0), (wf, 0.0), (0.0, hf), (wf, hf)] {
            let (du, dv) = (u - ou as f64, v - ov as f64);
            let ry = (a as f64 * dv - cc as f64 * du) / det; // rows from oy
            ymin = ymin.min(ry);
            ymax = ymax.max(ry);
        }
        let y0 = ((oy as f64 + ymin).floor() - 2.0).max(cy0 as f64) as i64;
        let y1 = ((oy as f64 + ymax).ceil() + 3.0).min(cy1 as f64) as i64;
        if y0 >= y1 {
            return None;
        }
        Some(Self {
            area,
            flip_x: o.flip_x,
            flip_y: o.flip_y,
            alpha: o.alpha,
            tint: o.tint,
            blend: o.blend,
            ou,
            ov,
            ox,
            oy,
            a,
            b,
            c: cc,
            d,
            y0,
            y1,
            cx0,
            cx1,
        })
    }

    /// Reduce drawing the `area` of a `src_w` x `src_h` image stretched over the whole destination rectangle `dst`
    /// to integers (how tiles draw), or `None` when nothing would be drawn. The steps are exact integers
    /// (`(size << FRAC) / dst size`, sampling at pixel centres), and every pixel drawn lies inside `dst`, so
    /// rectangles that share an edge never overlap or leave a gap. With `diag` the image is mirrored about its
    /// main diagonal first (its x runs down the rectangle), then `flip_x` / `flip_y` mirror the result.
    #[allow(clippy::too_many_arguments)]
    pub(crate) fn to_rect(
        src_w: u32,
        src_h: u32,
        area: Rect,
        dst: Rect,
        flip_x: bool,
        flip_y: bool,
        diag: bool,
        alpha: u8,
        clip: (i64, i64, i64, i64),
    ) -> Option<Self> {
        let (x0, y0) = ((area.x as i64).max(0), (area.y as i64).max(0));
        let x1 = (area.x as i64 + area.w.max(0) as i64).min(src_w as i64);
        let y1 = (area.y as i64 + area.h.max(0) as i64).min(src_h as i64);
        let area = (x0, y0, x1 - x0, y1 - y0);
        if area.2 <= 0 || area.3 <= 0 || dst.w <= 0 || dst.h <= 0 || alpha == 0 {
            return None;
        }
        let (dx, dy, dw, dh) = (dst.x as i64, dst.y as i64, dst.w as i64, dst.h as i64);
        let (cx0, cx1) = (clip.0.max(dx), clip.2.min(dx + dw));
        let (ry0, ry1) = (clip.1.max(dy), clip.3.min(dy + dh));
        if cx0 >= cx1 || ry0 >= ry1 {
            return None;
        }
        let (wl, hl) = (area.2 << FRAC, area.3 << FRAC);
        // Source x follows screen x (or screen y with `diag`), source y the other one.
        let (along_x, along_y) = if diag { (dh, dw) } else { (dw, dh) };
        let (su, sv) = (wl / along_x, hl / along_y);
        let (ou, ov) = (wl / (2 * along_x), hl / (2 * along_y));
        let (a, b, c, d) = if diag { (0, su, sv, 0) } else { (su, 0, 0, sv) };
        // After the swap a screen-axis flip mirrors the other source axis.
        let (fx, fy) = if diag { (flip_y, flip_x) } else { (flip_x, flip_y) };
        Some(Self {
            area,
            flip_x: fx,
            flip_y: fy,
            alpha,
            tint: WHITE,
            blend: BlendMode::Alpha,
            ou,
            ov,
            ox: dx,
            oy: dy,
            a,
            b,
            c,
            d,
            y0: ry0,
            y1: ry1,
            cx0,
            cx1,
        })
    }

    /// The reference pixel and its fixed-point texel: `(ox, oy, ou, ov)`. Texel at pixel `(x, y)` is
    /// `(ou + (x - ox) * a + (y - oy) * b, ov + (x - ox) * c + (y - oy) * d)`.
    #[cfg_attr(not(feature = "gpu"), allow(dead_code))] // used by the GPU renderer
    pub(crate) fn origin(&self) -> (i64, i64, i64, i64) {
        (self.ox, self.oy, self.ou, self.ov)
    }

    /// The destination clip of this plan, `(x0, y0, x1, y1)` (rows already limited).
    #[cfg_attr(not(feature = "gpu"), allow(dead_code))] // used by the GPU renderer
    pub(crate) fn bounds(&self) -> (i64, i64, i64, i64) {
        (self.cx0, self.y0, self.cx1, self.y1)
    }

    /// The covered pixels of row `y`, or `None` if there are none.
    pub(crate) fn span(&self, y: i64) -> Option<Span> {
        let ry = (y - self.oy) as i128;
        let ub = self.ou as i128 + ry * self.b as i128; // at x = ox
        let vb = self.ov as i128 + ry * self.d as i128;
        let (wl, hl) = ((self.area.2 as i128) << FRAC, (self.area.3 as i128) << FRAC);
        let (k0, k1) = steps_inside(ub, self.a as i128, wl)?;
        let (m0, m1) = steps_inside(vb, self.c as i128, hl)?;
        let lo = k0.max(m0).max((self.cx0 - self.ox) as i128);
        let hi = k1.min(m1).min((self.cx1 - self.ox) as i128);
        if lo >= hi {
            return None;
        }
        Some(Span {
            y,
            x0: self.ox + lo as i64,
            x1: self.ox + hi as i64,
            u: (ub + lo * self.a as i128) as i64,
            v: (vb + lo * self.c as i128) as i64,
        })
    }

    /// Every non-empty row, top to bottom.
    pub(crate) fn spans(&self) -> impl Iterator<Item = Span> + '_ {
        (self.y0..self.y1).filter_map(move |y| self.span(y))
    }

    /// The source pixel for a fixed-point texel that lies inside the shown part.
    #[inline]
    pub(crate) fn texel(&self, u: i64, v: i64) -> (i64, i64) {
        let (mut tu, mut tv) = (u >> FRAC, v >> FRAC);
        if self.flip_x {
            tu = self.area.2 - 1 - tu;
        }
        if self.flip_y {
            tv = self.area.3 - 1 - tv;
        }
        (self.area.0 + tu, self.area.1 + tv)
    }
}

/// The integers `k` (as a half-open range) with `0 <= base + k * step < limit`, or `None`.
fn steps_inside(base: i128, step: i128, limit: i128) -> Option<(i128, i128)> {
    const ALL: (i128, i128) = (i64::MIN as i128, i64::MAX as i128);
    let r = if step == 0 {
        if (0..limit).contains(&base) {
            ALL
        } else {
            return None;
        }
    } else if step > 0 {
        // k >= ceil(-base / step), k < ceil((limit - base) / step)
        (ceil_div(-base, step), ceil_div(limit - base, step))
    } else {
        let n = -step;
        // base - k*n >= 0  <=>  k <= floor(base / n);  base - k*n < limit  <=>  k > (base - limit) / n
        (floor_div(base - limit, n) + 1, floor_div(base, n) + 1)
    };
    (r.0 < r.1).then_some(r)
}

fn floor_div(a: i128, b: i128) -> i128 {
    a.div_euclid(b) // b > 0
}

fn ceil_div(a: i128, b: i128) -> i128 {
    -(-a).div_euclid(b)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn div255_rounds_to_nearest() {
        for v in 0..=65025u32 {
            assert_eq!(div255(v), (v + 127) / 255, "v={v}");
            assert_eq!(div255(v), (v as f64 / 255.0).round() as u32, "v={v}");
        }
        assert_eq!(mul255(255, 255), 255);
        assert_eq!(mul255(128, 128), 64);
        assert_eq!(mul255(1, 128), 1);
    }

    #[test]
    fn sin_cos_matches_std_and_is_exact_on_quarters() {
        for i in -3600..=3600 {
            let deg = i as f64 * 0.37;
            let (s, c) = sin_cos_deg(deg);
            let r = deg.to_radians();
            assert!((s - r.sin()).abs() < 1e-14 && (c - r.cos()).abs() < 1e-14, "{deg}");
        }
        for (deg, sc) in [(0.0, (0.0, 1.0)), (90.0, (1.0, 0.0)), (180.0, (0.0, -1.0)), (270.0, (-1.0, 0.0))] {
            assert_eq!(sin_cos_deg(deg), sc);
            assert_eq!(sin_cos_deg(deg - 720.0), sc);
        }
    }

    #[test]
    fn steps_inside_is_exact() {
        for base in -40i128..40 {
            for step in -7i128..=7 {
                for limit in 1i128..12 {
                    let want: Vec<i128> = (-60..60).filter(|k| (0..limit).contains(&(base + k * step))).collect();
                    let got: Vec<i128> = match steps_inside(base, step, limit) {
                        Some((a, b)) => (a.max(-60)..b.min(60)).collect(),
                        None => vec![],
                    };
                    assert_eq!(got, want, "base {base} step {step} limit {limit}");
                }
            }
        }
    }

    #[test]
    fn rejects_what_draws_nothing() {
        let clip = (0, 0, 100, 100);
        let o = BlitOptions::default();
        assert!(Plan::new(4, 4, 0.0, 0.0, &o, clip).is_some());
        assert!(Plan::new(0, 4, 0.0, 0.0, &o, clip).is_none());
        assert!(Plan::new(4, 4, f32::NAN, 0.0, &o, clip).is_none());
        assert!(Plan::new(4, 4, 3e9, 0.0, &o, clip).is_none());
        assert!(Plan::new(4, 4, 0.0, 0.0, &o, (5, 5, 5, 9)).is_none());
        for bad in [0.0, -1.0, 2000.0, f32::INFINITY, 1e-4] {
            assert!(Plan::new(4, 4, 0.0, 0.0, &BlitOptions { scale: (bad, 1.0), ..o }, clip).is_none(), "{bad}");
        }
        assert!(Plan::new(4, 4, 0.0, 0.0, &BlitOptions { alpha: 0, ..o }, clip).is_none());
        assert!(Plan::new(4, 4, 0.0, 0.0, &BlitOptions { angle: f32::NAN, ..o }, clip).is_none());
        let off = Rect { x: 4, y: 0, w: 3, h: 3 };
        assert!(Plan::new(4, 4, 0.0, 0.0, &BlitOptions { area: Some(off), ..o }, clip).is_none());
    }

    /// Every covered pixel's centre really maps inside the area, every uncovered one outside,
    /// checked against the per-pixel formula with no span logic.
    #[test]
    fn spans_equal_per_pixel_test() {
        let clip = (0, 0, 64, 48);
        let mut n = 0;
        for &(angle, sx, sy) in
            &[(0.0, 1.0, 1.0), (33.0, 1.3, 0.7), (-121.5, 2.0, 2.0), (90.0, 0.5, 3.0), (200.0, 0.3, 0.3)]
        {
            for &(x, y) in &[(20.3f32, 17.8f32), (-3.0, 5.5), (63.9, 47.1)] {
                let o = BlitOptions { scale: (sx, sy), angle, pivot: (4.5, 3.0), ..Default::default() };
                let p = Plan::new(9, 6, x, y, &o, clip).unwrap();
                let mut covered = std::collections::HashSet::new();
                for s in p.spans() {
                    for xx in s.x0..s.x1 {
                        covered.insert((xx, s.y));
                    }
                }
                for py in -10..60i64 {
                    for px in -10..80i64 {
                        let u = p.ou as i128 + (px - p.ox) as i128 * p.a as i128 + (py - p.oy) as i128 * p.b as i128;
                        let v = p.ov as i128 + (px - p.ox) as i128 * p.c as i128 + (py - p.oy) as i128 * p.d as i128;
                        let inside = (0..(9i128 << FRAC)).contains(&u)
                            && (0..(6i128 << FRAC)).contains(&v)
                            && (0..64).contains(&px)
                            && (0..48).contains(&py);
                        assert_eq!(covered.contains(&(px, py)), inside, "{angle} {sx} {sy} at {px},{py}");
                        n += inside as usize;
                    }
                }
            }
        }
        assert!(n > 500);
    }
}

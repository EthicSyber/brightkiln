#![forbid(unsafe_code)]
//! Safe software surface: RGBA8, row-major, origin top-left.
//! Every drawing call accepts arbitrary i32 coordinates; clipping is done in i64/f64
//! so extreme values can neither overflow nor cause long loops.

use crate::sprite::div255;

/// Largest surface we will allocate, in pixels (2^28 px = 1 GiB of RGBA).
pub const BK_MAX_PIXELS: u64 = 1 << 28;

/// A straight-alpha RGBA colour, 8 bits per channel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Color {
    /// Red.
    pub r: u8,
    /// Green.
    pub g: u8,
    /// Blue.
    pub b: u8,
    /// Alpha (0 transparent, 255 opaque).
    pub a: u8,
}

impl Color {
    /// A colour from its channels.
    pub const fn new(r: u8, g: u8, b: u8, a: u8) -> Self {
        Self { r, g, b, a }
    }
    /// 0xRRGGBBAA
    pub fn from_u32(v: u32) -> Self {
        Self::new((v >> 24) as u8, (v >> 16) as u8, (v >> 8) as u8, v as u8)
    }
    /// The colour as `0xRRGGBBAA`.
    pub fn to_u32(self) -> u32 {
        ((self.r as u32) << 24) | ((self.g as u32) << 16) | ((self.b as u32) << 8) | self.a as u32
    }
}

/// A rectangle of whole pixels: top-left corner (`x`, `y`), width `w` and height `h`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Rect {
    /// Left edge.
    pub x: i32,
    /// Top edge.
    pub y: i32,
    /// Width.
    pub w: i32,
    /// Height.
    pub h: i32,
}

/// The part of `r` inside the edges `(x0, y0, x1, y1)`.
pub(crate) fn cut(r: Rect, (x0, y0, x1, y1): (i64, i64, i64, i64)) -> Option<Rect> {
    let (l, t) = (i64::from(r.x).max(x0), i64::from(r.y).max(y0));
    let (w, h) = ((i64::from(r.x) + i64::from(r.w)).min(x1) - l, (i64::from(r.y) + i64::from(r.h)).min(y1) - t);
    // inside the edges of a surface, so every number fits
    (w > 0 && h > 0).then_some(Rect { x: l as i32, y: t as i32, w: w as i32, h: h as i32 })
}

/// The alpha a pixel gets of `c` when a path covers `cov` of it: the same in both renderers.
pub(crate) fn path_alpha(cov: f32, c: Color) -> u8 {
    crate::sprite::mul255((cov.clamp(0.0, 1.0) * 255.0).round() as u32, u32::from(c.a)) as u8
}

/// An RGBA image in memory that the software renderer draws on, with a clip rectangle.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Surface {
    w: u32,
    h: u32,
    px: Vec<u8>,
    /// Drawing is limited to `clip.0..clip.2` x `clip.1..clip.3`, always inside the surface.
    clip: (u32, u32, u32, u32),
}

impl Surface {
    /// Allocate a transparent surface, or `None` if the size is zero-overflowing/too large.
    pub fn try_new(w: u32, h: u32) -> Option<Self> {
        let n = (w as u64).checked_mul(h as u64)?;
        if n > BK_MAX_PIXELS {
            return None;
        }
        Some(Self { w, h, px: vec![0; n as usize * 4], clip: (0, 0, w, h) })
    }

    /// Panicking convenience for tests/examples; prefer `try_new` at API boundaries.
    ///
    /// ```
    /// use brightkiln::{Color, Rect, Surface};
    ///
    /// let (black, green) = (Color::new(0, 0, 0, 255), Color::new(0, 255, 0, 255));
    /// let mut s = Surface::new(64, 48); // transparent black
    /// s.fill(black);
    /// s.rect(Rect { x: -10, y: 4, w: 20, h: 8 }, green); // what falls outside is left out
    /// s.circle(40, 24, 10, Color::new(255, 255, 255, 128)); // half see-through: blended
    /// assert_eq!(s.get(9, 4), Some(green));
    /// assert_eq!(s.get(40, 24), Some(Color::new(128, 128, 128, 255)));
    /// assert_eq!(s.get(64, 0), None);
    /// ```
    pub fn new(w: u32, h: u32) -> Self {
        Self::try_new(w, h).expect("surface too large")
    }

    /// A surface from `w * h * 4` bytes of RGBA; `None` if the length does not match or it is too large.
    pub fn from_rgba(w: u32, h: u32, data: Vec<u8>) -> Option<Self> {
        let n = (w as u64).checked_mul(h as u64)?;
        if n > BK_MAX_PIXELS || data.len() as u64 != n * 4 {
            return None;
        }
        Some(Self { w, h, px: data, clip: (0, 0, w, h) })
    }

    /// Change the size in place, keeping the pixels that still fit (top-left aligned); new pixels are transparent.
    /// The clip is reset to the whole surface. Returns `false`, changing nothing, if the new size is too large
    /// (see [`BK_MAX_PIXELS`]).
    ///
    /// ```
    /// use brightkiln::{Color, Surface};
    /// let mut s = Surface::new(2, 2);
    /// s.fill(Color::new(255, 0, 0, 255));
    /// assert!(s.resize(3, 1));
    /// assert_eq!((s.width(), s.height()), (3, 1));
    /// assert_eq!(s.get(1, 0), Some(Color::new(255, 0, 0, 255))); // kept
    /// assert_eq!(s.get(2, 0), Some(Color::new(0, 0, 0, 0))); // new
    /// ```
    pub fn resize(&mut self, w: u32, h: u32) -> bool {
        let Some(n) = (w as u64).checked_mul(h as u64) else { return false };
        if n > BK_MAX_PIXELS {
            return false;
        }
        if (w, h) != (self.w, self.h) {
            let mut px = vec![0u8; n as usize * 4];
            let (cw, ch) = (self.w.min(w) as usize * 4, self.h.min(h) as usize);
            for y in 0..ch {
                let (s, d) = (y * self.w as usize * 4, y * w as usize * 4);
                px[d..d + cw].copy_from_slice(&self.px[s..s + cw]);
            }
            (self.w, self.h, self.px) = (w, h, px);
        }
        self.clip = (0, 0, w, h);
        true
    }

    /// Width in pixels.
    pub fn width(&self) -> u32 {
        self.w
    }
    /// Height in pixels.
    pub fn height(&self) -> u32 {
        self.h
    }
    /// The pixels as RGBA bytes, row by row.
    pub fn as_bytes(&self) -> &[u8] {
        &self.px
    }

    /// Limit all drawing (including `fill` and blits) to `r`, cut to the surface; `None` lifts the
    /// limit. Reading pixels is not limited.
    pub fn set_clip(&mut self, r: Option<Rect>) {
        self.clip = match r {
            None => (0, 0, self.w, self.h),
            Some(r) => {
                let (w, h) = (self.w as i64, self.h as i64);
                let x0 = (r.x as i64).clamp(0, w);
                let y0 = (r.y as i64).clamp(0, h);
                let x1 = (r.x as i64 + r.w.max(0) as i64).clamp(x0, w);
                let y1 = (r.y as i64 + r.h.max(0) as i64).clamp(y0, h);
                (x0 as u32, y0 as u32, x1 as u32, y1 as u32)
            }
        };
    }

    /// The clip rectangle (the whole surface when there is none).
    pub fn clip(&self) -> Rect {
        let (x0, y0, x1, y1) = self.clip;
        Rect { x: x0 as i32, y: y0 as i32, w: (x1 - x0) as i32, h: (y1 - y0) as i32 }
    }

    pub(crate) fn clip_i64(&self) -> (i64, i64, i64, i64) {
        let (x0, y0, x1, y1) = self.clip;
        (x0 as i64, y0 as i64, x1 as i64, y1 as i64)
    }

    /// Index of a pixel that may be drawn on (inside the clip).
    fn idx_draw(&self, x: i64, y: i64) -> Option<usize> {
        let (x0, y0, x1, y1) = self.clip_i64();
        if x < x0 || y < y0 || x >= x1 || y >= y1 {
            None
        } else {
            Some((y as usize * self.w as usize + x as usize) * 4)
        }
    }

    fn idx(&self, x: i64, y: i64) -> Option<usize> {
        if x < 0 || y < 0 || x >= self.w as i64 || y >= self.h as i64 {
            None
        } else {
            Some((y as usize * self.w as usize + x as usize) * 4)
        }
    }

    /// The pixel at (`x`, `y`) exactly as stored; `None` outside the surface.
    pub fn get(&self, x: i32, y: i32) -> Option<Color> {
        self.idx(x as i64, y as i64).map(|i| Color::new(self.px[i], self.px[i + 1], self.px[i + 2], self.px[i + 3]))
    }

    /// Set every pixel inside the clip to `c` (no blending).
    pub fn fill(&mut self, c: Color) {
        let (x0, y0, x1, y1) = self.clip;
        let w = self.w as usize;
        for y in y0 as usize..y1 as usize {
            for p in self.px[(y * w + x0 as usize) * 4..(y * w + x1 as usize) * 4].chunks_exact_mut(4) {
                p.copy_from_slice(&[c.r, c.g, c.b, c.a]);
            }
        }
    }

    /// Alpha-blended write; out of bounds is a silent no-op.
    pub fn set(&mut self, x: i32, y: i32, c: Color) {
        self.set_i64(x as i64, y as i64, c);
    }

    fn set_i64(&mut self, x: i64, y: i64, c: Color) {
        if let Some(i) = self.idx_draw(x, y) {
            let out = if c.a == 255 {
                c
            } else if c.a == 0 {
                return;
            } else {
                blend(c, Color::new(self.px[i], self.px[i + 1], self.px[i + 2], self.px[i + 3]))
            };
            self.px[i..i + 4].copy_from_slice(&[out.r, out.g, out.b, out.a]);
        }
    }

    /// Fill the span [x0, x1) on row y, clipped.
    fn hspan(&mut self, y: i64, x0: i64, x1: i64, c: Color) {
        let (cx0, cy0, cx1, cy1) = self.clip_i64();
        if y < cy0 || y >= cy1 {
            return;
        }
        let (x0, x1) = (x0.max(cx0), x1.min(cx1));
        if x0 >= x1 {
            return;
        }
        if c.a == 255 {
            // fast path: opaque spans are a straight memory fill
            let start = (y as usize * self.w as usize + x0 as usize) * 4;
            let end = start + (x1 - x0) as usize * 4;
            for px in self.px[start..end].chunks_exact_mut(4) {
                px.copy_from_slice(&[c.r, c.g, c.b, c.a]);
            }
        } else {
            for x in x0..x1 {
                self.set_i64(x, y, c);
            }
        }
    }

    /// Fills a rectangle (inside the clip) with `c`, blending it over what is there.
    pub fn rect(&mut self, r: Rect, c: Color) {
        self.rect64(r.x as i64, r.y as i64, r.w.max(0) as i64, r.h.max(0) as i64, c);
    }

    fn rect64(&mut self, x: i64, y: i64, w: i64, h: i64, c: Color) {
        for row in y.max(0)..(y + h).min(self.h as i64) {
            self.hspan(row, x, x + w, c);
        }
    }

    /// Rectangle outline drawn inward with the given thickness.
    pub fn rect_outline(&mut self, r: Rect, thickness: i32, c: Color) {
        for (x, y, w, h) in outline_rects(r, thickness) {
            self.rect64(x, y, w, h, c);
        }
    }

    /// Bresenham line; endpoints are clipped to the surface first (Liang-Barsky).
    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: Color) {
        for (x, y) in LinePixels::new(x0, y0, x1, y1, self.w, self.h) {
            self.set_i64(x, y, c);
        }
    }

    /// Line with a pixel width, drawn as a filled quad. Width <= 1 falls back to `line`.
    pub fn line_thick(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, width: f32, c: Color) {
        match thick_line(x0, y0, x1, y1, width) {
            ThickLine::Skip => {}
            ThickLine::Plain => self.line(x0, y0, x1, y1, c),
            ThickLine::Quad(q) => self.polygon_f(&q, c),
        }
    }

    /// Filled circle, clipped to the visible rows.
    pub fn circle(&mut self, cx: i32, cy: i32, r: i32, c: Color) {
        for (y, x0, x1) in circle_spans(cx, cy, r, self.h) {
            self.hspan(y, x0, x1, c);
        }
    }

    /// One-pixel-wide circle outline (pixels whose centre lies within 0.5 of radius r).
    pub fn circle_outline(&mut self, cx: i32, cy: i32, r: i32, c: Color) {
        for (y, x0, x1) in circle_outline_spans(cx, cy, r, self.h) {
            self.hspan(y, x0, x1, c);
        }
    }

    /// Even-odd filled polygon from integer vertices.
    pub fn polygon(&mut self, pts: &[(i32, i32)], c: Color) {
        let f: Vec<(f64, f64)> = pts.iter().map(|&(x, y)| (x as f64, y as f64)).collect();
        self.polygon_f(&f, c);
    }

    /// Fills a [`Path`](crate::imaging::path::Path) (lines, Bézier curves, ellipses) with smooth edges: a pixel at the edge gets as much of `c` as
    /// the path covers of it. Pixel (x, y) is the square from (x, y) to (x + 1, y + 1). A path with an [error](crate::imaging::path::Path::check)
    /// draws nothing. For a smooth line, fill what [`Path::stroked`](crate::imaging::path::Path::stroked) gives. (0.39)
    ///
    /// ```
    /// use brightkiln::imaging::path::{Cap, LineStyle, Path};
    /// use brightkiln::{Color, Surface};
    ///
    /// let (white, blue) = (Color::new(255, 255, 255, 255), Color::new(0, 0, 255, 255));
    /// let mut s = Surface::new(40, 40);
    /// s.fill(white);
    /// let mut disc = Path::new();
    /// disc.ellipse(4.5, 4.5, 20.0, 20.0);
    /// s.fill_path(&disc, blue);
    /// let mut line = Path::new();
    /// line.move_to(5.0, 35.0);
    /// line.line_to(35.0, 30.0);
    /// let mut style = LineStyle::new(2.5);
    /// style.cap = Cap::Round;
    /// s.fill_path(&line.stroked(&style), blue);
    /// assert_eq!(s.get(14, 14), Some(blue));
    /// let edge = s.get(4, 14).unwrap(); // half covered
    /// assert!(edge.r > 100 && edge.r < 150 && edge.b == 255);
    /// ```
    pub fn fill_path(&mut self, path: &crate::imaging::path::Path, c: Color) {
        let Some(r) = path.bounds().and_then(|b| cut(b, self.clip_i64())) else { return };
        if c.a == 0 {
            return;
        }
        // A path that costs too much to draw is left out, as one with an error is.
        let _ = crate::imaging::path::rows(path, r, true, |y, cov| {
            for (x, a) in cov.iter().map(|&v| path_alpha(v, c)).enumerate().filter(|&(_, a)| a > 0) {
                self.set_i64(i64::from(r.x) + x as i64, i64::from(r.y) + y as i64, Color::new(c.r, c.g, c.b, a));
            }
            Ok(())
        });
    }

    fn polygon_f(&mut self, pts: &[(f64, f64)], c: Color) {
        for (y, x0, x1) in polygon_spans(pts, self.h as i64) {
            self.hspan(y, x0, x1, c);
        }
    }

    /// Copy `src` onto self at (dx, dy), alpha-blended, clipped. Works row by row:
    /// opaque source pixels are copied, fully transparent ones skipped, the rest blended.
    pub fn blit(&mut self, src: &Surface, dx: i32, dy: i32) {
        let (dx, dy) = (dx as i64, dy as i64);
        let (cx0, cy0, cx1, cy1) = self.clip_i64();
        let sx0 = (cx0 - dx).max(0);
        let sx1 = (cx1 - dx).min(src.w as i64);
        let sy0 = (cy0 - dy).max(0);
        let sy1 = (cy1 - dy).min(src.h as i64);
        if sx0 >= sx1 || sy0 >= sy1 {
            return;
        }
        let n = (sx1 - sx0) as usize * 4;
        for sy in sy0..sy1 {
            let s_start = (sy as usize * src.w as usize + sx0 as usize) * 4;
            let d_start = ((dy + sy) as usize * self.w as usize + (dx + sx0) as usize) * 4;
            let s_row = &src.px[s_start..s_start + n];
            let d_row = &mut self.px[d_start..d_start + n];
            for (sp, dp) in s_row.chunks_exact(4).zip(d_row.chunks_exact_mut(4)) {
                match sp[3] {
                    0 => {}
                    255 => dp.copy_from_slice(sp),
                    _ => {
                        let out = blend(Color::new(sp[0], sp[1], sp[2], sp[3]), Color::new(dp[0], dp[1], dp[2], dp[3]));
                        dp.copy_from_slice(&[out.r, out.g, out.b, out.a]);
                    }
                }
            }
        }
    }

    /// Draw `src` (or part of it) at `(x, y)`, scaled, rotated, flipped and faded as `opts` says,
    /// alpha-blended and clipped. See [`crate::sprite`] for exactly which pixels are drawn; with the
    /// default options this is the same as `blit` at the nearest whole pixel (halves round down). Options that cannot be
    /// drawn (a scale outside 1/1024..1024, anything not finite, an empty area) draw nothing.
    pub fn blit_ex(&mut self, src: &Surface, x: f32, y: f32, opts: &crate::sprite::BlitOptions) {
        let Some(plan) = crate::sprite::Plan::new(src.w, src.h, x, y, opts, self.clip_i64()) else { return };
        self.draw_plan(src, &plan);
    }

    /// Draw the pixels of a plan from `src` (shared by `blit_ex` and tile drawing).
    pub(crate) fn draw_plan(&mut self, src: &Surface, plan: &crate::sprite::Plan) {
        if plan.tint != crate::sprite::WHITE || plan.blend != crate::sprite::BlendMode::Alpha {
            return self.draw_plan_tinted(src, plan);
        }
        let (sw, dw) = (src.w as usize, self.w as usize);
        let fade = plan.alpha as u32;
        for s in plan.spans() {
            let (mut u, mut v) = (s.u, s.v);
            let row = s.y as usize * dw;
            for x in s.x0..s.x1 {
                let (tx, ty) = plan.texel(u, v);
                u += plan.a;
                v += plan.c;
                let si = (ty as usize * sw + tx as usize) * 4;
                let sp = &src.px[si..si + 4];
                let sa = if fade == 255 { sp[3] } else { div255(sp[3] as u32 * fade) as u8 };
                let di = (row + x as usize) * 4;
                match sa {
                    0 => {}
                    255 => self.px[di..di + 4].copy_from_slice(sp),
                    _ => {
                        let dp = &self.px[di..di + 4];
                        let out = blend(Color::new(sp[0], sp[1], sp[2], sa), Color::new(dp[0], dp[1], dp[2], dp[3]));
                        self.px[di..di + 4].copy_from_slice(&[out.r, out.g, out.b, out.a]);
                    }
                }
            }
        }
    }

    /// `draw_plan` with a tint or another blend mode (see [`crate::sprite`] for the rule).
    fn draw_plan_tinted(&mut self, src: &Surface, plan: &crate::sprite::Plan) {
        let (sw, dw) = (src.w as usize, self.w as usize);
        let (t, fade, mode) = (plan.tint, plan.alpha as u32, plan.blend);
        let mul = |c: u8, k: u8| div255(c as u32 * k as u32) as u8;
        for s in plan.spans() {
            let (mut u, mut v) = (s.u, s.v);
            let row = s.y as usize * dw;
            for x in s.x0..s.x1 {
                let (tx, ty) = plan.texel(u, v);
                u += plan.a;
                v += plan.c;
                let si = (ty as usize * sw + tx as usize) * 4;
                let sp = &src.px[si..si + 4];
                let a = div255(mul(sp[3], t.a) as u32 * fade) as u8;
                let c = Color::new(mul(sp[0], t.r), mul(sp[1], t.g), mul(sp[2], t.b), a);
                self.put_mode((row + x as usize) * 4, c, mode);
            }
        }
    }

    /// Combine `c` into the pixel at byte index `di` by `mode`.
    #[inline]
    fn put_mode(&mut self, di: usize, c: Color, mode: crate::sprite::BlendMode) {
        let dp = &mut self.px[di..di + 4];
        match (mode, c.a) {
            (_, 0) => {}
            (crate::sprite::BlendMode::Alpha, 255) => dp.copy_from_slice(&[c.r, c.g, c.b, 255]),
            (crate::sprite::BlendMode::Alpha, _) => {
                let out = blend(c, Color::new(dp[0], dp[1], dp[2], dp[3]));
                dp.copy_from_slice(&[out.r, out.g, out.b, out.a]);
            }
            (crate::sprite::BlendMode::Add, sa) => {
                let sa = sa as u32;
                let add = |s: u8, d: u8| (d as u32 + div255(s as u32 * sa)).min(255) as u8;
                let oa = (sa + div255(dp[3] as u32 * (255 - sa))).min(255) as u8;
                let out = [add(c.r, dp[0]), add(c.g, dp[1]), add(c.b, dp[2]), oa];
                dp.copy_from_slice(&out);
            }
        }
    }

    /// A filled `w` x `h` rectangle at `(x, y)` combined by `mode`, clipped.
    pub(crate) fn rect_mode(&mut self, x: i64, y: i64, w: i64, h: i64, c: Color, mode: crate::sprite::BlendMode) {
        if mode == crate::sprite::BlendMode::Alpha {
            return self.rect64(x, y, w, h, c);
        }
        let (cx0, cy0, cx1, cy1) = self.clip_i64();
        let (x0, x1) = (x.max(cx0), x.saturating_add(w).min(cx1));
        for row in y.max(cy0)..y.saturating_add(h).min(cy1) {
            for px in x0..x1 {
                self.put_mode((row as usize * self.w as usize + px as usize) * 4, c, mode);
            }
        }
    }

    /// A filled circle (as [`Surface::circle`]) combined by `mode`.
    pub(crate) fn circle_mode(&mut self, cx: i32, cy: i32, r: i32, c: Color, mode: crate::sprite::BlendMode) {
        for (y, x0, x1) in circle_spans(cx, cy, r, self.h) {
            self.rect_mode(x0, y, x1 - x0, 1, c, mode);
        }
    }

    /// Largest per-channel difference and number of differing pixels vs `other`.
    pub fn diff(&self, other: &Surface) -> Option<(u8, usize)> {
        if self.w != other.w || self.h != other.h {
            return None;
        }
        let mut max = 0u8;
        let mut count = 0;
        for (a, b) in self.px.chunks_exact(4).zip(other.px.chunks_exact(4)) {
            let d = a.iter().zip(b).map(|(x, y)| x.abs_diff(*y)).max().unwrap_or(0);
            if d > 0 {
                count += 1;
                max = max.max(d);
            }
        }
        Some((max, count))
    }
}

// ---------------------------------------------------------------------------------------------
// Shape geometry shared by the software renderer and the GPU renderer. Keeping one definition of
// "which pixels does this shape cover" is what lets the two be compared pixel-for-pixel.
// ---------------------------------------------------------------------------------------------

/// The pixels of a segment's visible part (Bresenham), clipped to a `w` x `h` surface.
pub(crate) struct LinePixels {
    x: i64,
    y: i64,
    bx: i64,
    by: i64,
    dx: i64,
    dy: i64,
    sx: i64,
    sy: i64,
    err: i64,
    done: bool,
}

impl LinePixels {
    pub(crate) fn new(x0: i32, y0: i32, x1: i32, y1: i32, w: u32, h: u32) -> Self {
        let inside = |x: i32, y: i32| x >= 0 && y >= 0 && (x as i64) < w as i64 && (y as i64) < h as i64;
        let (mut ax, mut ay, mut bx, mut by) = (x0 as i64, y0 as i64, x1 as i64, y1 as i64);
        let mut done = false;
        if !(inside(x0, y0) && inside(x1, y1)) {
            match clip_line(x0 as f64, y0 as f64, x1 as f64, y1 as f64, w as f64 - 1.0, h as f64 - 1.0) {
                Some((a, b, c, d)) => {
                    ax = a.round() as i64;
                    ay = b.round() as i64;
                    bx = c.round() as i64;
                    by = d.round() as i64;
                }
                None => done = true,
            }
        }
        let dx = (bx - ax).abs();
        let dy = -(by - ay).abs();
        Self {
            x: ax,
            y: ay,
            bx,
            by,
            dx,
            dy,
            sx: if ax < bx { 1 } else { -1 },
            sy: if ay < by { 1 } else { -1 },
            err: dx + dy,
            done,
        }
    }
}

impl Iterator for LinePixels {
    type Item = (i64, i64);

    fn next(&mut self) -> Option<(i64, i64)> {
        if self.done {
            return None;
        }
        let cur = (self.x, self.y);
        if self.x == self.bx && self.y == self.by {
            self.done = true;
        } else {
            let e2 = 2 * self.err;
            if e2 >= self.dy {
                self.err += self.dy;
                self.x += self.sx;
            }
            if e2 <= self.dx {
                self.err += self.dx;
                self.y += self.sy;
            }
        }
        Some(cur)
    }
}

/// Even-odd scanline spans `(y, x_start, x_end)` (end exclusive, x not clipped) of a polygon,
/// sampled at pixel centres, for rows within `0..height`.
pub(crate) fn polygon_spans(pts: &[(f64, f64)], height: i64) -> Vec<(i64, i64, i64)> {
    let mut out = Vec::new();
    if pts.len() < 3 {
        return out;
    }
    let min_y = pts.iter().map(|p| p.1).fold(f64::INFINITY, f64::min);
    let max_y = pts.iter().map(|p| p.1).fold(f64::NEG_INFINITY, f64::max);
    let y_start = (min_y.floor().max(0.0)) as i64;
    let y_end = (max_y.ceil().min(height as f64 - 1.0)) as i64;
    let mut xs: Vec<f64> = Vec::with_capacity(pts.len());
    for y in y_start..=y_end {
        let sy = y as f64 + 0.5; // sample at pixel centre
        xs.clear();
        for i in 0..pts.len() {
            let (a, b) = (pts[i], pts[(i + 1) % pts.len()]);
            if (a.1 <= sy && b.1 > sy) || (b.1 <= sy && a.1 > sy) {
                xs.push(a.0 + (sy - a.1) / (b.1 - a.1) * (b.0 - a.0));
            }
        }
        xs.sort_by(|p, q| p.partial_cmp(q).unwrap_or(std::cmp::Ordering::Equal));
        for pair in xs.chunks_exact(2) {
            let x0 = (pair[0] - 0.5).ceil().max(-1.0e9) as i64;
            let x1 = (pair[1] - 0.5).ceil().min(1.0e9) as i64;
            out.push((y, x0, x1));
        }
    }
    out
}

/// Row spans of a filled circle whose centre pixel is (cx, cy): pixels with (x-cx)^2 + (y-cy)^2 <= r^2.
pub(crate) fn circle_spans(cx: i32, cy: i32, r: i32, height: u32) -> Vec<(i64, i64, i64)> {
    let mut out = Vec::new();
    if r < 0 {
        return out;
    }
    let (cx, cy, r) = (cx as i64, cy as i64, r as i64);
    for y in (cy - r).max(0)..=(cy + r).min(height as i64 - 1) {
        let dy = y - cy;
        let dx = isqrt((r * r - dy * dy) as u64) as i64;
        out.push((y, cx - dx, cx + dx + 1));
    }
    out
}

/// Row spans of a one-pixel circle outline: pixels with r^2 - r + 1 <= d^2 <= r^2 + r.
pub(crate) fn circle_outline_spans(cx: i32, cy: i32, r: i32, height: u32) -> Vec<(i64, i64, i64)> {
    let mut out = Vec::new();
    if r < 0 {
        return out;
    }
    let (cx, cy, r) = (cx as i64, cy as i64, r as i64);
    let outer = r * r + r;
    let inner = r * r - r + 1;
    for y in (cy - r).max(0)..=(cy + r).min(height as i64 - 1) {
        let dy = y - cy;
        let xo = isqrt((outer - dy * dy).max(0) as u64) as i64;
        let rem = inner - dy * dy;
        if rem <= 0 {
            out.push((y, cx - xo, cx + xo + 1));
        } else {
            let mut xi = isqrt(rem as u64) as i64;
            if xi * xi < rem {
                xi += 1;
            }
            if xi <= xo {
                out.push((y, cx - xo, cx - xi + 1));
                out.push((y, cx + xi, cx + xo + 1));
            }
        }
    }
    out
}

/// The up-to-four rectangles `(x, y, w, h)` that make up a rectangle outline drawn inward.
pub(crate) fn outline_rects(r: Rect, thickness: i32) -> Vec<(i64, i64, i64, i64)> {
    if r.w <= 0 || r.h <= 0 || thickness <= 0 {
        return Vec::new();
    }
    let (x, y, w, h) = (r.x as i64, r.y as i64, r.w as i64, r.h as i64);
    let t = (thickness as i64).min(w / 2 + 1).min(h / 2 + 1).max(1);
    if w <= 2 * t || h <= 2 * t {
        return vec![(x, y, w, h)];
    }
    vec![(x, y, w, t), (x, y + h - t, w, t), (x, y + t, t, h - 2 * t), (x + w - t, y + t, t, h - 2 * t)]
}

/// How a thick line is drawn: nothing, as a plain 1px line, or as a filled quad.
pub(crate) enum ThickLine {
    Skip,
    Plain,
    Quad([(f64, f64); 4]),
}

pub(crate) fn thick_line(x0: i32, y0: i32, x1: i32, y1: i32, width: f32) -> ThickLine {
    if !width.is_finite() || width <= 0.0 {
        return ThickLine::Skip;
    }
    if width <= 1.0 {
        return ThickLine::Plain;
    }
    let (fx0, fy0, fx1, fy1) = (x0 as f64, y0 as f64, x1 as f64, y1 as f64);
    let (dx, dy) = (fx1 - fx0, fy1 - fy0);
    let len = (dx * dx + dy * dy).sqrt();
    let half = (width as f64).min(1.0e6) / 2.0;
    let (nx, ny) = if len == 0.0 { (0.0, half) } else { (-dy / len * half, dx / len * half) };
    ThickLine::Quad([(fx0 + nx, fy0 + ny), (fx1 + nx, fy1 + ny), (fx1 - nx, fy1 - ny), (fx0 - nx, fy0 - ny)])
}

#[inline]
fn blend(s: Color, d: Color) -> Color {
    let sa = s.a as u32;
    let inv = 255 - sa;
    let mix = |a: u8, b: u8| div255(a as u32 * sa + b as u32 * inv) as u8;
    let oa = (sa + div255(d.a as u32 * inv)).min(255) as u8;
    Color::new(mix(s.r, d.r), mix(s.g, d.g), mix(s.b, d.b), oa)
}

fn isqrt(n: u64) -> u64 {
    let mut r = (n as f64).sqrt() as u64;
    while r * r > n {
        r -= 1;
    }
    while (r + 1) * (r + 1) <= n {
        r += 1;
    }
    r
}

/// Liang-Barsky clip of a segment to [0, maxx] x [0, maxy].
fn clip_line(x0: f64, y0: f64, x1: f64, y1: f64, maxx: f64, maxy: f64) -> Option<(f64, f64, f64, f64)> {
    let (dx, dy) = (x1 - x0, y1 - y0);
    let (mut t0, mut t1) = (0.0f64, 1.0f64);
    for (p, q) in [(-dx, x0), (dx, maxx - x0), (-dy, y0), (dy, maxy - y0)] {
        if p == 0.0 {
            if q < 0.0 {
                return None;
            }
        } else {
            let t = q / p;
            if p < 0.0 {
                if t > t1 {
                    return None;
                }
                t0 = t0.max(t);
            } else {
                if t < t0 {
                    return None;
                }
                t1 = t1.min(t);
            }
        }
    }
    Some((x0 + t0 * dx, y0 + t0 * dy, x0 + t1 * dx, y0 + t1 * dy))
}

#[cfg(test)]
mod tests {
    #[test]
    fn resize_keeps_the_top_left_pixels_and_resets_the_clip() {
        let mut s = super::Surface::new(3, 2);
        for (i, p) in s.px.iter_mut().enumerate() {
            *p = i as u8 + 1;
        }
        let before = s.px.clone();
        s.clip = (1, 1, 2, 2);
        assert!(s.resize(2, 3));
        assert_eq!((s.w, s.h, s.clip), (2, 3, (0, 0, 2, 3)));
        assert_eq!(&s.px[0..8], &before[0..8]); // row 0, first two pixels
        assert_eq!(&s.px[8..16], &before[12..20]); // row 1
        assert!(s.px[16..].iter().all(|&b| b == 0)); // the new row is transparent
        let kept = s.px.clone();
        assert!(!s.resize(1 << 20, 1 << 20));
        assert!(!s.resize(u32::MAX, u32::MAX));
        assert_eq!((s.w, s.h), (2, 3));
        assert_eq!(s.px, kept, "a refused resize changes nothing");
        assert!(s.resize(0, 5));
        assert!(s.px.is_empty());
        assert!(s.resize(1, 1));
        assert_eq!(s.px, vec![0; 4]);
    }

    use super::*;
    const RED: Color = Color::new(255, 0, 0, 255);

    #[test]
    fn fill_and_clip() {
        let mut s = Surface::new(4, 4);
        s.fill(Color::new(1, 2, 3, 255));
        s.rect(Rect { x: -5, y: -5, w: 7, h: 7 }, Color::new(9, 9, 9, 255));
        assert_eq!(s.get(0, 0).unwrap().r, 9);
        assert_eq!(s.get(3, 3).unwrap().r, 1);
        assert!(s.get(4, 0).is_none());
    }

    #[test]
    fn line_endpoints() {
        let mut s = Surface::new(8, 8);
        s.line(0, 0, 7, 7, RED);
        assert_eq!(s.get(0, 0), Some(RED));
        assert_eq!(s.get(7, 7), Some(RED));
    }

    #[test]
    fn alpha_blend() {
        let mut s = Surface::new(1, 1);
        s.fill(Color::new(0, 0, 0, 255));
        s.set(0, 0, Color::new(255, 255, 255, 128));
        let p = s.get(0, 0).unwrap();
        assert!(p.r > 120 && p.r < 135);
    }

    #[test]
    fn extreme_coordinates_terminate_and_dont_panic() {
        let mut s = Surface::new(16, 16);
        s.line(i32::MIN, i32::MIN, i32::MAX, i32::MAX, RED);
        s.line(i32::MIN, 5, i32::MAX, 5, RED);
        s.circle(i32::MAX, i32::MIN, i32::MAX, RED);
        s.circle_outline(0, 0, i32::MAX, RED);
        s.rect(Rect { x: i32::MIN, y: i32::MIN, w: i32::MAX, h: i32::MAX }, RED);
        s.rect_outline(Rect { x: i32::MAX - 1, y: 0, w: i32::MAX, h: 5 }, 3, RED);
        s.line_thick(i32::MIN, 0, i32::MAX, 15, 1.0e9, RED);
        s.polygon(&[(i32::MIN, i32::MIN), (i32::MAX, 0), (0, i32::MAX)], RED);
        s.blit(&Surface::new(4, 4), i32::MIN, i32::MAX);
        assert_eq!(s.as_bytes().len(), 16 * 16 * 4);
    }

    /// Regression: property tests found i32 overflow in rect_outline (y + h - t).
    #[test]
    fn rect_outline_does_not_overflow() {
        let mut s = Surface::new(8, 8);
        s.rect_outline(Rect { x: 0, y: i32::MAX - 2, w: i32::MAX, h: i32::MAX }, i32::MAX, RED);
        s.rect_outline(Rect { x: -3, y: -3, w: i32::MAX, h: i32::MAX }, 2, RED);
        assert_eq!(s.as_bytes().len(), 8 * 8 * 4);
    }

    #[test]
    fn diagonal_line_is_clipped_not_lost() {
        let mut s = Surface::new(10, 10);
        s.line(-100, -100, 100, 100, RED);
        assert_eq!(s.get(5, 5), Some(RED));
    }

    #[test]
    fn size_limits() {
        assert!(Surface::try_new(u32::MAX, u32::MAX).is_none());
        assert!(Surface::try_new(1 << 15, 1 << 15).is_none());
        assert!(Surface::try_new(0, 100).is_some());
        assert!(Surface::from_rgba(2, 2, vec![0; 15]).is_none());
    }

    #[test]
    fn circle_outline_is_hollow() {
        let mut s = Surface::new(41, 41);
        s.circle_outline(20, 20, 15, RED);
        assert_eq!(s.get(20, 20), None.or(Some(Color::new(0, 0, 0, 0))));
        assert_eq!(s.get(35, 20), Some(RED));
        assert_eq!(s.get(20, 5), Some(RED));
    }

    #[test]
    fn polygon_triangle_fills_inside_only() {
        let mut s = Surface::new(20, 20);
        s.polygon(&[(2, 2), (17, 2), (2, 17)], RED);
        assert_eq!(s.get(4, 4), Some(RED));
        assert_eq!(s.get(16, 16), Some(Color::new(0, 0, 0, 0)));
    }
}

//! Rebuilding an animation's frames for a smaller file ([`FrameLayout::Optimized`]).
//!
//! The writers hand [`rebuild`] the frames as they would write them (one format for all), and it gives back
//! frames that compose to the same canvases (colour under clear pixels not counted): frame 0 as given, then for
//! each later frame the smallest by a quick estimate of these candidates, each tried after every disposal of the
//! frame before it that the format allows (None, Background, and Previous where allowed):
//!
//! - the frame as given, when drawing it there gives the canvas;
//! - the rectangle that differs, drawn with [`Blend::Source`];
//! - the same rectangle drawn with [`Blend::Over`], its unchanged pixels clear, when the format has a clear value
//!   and every changed pixel is opaque (so no partly clear pixel is blended, and every player agrees).
//!
//! Ties go to the first in that order (the frame as given first, then the disposals None, Background, Previous,
//! Source before Over). A frame that changes nothing becomes a 1 x 1 frame at (0, 0). Choosing frame by frame can
//! reach a frame with no candidate (pixels that only a disposal of a larger frame could clear, in a format
//! without a clear value; colours made by blending that are not in the palette): the frames are then kept as
//! given.

use super::anim::{frame_pixels, has_alpha, over8, over8_libwebp};
use super::{AnimFrame, AnimatedRaster, Blend, ComposeOptions, Dispose, ImagingError, OverMath, PixelFormat, Raster};

/// How an animation writer lays out the frames it writes.
///
/// ```
/// use brightkiln::imaging::FrameLayout;
/// assert_eq!(FrameLayout::default(), FrameLayout::Optimized);
/// ```
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum FrameLayout {
    /// Frames rebuilt from the composed canvases for a smaller file (the default): each frame after the first
    /// holds what changed, with the disposal of the frame before it and the blending that make it smallest by a
    /// quick estimate (or stays as given when that is smallest). The file shows the same canvases, keeps the
    /// frame count and the delays, and is never larger than [`AsGiven`](Self::AsGiven) gives (the writer
    /// writes the frames as given when that is smaller).
    #[default]
    Optimized,
    /// The frames as given, each with its own place, blending and disposal.
    AsGiven,
}

/// What a format allows when its frames are rebuilt.
#[derive(Clone, Copy, Debug)]
pub(crate) struct Rules {
    /// 16-bit canvases (else 8-bit).
    pub wide: bool,
    /// [`Dispose::Previous`] may be written.
    pub previous: bool,
    /// Frames start at even offsets.
    pub even: bool,
    /// The frames' format can hold a clear pixel (for [`Blend::Over`] candidates).
    pub over: bool,
    /// Canvases composed as libwebp does ([`OverMath::Libwebp`](super::OverMath::Libwebp): its rounding, its key
    /// frames and its unblended pixels inside a cleared frame), else exactly.
    pub libwebp: bool,
    /// Frame 0 may be rebuilt too (cropped to what is not clear), else it is kept as given.
    pub crop_first: bool,
}

/// A format's side of rebuilding: making frames in its format, and estimating their size.
pub(crate) trait Target {
    /// `w` x `h` canvas pixels (8-bit or 16-bit RGBA, native order) as a frame in the format written, or `None`
    /// when a pixel cannot be held exactly (a clear pixel in a format without alpha, a colour not in the palette).
    fn fit(&self, px: &[u8], w: u32, h: u32) -> Result<Option<Raster>, ImagingError>;
    /// A quick estimate of frame `i`'s size written as `r`.
    fn estimate(&mut self, i: usize, r: &Raster) -> Result<u64, ImagingError>;
    /// Whether frame `i` may be an [`Blend::Over`] frame with clear pixels (default: yes).
    fn over_ok(&self, _i: usize) -> bool {
        true
    }
}

/// RGBA colours to palette indices: an open-addressing table of 1 024 slots (at most 256 keys), each slot the
/// colour in the high bits, the index in the low byte and bit 40 set when used.
pub(crate) struct Lookup(Vec<u64>);

impl Lookup {
    const MASK: usize = 1023;

    fn slot(c: u32) -> usize {
        let h = c.wrapping_mul(0x9E37_79B1);
        ((h ^ (h >> 15)) >> 7) as usize & Self::MASK
    }

    /// The table of `palette` (at most 256 entries), the first index of equal entries kept.
    pub(crate) fn new(palette: &[[u8; 4]]) -> Lookup {
        let mut t = vec![0u64; Self::MASK + 1];
        for (k, c) in palette.iter().enumerate().take(256) {
            let c = u32::from_le_bytes(*c);
            let mut at = Self::slot(c);
            loop {
                if t[at] == 0 {
                    t[at] = (1 << 40) | ((c as u64) << 8) | k as u64;
                    break;
                }
                if (t[at] >> 8) as u32 == c {
                    break;
                }
                at = (at + 1) & Self::MASK;
            }
        }
        Lookup(t)
    }

    pub(crate) fn get(&self, c: [u8; 4]) -> Option<u8> {
        let c = u32::from_le_bytes(c);
        let mut at = Self::slot(c);
        loop {
            let v = self.0[at];
            if v == 0 {
                return None;
            }
            if (v >> 8) as u32 == c {
                return Some(v as u8);
            }
            at = (at + 1) & Self::MASK;
        }
    }
}

#[cfg(test)]
thread_local! {
    /// Frames chosen by kind: as given, Source, Over, and a 1 x 1 frame for no change.
    pub(crate) static CHOSEN: std::cell::Cell<[usize; 4]> = const { std::cell::Cell::new([0; 4]) };
    /// Choose the largest estimate instead, never the frame as given (to test the writers' fallback to the frames
    /// as given).
    pub(crate) static WORST: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
    /// How many rebuilds reached a frame with no candidate, and how many chose every frame as given.
    pub(crate) static DEAD_ENDS: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
    pub(crate) static ALL_GIVEN: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// A canvas: `w` x `h` pixels of `bpp` bytes.
struct Board {
    w: usize,
    h: usize,
    bpp: usize,
    px: Vec<u8>,
}

/// A rectangle in pixels: x, y, width, height.
type Area = (usize, usize, usize, usize);

impl Board {
    fn stride(&self) -> usize {
        self.w * self.bpp
    }

    /// Whether pixel bytes are clear (alpha 0).
    fn clear(&self, p: &[u8]) -> bool {
        if self.bpp == 4 {
            p[3] == 0
        } else {
            p[6] == 0 && p[7] == 0
        }
    }

    fn opaque(&self, p: &[u8]) -> bool {
        if self.bpp == 4 {
            p[3] == 255
        } else {
            p[6] == 255 && p[7] == 255
        }
    }

    /// Whether two pixels look the same (both clear, or equal).
    fn same(&self, a: &[u8], b: &[u8]) -> bool {
        a == b || (self.clear(a) && self.clear(b))
    }

    /// The bounding box of the pixels where `self` and `o` differ, or `None` when none do.
    fn diff(&self, o: &Board) -> Option<Area> {
        let (bpp, st) = (self.bpp, self.stride());
        let (mut x0, mut x1, mut y0, mut y1) = (usize::MAX, 0, usize::MAX, 0);
        for y in 0..self.h {
            let (a, b) = (&self.px[y * st..(y + 1) * st], &o.px[y * st..(y + 1) * st]);
            if a == b {
                continue;
            }
            // the first and last pixels that differ, found from each end
            let mut px = a.chunks_exact(bpp).zip(b.chunks_exact(bpp));
            if let Some(f) = px.position(|(p, q)| !self.same(p, q)) {
                let tail = a.chunks_exact(bpp).rev().zip(b.chunks_exact(bpp).rev());
                let last = self.w - 1 - tail.take(self.w - f).position(|(p, q)| !self.same(p, q)).unwrap_or(0);
                x0 = x0.min(f);
                x1 = x1.max(last);
                y0 = y0.min(y);
                y1 = y;
            }
        }
        (y0 != usize::MAX).then(|| (x0, y0, x1 - x0 + 1, y1 - y0 + 1))
    }

    /// Whether the canvases look the same.
    fn equal(&self, o: &Board) -> bool {
        self.diff(o).is_none()
    }

    /// Clears the area to transparent black.
    fn clear_area(&mut self, (x, y, w, h): Area) {
        let (bpp, st) = (self.bpp, self.stride());
        for j in y..y + h {
            self.px[j * st + x * bpp..j * st + (x + w) * bpp].fill(0);
        }
    }

    /// Copies the area from `o`.
    fn copy_area(&mut self, o: &Board, (x, y, w, h): Area) {
        let (bpp, st) = (self.bpp, self.stride());
        for j in y..y + h {
            let r = j * st + x * bpp..j * st + (x + w) * bpp;
            self.px[r.clone()].copy_from_slice(&o.px[r]);
        }
    }

    /// The area's pixels, row after row.
    fn crop(&self, (x, y, w, h): Area) -> Vec<u8> {
        let (bpp, st) = (self.bpp, self.stride());
        let mut out = Vec::with_capacity(w * h * bpp);
        for j in y..y + h {
            out.extend_from_slice(&self.px[j * st + x * bpp..j * st + (x + w) * bpp]);
        }
        out
    }

    /// Draws frame pixels `src` (the canvas's layout) into the area, replacing or "over" (exact rounding, or
    /// libwebp's with `raw`: the pixels inside its area replace the canvas, as libwebp draws them inside a cleared
    /// frame).
    fn draw(&mut self, src: &[u8], (x, y, w, h): Area, over: bool, libwebp: Option<Option<Area>>) {
        let (bpp, st) = (self.bpp, self.stride());
        for (j, s) in src.chunks_exact(w * bpp).take(h).enumerate() {
            let at = (y + j) * st + x * bpp;
            let d = &mut self.px[at..at + w * bpp];
            if !over {
                d.copy_from_slice(s);
            } else if let Some(raw) = libwebp {
                let row = y + j;
                for (k, (d, s)) in d.as_chunks_mut::<4>().0.iter_mut().zip(s.as_chunks::<4>().0).enumerate() {
                    let inside = raw.is_some_and(|(rx, ry, rw, rh)| {
                        (ry..ry + rh).contains(&row) && (rx..rx + rw).contains(&(x + k))
                    });
                    *d = if inside { *s } else { over8_libwebp(*s, *d) };
                }
            } else if bpp == 4 {
                for (d, s) in d.as_chunks_mut::<4>().0.iter_mut().zip(s.as_chunks::<4>().0) {
                    *d = over8(*s, *d);
                }
            } else {
                for (d, s) in d.as_chunks_mut::<8>().0.iter_mut().zip(s.as_chunks::<8>().0) {
                    *d = super::anim::over16(s, d);
                }
            }
        }
    }
}

/// The most pixels a quick estimate looks at.
const SAMPLE: u64 = 1 << 16;

/// Rows of the raster for a quick estimate of a large one: bands of 16 rows spread evenly, about [`SAMPLE`]
/// pixels in all, with the factor (rows in all, rows taken) to scale the estimate by; the raster itself when it is
/// small.
pub(crate) fn sampled(r: &Raster) -> Result<(Option<Raster>, u64, u64), ImagingError> {
    let (w, h) = (r.width() as u64, r.height() as u64);
    if w * h <= SAMPLE || h <= 32 {
        return Ok((None, 1, 1));
    }
    let bands = (SAMPLE / (16 * w)).clamp(1, h / 16);
    let step = h / bands;
    let bpp = r.format().bytes_per_pixel();
    let mut out = Raster::new(w as u32, (bands * 16) as u32, r.format())?;
    if !r.palette().is_empty() {
        out.set_palette(r.palette().to_vec())?;
    }
    let mut row = vec![0u8; w as usize * bpp];
    for b in 0..bands {
        for j in 0..16 {
            r.raw_row(0, (b * step + j) as u32, &mut row);
            out.put_row(0, (b * 16 + j) as u32, &row);
        }
    }
    Ok((Some(out), h, bands * 16))
}

/// One candidate for a frame.
struct Cand {
    raster: Raster,
    area: Area,
    blend: Blend,
    /// Index into the disposals tried.
    d: usize,
    kind: usize,
}

/// The frames of `p` rebuilt as [`Rules`] and the [`Target`] allow (see the module notes), or `None` when the
/// frames are to be written as given: every frame was chosen as given, or a frame has no candidate. `p`'s frames
/// must all be in the target's format when frame 0 is kept as given (it is then as it is to be written).
pub(crate) fn rebuild(
    p: &AnimatedRaster,
    rules: &Rules,
    t: &mut impl Target,
) -> Result<Option<Vec<AnimFrame>>, ImagingError> {
    let fmt = if rules.wide { PixelFormat::RGBA16 } else { PixelFormat::RGBA8 };
    let bpp = fmt.bytes_per_pixel();
    let (w, h) = (p.width as usize, p.height as usize);
    let canvas = |px: Vec<u8>| Board { w, h, bpp, px };
    let over_math = if rules.libwebp { OverMath::Libwebp } else { OverMath::Exact };
    let pics = p.canvases(&ComposeOptions { format: fmt, over: over_math, ..ComposeOptions::default() })?;
    let mut out: Vec<AnimFrame> = Vec::with_capacity(p.frames.len());
    // the canvas after the last frame chosen was drawn, and before it was drawn; whether it was a key frame to
    // libwebp (drawn without blending)
    let mut cur = canvas(vec![0; w * h * bpp]);
    let mut before = canvas(vec![0; w * h * bpp]);
    let mut prev_key = false;
    let mut all_given = true;
    let full = |a: Area| a == (0, 0, w, h);
    let area_of = |f: &AnimFrame| (f.x as usize, f.y as usize, f.raster.width() as usize, f.raster.height() as usize);
    for (i, pic) in pics.enumerate() {
        let target = canvas(pic?.to_bytes());
        let given = &p.frames[i];
        if i == 0 && !rules.crop_first {
            // frame 0 kept: drawn on the clear canvas, it is its canvas
            out.push(given.clone());
            cur = target;
            prev_key = true;
            continue;
        }
        let parea = out.last().map(area_of);
        // the canvas after each disposal of the frame before (frame 0: the clear canvas)
        let mut disposals = vec![Dispose::None];
        if i > 0 {
            disposals.push(Dispose::Background);
            if rules.previous && i > 1 {
                disposals.push(Dispose::Previous);
            }
        }
        let states: Vec<Board> = disposals
            .iter()
            .map(|d| {
                let mut s = canvas(cur.px.clone());
                match (d, parea) {
                    (Dispose::Background, Some(a)) => s.clear_area(a),
                    (Dispose::Previous, Some(a)) => s.copy_area(&before, a),
                    _ => {}
                }
                s
            })
            .collect();
        // how a frame is drawn after disposal `k`: replacing or over, and (libwebp) the area drawn without
        // blending; libwebp draws a key frame (the first; a whole-canvas frame without alpha or replacing what is
        // there; one after a frame cleared that covered the canvas or was a key frame) without blending
        let how = |k: usize, r: &Raster, area: Area, blend: Blend| -> (bool, Option<Option<Area>>, bool) {
            let cleared = disposals[k] == Dispose::Background;
            if !rules.libwebp {
                return (blend == Blend::Over, None, false);
            }
            let key = i == 0
                || ((!has_alpha(r) || blend == Blend::Source) && full(area))
                || (cleared && (parea.is_some_and(full) || prev_key));
            (blend == Blend::Over && !key, Some(parea.filter(|_| cleared)), key)
        };
        let mut cands: Vec<Cand> = Vec::new();
        // the frame as given, after the first disposal that makes it right (its own first); at even offsets only
        // where frames must start there
        let garea = area_of(given);
        let odd = rules.even && (given.x | given.y) & 1 == 1;
        if !odd {
            let gpx = frame_pixels(&given.raster, fmt)?;
            let own = disposals.iter().position(|&d| Some(d) == out.last().map(|f| f.dispose)).unwrap_or(0);
            let order = std::iter::once(own).chain((0..disposals.len()).filter(|&k| k != own));
            for k in order {
                let mut s = canvas(states[k].px.clone());
                let (over, lw, _) = how(k, &given.raster, garea, given.blend);
                s.draw(&gpx, garea, over, lw);
                if s.equal(&target) {
                    cands.push(Cand { raster: given.raster.clone(), area: garea, blend: given.blend, d: k, kind: 0 });
                    break;
                }
            }
        }
        let over_ok = rules.over && t.over_ok(i) && i > 0;
        for (k, s) in states.iter().enumerate() {
            let d = s.diff(&target);
            let none = d.is_none();
            let area = match d {
                Some((x, y, aw, ah)) if rules.even => (x & !1, y & !1, aw + (x & 1), ah + (y & 1)),
                Some(a) => a,
                None => (0, 0, 1, 1),
            };
            let kind = if none { 3 } else { 1 };
            let mut push = |r: Raster, blend: Blend, kind: usize| -> Result<(), ImagingError> {
                if rules.libwebp {
                    // libwebp may draw it without blending, or not blend pixels inside a cleared frame: keep it
                    // only when it gives the canvas
                    let (over, lw, _) = how(k, &r, area, blend);
                    let mut c = canvas(s.px.clone());
                    c.draw(&frame_pixels(&r, fmt)?, area, over, lw);
                    if !c.equal(&target) {
                        return Ok(());
                    }
                }
                cands.push(Cand { raster: r, area, blend, d: k, kind });
                Ok(())
            };
            if let Some(r) = t.fit(&target.crop(area), area.2 as u32, area.3 as u32)? {
                push(r, Blend::Source, kind)?;
            }
            if over_ok {
                if let Some(px) = over_pixels(s, &target, area) {
                    if let Some(r) = t.fit(&px, area.2 as u32, area.3 as u32)? {
                        push(r, Blend::Over, if none { 3 } else { 2 })?;
                    }
                }
            }
        }
        // the smallest by the estimate, the first on a tie (identical rasters estimated once)
        let mut best: Option<(usize, u64)> = None;
        let mut seen: Vec<(usize, u64)> = Vec::new();
        for (j, c) in cands.iter().enumerate() {
            #[cfg(test)]
            if c.kind == 0 && WORST.with(|w| w.get()) {
                continue;
            }
            let known = seen.iter().find(|&&(k, _)| cands[k].raster == c.raster).map(|&(_, e)| e);
            let e = match known {
                Some(e) => e,
                None => {
                    let e = t.estimate(i, &c.raster)?;
                    seen.push((j, e));
                    e
                }
            };
            #[cfg(test)]
            let e = if WORST.with(|w| w.get()) { u64::MAX - e } else { e };
            if best.is_none_or(|(_, b)| e < b) {
                best = Some((j, e));
            }
        }
        let Some((j, _)) = best else {
            // a dead end: an earlier choice left no way to give this canvas in the format (pixels only a
            // disposal can clear, in a format without a clear value; colours made by blending, not in the palette)
            #[cfg(test)]
            DEAD_ENDS.with(|n| n.set(n.get() + 1));
            return Ok(None);
        };
        let c = cands.swap_remove(j);
        debug_assert!(c.kind < 4);
        #[cfg(test)]
        CHOSEN.with(|n| {
            let mut v = n.get();
            v[c.kind] += 1;
            n.set(v);
        });
        all_given &= c.kind == 0;
        if i > 0 {
            let own = p.frames[i - 1].dispose;
            let own = if i == 1 && own == Dispose::Previous { Dispose::Background } else { own };
            all_given &= disposals[c.d] == own;
            out[i - 1].dispose = disposals[c.d];
        }
        let (over, lw, key) = how(c.d, &c.raster, c.area, c.blend);
        let mut next = canvas(states[c.d].px.clone());
        next.draw(&frame_pixels(&c.raster, fmt)?, c.area, over, lw);
        prev_key = key;
        before = states.into_iter().nth(c.d).expect("a state");
        cur = next;
        let (x, y) = (c.area.0 as u32, c.area.1 as u32);
        out.push(AnimFrame { raster: c.raster, x, y, delay: given.delay, dispose: given.dispose, blend: c.blend });
    }
    if all_given {
        #[cfg(test)]
        ALL_GIVEN.with(|n| n.set(n.get() + 1));
        return Ok(None);
    }
    if let Some(last) = out.last_mut().filter(|f| f.dispose == Dispose::Previous && !rules.previous) {
        // nothing follows the last frame: its disposal changes no canvas
        last.dispose = Dispose::Background;
    }
    Ok(Some(out))
}

/// The area's pixels for an [`Blend::Over`] frame drawn on `s` to give `target`: unchanged pixels clear, changed
/// ones from `target`; `None` when a changed pixel is not opaque.
fn over_pixels(s: &Board, target: &Board, area: Area) -> Option<Vec<u8>> {
    let (a, b) = (s.crop(area), target.crop(area));
    let mut px = vec![0u8; b.len()];
    for ((o, p), q) in px.chunks_exact_mut(s.bpp).zip(a.chunks_exact(s.bpp)).zip(b.chunks_exact(s.bpp)) {
        if !s.same(p, q) {
            if !s.opaque(q) {
                return None;
            }
            o.copy_from_slice(q);
        }
    }
    Some(px)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn large_rasters_are_estimated_from_bands_of_rows() {
        let small = Raster::new(256, 256, PixelFormat::RGB8).unwrap();
        assert!(sampled(&small).unwrap().0.is_none());
        let tall = Raster::new(10, 30_000, PixelFormat::GREY8).unwrap();
        let (part, all, taken) = sampled(&tall).unwrap();
        assert!(part.is_none() || (all, taken) != (1, 1));
        // 3000 x 2000: bands of 16 rows, evenly spread, about SAMPLE pixels
        let b: Vec<u8> = (0..3000u32 * 2000).map(|i| (i / 3000) as u8).collect();
        let r = Raster::from_bytes(3000, 2000, PixelFormat::GREY8, &b).unwrap();
        let (part, all, taken) = sampled(&r).unwrap();
        let part = part.unwrap();
        assert_eq!((all, taken, part.height()), (2000, 16, 16));
        assert!(part.width() as u64 * part.height() as u64 <= SAMPLE);
        let r = Raster::from_bytes(1000, 1000, PixelFormat::GREY8, &b[..1_000_000]).unwrap();
        let (part, all, taken) = sampled(&r).unwrap();
        let part = part.unwrap();
        assert_eq!((all, taken), (1000, 64));
        // band k starts at row k * (1000 / 4)
        let mut row = [0u8; 1000];
        part.raw_row(0, 16, &mut row);
        assert_eq!(row[0], ((250u32 * 1000) / 3000) as u8);
        // an indexed raster keeps its palette
        let mut ix = Raster::from_bytes(
            1000,
            1000,
            PixelFormat::new(super::super::Mode::Indexed, super::super::Depth::U8),
            &b[..1_000_000],
        )
        .unwrap();
        ix.set_palette(vec![[1, 2, 3, 255]; 256]).unwrap();
        assert_eq!(sampled(&ix).unwrap().0.unwrap().palette(), ix.palette());
    }
}

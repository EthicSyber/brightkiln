//! What OpenRaster cannot hold, baked into pixels so the file draws as the document does.
//!
//! Four passes over a copy of the layer tree, each giving warnings:
//!
//! 1. clipping: a base and the visible layers clipped to it become one pixel layer `R` (drawn by the renderer's own
//!    code), keeping the base's blend mode and opacity; clipping that changes nothing (at the bottom of a stack,
//!    above an adjustment, only hidden layers clipped) is dropped;
//! 2. tidying: hidden adjustment layers and disabled masks are left out;
//! 3. masks: multiplied into their pixel layer's alpha; an isolated group with a mask is drawn into one pixel
//!    layer first;
//! 4. backdrops: in each isolated stack (pass-through groups at opacity 1 without a mask seen through), the topmost
//!    layer that needs what is below it (a visible adjustment, a pass-through group with a mask or an opacity
//!    below 1, a blend mode OpenRaster lacks, Add where `svg:plus` is not exact) and everything below it become
//!    one pixel layer at the bottom of the stack.
//!
//! Hidden layers inside what a pass bakes are kept, hidden, above the baked layer (in their order).
//!
//! For PSD ([`Baker::for_psd`]), which holds masks, clipping, pass-through groups and every blend mode, only the
//! adjustment layers PSD cannot hold exactly need baking: a clipping run is merged only when its base or a layer
//! clipped to it is such an adjustment (or a pass-through group holding one), tidying leaves out only hidden ones, masks are kept, and a backdrop is needed by
//! such an adjustment, or by a pass-through group with a mask or an opacity below 1 that holds one.

use super::about;
use crate::imaging::batch::Step;
use crate::imaging::composite::BlendMode;
use crate::imaging::doc::{Content, Document, Layer, LayerMask, RenderOptions};
use crate::imaging::{Depth, ImagingError, Raster};
use crate::surface::Rect;

/// The blend modes OpenRaster has no `svg:` operation for.
fn lacking(b: BlendMode) -> bool {
    matches!(b, BlendMode::Exclusion | BlendMode::Subtract | BlendMode::Divide)
}

pub(crate) struct Baker<'d> {
    doc: &'d Document,
    ro: RenderOptions,
    pub(crate) warnings: Vec<ImagingError>,
    /// For PSD: whether an adjustment step is one PSD holds (`None` for OpenRaster).
    psd: Option<&'d dyn Fn(&Step) -> bool>,
}

/// A pass-through group seen through when looking for what needs a backdrop.
fn clean_pass(l: &Layer) -> bool {
    matches!(l.content, Content::Group { pass_through: true, .. }) && l.opacity == 1.0 && l.mask.is_none()
}

fn is_adjustment(l: &Layer) -> bool {
    matches!(l.content, Content::Adjustment(_))
}

/// Whether a visible layer of `s`, or inside its groups seen through, is an adjustment `held` refuses.
fn holds_unheld(s: &[Layer], held: &dyn Fn(&Step) -> bool) -> bool {
    s.iter().any(|l| {
        l.visible
            && match &l.content {
                Content::Adjustment(st) => !held(st),
                Content::Group { children, pass_through: true } => holds_unheld(children, held),
                _ => false,
            }
    })
}

fn children_mut(l: &mut Layer) -> Option<&mut Vec<Layer>> {
    match &mut l.content {
        Content::Group { children, .. } => Some(children),
        _ => None,
    }
}

/// The hidden layers inside `s`, with the hidden ones inside visible groups, in drawing order.
fn hidden_in(s: &[Layer], out: &mut Vec<Layer>) {
    for l in s {
        if !l.visible {
            out.push(l.clone());
        } else if let Content::Group { children, .. } = &l.content {
            hidden_in(children, out);
        }
    }
}

/// The stack up to the layer at `path` (taken when `incl`), the groups on the path cut likewise.
fn below(s: &[Layer], path: &[usize], incl: bool) -> Vec<Layer> {
    let i = path[0];
    let mut v = s[..i].to_vec();
    if path.len() == 1 {
        if incl {
            v.push(s[i].clone());
        }
    } else {
        let mut g = s[i].clone();
        if let Some(c) = children_mut(&mut g) {
            *c = below(c, &path[1..], incl);
        }
        v.push(g);
    }
    v
}

/// What is above the layer at `path`: the groups on the path keep the layers above it.
fn above(s: &[Layer], path: &[usize]) -> Vec<Layer> {
    let i = path[0];
    let mut v = Vec::new();
    if path.len() > 1 {
        let mut g = s[i].clone();
        if let Some(c) = children_mut(&mut g) {
            *c = above(c, &path[1..]);
        }
        v.push(g);
    }
    v.extend_from_slice(&s[i + 1..]);
    v
}

fn at<'a>(s: &'a [Layer], path: &[usize]) -> &'a Layer {
    let l = &s[path[0]];
    if path.len() == 1 {
        l
    } else {
        at(l.children(), &path[1..])
    }
}

/// The visible layers of a stack in drawing order, by path, through pass-through groups seen through.
fn items(s: &[Layer], prefix: &mut Vec<usize>, out: &mut Vec<Vec<usize>>) {
    for (i, l) in s.iter().enumerate() {
        if !l.visible {
            continue;
        }
        prefix.push(i);
        if clean_pass(l) {
            items(l.children(), prefix, out);
        } else {
            out.push(prefix.clone());
        }
        prefix.pop();
    }
}

/// The maximum sample of the depth.
fn full(d: Depth) -> u32 {
    if d == Depth::U16 {
        65535
    } else {
        255
    }
}

/// Whether every pixel of `r` (RGBA in the document's format, at `(x, y)` on the canvas) inside the canvas
/// rectangle `within` is fully opaque.
fn opaque(r: &Raster, x: i64, y: i64, within: Rect) -> Result<bool, ImagingError> {
    let x0 = x.max(within.x as i64);
    let y0 = y.max(within.y as i64);
    let x1 = (x + r.width() as i64).min(within.x as i64 + within.w as i64);
    let y1 = (y + r.height() as i64).min(within.y as i64 + within.h as i64);
    if x1 <= x0 || y1 <= y0 {
        return Ok(true);
    }
    let fmt = r.format();
    let part = Rect { x: (x0 - x) as i32, y: (y0 - y) as i32, w: (x1 - x0) as i32, h: (y1 - y0) as i32 };
    let row = part.w as usize * fmt.bytes_per_pixel();
    let mut buf = crate::imaging::raster::alloc_zeroed(row * part.h as usize)?;
    r.read_rect(part, fmt, &mut buf, row)?;
    Ok(if fmt.depth == Depth::U16 {
        buf.as_chunks::<8>().0.iter().all(|p| u16::from_ne_bytes([p[6], p[7]]) == u16::MAX)
    } else {
        buf.as_chunks::<4>().0.iter().all(|p| p[3] == u8::MAX)
    })
}

/// The bounding box of the pixels of a canvas-sized raster with alpha above 0, cut out (one transparent pixel
/// at the corner when there are none).
pub(crate) fn trim(r: &Raster) -> Result<(Raster, i32, i32), ImagingError> {
    let fmt = r.format();
    let (w, h) = (r.width() as usize, r.height() as usize);
    let bytes = r.to_bytes();
    let bpp = fmt.bytes_per_pixel();
    let alpha = |i: usize| -> bool {
        if fmt.depth == Depth::U16 {
            bytes[i * bpp + 6] != 0 || bytes[i * bpp + 7] != 0
        } else {
            bytes[i * bpp + 3] != 0
        }
    };
    let (mut x0, mut y0, mut x1, mut y1) = (w, h, 0usize, 0usize);
    for y in 0..h {
        for x in 0..w {
            if alpha(y * w + x) {
                x0 = x0.min(x);
                x1 = x1.max(x + 1);
                y0 = y0.min(y);
                y1 = y1.max(y + 1);
            }
        }
    }
    if x1 <= x0 {
        return Ok((Raster::new(1, 1, fmt)?, 0, 0));
    }
    if (x0, y0, x1, y1) == (0, 0, w, h) {
        return Ok((r.clone(), 0, 0));
    }
    let part = Rect { x: x0 as i32, y: y0 as i32, w: (x1 - x0) as i32, h: (y1 - y0) as i32 };
    let row = part.w as usize * bpp;
    let mut buf = crate::imaging::raster::alloc_zeroed(row * part.h as usize)?;
    r.read_rect(part, fmt, &mut buf, row)?;
    Ok((Raster::from_bytes(part.w as u32, part.h as u32, fmt, &buf)?, x0 as i32, y0 as i32))
}

/// Multiplies a mask into the alpha of `r` (its top-left pixel at `(x, y)` on the canvas), rounding to nearest.
pub(crate) fn multiply(r: &Raster, x: i32, y: i32, m: &LayerMask) -> Result<Raster, ImagingError> {
    let fmt = r.format();
    let (w, h) = (r.width() as usize, r.height() as usize);
    let mut px = r.to_bytes();
    let mb = m.raster.to_bytes();
    let (mw, mh) = (m.raster.width() as i64, m.raster.height() as i64);
    let wide = fmt.depth == Depth::U16;
    let max = full(fmt.depth);
    let outside = if m.reveal_outside { max } else { 0 };
    for j in 0..h {
        for i in 0..w {
            let (cx, cy) = (x as i64 + i as i64 - m.x as i64, y as i64 + j as i64 - m.y as i64);
            let cov = if cx >= 0 && cy >= 0 && cx < mw && cy < mh {
                let k = (cy * mw + cx) as usize;
                if wide {
                    u16::from_ne_bytes([mb[2 * k], mb[2 * k + 1]]) as u32
                } else {
                    mb[k] as u32
                }
            } else {
                outside
            };
            let p = j * w + i;
            if wide {
                let a = u16::from_ne_bytes([px[p * 8 + 6], px[p * 8 + 7]]) as u32;
                let v = ((a * cov + max / 2) / max) as u16;
                px[p * 8 + 6..p * 8 + 8].copy_from_slice(&v.to_ne_bytes());
            } else {
                let a = px[p * 4 + 3] as u32;
                px[p * 4 + 3] = ((a * cov + max / 2) / max) as u8;
            }
        }
    }
    Raster::from_bytes(r.width(), r.height(), fmt, &px)
}

impl<'d> Baker<'d> {
    pub(super) fn new(doc: &'d Document, ro: RenderOptions) -> Baker<'d> {
        Baker { doc, ro, warnings: Vec::new(), psd: None }
    }

    /// A baker for PSD, `held` saying which adjustment steps PSD holds.
    pub(crate) fn for_psd(doc: &'d Document, ro: RenderOptions, held: &'d dyn Fn(&Step) -> bool) -> Baker<'d> {
        Baker { doc, ro, warnings: Vec::new(), psd: Some(held) }
    }

    fn unheld(&self, l: &Layer) -> bool {
        match (&l.content, self.psd) {
            (Content::Adjustment(s), Some(h)) => !h(s),
            _ => false,
        }
    }

    fn warn(&mut self, name: &str, what: &str) {
        self.warnings.push(about(name, what));
    }

    /// The document's layers as OpenRaster (or PSD) can hold them.
    pub(crate) fn bake(&mut self) -> Result<Vec<Layer>, ImagingError> {
        let mut s = self.doc.layers.clone();
        self.untext(&mut s);
        let s = self.clips(&s)?;
        let s = self.tidy(s);
        let s = if self.psd.is_some() { s } else { self.masks(s)? };
        self.backdrops(s)
    }

    /// A pixel layer holding `r` (canvas-sized, trimmed) with `from`'s name, visibility and lock.
    fn baked(&self, from: &Layer, r: &Raster) -> Result<Layer, ImagingError> {
        let (raster, x, y) = trim(r)?;
        let mut l = Layer::pixels_at(&from.name, raster, x, y);
        l.visible = from.visible;
        l.locked = from.locked;
        Ok(l)
    }

    fn keep_hidden(&mut self, kept: Vec<Layer>, out: &mut Vec<Layer>) {
        for mut k in kept {
            k.clip = false;
            self.warn(&k.name, "hidden, inside layers merged into one: kept above them, hidden");
            out.push(k);
        }
    }

    // ------------------------------------------------------------------ 0. text

    /// Every text layer made a pixel layer of what it draws (neither OpenRaster nor PSD holds text exactly).
    fn untext(&mut self, s: &mut [Layer]) {
        for l in s {
            if let Content::Text(t) = &l.content {
                let (raster, x, y) = match t.drawn() {
                    Some((r, x, y)) => (r.clone(), x, y),
                    None => continue,
                };
                l.content = Content::Pixels { raster, x, y };
                self.warn(&l.name, "a text layer: written as the pixels it draws");
            } else if let Content::Group { children, .. } = &mut l.content {
                self.untext(children);
            }
        }
    }

    // ------------------------------------------------------------------ 1. clipping

    fn clips(&mut self, s: &[Layer]) -> Result<Vec<Layer>, ImagingError> {
        let mut out = Vec::with_capacity(s.len());
        let mut i = 0;
        while i < s.len() {
            let mut j = i + 1;
            while j < s.len() && s[j].clip {
                j += 1;
            }
            let (base, run) = (&s[i], &s[i + 1..j]);
            let mut b = base.clone();
            if b.clip {
                b.clip = false;
                self.warn(&b.name, "clipped at the bottom of its stack (drawn as not clipped): written not clipped");
            }
            if is_adjustment(base) {
                out.push(b);
                for c in run {
                    self.warn(&c.name, "clipped to an adjustment layer (drawn as not clipped): written not clipped");
                    out.push(Layer { clip: false, ..c.clone() });
                }
            } else if run.is_empty() {
                out.push(b);
            } else if self.psd.is_some_and(|h| !holds_unheld(&s[i..j], h)) {
                // PSD holds clipping: kept as it is, unless the base or a layer clipped to it is (or sees through
                // to) an adjustment that needs baking with what is below it
                out.push(b);
                out.extend(run.iter().cloned());
            } else if !run.iter().any(|c| c.visible) {
                out.push(b);
                for c in run {
                    self.warn(&c.name, "hidden and clipped: written hidden and not clipped");
                    out.push(Layer { clip: false, ..c.clone() });
                }
            } else {
                let r = self.doc.draw_clip_run(base, run, &self.ro)?;
                let mut l = self.baked(base, &r)?;
                l.opacity = base.opacity;
                l.blend = base.blend;
                self.warn(&base.name, "a clipping base: it and the layers clipped to it were merged into one layer");
                out.push(l);
                let mut kept = Vec::new();
                hidden_in(base.children(), &mut kept);
                for c in run {
                    if !c.visible {
                        kept.push(c.clone());
                    } else {
                        hidden_in(c.children(), &mut kept);
                    }
                }
                self.keep_hidden(kept, &mut out);
            }
            i = j;
        }
        for l in &mut out {
            if let Some(c) = children_mut(l) {
                let inner = std::mem::take(c);
                *c = self.clips(&inner)?;
            }
        }
        Ok(out)
    }

    // ------------------------------------------------------------------ 2. tidying

    fn tidy(&mut self, s: Vec<Layer>) -> Vec<Layer> {
        let mut out = Vec::with_capacity(s.len());
        for mut l in s {
            if is_adjustment(&l) && !l.visible && (self.psd.is_none() || self.unheld(&l)) {
                self.warn(&l.name, "a hidden adjustment layer: left out");
                continue;
            }
            if self.psd.is_none() && l.mask.as_ref().is_some_and(|m| !m.enabled) {
                self.warn(&l.name, "a disabled mask: left out");
                l.mask = None;
            }
            if let Some(c) = children_mut(&mut l) {
                let inner = std::mem::take(c);
                *c = self.tidy(inner);
            }
            out.push(l);
        }
        out
    }

    // ------------------------------------------------------------------ 3. masks

    fn masks(&mut self, s: Vec<Layer>) -> Result<Vec<Layer>, ImagingError> {
        let mut out = Vec::with_capacity(s.len());
        for mut l in s {
            let Some(m) = l.mask.clone() else {
                if let Some(c) = children_mut(&mut l) {
                    let inner = std::mem::take(c);
                    *c = self.masks(inner)?;
                }
                out.push(l);
                continue;
            };
            match &l.content {
                Content::Pixels { raster, x, y } => {
                    let r = multiply(raster, *x, *y, &m)?;
                    let (x, y) = (*x, *y);
                    l.content = Content::Pixels { raster: r, x, y };
                    l.mask = None;
                    self.warn(&l.name, "its mask was multiplied into its pixels");
                    out.push(l);
                }
                Content::Group { children, pass_through: false } => {
                    let g = self.doc.draw_layers(children, &self.ro)?;
                    let g = multiply(&g, 0, 0, &m)?;
                    let mut nl = self.baked(&l, &g)?;
                    nl.opacity = l.opacity;
                    nl.blend = l.blend;
                    self.warn(&l.name, "a group with a mask: drawn into one layer, the mask multiplied into it");
                    out.push(nl);
                    let mut kept = Vec::new();
                    hidden_in(children, &mut kept);
                    let kept = self.masks(kept)?;
                    self.keep_hidden(kept, &mut out);
                }
                _ => {
                    // pass-through groups and adjustments: baked with what is below them (or, hidden, the mask
                    // is left out when written)
                    if let Some(c) = children_mut(&mut l) {
                        let inner = std::mem::take(c);
                        *c = self.masks(inner)?;
                    }
                    out.push(l);
                }
            }
        }
        Ok(out)
    }

    // ------------------------------------------------------------------ 4. backdrops

    /// What makes a visible layer need what is below it, if anything.
    fn needs(&self, s: &[Layer], path: &[usize]) -> Result<Option<&'static str>, ImagingError> {
        let l = at(s, path);
        if let Some(held) = self.psd {
            return Ok(match &l.content {
                Content::Adjustment(st) if !held(st) => {
                    Some("an adjustment PSD cannot hold exactly: it and everything below it in its stack")
                }
                Content::Group { children, pass_through: true } if holds_unheld(children, held) => Some(
                    "a pass-through group with a mask or an opacity below 1 holding an adjustment PSD cannot \
                     hold exactly: it and everything below it in its stack",
                ),
                _ => None,
            });
        }
        Ok(match &l.content {
            Content::Adjustment(_) => Some("an adjustment layer: it and everything below it in its stack"),
            Content::Group { pass_through: true, .. } => {
                Some("a pass-through group with a mask or an opacity below 1: it and everything below it in its stack")
            }
            _ if lacking(l.blend) => {
                Some("a blend mode OpenRaster lacks: the layer and everything below it in its stack")
            }
            _ if l.blend == BlendMode::Add && !self.exact_add(s, path)? => Some(
                "Add over pixels that are not all opaque (svg:plus would differ): the layer and everything below \
                 it in its stack",
            ),
            _ => None,
        })
    }

    /// Whether `svg:plus` draws the Add layer at `path` exactly as the document does.
    fn exact_add(&self, s: &[Layer], path: &[usize]) -> Result<bool, ImagingError> {
        let l = at(s, path);
        if l.opacity != 1.0 || l.mask.is_some() {
            return Ok(false);
        }
        let canvas = self.doc.bounds();
        let (src, x, y) = match &l.content {
            Content::Group { children, .. } => (self.doc.draw_layers(children, &self.ro)?, 0, 0),
            c => match c.placed() {
                Some((raster, x, y)) => (raster.clone(), x as i64, y as i64),
                None => return Ok(false),
            },
        };
        if !opaque(&src, x, y, canvas)? {
            return Ok(false);
        }
        let back = self.doc.draw_layers(&below(s, path, false), &self.ro)?;
        let x0 = x.max(0);
        let y0 = y.max(0);
        let x1 = (x + src.width() as i64).min(canvas.w as i64);
        let y1 = (y + src.height() as i64).min(canvas.h as i64);
        if x1 <= x0 || y1 <= y0 {
            return Ok(true);
        }
        let within = Rect { x: x0 as i32, y: y0 as i32, w: (x1 - x0) as i32, h: (y1 - y0) as i32 };
        opaque(&back, 0, 0, within)
    }

    /// An isolated stack: the topmost layer needing a backdrop and everything below it baked into one layer;
    /// then the isolated stacks inside.
    fn backdrops(&mut self, s: Vec<Layer>) -> Result<Vec<Layer>, ImagingError> {
        let mut paths = Vec::new();
        items(&s, &mut Vec::new(), &mut paths);
        let mut found = None;
        for p in paths.iter().rev() {
            if let Some(why) = self.needs(&s, p)? {
                found = Some((p.clone(), why));
                break;
            }
        }
        let mut s = s;
        if let Some((p, why)) = found {
            let low = below(&s, &p, true);
            let r = self.doc.draw_layers(&low, &self.ro)?;
            let top = at(&s, &p).clone();
            let mut l = self.baked(&top, &r)?;
            l.visible = true;
            self.warn(&top.name, &format!("{why} were merged into one layer"));
            let mut out = vec![l];
            let mut kept = Vec::new();
            hidden_in(&low, &mut kept);
            self.keep_hidden(kept, &mut out);
            out.extend(above(&s, &p));
            s = out;
        }
        for l in &mut s {
            self.inner(l)?;
        }
        Ok(s)
    }

    /// The isolated stacks inside a layer of a stack already done.
    fn inner(&mut self, l: &mut Layer) -> Result<(), ImagingError> {
        let seen_through = l.visible && clean_pass(l);
        let Some(c) = children_mut(l) else { return Ok(()) };
        if seen_through {
            for k in c.iter_mut() {
                self.inner(k)?;
            }
        } else {
            let inner = std::mem::take(c);
            *c = self.backdrops(inner)?;
        }
        Ok(())
    }
}

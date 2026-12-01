//! Drawing a document: regions of the canvas by the rules of the module documentation, and a renderer that keeps
//! the canvas tiles it drew.

use super::cache::{count_to, fingerprint, level_count, level_size, GroupKey, Pyramid, RenderCache};
use super::{Content, Document, Layer, LayerMask, Rect64};
use crate::imaging::adjust::AdjustOptions;
use crate::imaging::batch::{run_step, ApplyOptions};
use crate::imaging::color::lin::{Lin, LINEAR_F32};
use crate::imaging::composite::{composite, BlendMode, Composite, Mask, MaskChannel, PorterDuff};
use crate::imaging::convert::ConvertOptions;
use crate::imaging::{ColorSpace, Depth, ImageMeta, ImagingError, Mode, PixelFormat, Raster, Runner, TILE};
use crate::surface::Rect;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;

/// Settings for drawing a document.
#[derive(Clone, Debug, Default)]
pub struct RenderOptions {
    /// Threads (0, the default: one per core). Results never depend on it.
    pub threads: usize,
    /// Checked before each layer of each tile: once set, drawing stops with
    /// [`ErrorKind::Cancelled`](crate::imaging::ErrorKind::Cancelled).
    pub cancel: Option<Arc<AtomicBool>>,
}

/// Equal when the thread counts are and the cancel flags are the same flag (or both absent).
impl PartialEq for RenderOptions {
    fn eq(&self, o: &RenderOptions) -> bool {
        let same = match (&self.cancel, &o.cancel) {
            (None, None) => true,
            (Some(a), Some(b)) => Arc::ptr_eq(a, b),
            _ => false,
        };
        self.threads == o.threads && same
    }
}

/// What every part of drawing one region shares.
struct Ctx {
    /// The working format: the document's, or linear floats in linear light.
    fmt: PixelFormat,
    /// The document's depth, and its curves in linear light.
    depth: Depth,
    lin: Option<Arc<Lin>>,
    mask_fmt: PixelFormat,
    /// The region on the canvas.
    region: Rect64,
    cancel: Option<Arc<AtomicBool>>,
    /// When drawing a whole canvas tile for a renderer with a cache: the cache and where its group tiles go.
    groups: Option<(RenderCache, GroupKey)>,
}

impl Ctx {
    fn check(&self) -> Result<(), ImagingError> {
        if self.cancel.as_ref().is_some_and(|c| c.load(Ordering::Relaxed)) {
            return Err(ImagingError::cancelled());
        }
        Ok(())
    }

    fn size(&self) -> (u32, u32) {
        ((self.region.x1 - self.region.x0) as u32, (self.region.y1 - self.region.y0) as u32)
    }

    fn blank(&self) -> Result<Raster, ImagingError> {
        let (w, h) = self.size();
        Raster::new(w, h, self.fmt)
    }

    /// Whether a layer's extent reaches the region.
    fn reaches(&self, l: &Layer) -> bool {
        match l.extent() {
            None => true,
            Some(e) => !e.meet(&self.region).is_empty(),
        }
    }

    fn settings(&self, x: i32, y: i32) -> Composite {
        Composite {
            x,
            y,
            base: AdjustOptions { threads: 1, cancel: self.cancel.clone(), ..AdjustOptions::default() },
            ..Composite::default()
        }
    }

    /// The part of `raster` (its top-left corner at `(x, y)` on the canvas) inside `within`, with its corner in
    /// region coordinates; `None` when they do not meet.
    fn crop(
        &self,
        raster: &Raster,
        x: i64,
        y: i64,
        within: &Rect64,
    ) -> Result<Option<(Raster, i32, i32)>, ImagingError> {
        let at = Rect64::new(x, y, raster.width() as i64, raster.height() as i64).meet(within);
        if at.is_empty() {
            return Ok(None);
        }
        let r =
            Rect { x: (at.x0 - x) as i32, y: (at.y0 - y) as i32, w: (at.x1 - at.x0) as i32, h: (at.y1 - at.y0) as i32 };
        let fmt = raster.format();
        let row = r.w as usize * fmt.bytes_per_pixel();
        let mut buf = crate::imaging::raster::alloc_zeroed(row * r.h as usize)?;
        raster.read_rect(r, fmt, &mut buf, row)?;
        let out = Raster::from_bytes(r.w as u32, r.h as u32, fmt, &buf)?;
        Ok(Some((out, (at.x0 - self.region.x0) as i32, (at.y0 - self.region.y0) as i32)))
    }

    /// A layer's pixels cut by [`Ctx::crop`] in the working format (decoded in linear light).
    fn working(&self, part: Raster) -> Result<Raster, ImagingError> {
        match &self.lin {
            Some(l) => l.decode(&part, &Runner::new(1)),
            None => Ok(part),
        }
    }

    /// A drawn region in the document's format (encoded in linear light).
    fn finish(&self, r: Raster) -> Result<Raster, ImagingError> {
        match &self.lin {
            Some(l) => l.encode(&r, self.depth, &Runner::new(1)),
            None => Ok(r),
        }
    }

    /// A mask's coverage over the whole region, in the mask format (outside the mask: its outside value).
    fn mask(&self, m: &LayerMask) -> Result<Raster, ImagingError> {
        let (w, h) = self.size();
        let mut r = Raster::new(w, h, self.mask_fmt)?;
        if m.reveal_outside {
            r.fill([1.0; 4]);
        }
        if let Some((part, x, y)) = self.crop(&m.raster, m.x as i64, m.y as i64, &self.region)? {
            let fmt = part.format();
            let rect = Rect { x, y, w: part.width() as i32, h: part.height() as i32 };
            r.write_rect(rect, fmt, &part.to_bytes(), part.width() as usize * fmt.bytes_per_pixel())?;
        }
        Ok(r)
    }

    /// The composite mask of a layer, if it has an enabled one.
    fn layer_mask(&self, l: &Layer) -> Result<Option<Mask>, ImagingError> {
        match &l.mask {
            Some(m) if m.enabled => {
                Ok(Some(Mask { raster: self.mask(m)?, offset: Some((0, 0)), channel: MaskChannel::Grey }))
            }
            _ => Ok(None),
        }
    }

    /// The opacity times the layer's mask as float coverage over the region.
    fn coverage(&self, l: &Layer) -> Result<Mask, ImagingError> {
        let (w, h) = self.size();
        let n = w as usize * h as usize;
        let vals: Vec<f32> = match &l.mask {
            Some(m) if m.enabled => {
                let r = self.mask(m)?;
                match self.mask_fmt.depth {
                    Depth::U8 => r.to_bytes().iter().map(|&v| l.opacity * (v as f32 / 255.0)).collect(),
                    _ => r
                        .to_bytes()
                        .as_chunks::<2>()
                        .0
                        .iter()
                        .map(|b| l.opacity * (u16::from_ne_bytes(*b) as f32 / 65535.0))
                        .collect(),
                }
            }
            _ => vec![l.opacity; n],
        };
        let bytes: Vec<u8> = vals.iter().flat_map(|v| v.to_ne_bytes()).collect();
        let fmt = PixelFormat { mode: Mode::Grey, depth: Depth::F32, space: ColorSpace::Linear };
        let raster = Raster::from_bytes(w, h, fmt, &bytes)?;
        Ok(Mask { raster, offset: Some((0, 0)), channel: MaskChannel::Grey })
    }

    /// `a` over `b` (both region-sized) by the opacity times the mask, inside `within` only (canvas coordinates).
    fn mix(&self, b: &Raster, a: &Raster, l: &Layer, within: Rect64) -> Result<Raster, ImagingError> {
        let Some((part, x, y)) = self.crop(a, self.region.x0, self.region.y0, &within)? else {
            return Ok(b.clone());
        };
        let mut cov = self.coverage(l)?;
        cov.offset = Some((0, 0));
        let o = Composite { op: PorterDuff::Source, mask: Some(cov), ..self.settings(x, y) };
        composite(b, &part, &o)
    }

    /// An isolated group's layers drawn onto a transparent region: from the cache when the region is a whole canvas
    /// tile drawn for a renderer with one, the group holds two or more layers and nothing it was made from changed.
    fn composed(&self, l: &Layer, children: &[Layer]) -> Result<Raster, ImagingError> {
        if let Some((cache, k)) = &self.groups {
            if count_to(children, 2) >= 2 {
                let mut fp = Vec::new();
                fingerprint(children, &self.region, &mut fp);
                let key = GroupKey { id: l.id().get(), ..k.clone() };
                if let Some(r) = cache.group_get(&key, &fp) {
                    return Ok(r);
                }
                let r = draw_stack(children, self.blank()?, self)?;
                cache.group_put(&key, fp, r.clone());
                return Ok(r);
            }
        }
        draw_stack(children, self.blank()?, self)
    }

    /// An adjustment's step on `b`.
    /// In linear light the step runs on `b` encoded to the document's depth, and its result is decoded.
    fn adjust(&self, step: &crate::imaging::batch::Step, b: &Raster) -> Result<Raster, ImagingError> {
        let o = ApplyOptions { threads: 1, cancel: self.cancel.clone(), ..ApplyOptions::default() };
        let stored = self.finish(b.clone())?;
        let fmt = stored.format();
        let (r, _) = run_step(step, stored, ImageMeta::default(), &o)?;
        let r = if r.format() == fmt {
            r
        } else {
            r.convert(fmt, &ConvertOptions { threads: 1, ..ConvertOptions::default() })?
        };
        self.working(r)
    }
}

/// Draws a stack onto `b` (region-sized).
fn draw_stack(s: &[Layer], mut b: Raster, cx: &Ctx) -> Result<Raster, ImagingError> {
    let mut i = 0;
    while i < s.len() {
        let l = &s[i];
        let mut j = i + 1;
        while j < s.len() && s[j].clip {
            j += 1;
        }
        let run = &s[i + 1..j];
        if matches!(l.content, Content::Adjustment(_)) {
            // never a base: the run is drawn as if not clipped
            if l.visible {
                b = draw_one(l, b, cx, PorterDuff::Over)?;
            }
            for c in run.iter().filter(|c| c.visible) {
                b = draw_one(c, b, cx, PorterDuff::Over)?;
            }
        } else if l.visible {
            if run.iter().any(|c| c.visible) {
                b = draw_clipped(l, run, b, cx)?;
            } else {
                b = draw_one(l, b, cx, PorterDuff::Over)?;
            }
        }
        i = j;
    }
    Ok(b)
}

/// Draws one layer onto `b` with `op` (over, or atop inside a clipping run, where groups are drawn isolated).
fn draw_one(l: &Layer, b: Raster, cx: &Ctx, op: PorterDuff) -> Result<Raster, ImagingError> {
    cx.check()?;
    if !cx.reaches(l) {
        return Ok(b);
    }
    match &l.content {
        Content::Pixels { .. } | Content::Text(_) => {
            let Some((raster, x, y)) = l.content.placed() else { return Ok(b) };
            let Some((part, px, py)) = cx.crop(raster, x as i64, y as i64, &cx.region)? else {
                return Ok(b);
            };
            let part = cx.working(part)?;
            let o =
                Composite { op, blend: l.blend, opacity: l.opacity, mask: cx.layer_mask(l)?, ..cx.settings(px, py) };
            composite(&b, &part, &o)
        }
        Content::Group { children, pass_through } if *pass_through && op == PorterDuff::Over => {
            let a = draw_stack(children, b.clone(), cx)?;
            if l.opacity == 1.0 && !l.mask.as_ref().is_some_and(|m| m.enabled) {
                return Ok(a);
            }
            let within = l.extent().unwrap_or(cx.region).meet(&cx.region);
            cx.mix(&b, &a, l, within)
        }
        Content::Group { children, .. } => {
            let g = cx.composed(l, children)?;
            let o = Composite { op, blend: l.blend, opacity: l.opacity, mask: cx.layer_mask(l)?, ..cx.settings(0, 0) };
            composite(&b, &g, &o)
        }
        Content::Adjustment(step) => {
            let a = cx.adjust(step, &b)?;
            let masked = l.mask.as_ref().is_some_and(|m| m.enabled);
            if l.blend == BlendMode::Normal && l.opacity == 1.0 && !masked {
                return Ok(a);
            }
            let o =
                Composite { op: PorterDuff::Source, blend: l.blend, mask: Some(cx.coverage(l)?), ..cx.settings(0, 0) };
            composite(&b, &a, &o)
        }
    }
}

/// Draws a base and the layers clipped to it onto `b`.
fn draw_clipped(base: &Layer, run: &[Layer], b: Raster, cx: &Ctx) -> Result<Raster, ImagingError> {
    cx.check()?;
    if !cx.reaches(base) {
        return Ok(b);
    }
    let r = clip_result(base, run, cx)?;
    let o = Composite { blend: base.blend, opacity: base.opacity, ..cx.settings(0, 0) };
    composite(&b, &r, &o)
}

/// A base and the layers clipped to it drawn onto a transparent backdrop (`R`), before it is blended down.
fn clip_result(base: &Layer, run: &[Layer], cx: &Ctx) -> Result<Raster, ImagingError> {
    let alone = Layer { opacity: 1.0, blend: BlendMode::Normal, ..base.clone() };
    let alone = match &alone.content {
        Content::Group { children, .. } => {
            Layer { content: Content::Group { children: children.clone(), pass_through: false }, ..alone }
        }
        _ => alone,
    };
    let mut r = draw_one(&alone, cx.blank()?, cx, PorterDuff::Over)?;
    for c in run.iter().filter(|c| c.visible) {
        r = draw_one(c, r, cx, PorterDuff::Atop)?;
    }
    Ok(r)
}

impl Document {
    fn ctx(&self, region: Rect64, o: &RenderOptions) -> Ctx {
        let lin = self.light().cloned();
        Ctx {
            fmt: if lin.is_some() { LINEAR_F32 } else { self.format() },
            depth: self.depth(),
            lin,
            mask_fmt: self.mask_format(),
            region,
            cancel: o.cancel.clone(),
            groups: None,
        }
    }

    /// Canvas tile `t` drawn on the calling thread, its groups' tiles kept in (and taken from) `cache`.
    pub(super) fn draw_tile(&self, t: u32, o: &RenderOptions, cache: &RenderCache) -> Result<Raster, ImagingError> {
        let tx = self.w.div_ceil(TILE) as usize;
        let region = Rect64::of(self.tile_rect(t as usize, tx));
        let light = self.light().map(|l| l.key());
        let key = GroupKey { size: (self.w, self.h), wide: self.depth == Depth::U16, light, id: 0, tile: t };
        let cx = Ctx { groups: Some((cache.clone(), key)), ..self.ctx(region, o) };
        cx.check()?;
        cx.finish(draw_stack(&self.layers, cx.blank()?, &cx)?)
    }

    /// The merged image of `rect` for the tools: through the render cache the document carries (a history's), else
    /// drawn as [`Document::render`] does. The same bytes either way.
    pub(super) fn merged(&self, rect: Rect, o: &RenderOptions) -> Result<Raster, ImagingError> {
        match &self.cache {
            Some(c) => Renderer::with_cache(c.clone()).render(self, rect, o),
            None => self.render(rect, o),
        }
    }

    /// One region of the canvas (inside it), drawn on the calling thread.
    fn draw_region(&self, region: Rect64, o: &RenderOptions) -> Result<Raster, ImagingError> {
        let cx = self.ctx(region, o);
        cx.check()?;
        cx.finish(draw_stack(&self.layers, cx.blank()?, &cx)?)
    }

    /// The canvas tiles a rectangle meets, by index.
    fn tiles_in(&self, rect: Rect) -> Vec<usize> {
        let tx = self.w.div_ceil(TILE) as usize;
        if rect.w == 0 || rect.h == 0 {
            return Vec::new();
        }
        let t = TILE as usize;
        let (x0, y0) = (rect.x as usize / t, rect.y as usize / t);
        let (x1, y1) = ((rect.x + rect.w - 1) as usize / t, (rect.y + rect.h - 1) as usize / t);
        (y0..=y1).flat_map(|y| (x0..=x1).map(move |x| y * tx + x)).collect()
    }

    fn check_rect(&self, rect: Rect) -> Result<(), ImagingError> {
        let inside = rect.x >= 0
            && rect.y >= 0
            && rect.w >= 0
            && rect.h >= 0
            && rect.x as i64 + rect.w as i64 <= self.w as i64
            && rect.y as i64 + rect.h as i64 <= self.h as i64;
        if inside {
            Ok(())
        } else {
            Err(ImagingError::invalid("rectangle is outside the canvas"))
        }
    }

    /// A rectangle of the canvas, drawn: a raster of its size in [`Document::format`], the same bytes as that
    /// rectangle of [`Document::flatten`]. Work is cut by canvas tiles, on `o.threads` threads.
    ///
    /// ```
    /// use brightkiln::imaging::doc::{Document, Layer};
    /// use brightkiln::imaging::{Depth, PixelFormat, Raster};
    /// use brightkiln::Rect;
    /// let mut doc = Document::new(300, 300, Depth::U8).unwrap();
    /// let mut dot = Raster::new(1, 1, PixelFormat::RGBA8).unwrap();
    /// dot.fill([0.0, 0.0, 1.0, 1.0]);
    /// doc.push(Layer::pixels_at("dot", dot, 260, 10)).unwrap();
    /// let part = doc.render(Rect { x: 250, y: 0, w: 20, h: 20 }, &Default::default()).unwrap();
    /// assert_eq!(part.get_pixel(10, 10), Some([0.0, 0.0, 1.0, 1.0]));
    /// assert_eq!(part.get_pixel(0, 0), Some([0.0; 4])); // transparent where no layer is
    /// ```
    pub fn render(&self, rect: Rect, o: &RenderOptions) -> Result<Raster, ImagingError> {
        self.check_rect(rect)?;
        self.draw_with(rect, o, |cx| draw_stack(&self.layers, cx.blank()?, cx))
    }

    /// A rectangle drawn by `f` region by region (canvas tiles on `o.threads` threads), assembled.
    fn draw_with(
        &self,
        rect: Rect,
        o: &RenderOptions,
        f: impl Fn(&Ctx) -> Result<Raster, ImagingError> + Sync,
    ) -> Result<Raster, ImagingError> {
        let fmt = self.format();
        let tiles = self.tiles_in(rect);
        let tx = self.w.div_ceil(TILE) as usize;
        let want = Rect64::of(rect);
        let pieces: Vec<Rect64> = tiles.iter().map(|&t| Rect64::of(self.tile_rect(t, tx)).meet(&want)).collect();
        let runner = Runner::new(o.threads);
        let drawn = runner.items(pieces.len(), |k| {
            let cx = self.ctx(pieces[k], o);
            cx.check()?;
            cx.finish(f(&cx)?)
        })?;
        assemble(rect, fmt, &pieces, &drawn)
    }

    /// The whole canvas with only the layers of `s` drawn onto a transparent backdrop, as a stack of this
    /// document (for OpenRaster's baking: what a group or the part of a stack below a layer draws).
    pub(super) fn draw_layers(&self, s: &[Layer], o: &RenderOptions) -> Result<Raster, ImagingError> {
        self.draw_with(self.bounds(), o, |cx| draw_stack(s, cx.blank()?, cx))
    }

    /// The whole canvas with a base and the layers clipped to it drawn onto a transparent backdrop, before the
    /// result is blended down (the base drawn whether it is visible or not).
    pub(super) fn draw_clip_run(&self, base: &Layer, run: &[Layer], o: &RenderOptions) -> Result<Raster, ImagingError> {
        self.draw_with(self.bounds(), o, |cx| clip_result(base, run, cx))
    }

    /// The whole canvas, drawn ([`Document::render`] of [`Document::bounds`]).
    pub fn flatten(&self, o: &RenderOptions) -> Result<Raster, ImagingError> {
        self.render(self.bounds(), o)
    }
}

/// The raster of `rect` from region rasters covering it: their tiles taken as they are when the regions are the
/// result's own tiles, copied otherwise.
fn assemble(rect: Rect, fmt: PixelFormat, pieces: &[Rect64], drawn: &[Raster]) -> Result<Raster, ImagingError> {
    let shell = Raster::shell(rect.w as u32, rect.h as u32, fmt)?;
    let aligned = shell.tile_count() == pieces.len()
        && pieces.iter().enumerate().all(|(t, p)| {
            let tr = shell.tile_rect(t);
            Rect64::new(rect.x as i64 + tr.x as i64, rect.y as i64 + tr.y as i64, tr.w as i64, tr.h as i64) == *p
        });
    if aligned {
        return Ok(shell.with_tiles(drawn.iter().map(|r| r.tile(0).clone()).collect()));
    }
    let mut out = Raster::new(rect.w as u32, rect.h as u32, fmt)?;
    for (p, r) in pieces.iter().zip(drawn) {
        let at = Rect {
            x: (p.x0 - rect.x as i64) as i32,
            y: (p.y0 - rect.y as i64) as i32,
            w: r.width() as i32,
            h: r.height() as i32,
        };
        out.write_rect(at, fmt, &r.to_bytes(), r.width() as usize * fmt.bytes_per_pixel())?;
    }
    Ok(out)
}

/// Draws documents and keeps the canvas tiles it drew, each with the stamp it was drawn at: drawing again redraws
/// only the tiles that changed since ([`Document::changed_since`]). One renderer is for one document and its
/// clones (a history's states share stamps where their tiles are the same); another size or depth starts afresh.
///
/// ```
/// use brightkiln::imaging::doc::{Document, Layer, Renderer};
/// use brightkiln::imaging::{Depth, PixelFormat, Raster};
/// use brightkiln::Rect;
/// let mut doc = Document::new(600, 300, Depth::U8).unwrap();
/// let id = doc.push(Layer::pixels("paint", Raster::new(600, 300, PixelFormat::RGBA8).unwrap())).unwrap();
/// let mut view = Renderer::new();
/// view.render(&doc, doc.bounds(), &Default::default()).unwrap();
/// assert_eq!(view.tiles_drawn(), 6); // 3 x 2 tiles of 256 pixels
/// // paint one pixel: only its tile is drawn again
/// let dot = Rect { x: 300, y: 10, w: 1, h: 1 };
/// doc.edit_pixels(id, dot, |r| { r.set_pixel(300, 10, [1.0; 4]); Ok(()) }).unwrap();
/// let all = view.render(&doc, doc.bounds(), &Default::default()).unwrap();
/// assert_eq!(view.tiles_drawn(), 7);
/// assert_eq!(all.to_bytes(), doc.flatten(&Default::default()).unwrap().to_bytes());
/// ```
#[derive(Clone, Debug, Default)]
pub struct Renderer {
    size: (u32, u32),
    fmt: Option<PixelFormat>,
    tiles: Vec<Option<(u64, Raster)>>,
    drawn: u64,
    /// The cache it keeps its tiles in (`None`: its own tiles, above, and no group tiles).
    cache: Option<RenderCache>,
    /// A cache of its own for levels, made when a renderer without one is first asked for a level.
    own: Option<RenderCache>,
}

impl Renderer {
    /// A renderer holding no tiles, keeping the canvas tiles it draws itself.
    pub fn new() -> Renderer {
        Renderer::default()
    }

    /// A renderer keeping its tiles in `cache` (shared with whatever else uses it), with the composed tiles of
    /// isolated groups too, so that a change inside one group draws no other group again (see
    /// [`RenderCache`]). Its results are the same bytes as [`Renderer::new`]'s.
    pub fn with_cache(cache: RenderCache) -> Renderer {
        Renderer { cache: Some(cache), ..Renderer::default() }
    }

    /// The cache it keeps its tiles in, if it was made with one.
    pub fn cache(&self) -> Option<&RenderCache> {
        self.cache.as_ref()
    }

    /// Forgets every tile (a shared cache is left as it is: clear that with [`RenderCache::clear`]).
    pub fn clear(&mut self) {
        self.tiles.clear();
        self.fmt = None;
        self.own = None;
    }

    /// How many canvas tiles it has drawn in all (tiles taken from what it kept are not counted).
    pub fn tiles_drawn(&self) -> u64 {
        self.drawn
    }

    /// How many canvas tiles it keeps (with a cache: the canvas tiles the cache keeps for documents of the size and
    /// depth it last drew, at any stamp).
    pub fn tiles_kept(&self) -> usize {
        match &self.cache {
            Some(c) => self.fmt.map_or(0, |f| c.tiles_for(self.size, f.depth == Depth::U16)),
            None => self.tiles.iter().filter(|t| t.is_some()).count(),
        }
    }

    /// The number of levels of a document's tile pyramid: level 0 (the canvas) up to the first that is 1 x 1.
    pub fn level_count(doc: &Document) -> u32 {
        level_count(doc.w, doc.h)
    }

    /// The size of a level of a document's tile pyramid (`ceil(w / 2^level)` x `ceil(h / 2^level)`), or `None`
    /// past its last level.
    pub fn level_size(doc: &Document, level: u32) -> Option<(u32, u32)> {
        (level < level_count(doc.w, doc.h)).then(|| level_size(doc.w, doc.h, level)).flatten()
    }

    /// A rectangle of a level of the document's tile pyramid (in that level's pixels; level 0 is
    /// [`Renderer::render`]): each level is the one below halved (see [`RenderCache`] for the rule). The level
    /// tiles are kept in the renderer's cache (one of its own, of the default budget, when it was made without one),
    /// each with the newest stamp of the canvas tiles under it, so after a change only the level tiles over changed
    /// canvas tiles are made again.
    ///
    /// ```
    /// use brightkiln::imaging::doc::{Document, Layer, RenderCache, Renderer};
    /// use brightkiln::imaging::{Depth, PixelFormat, Raster};
    /// use brightkiln::Rect;
    /// let mut doc = Document::new(3, 1, Depth::U8).unwrap();
    /// let px = [200, 0, 0, 255, 100, 0, 0, 255, 0, 0, 255, 128];
    /// doc.push(Layer::pixels("p", Raster::from_bytes(3, 1, doc.format(), &px).unwrap())).unwrap();
    /// let mut r = Renderer::with_cache(RenderCache::default());
    /// assert_eq!(Renderer::level_size(&doc, 1), Some((2, 1)));
    /// let half = r.render_level(&doc, 1, Rect { x: 0, y: 0, w: 2, h: 1 }, &Default::default()).unwrap();
    /// // (200 + 100) / 2, both opaque; the last pixel alone
    /// assert_eq!(half.to_bytes(), [150, 0, 0, 255, 0, 0, 255, 128]);
    /// ```
    pub fn render_level(
        &mut self,
        doc: &Document,
        level: u32,
        rect: Rect,
        o: &RenderOptions,
    ) -> Result<Raster, ImagingError> {
        let (lw, lh) =
            Renderer::level_size(doc, level).ok_or_else(|| ImagingError::invalid("no such level of the pyramid"))?;
        let inside = rect.x >= 0
            && rect.y >= 0
            && rect.w >= 0
            && rect.h >= 0
            && rect.x as i64 + rect.w as i64 <= lw as i64
            && rect.y as i64 + rect.h as i64 <= lh as i64;
        if !inside {
            return Err(ImagingError::invalid("rectangle is outside the level"));
        }
        if self.cache.is_none() && self.own.is_none() {
            self.own = Some(RenderCache::default());
        }
        let cache = self.cache.clone().or_else(|| self.own.clone()).expect("a cache");
        self.size = (doc.w, doc.h);
        self.fmt = Some(doc.format());
        self.cached(doc, &cache, level, rect, o)
    }

    /// A rectangle of a level through `cache`.
    fn cached(
        &mut self,
        doc: &Document,
        cache: &RenderCache,
        level: u32,
        rect: Rect,
        o: &RenderOptions,
    ) -> Result<Raster, ImagingError> {
        let fmt = doc.format();
        if rect.w == 0 || rect.h == 0 {
            return Raster::new(rect.w as u32, rect.h as u32, fmt);
        }
        let p = Pyramid { doc, cache, o, drawn: Default::default() };
        let t = TILE as i32;
        let mut list = Vec::new();
        for j in rect.y / t..=(rect.y + rect.h - 1) / t {
            for i in rect.x / t..=(rect.x + rect.w - 1) / t {
                list.push((level, i as u32, j as u32));
            }
        }
        let got = p.tiles(&list)?;
        self.drawn += p.drawn.load(std::sync::atomic::Ordering::Relaxed);
        let want = Rect64::of(rect);
        let mut pieces = Vec::with_capacity(list.len());
        let mut parts = Vec::with_capacity(list.len());
        for (&at, kept) in list.iter().zip(got) {
            let full = Rect64::of(p.rect(at));
            let piece = full.meet(&want);
            if piece == full {
                parts.push(kept);
            } else {
                let cx = doc.ctx(full, o);
                parts.push(cx.crop(&kept, full.x0, full.y0, &piece)?.expect("inside the tile").0);
            }
            pieces.push(piece);
        }
        assemble(rect, fmt, &pieces, &parts)
    }

    /// A rectangle of the canvas, as [`Document::render`] gives it: tiles whose stamp has not changed come from
    /// what the renderer kept, the others are drawn (whole) and kept.
    pub fn render(&mut self, doc: &Document, rect: Rect, o: &RenderOptions) -> Result<Raster, ImagingError> {
        doc.check_rect(rect)?;
        if let Some(cache) = self.cache.clone() {
            self.size = (doc.w, doc.h);
            self.fmt = Some(doc.format());
            return self.cached(doc, &cache, 0, rect, o);
        }
        let fmt = doc.format();
        let n = doc.tile_stamps().len();
        if self.size != (doc.w, doc.h) || self.fmt != Some(fmt) || self.tiles.len() != n {
            self.size = (doc.w, doc.h);
            self.fmt = Some(fmt);
            self.tiles = vec![None; n];
        }
        let tiles = doc.tiles_in(rect);
        let stamps = doc.tile_stamps();
        let tx = doc.w.div_ceil(TILE) as usize;
        let stale: Vec<usize> =
            tiles.iter().copied().filter(|&t| !matches!(&self.tiles[t], Some((s, _)) if *s == stamps[t])).collect();
        let runner = Runner::new(o.threads);
        let drawn = runner.items(stale.len(), |k| doc.draw_region(Rect64::of(doc.tile_rect(stale[k], tx)), o))?;
        self.drawn += stale.len() as u64;
        for (t, r) in stale.into_iter().zip(drawn) {
            self.tiles[t] = Some((stamps[t], r));
        }
        let want = Rect64::of(rect);
        let mut pieces = Vec::with_capacity(tiles.len());
        let mut parts = Vec::with_capacity(tiles.len());
        for &t in &tiles {
            let full = Rect64::of(doc.tile_rect(t, tx));
            let p = full.meet(&want);
            let kept = &self.tiles[t].as_ref().expect("drawn above").1;
            if p == full {
                parts.push(kept.clone());
            } else {
                let cx = doc.ctx(full, o);
                parts.push(cx.crop(kept, full.x0, full.y0, &p)?.expect("inside the tile").0);
            }
            pieces.push(p);
        }
        assemble(rect, fmt, &pieces, &parts)
    }
}

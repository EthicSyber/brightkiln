//! A cache shared by renderers: canvas tiles, the levels of a tile pyramid, and the composed tiles of groups, under
//! one byte budget.
//!
//! See [`RenderCache`] for the rules.

use super::{Content, Document, Layer, Rect64};
use crate::imaging::batch::Step;
use crate::imaging::color::lin::Tables;
use crate::imaging::composite::BlendMode;
use crate::imaging::{Depth, ImagingError, PixelFormat, Raster, Runner, TILE};
use crate::surface::Rect;
use std::collections::{BTreeMap, HashMap};
use std::sync::{Arc, Mutex, MutexGuard, Weak};

/// The default budget of a [`RenderCache`]: 512 MiB.
const DEFAULT_BUDGET: u64 = 512 << 20;

/// What a [`RenderCache`] holds and has done.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[non_exhaustive]
pub struct CacheStats {
    /// The most bytes it keeps.
    pub budget: u64,
    /// The bytes it keeps now (pixels only).
    pub bytes: u64,
    /// Canvas tiles kept.
    pub tiles: usize,
    /// Tiles of the pyramid's levels (1 and up) kept.
    pub level_tiles: usize,
    /// Composed group tiles kept.
    pub groups: usize,
    /// Canvas tiles drawn (not found in the cache).
    pub tiles_drawn: u64,
    /// Canvas tiles found in the cache.
    pub tiles_reused: u64,
    /// Level tiles made by halving.
    pub levels_drawn: u64,
    /// Level tiles found in the cache.
    pub levels_reused: u64,
    /// Group tiles composed.
    pub groups_drawn: u64,
    /// Group tiles found in the cache.
    pub groups_reused: u64,
}

/// A cache of drawn tiles shared by [`Renderer`](super::Renderer)s: canvas tiles, the levels of a tile pyramid and
/// the composed tiles of groups, under one byte budget (512 MiB by default). Cloning gives another handle to the
/// same cache; it can be used from several threads at once.
///
/// **Canvas tiles and levels.** Level 0 is the canvas itself, in tiles of [`TILE`] pixels; level `L` is level
/// `L − 1` halved, `ceil(w / 2^L)` x `ceil(h / 2^L)` pixels, in tiles of its own. A tile of level `L` is kept with
/// the newest stamp of the canvas tiles it covers (the `2^L` x `2^L` block under it). Stamps come from one counter of
/// the whole process and every change to a document's pixels gives the tiles it touches a new one, so a document
/// (or a clone of it, a history's other state, a preview's copy) whose covered tiles have the same newest stamp has
/// the same pixels there: the stamp names the pixels exactly, and a kept tile is used whatever document asks.
///
/// **Halving.** A level's pixel is the mean of the block of 2 x 2 pixels under it in the level below (1 or 2 at
/// its right and bottom edges, where the level below ends), on the stored values: alpha the block's mean, colour
/// the alpha-weighted mean of its colours (0 where the block is clear), each rounded to the nearest code, halves
/// up. Where a whole block is present this is
/// [`resize`](crate::imaging::resample::resize) by 2 with [`Sampler::Box`](crate::imaging::resample::Sampler::Box)
/// on stored values without a dither, exactly. A document drawn in linear light
/// ([`Document::set_linear_light`](super::Document::set_linear_light)) halves its colour in linear values instead:
/// the code (by the working profile's curve) of `Σ L·a / Σ a` over the block, `L` each pixel's linear value
/// (`curve(code / max)` in f64) and `a` its alpha code, summed in f64 left to right, then top to bottom; alpha is
/// halved as above.
///
/// **Groups.** For an isolated group of two or more layers, the renderer keeps the group's layers composed onto a
/// transparent canvas tile (before the group's own opacity, blend mode and mask are applied), with what it was made
/// from: every layer's settings and place, and the raster tiles of its pixels, mask and drawn text that meet the
/// canvas tile. Tiles are compared by identity (a tile shared between two states of a history is the same tile), and
/// the cache keeps a weak reference to each, so a changed tile always has another identity. A change outside the
/// group, or of the group's own settings, leaves its composed tiles as they are.
///
/// **Budget.** Everything kept counts its pixel bytes; past the budget the least recently used goes first. What a
/// renderer is drawing right now is held by the renderer, not the cache, so the budget always holds (a budget of 0
/// keeps nothing).
///
/// A [`History`](super::History) has one, which its tools use to read the merged image
/// ([`History::render_cache`](super::History::render_cache)); give it to a renderer to share the tiles.
///
/// ```
/// use brightkiln::imaging::doc::{Document, Layer, RenderCache, Renderer};
/// use brightkiln::imaging::{Depth, PixelFormat, Raster};
/// let mut doc = Document::new(512, 256, Depth::U8).unwrap();
/// let mut a = Raster::new(512, 256, PixelFormat::RGBA8).unwrap();
/// a.fill([1.0, 0.0, 0.0, 1.0]);
/// let g = doc.push(Layer::group("group")).unwrap();
/// doc.insert(Some(g), 0, Layer::pixels("a", a.clone())).unwrap();
/// doc.insert(Some(g), 1, Layer::pixels("b", a)).unwrap();
/// let top = doc.push(Layer::pixels("top", Raster::new(512, 256, PixelFormat::RGBA8).unwrap())).unwrap();
/// let cache = RenderCache::new(64 << 20);
/// let mut view = Renderer::with_cache(cache.clone());
/// view.render(&doc, doc.bounds(), &Default::default()).unwrap();
/// assert_eq!(cache.stats().groups_drawn, 2); // the group composed on both canvas tiles
/// // a change above the group draws both tiles again, but not the group
/// doc.edit(top, |l| l.opacity = 0.5).unwrap();
/// view.render(&doc, doc.bounds(), &Default::default()).unwrap();
/// let s = cache.stats();
/// assert_eq!((s.tiles_drawn, s.groups_drawn, s.groups_reused), (4, 2, 2));
/// ```
#[derive(Clone)]
pub struct RenderCache {
    inner: Arc<Mutex<Inner>>,
}

impl Default for RenderCache {
    fn default() -> RenderCache {
        RenderCache::new(DEFAULT_BUDGET)
    }
}

impl std::fmt::Debug for RenderCache {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("RenderCache").field("stats", &self.stats()).finish()
    }
}

/// Where a kept raster belongs.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
enum Key {
    /// A tile of a level (0: the canvas) at a size and depth, by its newest covered stamp.
    Tile { size: (u32, u32), wide: bool, level: u8, at: (u32, u32), stamp: u64 },
    /// A group's composed canvas tile, by a hash of what it was made from (the entry holds all of it: several
    /// states of a group, a history's undone one say, can be kept at once).
    Group { size: (u32, u32), wide: bool, light: Option<u64>, id: u64, tile: u32, hash: u64 },
}

struct Entry {
    raster: Raster,
    /// What a group's tile was made from (empty for other tiles).
    fp: Vec<Fp>,
    bytes: u64,
    tick: u64,
}

#[derive(Default)]
struct Inner {
    budget: u64,
    bytes: u64,
    tick: u64,
    map: HashMap<Key, Entry>,
    /// Entries by their last use.
    order: BTreeMap<u64, Key>,
    stats: CacheStats,
}

impl Inner {
    fn touch(&mut self, k: Key) -> Option<&Entry> {
        self.tick += 1;
        let tick = self.tick;
        let e = self.map.get_mut(&k)?;
        self.order.remove(&e.tick);
        e.tick = tick;
        self.order.insert(tick, k);
        Some(e)
    }

    fn remove(&mut self, k: &Key) {
        if let Some(e) = self.map.remove(k) {
            self.order.remove(&e.tick);
            self.bytes -= e.bytes;
        }
    }

    fn put(&mut self, k: Key, raster: Raster, fp: Vec<Fp>) {
        self.remove(&k);
        let bytes = raster.width() as u64 * raster.height() as u64 * raster.format().bytes_per_pixel() as u64;
        if bytes > self.budget {
            return;
        }
        self.evict_to(self.budget - bytes);
        self.tick += 1;
        self.order.insert(self.tick, k);
        self.map.insert(k, Entry { raster, fp, bytes, tick: self.tick });
        self.bytes += bytes;
    }

    /// Drops the least recently used until at most `limit` bytes are kept.
    fn evict_to(&mut self, limit: u64) {
        while self.bytes > limit {
            let Some((_, k)) = self.order.pop_first() else { break };
            if let Some(e) = self.map.remove(&k) {
                self.bytes -= e.bytes;
            }
        }
    }
}

impl RenderCache {
    /// An empty cache keeping at most `budget` bytes of pixels.
    pub fn new(budget: u64) -> RenderCache {
        let inner = Inner { budget, ..Inner::default() };
        RenderCache { inner: Arc::new(Mutex::new(inner)) }
    }

    fn lock(&self) -> MutexGuard<'_, Inner> {
        self.inner.lock().unwrap_or_else(|e| e.into_inner())
    }

    /// The most bytes it keeps.
    pub fn budget(&self) -> u64 {
        self.lock().budget
    }

    /// Sets the most bytes it keeps, dropping the least recently used past it.
    pub fn set_budget(&self, budget: u64) {
        let mut g = self.lock();
        g.budget = budget;
        g.evict_to(budget);
    }

    /// Forgets everything it keeps (its counts stay).
    pub fn clear(&self) {
        let mut g = self.lock();
        g.map.clear();
        g.order.clear();
        g.bytes = 0;
    }

    /// What it holds and has done.
    pub fn stats(&self) -> CacheStats {
        let g = self.lock();
        let mut s = g.stats;
        s.budget = g.budget;
        s.bytes = g.bytes;
        s.tiles = 0;
        s.level_tiles = 0;
        s.groups = 0;
        for k in g.map.keys() {
            match k {
                Key::Tile { level: 0, .. } => s.tiles += 1,
                Key::Tile { .. } => s.level_tiles += 1,
                Key::Group { .. } => s.groups += 1,
            }
        }
        s
    }

    /// Whether two handles are the same cache.
    pub fn same(&self, o: &RenderCache) -> bool {
        Arc::ptr_eq(&self.inner, &o.inner)
    }

    /// Canvas tiles kept for documents of this size and depth (any stamp).
    pub(crate) fn tiles_for(&self, size: (u32, u32), wide: bool) -> usize {
        let g = self.lock();
        g.map
            .keys()
            .filter(|k| matches!(k, Key::Tile { size: s, wide: w, level: 0, .. } if *s == size && *w == wide))
            .count()
    }

    fn tile_get(&self, k: Key) -> Option<Raster> {
        let mut g = self.lock();
        let found = g.touch(k).map(|e| e.raster.clone());
        let level0 = matches!(k, Key::Tile { level: 0, .. });
        match (&found, level0) {
            (Some(_), true) => g.stats.tiles_reused += 1,
            (Some(_), false) => g.stats.levels_reused += 1,
            _ => {}
        }
        found
    }

    fn tile_put(&self, k: Key, r: Raster) {
        let mut g = self.lock();
        if matches!(k, Key::Tile { level: 0, .. }) {
            g.stats.tiles_drawn += 1;
        } else {
            g.stats.levels_drawn += 1;
        }
        g.put(k, r, Vec::new());
    }

    /// A group's composed canvas tile when what it was made from is `fp`.
    pub(crate) fn group_get(&self, k: &GroupKey, fp: &[Fp]) -> Option<Raster> {
        let mut g = self.lock();
        let key = k.key(fp);
        let hit = g.map.get(&key).is_some_and(|e| e.fp == fp);
        if !hit {
            return None;
        }
        g.stats.groups_reused += 1;
        g.touch(key).map(|e| e.raster.clone())
    }

    pub(crate) fn group_put(&self, k: &GroupKey, fp: Vec<Fp>, r: Raster) {
        let mut g = self.lock();
        g.stats.groups_drawn += 1;
        let key = k.key(&fp);
        g.put(key, r, fp);
    }
}

/// Where a group's tile goes, but for the group's id.
#[derive(Clone, Debug)]
pub(crate) struct GroupKey {
    pub(crate) size: (u32, u32),
    pub(crate) wide: bool,
    /// The curves' key in linear light (the tile is linear floats then), `None` on stored values.
    pub(crate) light: Option<u64>,
    pub(crate) id: u64,
    pub(crate) tile: u32,
}

impl GroupKey {
    fn key(&self, fp: &[Fp]) -> Key {
        use std::hash::{Hash, Hasher};
        let mut h = std::hash::DefaultHasher::new();
        for f in fp {
            match f {
                Fp::Layer(l) => {
                    0u8.hash(&mut h);
                    (l.visible, l.opacity, l.blend, l.clip, l.mask).hash(&mut h);
                    match &l.kind {
                        Kind::Pixels(p) => (0u8, p).hash(&mut h),
                        Kind::Text(p) => (1u8, p).hash(&mut h),
                        Kind::Group(t) => (2u8, t).hash(&mut h),
                        Kind::Adjust(_) => 3u8.hash(&mut h), // told apart by the entry's comparison
                    }
                }
                Fp::Tile(w) => (1u8, w.as_ptr() as usize).hash(&mut h),
                Fp::Up => 2u8.hash(&mut h),
            }
        }
        Key::Group {
            size: self.size,
            wide: self.wide,
            light: self.light,
            id: self.id,
            tile: self.tile,
            hash: h.finish(),
        }
    }
}

// ------------------------------------------------------------------ what a group's tile is made from

/// One part of what a group's composed tile was made from.
#[derive(Debug)]
pub(crate) enum Fp {
    /// A layer's settings and place.
    Layer(LayerFp),
    /// A raster tile, by identity.
    Tile(Weak<Vec<u8>>),
    /// The end of a group's layers.
    Up,
}

impl PartialEq for Fp {
    fn eq(&self, o: &Fp) -> bool {
        match (self, o) {
            (Fp::Layer(a), Fp::Layer(b)) => a == b,
            (Fp::Tile(a), Fp::Tile(b)) => Weak::ptr_eq(a, b),
            (Fp::Up, Fp::Up) => true,
            _ => false,
        }
    }
}

type Place = (i32, i32, u32, u32);

#[derive(Debug, PartialEq)]
pub(crate) struct LayerFp {
    visible: bool,
    opacity: u32,
    blend: BlendMode,
    clip: bool,
    /// Enabled, outside value, place.
    mask: Option<(bool, bool, Place)>,
    kind: Kind,
}

#[derive(Debug, PartialEq)]
enum Kind {
    Pixels(Place),
    Text(Option<Place>),
    Group(bool),
    Adjust(Step),
}

fn place(r: &Raster, x: i32, y: i32) -> Place {
    (x, y, r.width(), r.height())
}

/// How many layers a stack holds, counting at most to `cap`.
pub(crate) fn count_to(s: &[Layer], cap: usize) -> usize {
    let mut n = 0;
    for l in s {
        n += 1 + count_to(l.children(), cap);
        if n >= cap {
            return cap;
        }
    }
    n
}

/// What a stack's tile at `region` is made from: every layer's settings and place, and, for visible layers, the
/// tiles of their pixels and mask that meet the region (a hidden layer draws nothing whatever its pixels).
pub(crate) fn fingerprint(s: &[Layer], region: &Rect64, out: &mut Vec<Fp>) {
    for l in s {
        let kind = match &l.content {
            Content::Pixels { raster, x, y } => Kind::Pixels(place(raster, *x, *y)),
            Content::Text(t) => Kind::Text(t.drawn().map(|(r, x, y)| place(r, x, y))),
            Content::Group { pass_through, .. } => Kind::Group(*pass_through),
            Content::Adjustment(step) => Kind::Adjust(step.clone()),
        };
        let mask = l.mask.as_ref().map(|m| (m.enabled, m.reveal_outside, place(&m.raster, m.x, m.y)));
        out.push(Fp::Layer(LayerFp {
            visible: l.visible,
            opacity: l.opacity.to_bits(),
            blend: l.blend,
            clip: l.clip,
            mask,
            kind,
        }));
        if !l.visible {
            continue;
        }
        if let Some((r, x, y)) = l.content.placed() {
            tiles_meeting(r, x, y, region, out);
        }
        if let Some(m) = l.mask.as_ref().filter(|m| m.enabled) {
            tiles_meeting(&m.raster, m.x, m.y, region, out);
        }
        if let Content::Group { children, .. } = &l.content {
            fingerprint(children, region, out);
            out.push(Fp::Up);
        }
    }
}

/// The tiles of `r` (its top-left corner at `(x, y)`) meeting `region`.
fn tiles_meeting(r: &Raster, x: i32, y: i32, region: &Rect64, out: &mut Vec<Fp>) {
    let (w, h) = (r.width() as i64, r.height() as i64);
    let at = Rect64::new(x as i64, y as i64, w, h).meet(region);
    if at.is_empty() || r.tile_count() == 0 {
        return;
    }
    let t = TILE as i64;
    let tx = (w as u64).div_ceil(t as u64) as i64;
    let (x0, x1) = ((at.x0 - x as i64) / t, (at.x1 - 1 - x as i64) / t);
    let (y0, y1) = ((at.y0 - y as i64) / t, (at.y1 - 1 - y as i64) / t);
    for ty in y0..=y1 {
        for txi in x0..=x1 {
            out.push(Fp::Tile(Arc::downgrade(r.tile((ty * tx + txi) as usize))));
        }
    }
}

// ------------------------------------------------------------------ halving

/// `src` (RGBA, 8 or 16 bits) halved by the module's rule: `ceil(w / 2)` x `ceil(h / 2)` pixels.
///
/// In linear light (`lin`: the document's tables at its depth) the colour is instead the code of
/// `Σ L(c)·a / Σ a` by the curve's thresholds, `L` each pixel's decoded `f64` value, `a` its alpha code, the sums in
/// f64 over the pixels in order (left to right, top to bottom); alpha is halved as on stored values.
pub(crate) fn halve(src: &Raster, lin: Option<&Tables>) -> Result<Raster, ImagingError> {
    let fmt = src.format();
    let (sw, sh) = (src.width() as usize, src.height() as usize);
    let (w, h) = (sw.div_ceil(2), sh.div_ceil(2));
    let wide = fmt.depth == Depth::U16;
    let bytes = src.to_bytes();
    let code = |x: usize, y: usize, c: usize| -> u64 {
        let i = (y * sw + x) * 4 + c;
        if wide {
            u16::from_ne_bytes([bytes[2 * i], bytes[2 * i + 1]]) as u64
        } else {
            bytes[i] as u64
        }
    };
    let max: u64 = if wide { 65535 } else { 255 };
    let bpc = if wide { 2 } else { 1 };
    let mut out = crate::imaging::raster::alloc_zeroed(w * h * 4 * bpc)?;
    for y in 0..h {
        for x in 0..w {
            let (mut s, mut a, mut n) = ([0u64; 3], 0u64, 0u64);
            let mut sl = [0f64; 3];
            for (px, py) in [(2 * x, 2 * y), (2 * x + 1, 2 * y), (2 * x, 2 * y + 1), (2 * x + 1, 2 * y + 1)] {
                if px < sw && py < sh {
                    let pa = code(px, py, 3);
                    a += pa;
                    n += 1;
                    match lin {
                        None => {
                            for (c, v) in s.iter_mut().enumerate() {
                                *v += code(px, py, c) * pa;
                            }
                        }
                        Some(t) => {
                            for (c, v) in sl.iter_mut().enumerate() {
                                *v += t.dec64[c][code(px, py, c) as usize] * pa as f64;
                            }
                        }
                    }
                }
            }
            let mut px = [0u64; 4];
            px[3] = (2 * a + n) / (2 * n);
            match lin {
                None => {
                    for (p, v) in px[..3].iter_mut().zip(s) {
                        *p = if a > 0 { ((2 * v + a) / (2 * a)).min(max) } else { 0 };
                    }
                }
                Some(t) => {
                    for (c, (p, v)) in px[..3].iter_mut().zip(sl).enumerate() {
                        *p = if a > 0 { t.enc(c, v / a as f64) as u64 } else { 0 };
                    }
                }
            }
            let o = (y * w + x) * 4 * bpc;
            for (c, v) in px.iter().enumerate() {
                if wide {
                    out[o + 2 * c..o + 2 * c + 2].copy_from_slice(&(*v as u16).to_ne_bytes());
                } else {
                    out[o + c] = *v as u8;
                }
            }
        }
    }
    Raster::from_bytes(w as u32, h as u32, fmt, &out)
}

// ------------------------------------------------------------------ the pyramid

/// The size of level `level` of a `w` x `h` canvas (`None` past 31).
pub(crate) fn level_size(w: u32, h: u32, level: u32) -> Option<(u32, u32)> {
    if level > 31 {
        return None;
    }
    let d = 1u64 << level;
    Some(((w as u64).div_ceil(d) as u32, (h as u64).div_ceil(d) as u32))
}

/// The number of levels of a `w` x `h` canvas: level 0 up to the first that is 1 x 1.
pub(crate) fn level_count(w: u32, h: u32) -> u32 {
    let mut n = 1;
    let mut s = w.max(h) as u64;
    while s > 1 {
        s = s.div_ceil(2);
        n += 1;
    }
    n
}

/// Draws tiles of a document's levels through a cache.
pub(crate) struct Pyramid<'a> {
    pub(crate) doc: &'a Document,
    pub(crate) cache: &'a RenderCache,
    pub(crate) o: &'a super::RenderOptions,
    /// Canvas tiles it drew.
    pub(crate) drawn: std::sync::atomic::AtomicU64,
}

/// A tile of a level: (level, column, row).
pub(crate) type At = (u32, u32, u32);

impl Pyramid<'_> {
    fn wide(&self) -> bool {
        self.doc.depth() == Depth::U16
    }

    fn fmt(&self) -> PixelFormat {
        self.doc.format()
    }

    /// The tiles of a level, columns and rows.
    pub(crate) fn grid(&self, level: u32) -> (u32, u32) {
        let (w, h) = level_size(self.doc.width(), self.doc.height(), level).unwrap_or((1, 1));
        (w.div_ceil(TILE), h.div_ceil(TILE))
    }

    /// A level tile's rectangle in its level's pixels.
    pub(crate) fn rect(&self, (level, i, j): At) -> Rect {
        let (w, h) = level_size(self.doc.width(), self.doc.height(), level).unwrap_or((1, 1));
        let (x, y) = (i * TILE, j * TILE);
        Rect { x: x as i32, y: y as i32, w: (w - x).min(TILE) as i32, h: (h - y).min(TILE) as i32 }
    }

    /// The newest stamp of the canvas tiles a level tile covers.
    fn stamp(&self, (level, i, j): At) -> u64 {
        let stamps = self.doc.tile_stamps();
        let (tx, ty) = self.grid(0);
        let (x0, y0) = ((i as u64) << level, (j as u64) << level);
        let x1 = ((i as u64 + 1) << level).min(tx as u64);
        let y1 = ((j as u64 + 1) << level).min(ty as u64);
        let mut m = 0;
        for y in y0..y1 {
            for x in x0..x1 {
                m = m.max(stamps[(y * tx as u64 + x) as usize]);
            }
        }
        m
    }

    fn key(&self, at: At) -> Key {
        let size = (self.doc.width(), self.doc.height());
        Key::Tile { size, wide: self.wide(), level: at.0 as u8, at: (at.1, at.2), stamp: self.stamp(at) }
    }

    /// The tiles `list` (all of one level), from the cache or drawn (and kept), in order. Work is spread over the
    /// options' threads: when there are fewer missing tiles than threads, the level below is made first, together.
    pub(crate) fn tiles(&self, list: &[At]) -> Result<Vec<Raster>, ImagingError> {
        let mut out: Vec<Option<Raster>> = list.iter().map(|&a| self.cache.tile_get(self.key(a))).collect();
        let missing: Vec<usize> = (0..list.len()).filter(|&k| out[k].is_none()).collect();
        if missing.is_empty() {
            return Ok(out.into_iter().map(|r| r.expect("found")).collect());
        }
        let mut runner = Runner::new(self.o.threads);
        if let Some(c) = &self.o.cancel {
            runner = runner.with_cancel(c.clone());
        }
        let level = list[missing[0]].0;
        let made = if level == 0 || missing.len() >= runner.threads() {
            runner.items(missing.len(), |k| self.one(list[missing[k]]))?
        } else {
            let mut below: Vec<At> = Vec::new();
            for &k in &missing {
                for c in self.children(list[k]) {
                    if !below.contains(&c) {
                        below.push(c);
                    }
                }
            }
            let got = self.tiles(&below)?;
            runner.items(missing.len(), |k| {
                let at = list[missing[k]];
                let parts: Vec<(At, &Raster)> = self
                    .children(at)
                    .into_iter()
                    .map(|c| (c, &got[below.iter().position(|b| *b == c).expect("made")]))
                    .collect();
                let r = self.combine(at, &parts)?;
                self.cache.tile_put(self.key(at), r.clone());
                Ok(r)
            })?
        };
        for (k, r) in missing.into_iter().zip(made) {
            out[k] = Some(r);
        }
        Ok(out.into_iter().map(|r| r.expect("made")).collect())
    }

    /// One tile, from the cache or drawn on this thread (and kept).
    fn one(&self, at: At) -> Result<Raster, ImagingError> {
        let key = self.key(at);
        if let Some(r) = self.cache.tile_get(key) {
            return Ok(r);
        }
        let r = if at.0 == 0 {
            let tx = self.grid(0).0;
            let t = at.2 * tx + at.1;
            let r = self.doc.draw_tile(t, self.o, self.cache)?;
            self.drawn.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
            r
        } else {
            let kids = self.children(at);
            let mut held = Vec::with_capacity(kids.len());
            for c in &kids {
                held.push(self.one(*c)?);
            }
            let parts: Vec<(At, &Raster)> = kids.iter().copied().zip(held.iter()).collect();
            self.combine(at, &parts)?
        };
        self.cache.tile_put(key, r.clone());
        Ok(r)
    }

    /// The tiles of the level below under a tile (1 to 4).
    fn children(&self, (level, i, j): At) -> Vec<At> {
        let (cx, cy) = self.grid(level - 1);
        let mut v = Vec::with_capacity(4);
        for dj in 0..2 {
            for di in 0..2 {
                let (ci, cj) = (2 * i + di, 2 * j + dj);
                if ci < cx && cj < cy {
                    v.push((level - 1, ci, cj));
                }
            }
        }
        v
    }

    /// A tile halved from the tiles under it.
    fn combine(&self, at: At, parts: &[(At, &Raster)]) -> Result<Raster, ImagingError> {
        if let Some(c) = &self.o.cancel {
            if c.load(std::sync::atomic::Ordering::Relaxed) {
                return Err(ImagingError::cancelled());
            }
        }
        let (_, i, j) = at;
        let fmt = self.fmt();
        let (bw, bh) = parts.iter().fold((0u32, 0u32), |(w, h), (c, r)| {
            (w.max((c.1 - 2 * i) * TILE + r.width()), h.max((c.2 - 2 * j) * TILE + r.height()))
        });
        let mut src = Raster::new(bw, bh, fmt)?;
        for (c, r) in parts {
            let rect = Rect {
                x: ((c.1 - 2 * i) * TILE) as i32,
                y: ((c.2 - 2 * j) * TILE) as i32,
                w: r.width() as i32,
                h: r.height() as i32,
            };
            src.write_rect(rect, fmt, &r.to_bytes(), r.width() as usize * fmt.bytes_per_pixel())?;
        }
        halve(&src, self.doc.light().map(|l| l.tables(self.doc.depth())))
    }
}

//! Thumbnail grids: a view whose items show as thumbnails with labels in rows that wrap to the width. The items come
//! from the view's [`RowSource`] (top level only) and share the views' selection, cursor and scrolling; only the
//! rows that show are asked for, laid out and drawn. Thumbnails come from the app by event: an item that shows
//! without one queues [`UiEventKind::ThumbnailWanted`], and [`Ui::set_thumbnail`] keeps a copy scaled to the box at
//! the physical size, as an image the UI owns. The copies stay under a byte budget, the least recently shown dropped
//! first; copies that show are kept past it.

use std::collections::{BTreeMap, BTreeSet};

use super::*;
use crate::surface::Surface;
use crate::text::Font;

/// The box side's range, in logical pixels.
const MIN_SIZE: f32 = 16.0;
const MAX_SIZE: f32 = 1024.0;
/// How many items across a `Fit` width holds, and how many rows a `Fit` height shows at most.
const FIT_COLS: usize = 4;
const FIT_GRID_ROWS: usize = 3;
/// What ends a label cut to fit (bk_sans has no ellipsis glyph).
const CUT: &str = "...";

/// A thumbnail's copy: the owned image, its size in bytes and when it last showed.
#[derive(Clone, Copy, Debug)]
struct Thumb {
    image: ImageId,
    bytes: usize,
    used: u64,
}

/// A thumbnail grid's settings, copies and layout.
#[derive(Clone, Debug)]
pub(in crate::ui) struct Grid {
    /// The box's side, in logical pixels.
    size: f32,
    budget: usize,
    copies: BTreeMap<u64, Thumb>,
    /// The copies by when they last showed: (used, key).
    lru: BTreeSet<(u64, u64)>,
    bytes: usize,
    tick: u64,
    /// The keys shown as of the last layout, and those of them asked for and not yet given.
    shown: BTreeSet<u64>,
    asked: BTreeSet<u64>,
    /// The physical box side the copies were made for (0 before the first).
    side: u32,
    /// As of the last layout (logical): an item's width and height, the gap between items, the labels' text height
    /// and the items' padding.
    cell: [f32; 2],
    gap: f32,
    text_h: f32,
    pad: super::super::Edges,
    /// The map the copies are made through (0.34).
    display: Option<super::super::picker::Shown>,
}

impl Grid {
    /// As of the last layout (logical): an item's width and height, and the gap between items.
    pub(super) fn metrics(&self) -> ([f32; 2], f32) {
        (self.cell, self.gap)
    }

    pub(super) fn new() -> Self {
        Self {
            size: 96.0,
            budget: 64 << 20,
            copies: BTreeMap::new(),
            lru: BTreeSet::new(),
            bytes: 0,
            tick: 0,
            shown: BTreeSet::new(),
            asked: BTreeSet::new(),
            side: 0,
            cell: [1.0; 2],
            gap: 0.0,
            text_h: 0.0,
            pad: super::super::Edges::ZERO,
            display: None,
        }
    }
}

/// Where item `flat` starts (logical), from a grid's scroll state and layout.
fn origin(v: &ViewState, g: &Grid, flat: usize) -> [f32; 2] {
    let cols = v.cols.max(1);
    let (col, row) = (flat % cols, flat / cols);
    let x = v.scroll.view[0] + col as f32 * (g.cell[0] + g.gap);
    let y = v.scroll.view[1] as f64 + row as f64 * v.pitch as f64 - v.scroll.offset[1] as f64;
    [x, y as f32]
}

/// An item's box in physical pixels: its corner rounded, its side the grid's physical side.
fn box_rect(s: f32, side: u32, pad: super::super::Edges, o: [f32; 2]) -> Rect {
    let x = ((o[0] + pad.left) * s).round().clamp(-1e9, 1e9) as i32;
    let y = ((o[1] + pad.top) * s).round().clamp(-1e9, 1e9) as i32;
    Rect { x, y, w: side as i32, h: side as i32 }
}

/// A copy of `src` that fits a `side` x `side` box: as it is when it fits, else shrunk keeping its shape by an area
/// average (premultiplied, integer weights, rounded).
pub(super) fn shrink(src: &Surface, side: u32) -> Surface {
    match shrink_rgba(src.width(), src.height(), src.as_bytes(), side) {
        None => src.clone(),
        Some((w, h, out)) => Surface::from_rgba(w, h, out).expect("a w x h buffer"),
    }
}

/// [`shrink`] on 8-bit straight RGBA rows of `sw` x `sh` pixels: `None` when they fit the box as they are, else the
/// new size and pixels. Also the image browser's thumbnails' rule (`imaging::browse`).
pub(crate) fn shrink_rgba(sw: u32, sh: u32, px: &[u8], side: u32) -> Option<(u32, u32, Vec<u8>)> {
    let (sw, sh) = (sw as u64, sh as u64);
    let side = side.max(1) as u64;
    if sw <= side && sh <= side {
        return None;
    }
    let m = sw.max(sh);
    let w = ((sw * side + m / 2) / m).clamp(1, side);
    let h = ((sh * side + m / 2) / m).clamp(1, side);
    // Output pixel i covers source units [i * sw, (i + 1) * sw) where a source pixel is w units wide: overlaps per
    // axis, as (first source pixel, weights).
    let spans = |n: u64, out: u64| -> Vec<(usize, Vec<u64>)> {
        (0..out)
            .map(|i| {
                let (a, b) = (i * n, (i + 1) * n);
                let first = a / out;
                let mut ws = Vec::new();
                let mut p = first;
                while p * out < b {
                    let lo = (p * out).max(a);
                    let hi = ((p + 1) * out).min(b);
                    ws.push(hi - lo);
                    p += 1;
                }
                (first as usize, ws)
            })
            .collect()
    };
    let (xs, ys) = (spans(sw, w), spans(sh, h));
    let total = sw * sh; // the weights of one output pixel sum to this
    let stride = sw as usize * 4;
    let mut out = vec![0u8; (w * h * 4) as usize];
    for (oy, (y0, wy)) in ys.iter().enumerate() {
        for (ox, (x0, wx)) in xs.iter().enumerate() {
            let mut acc = [0u64; 4]; // premultiplied colour sums, then alpha's
            for (j, &ky) in wy.iter().enumerate() {
                let row = &px[(y0 + j) * stride..];
                for (i, &kx) in wx.iter().enumerate() {
                    let p = &row[(x0 + i) * 4..(x0 + i) * 4 + 4];
                    let k = kx * ky;
                    let a = u64::from(p[3]) * k;
                    acc[0] += u64::from(p[0]) * a;
                    acc[1] += u64::from(p[1]) * a;
                    acc[2] += u64::from(p[2]) * a;
                    acc[3] += a;
                }
            }
            let o = (oy * w as usize + ox) * 4;
            // A clear pixel (no alpha at all) keeps colour 0.
            for (d, &a) in out[o..o + 3].iter_mut().zip(&acc[..3]) {
                *d = (a + acc[3] / 2).checked_div(acc[3]).map_or(0, |v| v.min(255) as u8);
            }
            out[o + 3] = ((acc[3] + total / 2) / total).min(255) as u8;
        }
    }
    Some((w as u32, h as u32, out))
}

/// `text` cut to fit `avail` physical pixels, ending in "...", or `None` if not even that fits.
fn cut(font: &mut Font, text: &str, px: f32, avail: i32) -> Option<String> {
    let fits = |font: &mut Font, t: &str| font.measure(t, px).0 as i64 <= avail as i64;
    if fits(font, text) {
        return Some(text.to_string());
    }
    let ends: Vec<usize> = text.char_indices().map(|(i, _)| i).collect();
    let with = |k: usize| format!("{}{CUT}", text[..ends[k]].trim_end());
    if !fits(font, CUT) {
        return None;
    }
    // The longest prefix (in chars) that fits with the mark: ends[lo] fits, ends[hi] does not (or is past the end).
    let (mut lo, mut hi) = (0usize, ends.len());
    while hi - lo > 1 {
        let mid = lo + (hi - lo) / 2;
        if fits(font, &with(mid)) {
            lo = mid;
        } else {
            hi = mid;
        }
    }
    Some(with(lo))
}

impl Ui {
    /// Queue the thumbnails grids asked for during a layout (after it, so no event is queued halfway through one).
    pub(in crate::ui) fn grid_wants_flush(&mut self) {
        for (widget, key) in std::mem::take(&mut self.grid_wants) {
            if self.contains(widget) {
                self.push_event(UiEvent { widget, kind: UiEventKind::ThumbnailWanted { key } });
            }
        }
    }

    fn grid(&self, id: WidgetId) -> Result<&Grid, UiError> {
        self.view(id)?.grid.as_deref().ok_or(UiError::WrongKind)
    }

    fn grid_mut(&mut self, id: WidgetId) -> Result<&mut Grid, UiError> {
        match &mut self.node_mut(id)?.content {
            Content::View(v) => v.grid.as_deref_mut().ok_or(UiError::WrongKind),
            _ => Err(UiError::WrongKind),
        }
    }

    /// Add a thumbnail grid: items from a [`RowSource`] ([`Ui::set_view_source`]; the top level only, each item's
    /// first cell its label and its icon shown until its thumbnail comes) as square thumbnails with a label under
    /// each, in rows that wrap to the grid's width and scroll down. Only the rows that show are asked for, laid out
    /// and drawn, so it may hold millions. It is a view: the selection ([`Ui::selection`], multiple at first),
    /// cursor, [`Ui::view_invalidate`] and the events are a list's ([`Ui::add_list`]). A click selects one item,
    /// Ctrl+click (Cmd+click) toggles one and Shift+click selects a range in item order; Left and Right move the
    /// cursor by an item, Up and Down by a row, Page Up and Page Down by the rows that show, Home and End to the
    /// ends (Shift extends, Ctrl moves only the cursor); Space toggles, Ctrl+A selects all, and Enter or a double
    /// click submits the cursor's item. A right press on an item moves the cursor there first (selecting just it
    /// unless it is selected already), then opens a context menu ([`Ui::set_context_menu`]).
    ///
    /// Thumbnails come by event: an item that comes into view without one queues
    /// [`UiEventKind::ThumbnailWanted`] (during layout); answer with [`Ui::set_thumbnail`], at once or when the
    /// picture is ready. The grid keeps a copy that fits its box ([`Ui::set_thumbnail_size`], 96 logical pixels at
    /// first) at the physical size, drawn 1:1 and centred; until then the box shows the item's icon scaled into it,
    /// or the theme's `placeholder` colour. The copies stay under a byte budget ([`Ui::set_thumbnail_budget`],
    /// 64 MiB), the least recently shown dropped first (and asked for again when they show); copies that show are
    /// kept past it. Items are drawn in the theme's `thumbnail` style, `thumbnail_gap` apart, inside the `view`
    /// style; a label too wide for its item is cut and ends in "...".
    ///
    /// ```
    /// use brightkiln::ui::{RowSource, Size, Ui, UiEventKind, ViewRow};
    /// use brightkiln::{Color, Surface};
    /// struct Pictures(usize);
    /// impl RowSource for Pictures {
    ///     fn count(&mut self, _parent: Option<u64>) -> usize {
    ///         self.0
    ///     }
    ///     fn row(&mut self, _parent: Option<u64>, index: usize, row: &mut ViewRow) {
    ///         row.cell(&format!("Picture {index}")); // the key stays the index
    ///     }
    /// }
    /// let mut ui = Ui::new(480, 320);
    /// let grid = ui.add_thumbnail_grid(ui.root()).unwrap();
    /// ui.set_size(grid, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
    /// ui.set_view_source(grid, Box::new(Pictures(10_000))).unwrap();
    /// ui.layout();
    /// let mut wanted = Vec::new();
    /// while let Some(e) = ui.poll() {
    ///     if let UiEventKind::ThumbnailWanted { key } = e.kind {
    ///         wanted.push(key);
    ///     }
    /// }
    /// assert_eq!(wanted.len(), 12); // 4 across, 3 rows (the third cut by the bottom edge)
    /// let mut picture = Surface::new(640, 480);
    /// picture.fill(Color::new(200, 60, 40, 255));
    /// ui.set_thumbnail(grid, wanted[0], &picture).unwrap();
    /// let copy = ui.thumbnail_image(grid, wanted[0]).unwrap();
    /// assert_eq!(ui.image_pixels(copy).map(|s| (s.width(), s.height())), Some((96, 72)));
    /// ```
    pub fn add_thumbnail_grid(&mut self, parent: WidgetId) -> Result<WidgetId, UiError> {
        self.add_view(parent, WidgetKind::Thumbnails)
    }

    /// The physical side of a grid's boxes at the current scale.
    fn grid_side(&self, size: f32) -> u32 {
        ((size * self.scale).round() as u32).max(1)
    }

    /// Drop every copy when they were made for another physical side (a new scale or size).
    fn grid_restale(&mut self, id: WidgetId, side: u32) {
        let Ok(g) = self.grid_mut(id) else { return };
        if g.side == side {
            return;
        }
        g.side = side;
        g.asked.clear();
        let keys: Vec<u64> = g.copies.keys().copied().collect();
        self.grid_drop(id, &keys);
    }

    /// Drop every grid's copies made for another physical side, after a new scale: done here and not only at a
    /// grid's layout, since a grid that is not laid out (hidden, or in a tab that does not show) would keep copies
    /// larger than its boxes (0.36 2x, found by `ui_events`).
    pub(in crate::ui) fn grids_restale(&mut self) {
        for i in 0..self.nodes.len() {
            let id = WidgetId(i as u32 + 1);
            if let Ok(size) = self.grid(id).map(|g| g.size) {
                let side = self.grid_side(size);
                self.grid_restale(id, side);
            }
        }
    }

    /// Drop these copies (their owned images freed).
    fn grid_drop(&mut self, id: WidgetId, keys: &[u64]) {
        let mut images = Vec::new();
        if let Ok(g) = self.grid_mut(id) {
            for k in keys {
                if let Some(t) = g.copies.remove(k) {
                    g.lru.remove(&(t.used, *k));
                    g.bytes -= t.bytes;
                    images.push(t.image);
                }
            }
        }
        for img in images {
            self.drop_owned_image(img);
        }
    }

    /// Drop the least recently shown copies that do not show until the copies fit the budget.
    fn grid_evict(&mut self, id: WidgetId) {
        let visible = self.node(id).is_ok_and(|n| n.shown);
        let Ok(g) = self.grid(id) else { return };
        if g.bytes <= g.budget {
            return;
        }
        let mut over = g.bytes - g.budget;
        let mut keys = Vec::new();
        for &(_, k) in &g.lru {
            if over == 0 {
                break;
            }
            if visible && g.shown.contains(&k) {
                continue;
            }
            over = over.saturating_sub(g.copies[&k].bytes);
            keys.push(k);
        }
        self.grid_drop(id, &keys);
    }

    /// After a grid's layout: these keys show (in order). Copies that show are marked used; items without one are
    /// asked for (once while they show).
    fn grid_shown(&mut self, id: WidgetId, keys: Vec<u64>) {
        let Ok(size) = self.grid(id).map(|g| g.size) else { return };
        let side = self.grid_side(size);
        self.grid_restale(id, side);
        let mut want = Vec::new();
        if let Ok(g) = self.grid_mut(id) {
            g.shown = keys.iter().copied().collect();
            let shown = &g.shown;
            g.asked.retain(|k| shown.contains(k));
            g.tick += 1;
            let tick = g.tick;
            for k in keys {
                if let Some(t) = g.copies.get_mut(&k) {
                    g.lru.remove(&(t.used, k));
                    t.used = tick;
                    g.lru.insert((tick, k));
                } else if g.asked.insert(k) {
                    want.push(k);
                }
            }
        }
        self.grid_wants.extend(want.into_iter().map(|k| (id, k)));
        self.grid_evict(id);
    }

    /// Give the item with this key its thumbnail: the grid keeps a copy that fits its box at the physical size
    /// (the picture as it is when it fits, else shrunk keeping its shape by an area average), replacing any it had,
    /// and drops older copies if the budget is passed. Any key may be given (one that does not show yet keeps its
    /// copy until the budget drops it). The copy is made for the current scale and size: after a change to either,
    /// the grid drops it and asks again. Queues nothing.
    pub fn set_thumbnail(&mut self, grid: WidgetId, key: u64, picture: &Surface) -> Result<(), UiError> {
        let size = self.grid(grid)?.size;
        check(picture.width() > 0 && picture.height() > 0, "a thumbnail needs at least one pixel")?;
        let side = self.grid_side(size);
        self.grid_restale(grid, side);
        let mut copy = shrink(picture, side);
        if let Some(map) = &self.grid(grid)?.display {
            let mut px = copy.as_bytes().to_vec();
            map.0.map_rgba8(&mut px);
            copy = Surface::from_rgba(copy.width(), copy.height(), px).expect("the same size");
        }
        let bytes = copy.as_bytes().len();
        let old = self.grid(grid)?.copies.get(&key).copied();
        let image = match old {
            Some(t) => {
                self.set_owned_image(t.image, copy);
                t.image
            }
            None => self.own_image(grid, copy)?,
        };
        let g = self.grid_mut(grid)?;
        if let Some(t) = old {
            g.lru.remove(&(t.used, key));
            g.bytes -= t.bytes;
        }
        g.tick += 1;
        let used = g.tick;
        g.copies.insert(key, Thumb { image, bytes, used });
        g.lru.insert((used, key));
        g.bytes += bytes;
        g.asked.remove(&key);
        self.grid_evict(grid);
        self.draw_dirty = true;
        Ok(())
    }

    /// Drop the copy of one item's thumbnail (`Some(key)`) or of all (`None`), when the pictures changed: items that
    /// show are asked for again at the next layout.
    pub fn forget_thumbnail(&mut self, grid: WidgetId, key: Option<u64>) -> Result<(), UiError> {
        let g = self.grid_mut(grid)?;
        let keys: Vec<u64> = match key {
            Some(k) => vec![k],
            None => g.copies.keys().copied().collect(),
        };
        match key {
            Some(k) => {
                g.asked.remove(&k);
            }
            None => g.asked.clear(),
        }
        self.grid_drop(grid, &keys);
        self.layout_dirty = true;
        Ok(())
    }

    /// Set the side of a grid's thumbnail boxes, in logical pixels (16 to 1024; 96 at first). Copies made for the
    /// old size are dropped, and asked for again at the next layout.
    pub fn set_thumbnail_size(&mut self, grid: WidgetId, size: f32) -> Result<(), UiError> {
        self.grid(grid)?;
        check((MIN_SIZE..=MAX_SIZE).contains(&size), "a thumbnail size from 16 to 1024")?;
        let g = self.grid_mut(grid)?;
        if g.size != size {
            g.size = size;
            self.layout_dirty = true;
            let side = self.grid_side(size);
            self.grid_restale(grid, side);
        }
        Ok(())
    }

    /// Show a grid's thumbnails through a display map (0.34), as a colour picker's images
    /// ([`Ui::set_color_picker_display`]): each copy is mapped when it is made, so a new map (one with another
    /// [`ColorMap::key`](crate::ui::ColorMap::key), or none) drops the copies and the items that show are asked for again. Icons are not mapped
    /// (the UI's own colours are not colour-managed).
    pub fn set_thumbnail_display(
        &mut self,
        grid: WidgetId,
        map: Option<std::sync::Arc<dyn super::super::ColorMap>>,
    ) -> Result<(), UiError> {
        let g = self.grid_mut(grid)?;
        let same = match (&g.display, &map) {
            (None, None) => true,
            (Some(a), Some(b)) => a.0.key() == b.key(),
            _ => false,
        };
        g.display = map.map(super::super::picker::Shown);
        if !same {
            self.forget_thumbnail(grid, None)?;
        }
        Ok(())
    }

    /// Whether a grid has a display map.
    pub fn thumbnail_has_display(&self, grid: WidgetId) -> bool {
        self.grid(grid).is_ok_and(|g| g.display.is_some())
    }

    /// The side of a grid's thumbnail boxes, in logical pixels.
    pub fn thumbnail_size(&self, grid: WidgetId) -> Option<f32> {
        self.grid(grid).ok().map(|g| g.size)
    }

    /// Set how many bytes a grid's copies may take (4 per pixel; 64 MiB at first), dropping the least recently
    /// shown ones now if they take more. Copies that show are kept past it, so 0 keeps only those.
    pub fn set_thumbnail_budget(&mut self, grid: WidgetId, bytes: usize) -> Result<(), UiError> {
        self.grid_mut(grid)?.budget = bytes;
        self.grid_evict(grid);
        Ok(())
    }

    /// How many bytes a grid's copies may take.
    pub fn thumbnail_budget(&self, grid: WidgetId) -> Option<usize> {
        self.grid(grid).ok().map(|g| g.budget)
    }

    /// How many bytes a grid's copies take now.
    pub fn thumbnail_bytes(&self, grid: WidgetId) -> Option<usize> {
        self.grid(grid).ok().map(|g| g.bytes)
    }

    /// How many copies a grid keeps now.
    pub fn thumbnail_count(&self, grid: WidgetId) -> Option<usize> {
        self.grid(grid).ok().map(|g| g.copies.len())
    }

    /// The owned image holding the copy of an item's thumbnail (read it with [`Ui::image_pixels`]), if the grid
    /// keeps one.
    pub fn thumbnail_image(&self, grid: WidgetId, key: u64) -> Option<ImageId> {
        self.grid(grid).ok()?.copies.get(&key).map(|t| t.image)
    }

    /// An item's thumbnail box in physical pixels, as of the last layout, if the item shows (it may reach past the
    /// grid's edges, which clip it).
    pub fn thumbnail_rect(&self, grid: WidgetId, key: u64) -> Option<Rect> {
        let v = self.view(grid).ok()?;
        let g = v.grid.as_deref()?;
        if v.rows_dirty {
            return None;
        }
        let i = v.rows.iter().position(|s| s.row.key == key)?;
        Some(box_rect(self.scale, self.grid_side(g.size), g.pad, origin(v, g, v.base + i)))
    }

    /// How many items a grid shows across, as of the last layout.
    pub fn grid_columns(&self, grid: WidgetId) -> Option<usize> {
        self.grid(grid).ok()?;
        self.view(grid).ok().map(|v| v.cols)
    }

    /// An item's size (logical) from the theme and the grid's box size: (width, height, label text height, padding).
    fn grid_metrics(&mut self, id: WidgetId) -> ([f32; 2], f32, super::super::Edges) {
        let n = self.node(id).expect("a live grid");
        let (font, s) = (n.font.0 as usize - 1, self.scale);
        let size = self.grid(id).map_or(96.0, |g| g.size);
        let style = self.theme.thumbnail;
        let text_h = self.fonts[font].measure("", style.text_px * s).1 as f32 / s;
        let p = style.padding;
        ([p.left + size + p.right, p.top + size + p.bottom + text_h + p.bottom], text_h, p)
    }

    /// A grid's content size for layout's measure pass: four items across, up to three rows down.
    pub(super) fn grid_measure(&mut self, id: WidgetId, fill: [bool; 2]) -> [f32; 2] {
        let (cell, _, _) = self.grid_metrics(id);
        let gap = self.theme.thumbnail_gap;
        self.with_view(id, |v, _| {
            let w = if fill[0] { 0.0 } else { FIT_COLS as f32 * (cell[0] + gap) - gap };
            let rows = if fill[1] { 1 } else { v.total.div_ceil(FIT_COLS).min(FIT_GRID_ROWS) };
            [w, (rows as f32 * (cell[1] + gap) - gap).max(0.0)]
        })
        .unwrap_or([0.0; 2])
    }

    /// Lay a grid out in its rectangle: the columns, the scrollbar, the rows that show (asking the source for new
    /// items and the app for missing thumbnails) and the parts the pointer uses.
    pub(super) fn grid_arrange(&mut self, id: WidgetId) {
        let (cell, text_h, pad_item) = self.grid_metrics(id);
        let n = self.node(id).expect("a live grid");
        let pad = super::super::layout::padding(self, n);
        let r = n.lrect;
        let lo = [r[0] + pad.left, r[1] + pad.top];
        let hi = [(r[2] - pad.right).max(lo[0]), (r[3] - pad.bottom).max(lo[1])];
        let (bw, s, gap) = (self.theme.scrollbar_width, self.scale, self.theme.thumbnail_gap);
        let mut parts = Vec::new();
        let mut keys = Vec::new();
        let _ = self.with_view(id, |v, src| {
            let pitch = cell[1] + gap;
            v.row_h = cell[1];
            v.pitch = pitch;
            let avail = [hi[0] - lo[0], hi[1] - lo[1]];
            let layout = |width: f32| {
                let cols = (((width + gap) / (cell[0] + gap)).floor().max(1.0) as usize).max(1);
                let rows = v.total.div_ceil(cols);
                (cols, if rows == 0 { 0.0 } else { (rows as f64 * pitch as f64 - gap as f64) as f32 })
            };
            let (mut cols, mut content_h) = layout(avail[0]);
            let bar = content_h > avail[1];
            if bar {
                (cols, content_h) = layout((avail[0] - bw).max(0.0));
            }
            v.cols = cols;
            let view = [lo[0], lo[1], (hi[0] - if bar { bw } else { 0.0 }).max(lo[0]), hi[1]];
            let vlen = [view[2] - view[0], view[3] - view[1]];
            let st = &mut v.scroll;
            st.axes = [false, true];
            st.content = [vlen[0], content_h.max(vlen[1])];
            st.offset[0] = 0.0;
            st.offset[1] = st.offset[1].min(st.max_offset(1)).max(0.0);
            st.view = view;
            st.bars = [false, bar];
            st.track = [(view[0], view[2]), (view[1], view[3])];
            v.header = [lo[0], lo[1], view[2], lo[1]];
            let off = v.scroll.offset[1] as f64;
            let first = (off / pitch as f64).floor().max(0.0) as usize;
            let last = ((off + vlen[1] as f64) / pitch as f64).ceil().max(0.0) as usize;
            v.fill(src, first.saturating_mul(cols), last.saturating_mul(cols));
            let Some(g) = v.grid.as_deref_mut() else { return };
            (g.cell, g.gap, g.text_h, g.pad) = (cell, gap, text_h, pad_item);
            let g = v.grid.as_deref().expect("a grid");
            let pview = super::super::layout::prect(s, view);
            for (i, sh) in v.rows.iter().enumerate() {
                let f = v.base + i;
                let o = origin(v, g, f);
                let rect = super::super::layout::prect(s, [o[0], o[1], o[0] + cell[0], o[1] + cell[1]]);
                let rect = super::super::intersect(rect, pview);
                // Rows below the last item's and items cut off entirely are not parts (nor shown).
                if rect.w > 0 && rect.h > 0 {
                    parts.push(Part { kind: PartKind::Row(f), rect });
                    keys.push(sh.row.key);
                }
            }
            if bar {
                let st = &v.scroll;
                let track = [view[2], view[1], view[2] + bw, view[3]];
                let (t, len) = st.thumb(1, bw);
                let thumb = [track[0], t, track[2], t + len];
                parts.push(Part { kind: PartKind::Track(1), rect: super::super::layout::prect(s, track) });
                parts.push(Part { kind: PartKind::Thumb(1), rect: super::super::layout::prect(s, thumb) });
            }
        });
        if let Ok(n) = self.node_mut(id) {
            n.parts = parts;
        }
        self.grid_shown(id, keys);
    }

    /// The arrow keys and Page Up / Page Down on a focused grid (the cursor by item and row; Home, End and the
    /// rest are the views' own). Whether it was one of them.
    pub(super) fn grid_key(&mut self, id: WidgetId, code: i32, pick: Pick) -> Option<bool> {
        let (cols, total, cur, page) = self
            .with_view(id, |v, _| {
                let page = ((v.scroll.view[3] - v.scroll.view[1] + v.pitch - v.row_h) / v.pitch).floor().max(1.0);
                (v.cols.max(1), v.total, v.cursor.map(|c| c.1), page as usize)
            })
            .ok()?;
        let last = total.saturating_sub(1);
        let (last_row, cur_row) = (last / cols, cur.map(|c| c / cols));
        let to = match code {
            BK_K_LEFT => cur.map_or(0, |c| c.saturating_sub(1)),
            BK_K_RIGHT => cur.map_or(0, |c| c + 1),
            BK_K_UP => cur.map_or(0, |c| c.checked_sub(cols).unwrap_or(c)),
            BK_K_DOWN => cur.map_or(0, |c| if c / cols < last_row { (c + cols).min(last) } else { c }),
            BK_K_PAGEUP => cur.map_or(0, |c| c - page.min(c / cols) * cols),
            BK_K_PAGEDOWN => {
                cur.map_or(0, |c| (c + page.min(last_row - cur_row.unwrap_or(0).min(last_row)) * cols).min(last))
            }
            _ => return None,
        };
        self.view_move(id, |_| to, pick);
        Some(true)
    }

    /// A gamepad direction on a focused grid: the cursor by item and row, out of the grid past its edges.
    pub(super) fn grid_nav(&mut self, id: WidgetId, dy: i32, dx: i32) -> bool {
        let Ok((cols, total, cur)) = self.with_view(id, |v, _| (v.cols.max(1), v.total, v.cursor.map(|c| c.1))) else {
            return false;
        };
        let Some(last) = total.checked_sub(1) else { return false };
        let to = match cur {
            None => 0,
            Some(c) => {
                let (col, row) = (c % cols, c / cols);
                match (dy.signum(), dx.signum()) {
                    (-1, _) if row == 0 => return false,
                    (-1, _) => c - cols,
                    (1, _) if row >= last / cols => return false,
                    (1, _) => (c + cols).min(last),
                    (_, -1) if col == 0 => return false,
                    (_, -1) => c - 1,
                    (_, 1) if col + 1 == cols || c >= last => return false,
                    (_, 1) => c + 1,
                    _ => return false,
                }
            }
        };
        self.view_move(id, |_| to, Pick::Select);
        true
    }
}

/// Draw a grid's items (its background and border are drawn as for any widget, its scrollbar after).
pub(super) fn draw(ui: &mut Ui, cmds: &mut Vec<DrawCmd>, id: WidgetId) {
    let s = ui.scale;
    let n = ui.node(id).expect("drawn widgets are live");
    let Content::View(v) = &n.content else { return };
    let Some(g) = v.grid.as_deref() else { return };
    let (enabled, font) = (n.enabled, n.font);
    let style = ui.theme.thumbnail;
    let placeholder = ui.theme.placeholder;
    let cursor = v.cursor.filter(|_| ui.focus == Some(id)).map(|c| c.1);
    let hover = ui.hover_part.filter(|h| h.0 == id).map(|h| h.1);
    let pview = px_rect(s, v.scroll.view);
    struct Item {
        flat: usize,
        icon: Option<ImageId>,
        label: String,
        o: [f32; 2],
        copy: Option<ImageId>,
        selected: bool,
    }
    let items: Vec<Item> = v
        .rows
        .iter()
        .enumerate()
        .map(|(i, sh)| {
            let flat = v.base + i;
            Item {
                flat,
                icon: sh.row.icon,
                label: sh.row.cells.first().cloned().unwrap_or_default(),
                o: origin(v, g, flat),
                copy: g.copies.get(&sh.row.key).map(|t| t.image),
                selected: v.selection.contains(&sh.row.key),
            }
        })
        .collect();
    let (cell, pad, size) = (g.cell, g.pad, g.size);
    let side = ui.grid_side(size);
    let px = style.text_px * s;
    let line = ((style.border_width * s).round() as i32).max(1);
    let avail = (((cell[0] - pad.left - pad.right) * s).round() as i32).max(0);
    cmds.push(DrawCmd::PushClip(pview));
    for it in items {
        let cr = px_rect(s, [it.o[0], it.o[1], it.o[0] + cell[0], it.o[1] + cell[1]]);
        let seen = super::super::intersect(cr, pview);
        if seen.w == 0 || seen.h == 0 {
            continue;
        }
        let hovered = matches!(hover, Some(PartKind::Row(h)) if h == it.flat);
        let colors = *style.colors(enabled, it.selected, hovered);
        if colors.background.a > 0 {
            cmds.push(DrawCmd::Rect { rect: cr, color: colors.background });
        }
        if cursor == Some(it.flat) && colors.border.a > 0 && style.border_width > 0.0 {
            cmds.push(DrawCmd::RectOutline { rect: cr, thickness: line, color: colors.border });
        }
        let b = box_rect(s, side, pad, it.o);
        let picture = it.copy.or(it.icon).and_then(|img| ui.image(img).ok().map(|p| (img, p.width(), p.height())));
        match picture {
            Some((img, w, h)) if w > 0 && h > 0 => {
                let (dw, dh) = if it.copy.is_some() {
                    (w as i64, h as i64)
                } else {
                    // An icon, scaled to fit the box keeping its shape.
                    let m = w.max(h) as i64;
                    (((w as i64 * side as i64 + m / 2) / m).max(1), ((h as i64 * side as i64 + m / 2) / m).max(1))
                };
                let rect = Rect {
                    x: b.x + ((side as i64 - dw).div_euclid(2)) as i32,
                    y: b.y + ((side as i64 - dh).div_euclid(2)) as i32,
                    w: dw as i32,
                    h: dh as i32,
                };
                let src = Rect { x: 0, y: 0, w: w as i32, h: h as i32 };
                cmds.push(DrawCmd::Image { rect, image: img, src, tint: crate::sprite::WHITE });
            }
            _ if placeholder.a > 0 => cmds.push(DrawCmd::Rect { rect: b, color: placeholder }),
            _ => {}
        }
        if colors.text.a == 0 || it.label.is_empty() {
            continue;
        }
        let f = &mut ui.fonts[font.0 as usize - 1];
        let Some(text) = cut(f, &it.label, px, avail) else { continue };
        let tw = f.measure(&text, px).0;
        let tx = cr.x as i64 + (cr.w as i64 - tw as i64).div_euclid(2);
        let ty = ((it.o[1] + pad.top + size + pad.bottom) * s).round() as i32;
        cmds.push(DrawCmd::Text { x: tx as i32, y: ty, text, px, color: colors.text, font });
    }
    super::gesture::overlay(ui, cmds, id);
    cmds.push(DrawCmd::PopClip);
}

#[cfg(test)]
mod tests {
    use super::*;

    /// The area average in floating point: each output pixel's box over the source, premultiplied.
    fn slow(src: &Surface, w: u32, h: u32) -> Vec<[f64; 4]> {
        let (sw, sh) = (src.width() as f64, src.height() as f64);
        let (fx, fy) = (sw / w as f64, sh / h as f64);
        let mut out = Vec::new();
        for oy in 0..h {
            for ox in 0..w {
                let (x0, x1, y0, y1) = (ox as f64 * fx, (ox + 1) as f64 * fx, oy as f64 * fy, (oy + 1) as f64 * fy);
                let mut acc = [0.0f64; 4];
                for y in y0.floor() as i32..y1.ceil() as i32 {
                    let ky = (y1.min(y as f64 + 1.0) - y0.max(y as f64)).max(0.0);
                    for x in x0.floor() as i32..x1.ceil() as i32 {
                        let kx = (x1.min(x as f64 + 1.0) - x0.max(x as f64)).max(0.0);
                        let c = src.get(x, y).expect("inside");
                        let a = c.a as f64 * kx * ky;
                        acc[0] += c.r as f64 * a;
                        acc[1] += c.g as f64 * a;
                        acc[2] += c.b as f64 * a;
                        acc[3] += a;
                    }
                }
                let area = fx * fy;
                let col = |v: f64| if acc[3] > 0.0 { v / acc[3] } else { 0.0 };
                out.push([col(acc[0]), col(acc[1]), col(acc[2]), acc[3] / area]);
            }
        }
        out
    }

    #[test]
    fn shrink_matches_the_area_average_in_floating_point() {
        let mut seed = 0x9e37_79b9_7f4a_7c15u64;
        let mut next = || {
            seed ^= seed << 13;
            seed ^= seed >> 7;
            seed ^= seed << 17;
            seed
        };
        for (sw, sh, side) in
            [(97u32, 61u32, 40u32), (300, 7, 96), (5, 211, 13), (128, 128, 96), (33, 34, 32), (2, 3, 1)]
        {
            let mut s = Surface::new(sw, sh);
            for y in 0..sh as i32 {
                for x in 0..sw as i32 {
                    let v = next();
                    let a = if v & 7 == 0 { 0 } else { (v >> 8) as u8 };
                    s.set(x, y, crate::surface::Color::new((v >> 16) as u8, (v >> 24) as u8, (v >> 32) as u8, a));
                }
            }
            let out = shrink(&s, side);
            let (w, h) = (out.width(), out.height());
            assert!(w <= side && h <= side && (w == side || h == side), "{sw}x{sh} into {side}: {w}x{h}");
            let want = slow(&s, w, h);
            for (i, (p, q)) in out.as_bytes().as_chunks::<4>().0.iter().zip(&want).enumerate() {
                assert!((p[3] as f64 - q[3]).abs() <= 0.5 + 1e-9, "alpha {i}: {p:?} {q:?}");
                if p[3] > 0 {
                    for (a, b) in p[..3].iter().zip(&q[..3]) {
                        assert!((*a as f64 - b).abs() <= 0.5 + 1e-9, "{sw}x{sh} pixel {i}: {p:?} {q:?}");
                    }
                }
            }
        }
        // Pictures that fit are kept byte for byte.
        let s = Surface::new(7, 3);
        assert_eq!(shrink(&s, 7).as_bytes(), s.as_bytes());
    }
}

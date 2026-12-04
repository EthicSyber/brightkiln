//! Merging and grouping layers (0.34 5a3): [`Document::merge`], [`Document::group_layers`] and
//! [`Document::ungroup`], and the records [`History`](super::History) keeps for them.

use super::render::RenderOptions;
use super::{Content, Document, Layer, LayerId, Rect64};
use crate::imaging::{ImagingError, Raster};
use crate::surface::Rect;
use std::collections::HashSet;

/// A layer taken out of a stack: where it was and the layer.
pub(crate) type Taken = (Option<LayerId>, usize, Layer);
/// A layer moved: its id and where it was.
pub(crate) type Moved = (LayerId, Option<LayerId>, usize);

impl Document {
    /// The layers given, in drawing order (bottom up, depth first), without those inside a group also given;
    /// fails for none, a missing layer or one given twice.
    pub(crate) fn roots(&self, layers: &[LayerId]) -> Result<Vec<LayerId>, ImagingError> {
        if layers.is_empty() {
            return Err(ImagingError::invalid("no layers given"));
        }
        let mut seen = HashSet::new();
        for &id in layers {
            self.find(id)?;
            if !seen.insert(id) {
                return Err(ImagingError::invalid(format!("layer {} is given twice", id.0)));
            }
        }
        let inside = |id: LayerId| {
            let mut p = self.place(id).and_then(|(g, _)| g);
            while let Some(g) = p {
                if seen.contains(&g) {
                    return true;
                }
                p = self.place(g).and_then(|(g, _)| g);
            }
            false
        };
        Ok(self.ids().into_iter().filter(|id| seen.contains(id) && !inside(*id)).collect())
    }

    /// Whether the base a clipped layer is clipped to (the nearest layer below it in its stack that is not
    /// clipped) is among `chosen`.
    fn base_chosen(&self, id: LayerId, chosen: &HashSet<LayerId>) -> bool {
        let Some((parent, i)) = self.place(id) else { return false };
        let Some(s) = self.stack(parent) else { return false };
        s[..i].iter().rev().find(|l| !l.clip).is_some_and(|b| chosen.contains(&b.id))
    }

    /// What `roots` draw by themselves over transparency, as one raster trimmed to its pixels with alpha above 0,
    /// and its top-left corner on the canvas.
    fn merged_pixels(&self, roots: &[LayerId], threads: usize) -> Result<(Raster, i32, i32), ImagingError> {
        let chosen: HashSet<LayerId> = roots.iter().copied().collect();
        let mut t = Document::new(self.w, self.h, self.depth)?;
        t.set_meta(self.meta.clone());
        t.set_linear_light(self.linear);
        let mut extent = Some(Rect64::EMPTY);
        for &id in roots {
            let mut l = self.layer(id).ok_or_else(|| super::no_layer(id))?.clone();
            if l.clip && !self.base_chosen(id, &chosen) {
                l.clip = false;
            }
            extent = super::union(extent, l.extent());
            t.push(l)?;
        }
        let all = Rect64::of(self.bounds());
        let r = extent.map_or(all, |e| e.meet(&all));
        if r.is_empty() {
            return Ok((Raster::new(1, 1, self.format())?, 0, 0));
        }
        let rect = Rect { x: r.x0 as i32, y: r.y0 as i32, w: (r.x1 - r.x0) as i32, h: (r.y1 - r.y0) as i32 };
        let drawn = t.render(rect, &RenderOptions { threads, cancel: None })?;
        let (raster, x, y) = super::ora::bake::trim(&drawn)?;
        if raster.width() == 1
            && raster.height() == 1
            && raster.to_bytes().iter().rev().take(raster.format().bytes_per_pixel() / 4).all(|&b| b == 0)
        {
            // nothing with alpha (or one transparent pixel): a transparent pixel at the canvas's corner
            let empty = Raster::new(1, 1, self.format())?;
            return Ok((empty, 0, 0));
        }
        Ok((raster, rect.x + x, rect.y + y))
    }

    /// Merges layers into one pixel layer (0.34 5a3): what they draw by themselves over transparency (their masks,
    /// clipping among them, adjustment layers and groups applied; hidden layers draw nothing), trimmed to the
    /// pixels with alpha above 0 inside the canvas, as a normal layer at full opacity named `name`. It takes the
    /// place of the topmost layer given; the others are removed. A layer inside a group given goes with the
    /// group; a clipped layer whose base is not given is drawn unclipped; groups holding a layer given (but not
    /// given themselves) do not apply their own opacity, blend mode or mask. Because the result is drawn over
    /// transparency, a layer that blended in another mode with what is below it may look different once merged.
    /// Fails, changing nothing, for no layers, a missing layer or one given twice. Returns the new layer's id.
    ///
    /// ```
    /// use brightkiln::imaging::doc::{Document, Layer, RenderOptions};
    /// use brightkiln::imaging::{Depth, PixelFormat, Raster};
    ///
    /// let mut d = Document::new(2, 1, Depth::U8).unwrap();
    /// let red = Raster::from_bytes(1, 1, PixelFormat::RGBA8, &[255, 0, 0, 255]).unwrap();
    /// let blue = Raster::from_bytes(1, 1, PixelFormat::RGBA8, &[0, 0, 255, 255]).unwrap();
    /// let a = d.push(Layer::pixels_at("a", red, 0, 0)).unwrap();
    /// let b = d.push(Layer::pixels_at("b", blue, 1, 0)).unwrap();
    /// let before = d.flatten(&RenderOptions::default()).unwrap();
    /// let m = d.merge(&[a, b], "a and b").unwrap();
    /// assert_eq!(d.layers().len(), 1);
    /// assert_eq!(d.layer(m).unwrap().name, "a and b");
    /// assert_eq!(d.flatten(&RenderOptions::default()).unwrap(), before);
    /// ```
    pub fn merge(&mut self, layers: &[LayerId], name: &str) -> Result<LayerId, ImagingError> {
        self.merge_with(layers, name, 0).map(|(id, _)| id)
    }

    /// [`Document::merge`], giving the layers taken out in the order they were taken.
    pub(crate) fn merge_with(
        &mut self,
        layers: &[LayerId],
        name: &str,
        threads: usize,
    ) -> Result<(LayerId, Vec<Taken>), ImagingError> {
        let roots = self.roots(layers)?;
        let (raster, x, y) = self.merged_pixels(&roots, threads)?;
        let top = *roots.last().expect("roots are not empty");
        let (parent, i) = self.find(top)?;
        let id = self.insert(parent, i + 1, Layer::pixels_at(name, raster, x, y))?;
        let mut taken = Vec::with_capacity(roots.len());
        for r in roots {
            let (p, i) = self.find(r)?;
            let l = self.remove(r)?;
            taken.push((p, i, l));
        }
        Ok((id, taken))
    }

    /// Puts layers into a new group named `name` (0.34 5a3), passing through (so they draw as before), at the
    /// place of the topmost layer given, the layers in their drawing order. A layer inside a group given goes
    /// with the group. Fails, changing nothing, for no layers, a missing layer or one given twice, or groups
    /// nested too deep. Returns the group's id.
    ///
    /// ```
    /// use brightkiln::imaging::doc::{Content, Document, Layer};
    /// use brightkiln::imaging::{Depth, PixelFormat, Raster};
    ///
    /// let mut d = Document::new(1, 1, Depth::U8).unwrap();
    /// let px = Raster::from_bytes(1, 1, PixelFormat::RGBA8, &[255, 0, 0, 255]).unwrap();
    /// let a = d.push(Layer::pixels("a", px.clone())).unwrap();
    /// let b = d.push(Layer::pixels("b", px)).unwrap();
    /// let g = d.group_layers(&[b, a], "both").unwrap();
    /// let ids: Vec<_> = d.layer(g).unwrap().children().iter().map(|l| l.id()).collect();
    /// assert_eq!(ids, [a, b]);
    /// assert!(matches!(d.layer(g).unwrap().content, Content::Group { pass_through: true, .. }));
    /// d.ungroup(g).unwrap();
    /// assert_eq!(d.ids(), [a, b]);
    /// ```
    pub fn group_layers(&mut self, layers: &[LayerId], name: &str) -> Result<LayerId, ImagingError> {
        self.group_with(layers, name).map(|(id, _)| id)
    }

    /// [`Document::group_layers`], giving the moves made in order.
    pub(crate) fn group_with(&mut self, layers: &[LayerId], name: &str) -> Result<(LayerId, Vec<Moved>), ImagingError> {
        let roots = self.roots(layers)?;
        let top = *roots.last().expect("roots are not empty");
        let (parent, i) = self.find(top)?;
        let mut g = Layer::group(name);
        g.content = Content::Group { children: Vec::new(), pass_through: true };
        let gid = self.insert(parent, i + 1, g)?;
        let mut moved: Vec<Moved> = Vec::with_capacity(roots.len());
        for (k, &r) in roots.iter().enumerate() {
            let (p, i) = self.find(r)?;
            if let Err(e) = self.move_layer(r, Some(gid), k) {
                for &(id, p, i) in moved.iter().rev() {
                    let _ = self.move_layer(id, p, i);
                }
                let _ = self.remove(gid);
                return Err(e);
            }
            moved.push((r, p, i));
        }
        Ok((gid, moved))
    }

    /// Takes the layers out of a group into its place, in their order, and removes the group (its opacity,
    /// blend mode and mask go with it) (0.34 5a3). Fails, changing nothing, when the layer is missing or no group.
    pub fn ungroup(&mut self, id: LayerId) -> Result<(), ImagingError> {
        self.ungroup_with(id).map(|_| ())
    }

    /// [`Document::ungroup`], giving the moves made in order and the emptied group with its place.
    pub(crate) fn ungroup_with(&mut self, id: LayerId) -> Result<(Vec<Moved>, Taken), ImagingError> {
        let (parent, i) = self.find(id)?;
        let l = self.layer(id).ok_or_else(|| super::no_layer(id))?;
        if !matches!(l.content, Content::Group { .. }) {
            return Err(ImagingError::invalid(format!("layer {} is not a group", id.0)));
        }
        let kids: Vec<LayerId> = l.children().iter().map(|c| c.id).collect();
        let mut moved = Vec::with_capacity(kids.len());
        for (k, c) in kids.into_iter().enumerate() {
            self.move_layer(c, parent, i + 1 + k)?;
            moved.push((c, Some(id), 0));
        }
        let (p, i) = self.find(id)?;
        let g = self.remove(id)?;
        Ok((moved, (p, i, g)))
    }
}

//! Images the UI owns: made for its own widgets (a colour picker's square and strips, a thumbnail grid's copies),
//! numbered from `OWNED_BASE` up, the lowest free id first, and freed with their widget.

use super::{check, ImageId, OwnedImage, Ui, UiError, WidgetId, OWNED_BASE};
use crate::surface::Surface;

impl Ui {
    /// Look an image up: a registered one, or one the UI owns.
    pub(super) fn image(&self, image: ImageId) -> Result<&Surface, UiError> {
        image_in(&self.images, &self.owned, image).ok_or(UiError::NoSuchImage)
    }

    /// The pixels of an image: a registered one, or one the UI made for its widgets (ids from `0x8000_0000`), for
    /// apps that draw the draw list themselves. `None` for an unknown or freed id.
    pub fn image_pixels(&self, image: ImageId) -> Option<&Surface> {
        self.image(image).ok()
    }

    /// The widget an image the UI owns was made for (`None` for registered images and freed ids).
    pub fn image_owner(&self, image: ImageId) -> Option<WidgetId> {
        let i = image.0.checked_sub(OWNED_BASE)? as usize;
        self.owned.get(i)?.as_ref().map(|o| o.owner)
    }

    /// How many images the UI owns now (they are freed with their widgets).
    pub fn owned_image_count(&self) -> usize {
        self.owned.iter().flatten().count()
    }

    /// A new owned image for `owner`, the lowest free id.
    pub(super) fn own_image(&mut self, owner: WidgetId, surface: Surface) -> Result<ImageId, UiError> {
        let i = match self.owned_free.pop_first() {
            Some(i) => i as usize,
            None => {
                check(self.owned.len() < (u32::MAX - OWNED_BASE) as usize, "too many images")?;
                self.owned.push(None);
                self.owned.len() - 1
            }
        };
        self.owned[i] = Some(OwnedImage {
            surface,
            owner,
            #[cfg(feature = "gpu")]
            gpu: None,
        });
        self.draw_dirty = true;
        Ok(ImageId(OWNED_BASE + i as u32))
    }

    /// Replace an owned image's pixels (uploaded again to the GPU on next use).
    pub(super) fn set_owned_image(&mut self, image: ImageId, surface: Surface) {
        let Some(i) = image.0.checked_sub(OWNED_BASE) else { return };
        if let Some(Some(o)) = self.owned.get_mut(i as usize) {
            o.surface = surface;
            #[cfg(feature = "gpu")]
            {
                o.gpu = None;
            }
            self.draw_dirty = true;
        }
    }

    /// Free an owned image (its id may be given out again).
    pub(super) fn drop_owned_image(&mut self, image: ImageId) {
        let Some(i) = image.0.checked_sub(OWNED_BASE) else { return };
        if let Some(slot) = self.owned.get_mut(i as usize) {
            if slot.take().is_some() {
                self.owned_free.insert(i);
                self.draw_dirty = true;
            }
        }
        self.trim_owned();
    }

    /// Free the images of widgets that are gone (after a removal).
    pub(super) fn free_owned_images(&mut self) {
        let nodes = &self.nodes;
        let alive = |w: WidgetId| nodes.get((w.0 as usize).wrapping_sub(1)).is_some_and(|n| n.is_some());
        for (i, slot) in self.owned.iter_mut().enumerate() {
            if slot.as_ref().is_some_and(|o| !alive(o.owner)) {
                *slot = None;
                self.owned_free.insert(i as u32);
            }
        }
        self.trim_owned();
    }

    /// Drop free slots at the end, so the table shrinks back.
    fn trim_owned(&mut self) {
        while self.owned.last().is_some_and(|o| o.is_none()) {
            self.owned.pop();
            self.owned_free.remove(&(self.owned.len() as u32));
        }
    }
}

/// An image by id among the registered ones (from 1) and the owned ones (from `OWNED_BASE`).
pub(super) fn image_in<'a>(images: &'a [Surface], owned: &'a [Option<OwnedImage>], id: ImageId) -> Option<&'a Surface> {
    match id.0.checked_sub(OWNED_BASE) {
        Some(i) => owned.get(i as usize)?.as_ref().map(|o| &o.surface),
        None => images.get((id.0 as usize).wrapping_sub(1)),
    }
}

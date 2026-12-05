#![forbid(unsafe_code)]
//! Glyph atlas: glyph bitmaps are rasterized on the CPU (by the same code as the software renderer), one per glyph,
//! size and quarter-pixel offset, packed into shared textures, and drawn as textured quads.
//!
//! Atlas texels are (255, 255, 255, coverage), so drawing with a colour tint gives
//! (tint.rgb, coverage * tint.a): the same straight-alpha blend the software renderer does per pixel.

use super::{GpuContext, FORMAT};
use crate::text::{Font, PlacedGlyph};
use std::collections::HashMap;

const PAGE: u32 = 1024;
/// When this many pages are in use the atlas starts over with fresh textures (the old ones stay alive
/// for any drawing already queued, because queued batches hold their bind groups).
const MAX_PAGES: usize = 16;

struct Shelf {
    y: u32,
    height: u32,
    x: u32,
}

struct Page {
    id: u64,
    texture: wgpu::Texture,
    bind: wgpu::BindGroup,
    shelves: Vec<Shelf>,
    next_y: u32,
}

/// Where a glyph lives in the atlas.
#[derive(Clone)]
pub(super) struct Slot {
    pub page: u64,
    pub bind: wgpu::BindGroup,
    pub x: u32,
    pub y: u32,
}

#[derive(Default)]
pub(super) struct Atlas {
    pages: Vec<Page>,
    /// Keyed by font id, glyph id, pixel size's bits and quarter-pixel offset.
    glyphs: HashMap<(u64, u16, u32, u8), Slot>,
    next_page_id: u64,
}

impl Atlas {
    /// The slot for `g`, rasterizing and uploading it first if it is not in the atlas yet.
    pub(super) fn slot(&mut self, ctx: &GpuContext, font: &mut Font, g: &PlacedGlyph, px: f32) -> Slot {
        let key = (font.id(), g.glyph, px.to_bits(), g.quarter);
        if let Some(s) = self.glyphs.get(&key) {
            return s.clone();
        }
        let (w, h) = (g.width as u32, g.height as u32);
        let (page, x, y) = self.allocate(ctx, w, h);
        let coverage = font.coverage(g, px);
        let mut rgba = Vec::with_capacity(coverage.len() * 4);
        for c in coverage {
            rgba.extend_from_slice(&[255, 255, 255, *c]);
        }
        let p = &self.pages[page];
        ctx.queue.write_texture(
            wgpu::TexelCopyTextureInfo {
                texture: &p.texture,
                mip_level: 0,
                origin: wgpu::Origin3d { x, y, z: 0 },
                aspect: wgpu::TextureAspect::All,
            },
            &rgba,
            wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
            wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
        );
        let slot = Slot { page: p.id, bind: p.bind.clone(), x, y };
        self.glyphs.insert(key, slot.clone());
        slot
    }

    /// Find room for a `w` x `h` glyph: an existing shelf, else a new shelf, else a new page.
    fn allocate(&mut self, ctx: &GpuContext, w: u32, h: u32) -> (usize, u32, u32) {
        for (i, page) in self.pages.iter_mut().enumerate() {
            for shelf in page.shelves.iter_mut() {
                if h <= shelf.height && shelf.x + w <= PAGE {
                    let pos = (i, shelf.x, shelf.y);
                    shelf.x += w;
                    return pos;
                }
            }
            let shelf_h = h.div_ceil(8) * 8; // round up so similar glyphs share shelves
            if page.next_y + shelf_h <= PAGE && w <= PAGE {
                let y = page.next_y;
                page.next_y += shelf_h;
                page.shelves.push(Shelf { y, height: shelf_h, x: w });
                return (i, 0, y);
            }
        }
        if self.pages.len() >= MAX_PAGES {
            self.pages.clear(); // start over; see MAX_PAGES
            self.glyphs.clear();
        }
        let id = self.next_page_id;
        self.next_page_id += 1;
        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("brightkiln.glyph_atlas"),
            size: wgpu::Extent3d { width: PAGE, height: PAGE, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let bind = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("brightkiln.glyph_atlas_bg"),
            layout: &ctx.texture_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }],
        });
        let shelf_h = h.div_ceil(8) * 8;
        self.pages.push(Page {
            id,
            texture,
            bind,
            shelves: vec![Shelf { y: 0, height: shelf_h, x: w }],
            next_y: shelf_h,
        });
        (self.pages.len() - 1, 0, 0)
    }
}

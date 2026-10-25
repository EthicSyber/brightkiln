//! GPU backend built on wgpu (Vulkan, Metal, DirectX 12).
//!
//! A [`Canvas`] is a texture you draw shapes, text and [`GpuImage`] sprites onto, then read back as a
//! software [`Surface`] or, with the `window` feature, show in a `GpuDisplay`. Blending uses the same
//! straight-alpha "over" formula as the software renderer, and the output matches it pixel for pixel.
#![forbid(unsafe_code)]

use crate::surface::{
    circle_outline_spans, circle_spans, outline_rects, polygon_spans, thick_line, Color, LinePixels, Rect, Surface,
    ThickLine,
};
use std::sync::Arc;
use wgpu::util::DeviceExt;

mod text;

#[cfg(feature = "window")]
mod display;
#[cfg(feature = "window")]
pub use display::GpuDisplay;

const FORMAT: wgpu::TextureFormat = wgpu::TextureFormat::Rgba8Unorm;
const NO_SHAPE: [f32; 4] = [0.0; 4];
/// Circles up to this radius (and centres within `MAX_CENTRE`) are tested in the shader, where the
/// f32 arithmetic is exact. Larger ones use the exact CPU span path instead.
const MAX_SHADER_RADIUS: u32 = 2048;
const MAX_CENTRE: u32 = 1 << 22;

#[derive(Debug)]
pub enum GpuError {
    /// No usable GPU (or software fallback) was found.
    NoAdapter,
    Device(String),
    /// The GPU driver reported a validation error while running our commands.
    Validation(String),
    InvalidSize {
        w: u32,
        h: u32,
        max: u32,
    },
    Readback(String),
}

impl std::fmt::Display for GpuError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            GpuError::NoAdapter => write!(f, "no GPU adapter available"),
            GpuError::Device(e) => write!(f, "GPU device error: {e}"),
            GpuError::Validation(e) => write!(f, "GPU validation error: {e}"),
            GpuError::InvalidSize { w, h, max } => {
                write!(f, "invalid canvas size {w}x{h} (must be 1..={max} per side)")
            }
            GpuError::Readback(e) => write!(f, "GPU readback failed: {e}"),
        }
    }
}

impl std::error::Error for GpuError {}

impl From<String> for GpuError {
    fn from(e: String) -> Self {
        GpuError::Device(e)
    }
}

#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct Vertex {
    pos: [f32; 2],
    texel: [f32; 2],
    color: [f32; 4],
    /// (kind, centre x, centre y, radius). Kind 0 means "no shape test"; see shader.wgsl.
    shape: [f32; 4],
}

/// The GPU device, queue and the one render pipeline everything shares.
pub struct GpuContext {
    _instance: wgpu::Instance, // keeps the instance alive for as long as surfaces made from it exist
    device: wgpu::Device,
    queue: wgpu::Queue,
    info: wgpu::AdapterInfo,
    pipeline: wgpu::RenderPipeline,
    globals_layout: wgpu::BindGroupLayout,
    texture_layout: wgpu::BindGroupLayout,
    white: wgpu::BindGroup,
    atlas: std::sync::Mutex<text::Atlas>,
}

impl GpuContext {
    /// Create a context without a window. Falls back to a software adapter if no GPU exists.
    pub fn new_headless() -> Result<Arc<Self>, GpuError> {
        let instance = wgpu::Instance::default();
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions::default()))
            .or_else(|_| {
                pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                    force_fallback_adapter: true,
                    ..Default::default()
                }))
            })
            .map_err(|_| GpuError::NoAdapter)?;
        Self::from_adapter(instance, adapter)
    }

    /// Build a context on a chosen adapter. Windows use this so the adapter is one that can present to them.
    pub(crate) fn from_adapter(instance: wgpu::Instance, adapter: wgpu::Adapter) -> Result<Arc<Self>, GpuError> {
        let info = adapter.get_info();
        let (device, queue) = pollster::block_on(adapter.request_device(&wgpu::DeviceDescriptor::default()))
            .map_err(|e| GpuError::Device(e.to_string()))?;

        let shader = device.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("brightkiln.shader"),
            source: wgpu::ShaderSource::Wgsl(include_str!("shader.wgsl").into()),
        });
        let globals_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("brightkiln.globals"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::VERTEX,
                ty: wgpu::BindingType::Buffer {
                    ty: wgpu::BufferBindingType::Uniform,
                    has_dynamic_offset: false,
                    min_binding_size: None,
                },
                count: None,
            }],
        });
        let texture_layout = device.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("brightkiln.texture"),
            entries: &[wgpu::BindGroupLayoutEntry {
                binding: 0,
                visibility: wgpu::ShaderStages::FRAGMENT,
                ty: wgpu::BindingType::Texture {
                    sample_type: wgpu::TextureSampleType::Float { filterable: false },
                    view_dimension: wgpu::TextureViewDimension::D2,
                    multisampled: false,
                },
                count: None,
            }],
        });
        let layout = device.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("brightkiln.pipeline_layout"),
            bind_group_layouts: &[Some(&globals_layout), Some(&texture_layout)],
            immediate_size: 0,
        });
        // Straight-alpha "over": the same formula the software renderer uses.
        let blend = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::SrcAlpha,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::OneMinusSrcAlpha,
                operation: wgpu::BlendOperation::Add,
            },
        };
        let pipeline = device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("brightkiln.pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[Some(wgpu::VertexBufferLayout {
                    array_stride: std::mem::size_of::<Vertex>() as u64,
                    step_mode: wgpu::VertexStepMode::Vertex,
                    attributes: &wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32x4],
                })],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: FORMAT,
                    blend: Some(blend),
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });

        let white = texture_bind_group(&device, &queue, &texture_layout, 1, 1, &[255, 255, 255, 255]);
        Ok(Arc::new(Self {
            _instance: instance,
            device,
            queue,
            info,
            pipeline,
            globals_layout,
            texture_layout,
            white,
            atlas: std::sync::Mutex::new(text::Atlas::default()),
        }))
    }

    pub fn adapter_name(&self) -> String {
        format!("{} ({:?}, {:?})", self.info.name, self.info.backend, self.info.device_type)
    }

    /// True if rendering runs on the CPU (e.g. llvmpipe), as in CI without a GPU.
    pub fn is_software(&self) -> bool {
        self.info.device_type == wgpu::DeviceType::Cpu
    }

    fn max_dimension(&self) -> u32 {
        self.device.limits().max_texture_dimension_2d
    }
}

/// A sprite uploaded to the GPU from a software [`Surface`].
pub struct GpuImage {
    ctx: Arc<GpuContext>,
    bind: Option<wgpu::BindGroup>, // None for empty images (nothing to draw)
    w: u32,
    h: u32,
}

impl GpuImage {
    pub fn from_surface(ctx: &Arc<GpuContext>, s: &Surface) -> Result<Self, GpuError> {
        let (w, h) = (s.width(), s.height());
        let max = ctx.max_dimension();
        if w > max || h > max {
            return Err(GpuError::InvalidSize { w, h, max });
        }
        let bind = (w > 0 && h > 0)
            .then(|| texture_bind_group(&ctx.device, &ctx.queue, &ctx.texture_layout, w, h, s.as_bytes()));
        Ok(Self { ctx: ctx.clone(), bind, w, h })
    }

    pub fn width(&self) -> u32 {
        self.w
    }
    pub fn height(&self) -> u32 {
        self.h
    }
    /// The GPU context this image lives on; it can only be drawn onto canvases of the same context.
    pub fn context(&self) -> &Arc<GpuContext> {
        &self.ctx
    }
}

/// Which consecutive quads may share one draw call.
#[derive(Clone, Copy, PartialEq)]
enum BatchKey {
    White,     // flat colours and circles: the shared white texture
    Page(u64), // glyphs from one atlas page
    Unique,    // an image: never merged
}

struct Batch {
    key: BatchKey,
    bind: Option<wgpu::BindGroup>, // None = the shared white texture (flat colour)
    start: u32,
    end: u32,
}

/// An offscreen render target. Drawing calls are queued; [`Canvas::flush`] (or
/// [`Canvas::read_pixels`]) sends them to the GPU in order.
pub struct Canvas {
    ctx: Arc<GpuContext>,
    texture: wgpu::Texture,
    view: wgpu::TextureView,
    globals_bg: wgpu::BindGroup,
    w: u32,
    h: u32,
    verts: Vec<Vertex>,
    batches: Vec<Batch>,
    clear: Option<Color>,
}

impl Canvas {
    pub fn new(ctx: &Arc<GpuContext>, w: u32, h: u32) -> Result<Self, GpuError> {
        let max = ctx.max_dimension();
        if w == 0 || h == 0 || w > max || h > max {
            return Err(GpuError::InvalidSize { w, h, max });
        }
        let texture = ctx.device.create_texture(&wgpu::TextureDescriptor {
            label: Some("brightkiln.canvas"),
            size: wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 },
            mip_level_count: 1,
            sample_count: 1,
            dimension: wgpu::TextureDimension::D2,
            format: FORMAT,
            usage: wgpu::TextureUsages::RENDER_ATTACHMENT
                | wgpu::TextureUsages::COPY_SRC
                | wgpu::TextureUsages::TEXTURE_BINDING,
            view_formats: &[],
        });
        let view = texture.create_view(&wgpu::TextureViewDescriptor::default());
        let size_data = [w as f32, h as f32, 0.0, 0.0];
        let globals = ctx.device.create_buffer_init(&wgpu::util::BufferInitDescriptor {
            label: Some("brightkiln.globals"),
            contents: bytemuck::cast_slice(&size_data),
            usage: wgpu::BufferUsages::UNIFORM,
        });
        let globals_bg = ctx.device.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("brightkiln.globals_bg"),
            layout: &ctx.globals_layout,
            entries: &[wgpu::BindGroupEntry { binding: 0, resource: globals.as_entire_binding() }],
        });
        Ok(Self {
            ctx: ctx.clone(),
            texture,
            view,
            globals_bg,
            w,
            h,
            verts: Vec::new(),
            batches: Vec::new(),
            // A new surface is transparent black, like `Surface::new`.
            clear: Some(Color::new(0, 0, 0, 0)),
        })
    }

    pub fn width(&self) -> u32 {
        self.w
    }
    pub fn height(&self) -> u32 {
        self.h
    }
    pub fn context(&self) -> &Arc<GpuContext> {
        &self.ctx
    }

    /// Fill the whole canvas, discarding anything queued before it.
    pub fn clear(&mut self, c: Color) {
        self.verts.clear();
        self.batches.clear();
        self.clear = Some(c);
    }

    /// Alpha-blended filled rectangle, clipped to the canvas.
    pub fn fill_rect(&mut self, r: Rect, c: Color) {
        self.rect64(r.x as i64, r.y as i64, r.w.max(0) as i64, r.h.max(0) as i64, c);
    }

    fn rect64(&mut self, x: i64, y: i64, w: i64, h: i64, c: Color) {
        let (x0, y0) = (x.max(0), y.max(0));
        let (x1, y1) = ((x + w).min(self.w as i64), (y + h).min(self.h as i64));
        if x0 >= x1 || y0 >= y1 {
            return;
        }
        self.push_quad(BatchKey::White, None, (x0, y0, x1, y1), None, to_f32(c), NO_SHAPE);
    }

    /// Rectangle outline drawn inward with the given thickness.
    pub fn rect_outline(&mut self, r: Rect, thickness: i32, c: Color) {
        for (x, y, w, h) in outline_rects(r, thickness) {
            self.rect64(x, y, w, h, c);
        }
    }

    /// One-pixel line, pixel-for-pixel identical to the software renderer's Bresenham line.
    /// Runs of pixels in one row or column are merged into single rectangles.
    pub fn line(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, c: Color) {
        let mut run: Option<(i64, i64, i64, i64)> = None; // x0, y0, x1, y1 (end exclusive)
        for (x, y) in LinePixels::new(x0, y0, x1, y1, self.w, self.h) {
            run = match run {
                Some((rx0, ry0, rx1, ry1)) if ry1 == ry0 + 1 && y == ry0 && x == rx1 => Some((rx0, ry0, rx1 + 1, ry1)),
                Some((rx0, ry0, rx1, ry1)) if rx1 == rx0 + 1 && x == rx0 && y == ry1 => Some((rx0, ry0, rx1, ry1 + 1)),
                Some((rx0, ry0, rx1, ry1)) => {
                    self.rect64(rx0, ry0, rx1 - rx0, ry1 - ry0, c);
                    Some((x, y, x + 1, y + 1))
                }
                None => Some((x, y, x + 1, y + 1)),
            };
        }
        if let Some((rx0, ry0, rx1, ry1)) = run {
            self.rect64(rx0, ry0, rx1 - rx0, ry1 - ry0, c);
        }
    }

    /// Line with a pixel width, drawn as a filled quad. Width <= 1 draws a plain line.
    pub fn line_thick(&mut self, x0: i32, y0: i32, x1: i32, y1: i32, width: f32, c: Color) {
        match thick_line(x0, y0, x1, y1, width) {
            ThickLine::Skip => {}
            ThickLine::Plain => self.line(x0, y0, x1, y1, c),
            ThickLine::Quad(q) => self.fill_polygon_f(&q, c),
        }
    }

    /// Even-odd filled polygon. Handles concave and self-intersecting shapes.
    pub fn fill_polygon(&mut self, pts: &[(i32, i32)], c: Color) {
        let f: Vec<(f64, f64)> = pts.iter().map(|&(x, y)| (x as f64, y as f64)).collect();
        self.fill_polygon_f(&f, c);
    }

    fn fill_polygon_f(&mut self, pts: &[(f64, f64)], c: Color) {
        let spans = polygon_spans(pts, self.h as i64);
        self.spans(spans, c);
    }

    fn spans(&mut self, spans: Vec<(i64, i64, i64)>, c: Color) {
        for (y, x0, x1) in spans {
            self.rect64(x0, y, x1 - x0, 1, c);
        }
    }

    /// Filled circle whose centre pixel is (cx, cy).
    pub fn fill_circle(&mut self, cx: i32, cy: i32, r: i32, c: Color) {
        if !self.circle_in_shader(cx, cy, r, 1.0, c) {
            let spans = circle_spans(cx, cy, r, self.h);
            self.spans(spans, c);
        }
    }

    /// One-pixel circle outline.
    pub fn circle_outline(&mut self, cx: i32, cy: i32, r: i32, c: Color) {
        if !self.circle_in_shader(cx, cy, r, 2.0, c) {
            let spans = circle_outline_spans(cx, cy, r, self.h);
            self.spans(spans, c);
        }
    }

    /// Draw a circle as one quad tested per pixel in the shader. Returns false if the numbers are
    /// too large for exact f32 maths, in which case the caller uses the CPU span path.
    fn circle_in_shader(&mut self, cx: i32, cy: i32, r: i32, kind: f32, c: Color) -> bool {
        if r < 0 {
            return true; // nothing to draw, same as the software renderer
        }
        if r as u32 > MAX_SHADER_RADIUS || cx.unsigned_abs() > MAX_CENTRE || cy.unsigned_abs() > MAX_CENTRE {
            return false;
        }
        let (cx64, cy64, r64) = (cx as i64, cy as i64, r as i64);
        let (x0, y0) = ((cx64 - r64).max(0), (cy64 - r64).max(0));
        let (x1, y1) = ((cx64 + r64 + 1).min(self.w as i64), (cy64 + r64 + 1).min(self.h as i64));
        if x0 < x1 && y0 < y1 {
            let shape = [kind, cx as f32 + 0.5, cy as f32 + 0.5, r as f32];
            self.push_quad(BatchKey::White, None, (x0, y0, x1, y1), None, to_f32(c), shape);
        }
        true
    }

    /// Draw text with its top-left corner at (x, y), at pixel size `px`. Glyph positions come from the same
    /// layout code as the software renderer, so both draw each glyph at the same pixel.
    pub fn draw_text(&mut self, font: &mut crate::Font, text: &str, x: i32, y: i32, px: f32, c: Color) {
        let (glyphs, px) = font.layout(text, x, y, px);
        let (ctx, tint) = (self.ctx.clone(), to_f32(c));
        let mut atlas = ctx.atlas.lock().unwrap_or_else(|e| e.into_inner());
        for g in glyphs {
            let slot = atlas.slot(&ctx, font, &g, px);
            let (gx, gy) = (g.x as i64, g.y as i64);
            let (sx0, sy0) = ((-gx).max(0), (-gy).max(0));
            let (sx1, sy1) = ((self.w as i64 - gx).min(g.width as i64), (self.h as i64 - gy).min(g.height as i64));
            if sx0 >= sx1 || sy0 >= sy1 {
                continue;
            }
            let dst = (gx + sx0, gy + sy0, gx + sx1, gy + sy1);
            let texel0 = (slot.x as f32 + sx0 as f32, slot.y as f32 + sy0 as f32);
            self.push_quad(BatchKey::Page(slot.page), Some(&slot.bind), dst, Some(texel0), tint, NO_SHAPE);
        }
    }

    /// Alpha-blended sprite at (x, y), clipped to the canvas.
    ///
    /// # Panics
    /// If `img` was created on a different [`GpuContext`] than this canvas.
    pub fn blit(&mut self, img: &GpuImage, x: i32, y: i32) {
        assert!(Arc::ptr_eq(&img.ctx, &self.ctx), "image and canvas belong to different GPU contexts");
        let Some(bind) = &img.bind else { return };
        let (x, y) = (x as i64, y as i64);
        let (sx0, sy0) = ((-x).max(0), (-y).max(0));
        let (sx1, sy1) = ((self.w as i64 - x).min(img.w as i64), (self.h as i64 - y).min(img.h as i64));
        if sx0 >= sx1 || sy0 >= sy1 {
            return;
        }
        let dst = (x + sx0, y + sy0, x + sx1, y + sy1);
        self.push_quad(BatchKey::Unique, Some(bind), dst, Some((sx0 as f32, sy0 as f32)), [1.0; 4], NO_SHAPE);
    }

    fn push_quad(
        &mut self,
        key: BatchKey,
        bind: Option<&wgpu::BindGroup>,
        dst: (i64, i64, i64, i64),
        texel0: Option<(f32, f32)>,
        color: [f32; 4],
        shape: [f32; 4],
    ) {
        let (x0, y0, x1, y1) = (dst.0 as f32, dst.1 as f32, dst.2 as f32, dst.3 as f32);
        // Flat quads read texel (0.5, 0.5) of the 1x1 white texture; sprites map pixels 1:1.
        let t = |px: f32, py: f32| match texel0 {
            Some((tx, ty)) => [tx + (px - x0), ty + (py - y0)],
            None => [0.5, 0.5],
        };
        let v = |px: f32, py: f32| Vertex { pos: [px, py], texel: t(px, py), color, shape };
        let start = self.verts.len() as u32;
        self.verts.extend_from_slice(&[v(x0, y0), v(x1, y0), v(x0, y1), v(x1, y0), v(x1, y1), v(x0, y1)]);
        let end = self.verts.len() as u32;
        match self.batches.last_mut() {
            Some(last) if key != BatchKey::Unique && last.key == key => last.end = end, // merge consecutive quads
            _ => self.batches.push(Batch { key, bind: bind.cloned(), start, end }),
        }
    }

    /// Send queued drawing to the GPU.
    pub fn flush(&mut self) -> Result<(), GpuError> {
        if self.clear.is_none() && self.batches.is_empty() {
            return Ok(());
        }
        let dev = &self.ctx.device;
        let scope = dev.push_error_scope(wgpu::ErrorFilter::Validation);
        let vbuf = (!self.verts.is_empty()).then(|| {
            dev.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                label: Some("brightkiln.vertices"),
                contents: bytemuck::cast_slice(&self.verts),
                usage: wgpu::BufferUsages::VERTEX,
            })
        });
        let load = match self.clear.take() {
            Some(c) => {
                let [r, g, b, a] = to_f32(c);
                wgpu::LoadOp::Clear(wgpu::Color { r: r as f64, g: g as f64, b: b as f64, a: a as f64 })
            }
            None => wgpu::LoadOp::Load,
        };
        let mut enc = dev.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("brightkiln.pass"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &self.view,
                    resolve_target: None,
                    ops: wgpu::Operations { load, store: wgpu::StoreOp::Store },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            if let Some(vb) = &vbuf {
                pass.set_pipeline(&self.ctx.pipeline);
                pass.set_bind_group(0, &self.globals_bg, &[]);
                pass.set_vertex_buffer(0, vb.slice(..));
                for b in &self.batches {
                    pass.set_bind_group(1, b.bind.as_ref().unwrap_or(&self.ctx.white), &[]);
                    pass.draw(b.start..b.end, 0..1);
                }
            }
        }
        self.ctx.queue.submit([enc.finish()]);
        let err = pollster::block_on(scope.pop());
        self.verts.clear();
        self.batches.clear();
        match err {
            Some(e) => Err(GpuError::Validation(e.to_string())),
            None => Ok(()),
        }
    }

    /// Flush, then copy the canvas back into a software [`Surface`].
    pub fn read_pixels(&mut self) -> Result<Surface, GpuError> {
        self.flush()?;
        let dev = &self.ctx.device;
        let (w, h) = (self.w as usize, self.h as usize);
        let align = wgpu::COPY_BYTES_PER_ROW_ALIGNMENT as usize;
        let padded = (w * 4).div_ceil(align) * align;
        let scope = dev.push_error_scope(wgpu::ErrorFilter::Validation);
        let buf = dev.create_buffer(&wgpu::BufferDescriptor {
            label: Some("brightkiln.readback"),
            size: (padded * h) as u64,
            usage: wgpu::BufferUsages::COPY_DST | wgpu::BufferUsages::MAP_READ,
            mapped_at_creation: false,
        });
        let mut enc = dev.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        enc.copy_texture_to_buffer(
            wgpu::TexelCopyTextureInfo {
                texture: &self.texture,
                mip_level: 0,
                origin: wgpu::Origin3d::ZERO,
                aspect: wgpu::TextureAspect::All,
            },
            wgpu::TexelCopyBufferInfo {
                buffer: &buf,
                layout: wgpu::TexelCopyBufferLayout {
                    offset: 0,
                    bytes_per_row: Some(padded as u32),
                    rows_per_image: Some(self.h),
                },
            },
            wgpu::Extent3d { width: self.w, height: self.h, depth_or_array_layers: 1 },
        );
        self.ctx.queue.submit([enc.finish()]);
        let slice = buf.slice(..);
        let (tx, rx) = std::sync::mpsc::channel();
        slice.map_async(wgpu::MapMode::Read, move |r| {
            let _ = tx.send(r);
        });
        dev.poll(wgpu::PollType::wait_indefinitely()).map_err(|e| GpuError::Readback(e.to_string()))?;
        rx.recv().map_err(|e| GpuError::Readback(e.to_string()))?.map_err(|e| GpuError::Readback(e.to_string()))?;
        let mut out = Vec::with_capacity(w * h * 4);
        {
            let data = slice.get_mapped_range().map_err(|e| GpuError::Readback(e.to_string()))?;
            for row in 0..h {
                out.extend_from_slice(&data[row * padded..row * padded + w * 4]);
            }
        }
        buf.unmap();
        if let Some(e) = pollster::block_on(scope.pop()) {
            return Err(GpuError::Validation(e.to_string()));
        }
        Surface::from_rgba(self.w, self.h, out).ok_or_else(|| GpuError::Readback("bad pixel buffer size".into()))
    }
}

fn texture_bind_group(
    device: &wgpu::Device,
    queue: &wgpu::Queue,
    layout: &wgpu::BindGroupLayout,
    w: u32,
    h: u32,
    rgba: &[u8],
) -> wgpu::BindGroup {
    let size = wgpu::Extent3d { width: w, height: h, depth_or_array_layers: 1 };
    let tex = device.create_texture(&wgpu::TextureDescriptor {
        label: Some("brightkiln.image"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    });
    queue.write_texture(
        wgpu::TexelCopyTextureInfo {
            texture: &tex,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        },
        rgba,
        wgpu::TexelCopyBufferLayout { offset: 0, bytes_per_row: Some(w * 4), rows_per_image: Some(h) },
        size,
    );
    let view = tex.create_view(&wgpu::TextureViewDescriptor::default());
    device.create_bind_group(&wgpu::BindGroupDescriptor {
        label: Some("brightkiln.image_bg"),
        layout,
        entries: &[wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&view) }],
    })
}

fn to_f32(c: Color) -> [f32; 4] {
    [c.r as f32 / 255.0, c.g as f32 / 255.0, c.b as f32 / 255.0, c.a as f32 / 255.0]
}

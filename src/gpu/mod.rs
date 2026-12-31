//! The GPU renderer (Vulkan, Metal, DirectX 12).
//!
//! A [`Canvas`] is a texture you draw shapes, text and [`GpuImage`] sprites onto, then read back as a
//! software [`Surface`], turn into a [`GpuImage`] to draw elsewhere ([`Canvas::to_image`]) or, with the
//! `window` feature, show in a `GpuDisplay`. Blending uses the same
//! straight-alpha "over" formula as the software renderer, and the output matches it pixel for pixel.
//!
//! ```
//! use brightkiln::gpu::{Canvas, GpuContext, GpuImage};
//! use brightkiln::{Color, Rect, Surface};
//!
//! let Ok(ctx) = GpuContext::new_headless() else { return }; // no GPU here
//! let mut picture = Surface::new(4, 4);
//! picture.fill(Color::new(255, 0, 0, 255));
//! let picture = GpuImage::from_surface(&ctx, &picture).unwrap(); // uploaded once, drawn as often as you like
//!
//! let mut canvas = Canvas::new(&ctx, 32, 32).unwrap();
//! canvas.clear(Color::new(0, 0, 0, 255));
//! canvas.fill_rect(Rect { x: 2, y: 2, w: 8, h: 8 }, Color::new(0, 255, 0, 255));
//! canvas.blit(&picture, 20, 20);
//! let pixels = canvas.read_pixels().unwrap(); // what was queued is drawn, then copied back
//! assert_eq!(pixels.get(4, 4), Some(Color::new(0, 255, 0, 255)));
//! assert_eq!(pixels.get(21, 21), Some(Color::new(255, 0, 0, 255)));
//! ```
#![forbid(unsafe_code)]

use crate::anim::SpriteSheet;
use crate::camera::Camera2D;
use crate::particle_draw::{self, Dab};
use crate::particles::{Particle, ParticleStyle};
use crate::sprite::{BlendMode, BlitOptions, Plan};
use crate::surface::{
    circle_outline_spans, circle_spans, outline_rects, polygon_spans, thick_line, Color, LinePixels, Rect, Surface,
    ThickLine,
};
use crate::tiles::{TileLayer, TileSet};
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

/// What can go wrong on the GPU.
#[derive(Debug)]
pub enum GpuError {
    /// No usable GPU (or software fallback) was found.
    NoAdapter,
    /// The GPU device could not be made or used (the message says why).
    Device(String),
    /// The GPU driver reported a validation error while running our commands.
    Validation(String),
    /// A canvas size outside `1..=max` on a side.
    InvalidSize {
        /// The width asked for.
        w: u32,
        /// The height asked for.
        h: u32,
        /// The largest side the GPU allows.
        max: u32,
    },
    /// Reading pixels back from the GPU failed.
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

/// A vertex of a transformed sprite (see [`Canvas::blit_ex`]). The fragment shader recomputes each
/// pixel's texel from these integers exactly as the software renderer does, so no texture coordinate
/// is ever interpolated.
#[repr(C)]
#[derive(Clone, Copy, bytemuck::Pod, bytemuck::Zeroable)]
struct ExVertex {
    pos: [f32; 2],
    /// Fixed-point texel at the span's first pixel and the step per pixel right: (u, v, du, dv),
    /// as two's-complement u32 (the shader works modulo 2^32, which is exact here).
    uv: [u32; 4],
    /// (first pixel x of the span, area x, area y, flags: 1 = flip x, 2 = flip y, 4 = additive).
    span: [u32; 4],
    /// (area w, area h, opacity 0..=255, first pixel y for `steps`).
    area: [u32; 4],
    /// (du, dv) per pixel down, then the tint (`r | g << 8 | b << 16 | a << 24`) and an unused 0:
    /// (0, 0) steps for a one-row span; a whole-tile quad (see [`Canvas::draw_tiles`]) steps down its
    /// rows with these from `area[3]`.
    steps: [u32; 4],
}

/// Queue a whole plan as one quad: right for plans whose every pixel in [`Plan::bounds`] is covered
/// (those of [`Plan::to_rect`]). The shader steps the texel across and down from the plan's origin.
fn push_plan_quad(xverts: &mut Vec<ExVertex>, p: &Plan) {
    let (x0, y0, x1, y1) = p.bounds();
    let (ox, oy, ou, ov) = p.origin();
    let (ax, ay, aw, ah) = p.area;
    let flags = (p.flip_x as u32) | ((p.flip_y as u32) << 1);
    // As in blit_ex: texels fit u32 fixed point and the steps fit i32, so these casts are exact modulo 2^32.
    let uv = [ou as u32, ov as u32, p.a as i32 as u32, p.c as i32 as u32];
    let span = [ox as i32 as u32, ax as u32, ay as u32, flags];
    let area = [aw as u32, ah as u32, p.alpha as u32, oy as i32 as u32];
    let steps = [p.b as i32 as u32, p.d as i32 as u32, pack_tint(p.tint), 0];
    let v = |px: i64, py: i64| ExVertex { pos: [px as f32, py as f32], uv, span, area, steps };
    xverts.extend_from_slice(&[v(x0, y0), v(x1, y0), v(x0, y1), v(x1, y0), v(x1, y1), v(x0, y1)]);
}

/// `c` with each colour channel times its alpha (`round(c * a / 255)`), for the additive pipeline.
fn premultiplied(c: Color) -> Color {
    let m = |v: u8| crate::sprite::mul255(v as u32, c.a as u32) as u8;
    Color::new(m(c.r), m(c.g), m(c.b), c.a)
}

/// A tint packed for the shader: `r | g << 8 | b << 16 | a << 24`.
fn pack_tint(c: Color) -> u32 {
    c.r as u32 | (c.g as u32) << 8 | (c.b as u32) << 16 | (c.a as u32) << 24
}

/// Queue the covered rows of a plan, one quad per row span (see [`Canvas::blit_ex`]).
fn push_plan_spans(xverts: &mut Vec<ExVertex>, plan: &Plan) {
    let (ax, ay, aw, ah) = plan.area;
    let add = plan.blend == BlendMode::Add;
    let flags = (plan.flip_x as u32) | ((plan.flip_y as u32) << 1) | ((add as u32) << 2);
    // Areas are at most the texture limit wide (well under 2^16 texels), so every texel inside one
    // fits in u32 fixed point; the steps are below 2^26 in size, so i64 -> i32 -> u32 is exact.
    let (du, dv) = (plan.a as i32 as u32, plan.c as i32 as u32);
    let area = [aw as u32, ah as u32, plan.alpha as u32, 0];
    let steps = [0, 0, pack_tint(plan.tint), 0];
    for sp in plan.spans() {
        let (fx0, fx1, fy0, fy1) = (sp.x0 as f32, sp.x1 as f32, sp.y as f32, (sp.y + 1) as f32);
        let uv = [sp.u as u32, sp.v as u32, du, dv];
        let span = [sp.x0 as u32, ax as u32, ay as u32, flags];
        let v = |px: f32, py: f32| ExVertex { pos: [px, py], uv, span, area, steps };
        xverts.extend_from_slice(&[v(fx0, fy0), v(fx1, fy0), v(fx0, fy1), v(fx1, fy0), v(fx1, fy1), v(fx0, fy1)]);
    }
}

/// Which pipeline a batch draws with.
#[derive(Clone, Copy, PartialEq)]
enum Pipe {
    Blend,    // the shared "over" pipeline, vertices in `verts`
    Replace,  // no blending: `clear` limited by a clip; vertices in `verts`
    Ex,       // transformed sprites, vertices in `xverts`
    BlendAdd, // as `Blend`, but additive
    ExAdd,    // as `Ex`, but additive
}

impl Pipe {
    /// The pipe for flat quads or transformed sprites drawn with `mode`.
    fn of(ex: bool, mode: BlendMode) -> Pipe {
        match (ex, mode) {
            (false, BlendMode::Alpha) => Pipe::Blend,
            (false, BlendMode::Add) => Pipe::BlendAdd,
            (true, BlendMode::Alpha) => Pipe::Ex,
            (true, BlendMode::Add) => Pipe::ExAdd,
        }
    }
}

/// The GPU device, queue and the render pipelines everything shares.
pub struct GpuContext {
    // Keeps the instance alive for as long as surfaces made from it exist; windows sharing this context make their
    // surfaces from it and present through the adapter (read only with the `window` feature).
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    instance: wgpu::Instance,
    #[cfg_attr(not(feature = "window"), allow(dead_code))]
    adapter: wgpu::Adapter,
    device: wgpu::Device,
    queue: wgpu::Queue,
    info: wgpu::AdapterInfo,
    pipeline: wgpu::RenderPipeline,
    replace: wgpu::RenderPipeline,
    pipeline_ex: wgpu::RenderPipeline,
    pipeline_add: wgpu::RenderPipeline,
    pipeline_ex_add: wgpu::RenderPipeline,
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
        // Additive: colour times alpha added (saturating), alpha combined as in "over". The shaders hand it
        // round(c * a / 255) already (as the software renderer adds), so the colour is added as it is.
        let add = wgpu::BlendState {
            color: wgpu::BlendComponent {
                src_factor: wgpu::BlendFactor::One,
                dst_factor: wgpu::BlendFactor::One,
                operation: wgpu::BlendOperation::Add,
            },
            alpha: blend.alpha,
        };
        let make = |label: &str, entry: (&str, &str), attrs: &[wgpu::VertexAttribute], stride: usize, blend| {
            device.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
                label: Some(label),
                layout: Some(&layout),
                vertex: wgpu::VertexState {
                    module: &shader,
                    entry_point: Some(entry.0),
                    compilation_options: Default::default(),
                    buffers: &[Some(wgpu::VertexBufferLayout {
                        array_stride: stride as u64,
                        step_mode: wgpu::VertexStepMode::Vertex,
                        attributes: attrs,
                    })],
                },
                fragment: Some(wgpu::FragmentState {
                    module: &shader,
                    entry_point: Some(entry.1),
                    compilation_options: Default::default(),
                    targets: &[Some(wgpu::ColorTargetState {
                        format: FORMAT,
                        blend,
                        write_mask: wgpu::ColorWrites::ALL,
                    })],
                }),
                primitive: wgpu::PrimitiveState::default(),
                depth_stencil: None,
                multisample: wgpu::MultisampleState::default(),
                multiview_mask: None,
                cache: None,
            })
        };
        let attrs = wgpu::vertex_attr_array![0 => Float32x2, 1 => Float32x2, 2 => Float32x4, 3 => Float32x4];
        let ex_attrs =
            wgpu::vertex_attr_array![0 => Float32x2, 1 => Uint32x4, 2 => Uint32x4, 3 => Uint32x4, 4 => Uint32x4];
        let stride = std::mem::size_of::<Vertex>();
        let pipeline = make("brightkiln.pipeline", ("vs_main", "fs_main"), &attrs, stride, Some(blend));
        let replace = make("brightkiln.replace", ("vs_main", "fs_main"), &attrs, stride, None);
        let ex_stride = std::mem::size_of::<ExVertex>();
        let pipeline_ex = make("brightkiln.pipeline_ex", ("vs_ex", "fs_ex"), &ex_attrs, ex_stride, Some(blend));
        let pipeline_add = make("brightkiln.pipeline_add", ("vs_main", "fs_main"), &attrs, stride, Some(add));
        let pipeline_ex_add = make("brightkiln.pipeline_ex_add", ("vs_ex", "fs_ex"), &ex_attrs, ex_stride, Some(add));

        let white = texture_bind_group(&device, &queue, &texture_layout, 1, 1, &[255, 255, 255, 255]);
        Ok(Arc::new(Self {
            instance,
            adapter: adapter.clone(),
            device,
            queue,
            info,
            pipeline,
            replace,
            pipeline_ex,
            pipeline_add,
            pipeline_ex_add,
            globals_layout,
            texture_layout,
            white,
            atlas: std::sync::Mutex::new(text::Atlas::default()),
        }))
    }

    /// The instance and adapter, for a window that presents with this context.
    #[cfg(feature = "window")]
    pub(crate) fn instance(&self) -> &wgpu::Instance {
        &self.instance
    }

    #[cfg(feature = "window")]
    pub(crate) fn adapter(&self) -> &wgpu::Adapter {
        &self.adapter
    }

    /// The name of the GPU (or software renderer) in use.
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
    /// Another handle to the same texture (for the C API, which keeps its own image handle).
    #[allow(dead_code)]
    pub(crate) fn share(&self) -> GpuImage {
        GpuImage { ctx: self.ctx.clone(), bind: self.bind.clone(), w: self.w, h: self.h }
    }

    /// Uploads a surface as a GPU image.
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

    /// Width in pixels.
    pub fn width(&self) -> u32 {
        self.w
    }
    /// Height in pixels.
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
    pipe: Pipe,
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
    xverts: Vec<ExVertex>,
    batches: Vec<Batch>,
    clear: Option<Color>,
    /// Drawing is limited to `clip.0..clip.2` x `clip.1..clip.3`, always inside the canvas.
    clip: (i64, i64, i64, i64),
}

impl Canvas {
    /// A `w` by `h` canvas (each side from 1 to the GPU's largest).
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
                | wgpu::TextureUsages::COPY_DST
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
            xverts: Vec::new(),
            batches: Vec::new(),
            // A new surface is transparent black, like `Surface::new`.
            clear: Some(Color::new(0, 0, 0, 0)),
            clip: (0, 0, w as i64, h as i64),
        })
    }

    /// Width in pixels.
    pub fn width(&self) -> u32 {
        self.w
    }
    /// Height in pixels.
    pub fn height(&self) -> u32 {
        self.h
    }
    /// The GPU context it lives on.
    pub fn context(&self) -> &Arc<GpuContext> {
        &self.ctx
    }

    /// Change the canvas's size, like [`Surface::resize`]: the pixels that fit in both sizes keep their place at
    /// the top left, new pixels are transparent black, and the clip is lifted. Queued drawing is done first. On
    /// error (a size the device cannot make) the canvas is unchanged.
    ///
    /// ```
    /// use brightkiln::gpu::{Canvas, GpuContext};
    /// use brightkiln::{Color, Rect};
    ///
    /// let Ok(ctx) = GpuContext::new_headless() else { return }; // no GPU here
    /// let mut cv = Canvas::new(&ctx, 4, 4).unwrap();
    /// cv.fill_rect(Rect { x: 0, y: 0, w: 4, h: 4 }, Color::new(255, 0, 0, 255));
    /// cv.resize(6, 2).unwrap();
    /// let px = cv.read_pixels().unwrap();
    /// assert_eq!((px.width(), px.height()), (6, 2));
    /// assert_eq!(px.get(3, 1), Some(Color::new(255, 0, 0, 255))); // kept
    /// assert_eq!(px.get(5, 1), Some(Color::new(0, 0, 0, 0))); // new
    /// assert!(cv.resize(0, 5).is_err());
    /// ```
    pub fn resize(&mut self, w: u32, h: u32) -> Result<(), GpuError> {
        if (w, h) == (self.w, self.h) {
            self.set_clip(None);
            return Ok(());
        }
        let mut next = Canvas::new(&self.ctx, w, h)?;
        self.flush()?;
        next.flush()?; // clears the new texture to transparent black
        let (cw, ch) = (w.min(self.w), h.min(self.h));
        let dev = &self.ctx.device;
        let scope = dev.push_error_scope(wgpu::ErrorFilter::Validation);
        let mut enc = dev.create_command_encoder(&wgpu::CommandEncoderDescriptor { label: Some("brightkiln.resize") });
        enc.copy_texture_to_texture(
            self.texture.as_image_copy(),
            next.texture.as_image_copy(),
            wgpu::Extent3d { width: cw, height: ch, depth_or_array_layers: 1 },
        );
        self.ctx.queue.submit([enc.finish()]);
        if let Some(e) = pollster::block_on(scope.pop()) {
            return Err(GpuError::Validation(e.to_string()));
        }
        *self = next;
        Ok(())
    }

    /// Limit all drawing (including `clear` and blits) to `r`, cut to the canvas; `None` lifts the
    /// limit. The same rule as [`Surface::set_clip`]. Reading pixels is not limited.
    pub fn set_clip(&mut self, r: Option<Rect>) {
        let (w, h) = (self.w as i64, self.h as i64);
        self.clip = match r {
            None => (0, 0, w, h),
            Some(r) => {
                let x0 = (r.x as i64).clamp(0, w);
                let y0 = (r.y as i64).clamp(0, h);
                let x1 = (r.x as i64 + r.w.max(0) as i64).clamp(x0, w);
                let y1 = (r.y as i64 + r.h.max(0) as i64).clamp(y0, h);
                (x0, y0, x1, y1)
            }
        };
    }

    /// The clip rectangle (the whole canvas when there is none).
    pub fn clip(&self) -> Rect {
        let (x0, y0, x1, y1) = self.clip;
        Rect { x: x0 as i32, y: y0 as i32, w: (x1 - x0) as i32, h: (y1 - y0) as i32 }
    }

    /// Set every pixel inside the clip to `c` (no blending), like [`Surface::fill`]. Without a clip
    /// this discards anything queued before it.
    pub fn clear(&mut self, c: Color) {
        if self.clip == (0, 0, self.w as i64, self.h as i64) {
            self.verts.clear();
            self.xverts.clear();
            self.batches.clear();
            self.clear = Some(c);
        } else if self.clip.0 < self.clip.2 && self.clip.1 < self.clip.3 {
            self.push_quad_in(Pipe::Replace, BatchKey::Unique, None, self.clip, None, to_f32(c), NO_SHAPE);
        }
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

    /// Fills a [`Path`](crate::imaging::path::Path) with smooth edges, as [`Surface::fill_path`] does (the same coverage, worked out on the
    /// processor; blended by the GPU). (0.39)
    pub fn fill_path(&mut self, path: &crate::imaging::path::Path, c: Color) {
        let Some(r) = path.bounds().and_then(|b| crate::surface::cut(b, self.clip)) else { return };
        if c.a == 0 {
            return;
        }
        // Runs of pixels as covered as each other become rectangles; where there would be too many, all of it becomes
        // one image.
        let (w, most) = (r.w as usize, (r.w as usize * r.h as usize / 16).max(256));
        let mut alphas = Vec::with_capacity(w * r.h as usize);
        if crate::imaging::path::rows(path, r, true, |_, cov| {
            alphas.extend(cov.iter().map(|&v| crate::surface::path_alpha(v, c)));
            Ok(())
        })
        .is_err()
        {
            return;
        }
        let mut runs = Vec::new();
        for (y, row) in alphas.chunks_exact(w).enumerate() {
            let mut x = 0;
            for run in row.chunk_by(|a, b| a == b) {
                if run[0] > 0 {
                    runs.push((x, y, run.len(), run[0]));
                }
                x += run.len();
            }
            if runs.len() > most {
                let solid = Color::new(c.r, c.g, c.b, 255);
                self.blit_coverage(&alphas, w, i64::from(r.x), i64::from(r.y), solid);
                return;
            }
        }
        for (x, y, n, a) in runs {
            let (x, y) = (i64::from(r.x) + x as i64, i64::from(r.y) + y as i64);
            self.rect64(x, y, n as i64, 1, Color::new(c.r, c.g, c.b, a));
        }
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
        if !self.circle_in_shader(Pipe::Blend, cx, cy, r, 1.0, c) {
            let spans = circle_spans(cx, cy, r, self.h);
            self.spans(spans, c);
        }
    }

    /// [`fill_circle`](Self::fill_circle) drawn with `pipe`.
    fn fill_circle_in(&mut self, pipe: Pipe, cx: i32, cy: i32, r: i32, c: Color) {
        if !self.circle_in_shader(pipe, cx, cy, r, 1.0, c) {
            for (row, x0, x1) in circle_spans(cx, cy, r, self.h) {
                let dst = (x0, row, x1, row + 1);
                self.push_quad_in(pipe, BatchKey::White, None, dst, None, to_f32(c), NO_SHAPE);
            }
        }
    }

    /// One-pixel circle outline.
    pub fn circle_outline(&mut self, cx: i32, cy: i32, r: i32, c: Color) {
        if !self.circle_in_shader(Pipe::Blend, cx, cy, r, 2.0, c) {
            let spans = circle_outline_spans(cx, cy, r, self.h);
            self.spans(spans, c);
        }
    }

    /// Draw a circle as one quad tested per pixel in the shader. Returns false if the numbers are
    /// too large for exact f32 maths, in which case the caller uses the CPU span path.
    fn circle_in_shader(&mut self, pipe: Pipe, cx: i32, cy: i32, r: i32, kind: f32, c: Color) -> bool {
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
            self.push_quad_in(pipe, BatchKey::White, None, (x0, y0, x1, y1), None, to_f32(c), shape);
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
            let Some(slot) = atlas.slot(&ctx, font, &g, px) else {
                let coverage = font.coverage(&g, px).to_vec();
                self.blit_coverage(&coverage, g.width, g.x as i64, g.y as i64, c);
                continue;
            };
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

    /// Draws laid-out rich text with its top-left corner at (x, y), with the set that laid it out: the same pixels
    /// as [`Layout::draw`](crate::text::Layout::draw) (glyphs through the atlas, keyed by face uid, glyph, size,
    /// quarter and synthesis; underlines and overlines first, line-throughs last).
    pub fn draw_layout(&mut self, set: &crate::text::FontSet, layout: &crate::text::Layout, x: i32, y: i32) {
        self.draw_layout_lines(set, layout, x, y, 0..layout.lines().len(), None);
    }

    /// Draws `lines` of a layout as [`draw_layout`](Self::draw_layout) does, painted as the UI asks: the same walk
    /// as the software renderer's (`Layout::draw_items`).
    pub(crate) fn draw_layout_lines(
        &mut self,
        set: &crate::text::FontSet,
        layout: &crate::text::Layout,
        x: i32,
        y: i32,
        lines: std::ops::Range<usize>,
        paint: Option<Color>,
    ) {
        use crate::text::{DecorationShape, DrawItem, MAX_CACHED_PX};
        let ctx = self.ctx.clone();
        let size = (self.w, self.h);
        layout.draw_items(set, x, y, lines, paint, size, |item| match item {
            DrawItem::Glyph { glyph: g, pen, bitmap, x: gx, y: gy, color } => {
                let key = (set.face_uid(g.face_id), g.glyph.0, g.size.to_bits(), pen.quarter, g.synthesis.key());
                let slot = if g.size <= MAX_CACHED_PX {
                    let mut atlas = ctx.atlas.lock().unwrap_or_else(|e| e.into_inner());
                    atlas.slot_for(&ctx, key, &bitmap)
                } else {
                    None
                };
                let Some(slot) = slot else {
                    self.blit_coverage(&bitmap.coverage, bitmap.width, gx, gy, color);
                    return;
                };
                let (sx0, sy0) = ((-gx).max(0), (-gy).max(0));
                let (sx1, sy1) =
                    ((self.w as i64 - gx).min(bitmap.width as i64), (self.h as i64 - gy).min(bitmap.height as i64));
                if sx0 >= sx1 || sy0 >= sy1 {
                    return;
                }
                let dst = (gx + sx0, gy + sy0, gx + sx1, gy + sy1);
                let texel0 = (slot.x as f32 + sx0 as f32, slot.y as f32 + sy0 as f32);
                self.push_quad(BatchKey::Page(slot.page), Some(&slot.bind), dst, Some(texel0), to_f32(color), NO_SHAPE);
            }
            DrawItem::Decoration(DecorationShape::Rects(rects), color) => {
                for r in rects {
                    self.fill_rect(r, color);
                }
            }
            DrawItem::Decoration(DecorationShape::Path(p), color) => {
                if let Some((r, cov)) = crate::text::path_coverage(&p, self.w, self.h) {
                    self.blit_coverage(&cov, r.w as usize, i64::from(r.x), i64::from(r.y), color);
                }
            }
        });
    }

    /// Blends coverage (0-255, row-major, `w` wide) in a colour at (x, y), clipped to the canvas, through a
    /// texture of its own (for bitmaps the atlas does not keep).
    fn blit_coverage(&mut self, coverage: &[u8], w: usize, x: i64, y: i64, c: Color) {
        if w == 0 || coverage.is_empty() {
            return;
        }
        let h = coverage.len() / w;
        // Only the part on the canvas.
        let (sx0, sy0) = ((-x).max(0) as usize, (-y).max(0) as usize);
        let sx1 = (self.w as i64 - x).clamp(0, w as i64) as usize;
        let sy1 = (self.h as i64 - y).clamp(0, h as i64) as usize;
        if sx0 >= sx1 || sy0 >= sy1 {
            return;
        }
        let mut rgba = Vec::with_capacity((sx1 - sx0) * (sy1 - sy0) * 4);
        for line in coverage.chunks_exact(w).skip(sy0).take(sy1 - sy0) {
            for &cov in &line[sx0..sx1] {
                rgba.extend_from_slice(&[c.r, c.g, c.b, crate::sprite::mul255(u32::from(cov), u32::from(c.a)) as u8]);
            }
        }
        let Some(s) = Surface::from_rgba((sx1 - sx0) as u32, (sy1 - sy0) as u32, rgba) else { return };
        if let Ok(img) = GpuImage::from_surface(&self.ctx, &s) {
            self.blit(&img, (x + sx0 as i64) as i32, (y + sy0 as i64) as i32);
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

    /// Draw `img` (or part of it) at `(x, y)`, scaled, rotated, flipped and faded as `opts` says,
    /// alpha-blended and clipped: the same pixels as [`Surface::blit_ex`] (see [`crate::sprite`]).
    ///
    /// # Panics
    /// If `img` was created on a different [`GpuContext`] than this canvas.
    pub fn blit_ex(&mut self, img: &GpuImage, x: f32, y: f32, opts: &BlitOptions) {
        assert!(Arc::ptr_eq(&img.ctx, &self.ctx), "image and canvas belong to different GPU contexts");
        let Some(bind) = &img.bind else { return };
        let Some(plan) = Plan::new(img.w, img.h, x, y, opts, self.clip) else { return };
        let start = self.xverts.len() as u32;
        push_plan_spans(&mut self.xverts, &plan);
        let end = self.xverts.len() as u32;
        if end > start {
            let pipe = Pipe::of(true, plan.blend);
            self.batches.push(Batch { key: BatchKey::Unique, pipe, bind: Some(bind.clone()), start, end });
        }
    }

    /// Draw `particles` in order in `style`, seen through `camera` if there is one: the same pixels as
    /// [`Surface::draw_particles`] (see [`crate::particles`]). All particles go into one batch.
    ///
    /// ```
    /// use brightkiln::collide::Vec2;
    /// use brightkiln::gpu::{Canvas, GpuContext, GpuImage};
    /// use brightkiln::particles::{BlendMode, Emitter, EmitterConfig, ParticleShape, ParticleStyle};
    /// use brightkiln::Color;
    ///
    /// let Ok(ctx) = GpuContext::new_headless() else { return }; // no GPU here
    /// let mut cfg = EmitterConfig::default();
    /// cfg.burst = 1;
    /// cfg.speed = (0.0, 0.0);
    /// cfg.size_start = (5.0, 5.0);
    /// cfg.size_end = (5.0, 5.0);
    /// cfg.colors[0] = Color::new(0, 255, 0, 255);
    /// cfg.color_count = 1;
    /// let mut puff = Emitter::new(cfg, 3).unwrap();
    /// puff.set_position(Vec2::new(8.0, 8.0)).unwrap();
    /// puff.start();
    /// let mut canvas = Canvas::new(&ctx, 16, 16).unwrap();
    /// canvas.clear(Color::new(0, 0, 0, 255));
    /// let style = ParticleStyle::<GpuImage>::solid(ParticleShape::Disc).with_blend(BlendMode::Add);
    /// canvas.draw_particles(puff.particles(), &style, None);
    /// let pixels = canvas.read_pixels().unwrap();
    /// assert_eq!(pixels.get(8, 6), Some(Color::new(0, 255, 0, 255))); // radius 2 about pixel (8, 8)
    /// assert_eq!(pixels.get(6, 6), Some(Color::new(0, 0, 0, 255)));
    /// ```
    ///
    /// # Panics
    /// If the sprite's image was created on a different [`GpuContext`] than this canvas.
    pub fn draw_particles<'p>(
        &mut self,
        particles: impl IntoIterator<Item = &'p Particle>,
        style: &ParticleStyle<'_, GpuImage>,
        camera: Option<&Camera2D>,
    ) {
        let saved = self.clip;
        self.clip = particle_draw::clip_box(particle_draw::clip_for(self.clip(), camera));
        let cb = self.clip;
        if cb.0 < cb.2 && cb.1 < cb.3 {
            match &style.sprite {
                None => {
                    let pipe = Pipe::of(false, style.blend);
                    for p in particles {
                        let c = match style.blend {
                            BlendMode::Alpha => p.color,
                            BlendMode::Add => premultiplied(p.color),
                        };
                        match particle_draw::solid_dab(p, style.shape, camera, cb) {
                            Some(Dab::Square(x, y, s)) => {
                                let dst = (x, y, x + s, y + s);
                                self.push_quad_in(pipe, BatchKey::White, None, dst, None, to_f32(c), NO_SHAPE);
                            }
                            Some(Dab::Disc(x, y, r)) => self.fill_circle_in(pipe, x, y, r, c),
                            None => {}
                        }
                    }
                }
                Some(sprite) => {
                    let img = sprite.image;
                    assert!(Arc::ptr_eq(&img.ctx, &self.ctx), "image and canvas belong to different GPU contexts");
                    if let Some(bind) = &img.bind {
                        let start = self.xverts.len() as u32;
                        for p in particles {
                            let Some((x, y, o)) =
                                particle_draw::sprite_blit(p, sprite, (img.w, img.h), style.blend, camera)
                            else {
                                continue;
                            };
                            if let Some(plan) = Plan::new(img.w, img.h, x, y, &o, self.clip) {
                                push_plan_spans(&mut self.xverts, &plan);
                            }
                        }
                        let end = self.xverts.len() as u32;
                        if end > start {
                            let pipe = Pipe::of(true, style.blend);
                            self.batches.push(Batch {
                                key: BatchKey::Unique,
                                pipe,
                                bind: Some(bind.clone()),
                                start,
                                end,
                            });
                        }
                    }
                }
            }
        }
        self.clip = saved;
    }

    /// Draw the cells of `layer` that `camera` can see, from `tiles`, inside the camera's viewport and this
    /// canvas's clip: the same pixels as [`Surface::draw_tiles`] (see [`crate::tiles`]). Each tile is one quad,
    /// and a whole layer is one batch.
    ///
    /// ```
    /// use brightkiln::gpu::{Canvas, GpuContext, GpuImage};
    /// use brightkiln::tiles::{TileLayer, TileSet};
    /// use brightkiln::{Camera2D, Color, Rect, SpriteSheet, Surface};
    ///
    /// let Ok(ctx) = GpuContext::new_headless() else { return }; // no GPU here
    /// let mut tile = Surface::new(8, 8);
    /// tile.fill(Color::new(0, 200, 0, 255));
    /// let tiles = TileSet::new(GpuImage::from_surface(&ctx, &tile).unwrap(), SpriteSheet::grid(8, 8, 8, 8).unwrap());
    /// let mut layer = TileLayer::new(4, 4, 8.0, 8.0).unwrap();
    /// layer.fill_rect(0, 0, 4, 2, 1); // the top half
    /// let cam = Camera2D::new(Rect { x: 0, y: 0, w: 32, h: 32 }).unwrap();
    /// let mut canvas = Canvas::new(&ctx, 32, 32).unwrap();
    /// canvas.clear(Color::new(0, 0, 0, 0));
    /// canvas.draw_tiles(&layer, &tiles, &cam);
    /// let pixels = canvas.read_pixels().unwrap();
    /// assert_eq!(pixels.get(4, 4), Some(Color::new(0, 200, 0, 255)));
    /// assert_eq!(pixels.get(4, 28), Some(Color::new(0, 0, 0, 0)));
    /// ```
    ///
    /// # Panics
    /// If the tile set's image was created on a different [`GpuContext`] than this canvas.
    pub fn draw_tiles(&mut self, layer: &TileLayer, tiles: &TileSet<GpuImage>, camera: &Camera2D) {
        self.draw_tiles_from(layer, &tiles.image, &tiles.sheet, camera);
    }

    /// [`draw_tiles`](Self::draw_tiles) from a borrowed image and sheet (the C API's tile set).
    pub(crate) fn draw_tiles_from(
        &mut self,
        layer: &TileLayer,
        img: &GpuImage,
        sheet: &SpriteSheet,
        camera: &Camera2D,
    ) {
        assert!(Arc::ptr_eq(&img.ctx, &self.ctx), "image and canvas belong to different GPU contexts");
        let Some(bind) = &img.bind else { return };
        let start = self.xverts.len() as u32;
        let xverts = &mut self.xverts;
        layer.for_each_plan(sheet, (img.w, img.h), camera, self.clip, |p| push_plan_quad(xverts, &p));
        let end = self.xverts.len() as u32;
        if end > start {
            self.batches.push(Batch { key: BatchKey::Unique, pipe: Pipe::Ex, bind: Some(bind.clone()), start, end });
        }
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
        self.push_quad_in(Pipe::Blend, key, bind, dst, texel0, color, shape);
    }

    /// Queue one quad, cut to the clip rectangle (texels follow the cut, so sprites stay 1:1).
    #[allow(clippy::too_many_arguments)]
    fn push_quad_in(
        &mut self,
        pipe: Pipe,
        key: BatchKey,
        bind: Option<&wgpu::BindGroup>,
        dst: (i64, i64, i64, i64),
        texel0: Option<(f32, f32)>,
        color: [f32; 4],
        shape: [f32; 4],
    ) {
        let (cx0, cy0, cx1, cy1) = self.clip;
        let cut = (dst.0.max(cx0), dst.1.max(cy0), dst.2.min(cx1), dst.3.min(cy1));
        if cut.0 >= cut.2 || cut.1 >= cut.3 {
            return;
        }
        let texel0 = texel0.map(|(tx, ty)| (tx + (cut.0 - dst.0) as f32, ty + (cut.1 - dst.1) as f32));
        let (x0, y0, x1, y1) = (cut.0 as f32, cut.1 as f32, cut.2 as f32, cut.3 as f32);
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
            Some(last) if key != BatchKey::Unique && last.key == key && last.pipe == pipe => last.end = end, // merge consecutive quads
            _ => self.batches.push(Batch { key, pipe, bind: bind.cloned(), start, end }),
        }
    }

    /// Send queued drawing to the GPU.
    pub fn flush(&mut self) -> Result<(), GpuError> {
        if self.clear.is_none() && self.batches.is_empty() {
            return Ok(());
        }
        let dev = &self.ctx.device;
        let scope = dev.push_error_scope(wgpu::ErrorFilter::Validation);
        let buffer = |label, bytes: &[u8]| {
            (!bytes.is_empty()).then(|| {
                dev.create_buffer_init(&wgpu::util::BufferInitDescriptor {
                    label: Some(label),
                    contents: bytes,
                    usage: wgpu::BufferUsages::VERTEX,
                })
            })
        };
        let vbuf = buffer("brightkiln.vertices", bytemuck::cast_slice(&self.verts));
        let xbuf = buffer("brightkiln.sprite_vertices", bytemuck::cast_slice(&self.xverts));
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
            pass.set_bind_group(0, &self.globals_bg, &[]);
            let mut current = None;
            for b in &self.batches {
                if current != Some(b.pipe) {
                    let (pipeline, buf) = match b.pipe {
                        Pipe::Blend => (&self.ctx.pipeline, &vbuf),
                        Pipe::Replace => (&self.ctx.replace, &vbuf),
                        Pipe::Ex => (&self.ctx.pipeline_ex, &xbuf),
                        Pipe::BlendAdd => (&self.ctx.pipeline_add, &vbuf),
                        Pipe::ExAdd => (&self.ctx.pipeline_ex_add, &xbuf),
                    };
                    let Some(buf) = buf else { continue }; // a batch always has vertices; never happens
                    pass.set_pipeline(pipeline);
                    pass.set_vertex_buffer(0, buf.slice(..));
                    current = Some(b.pipe);
                }
                pass.set_bind_group(1, b.bind.as_ref().unwrap_or(&self.ctx.white), &[]);
                pass.draw(b.start..b.end, 0..1);
            }
        }
        self.ctx.queue.submit([enc.finish()]);
        let err = pollster::block_on(scope.pop());
        self.verts.clear();
        self.xverts.clear();
        self.batches.clear();
        match err {
            Some(e) => Err(GpuError::Validation(e.to_string())),
            None => Ok(()),
        }
    }

    /// Flush, then copy the canvas, as it is now, into a new [`GpuImage`] on the same context: render to
    /// texture. The copy stays on the GPU, so it is much cheaper than [`Canvas::read_pixels`] followed by
    /// [`GpuImage::from_surface`], and draws exactly the same pixels. Later drawing on the canvas does not
    /// change the image, and the image may be drawn onto this canvas too.
    pub fn to_image(&mut self) -> Result<GpuImage, GpuError> {
        self.flush()?;
        let dev = &self.ctx.device;
        let scope = dev.push_error_scope(wgpu::ErrorFilter::Validation);
        let size = wgpu::Extent3d { width: self.w, height: self.h, depth_or_array_layers: 1 };
        let tex = image_texture(dev, size);
        let mut enc = dev.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        let at = |texture| wgpu::TexelCopyTextureInfo {
            texture,
            mip_level: 0,
            origin: wgpu::Origin3d::ZERO,
            aspect: wgpu::TextureAspect::All,
        };
        enc.copy_texture_to_texture(at(&self.texture), at(&tex), size);
        self.ctx.queue.submit([enc.finish()]);
        if let Some(e) = pollster::block_on(scope.pop()) {
            return Err(GpuError::Validation(e.to_string()));
        }
        let bind = image_bind_group(dev, &self.ctx.texture_layout, &tex);
        Ok(GpuImage { ctx: self.ctx.clone(), bind: Some(bind), w: self.w, h: self.h })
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
    let tex = image_texture(device, size);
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
    image_bind_group(device, layout, &tex)
}

/// A texture an image is drawn from, filled by an upload or a copy.
fn image_texture(device: &wgpu::Device, size: wgpu::Extent3d) -> wgpu::Texture {
    device.create_texture(&wgpu::TextureDescriptor {
        label: Some("brightkiln.image"),
        size,
        mip_level_count: 1,
        sample_count: 1,
        dimension: wgpu::TextureDimension::D2,
        format: FORMAT,
        usage: wgpu::TextureUsages::TEXTURE_BINDING | wgpu::TextureUsages::COPY_DST,
        view_formats: &[],
    })
}

fn image_bind_group(device: &wgpu::Device, layout: &wgpu::BindGroupLayout, tex: &wgpu::Texture) -> wgpu::BindGroup {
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

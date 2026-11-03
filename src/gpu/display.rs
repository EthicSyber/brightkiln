#![forbid(unsafe_code)]
//! A window that shows a GPU [`Canvas`].
//!
//! You draw on [`GpuDisplay::canvas`] with the GPU renderer and call [`GpuDisplay::flip`]; the canvas
//! is then scaled onto the window by a small full-screen pass (nearest-neighbour, using the same
//! integer mapping as the software window, so the two look identical at any window size).

use super::{Canvas, GpuContext, GpuError};
use crate::display::{
    create_window, park_event_loop, run_loop, set_grab, take_event_loop, Input, InputEvent, PointerState, RunEvent,
    Shown,
};
use crate::window_size::WindowOptions;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::sync::Arc;
use winit::event::WindowEvent;
use winit::event_loop::EventLoop;
use winit::window::{Window, WindowId};

/// Full-screen triangle that copies the canvas onto the window. Texels are fetched with integer
/// maths, `canvas_px = window_px * canvas_size / window_size`, exactly like the software path.
/// Alpha is ignored (written as 1), like the software path.
const BLIT_SHADER: &str = r#"
struct Sizes {
    canvas: vec2<u32>,
    window: vec2<u32>,
};

@group(0) @binding(0) var src: texture_2d<f32>;
@group(0) @binding(1) var<uniform> sizes: Sizes;

@vertex
fn vs_main(@builtin(vertex_index) i: u32) -> @builtin(position) vec4<f32> {
    let x = f32((i << 1u) & 2u);
    let y = f32(i & 2u);
    return vec4<f32>(x * 2.0 - 1.0, y * 2.0 - 1.0, 0.0, 1.0);
}

@fragment
fn fs_main(@builtin(position) p: vec4<f32>) -> @location(0) vec4<f32> {
    let dst = vec2<u32>(u32(p.x), u32(p.y));
    let s = (dst * sizes.canvas) / sizes.window;
    let c = textureLoad(src, vec2<i32>(s), 0);
    return vec4<f32>(c.rgb, 1.0);
}
"#;

pub struct GpuDisplay {
    // Field order matters: GPU objects are released before the window, and the window before the loop.
    canvas: Canvas,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    blit: wgpu::RenderPipeline,
    blit_layout: wgpu::BindGroupLayout,
    sizes: wgpu::Buffer,
    ctx: Arc<GpuContext>,
    input: Input,
    window: Arc<Window>,
    event_loop: Option<EventLoop<()>>,
}

impl Drop for GpuDisplay {
    fn drop(&mut self) {
        self.window.set_visible(false); // vanish at once, even if releasing the GPU objects takes a moment
        if let Some(el) = self.event_loop.take() {
            park_event_loop(el);
        }
    }
}

impl GpuDisplay {
    /// Open a window whose drawing surface is a `w` x `h` GPU canvas. Must be called on the main
    /// thread (a macOS requirement).
    pub fn open(w: u32, h: u32, title: &str) -> Result<Self, GpuError> {
        let event_loop = take_event_loop().map_err(GpuError::Device)?;
        match Self::build(&event_loop, w, h, title) {
            Ok(mut d) => {
                d.event_loop = Some(event_loop);
                Ok(d)
            }
            Err(e) => {
                park_event_loop(event_loop); // keep the loop so a later attempt can reuse it
                Err(e)
            }
        }
    }

    fn build(el: &EventLoop<()>, w: u32, h: u32, title: &str) -> Result<Self, GpuError> {
        let window = create_window(el, &WindowOptions::new(w, h), title).map_err(GpuError::Device)?;
        let instance = wgpu::Instance::default();
        let surface = instance.create_surface(window.clone()).map_err(|e| GpuError::Device(e.to_string()))?;
        let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
            compatible_surface: Some(&surface),
            ..Default::default()
        }))
        .map_err(|_| GpuError::NoAdapter)?;
        let ctx = GpuContext::from_adapter(instance, adapter.clone())?;

        let size = window.inner_size();
        let caps = surface.get_capabilities(&adapter);
        let mut config = surface
            .get_default_config(&adapter, size.width.max(1), size.height.max(1))
            .ok_or_else(|| GpuError::Device("the surface cannot be used with this adapter".into()))?;
        // The canvas holds raw 8-bit values, so present through a non-sRGB format: no gamma change.
        config.format = caps
            .formats
            .iter()
            .copied()
            .find(|f| !f.is_srgb())
            .ok_or_else(|| GpuError::Device("the surface offers only sRGB formats".into()))?;
        config.present_mode = wgpu::PresentMode::Fifo; // vsync; supported everywhere
        if caps.alpha_modes.contains(&wgpu::CompositeAlphaMode::Opaque) {
            config.alpha_mode = wgpu::CompositeAlphaMode::Opaque;
        }
        surface.configure(&ctx.device, &config);

        let dev = &ctx.device;
        let shader = dev.create_shader_module(wgpu::ShaderModuleDescriptor {
            label: Some("brightkiln.blit"),
            source: wgpu::ShaderSource::Wgsl(BLIT_SHADER.into()),
        });
        let blit_layout = dev.create_bind_group_layout(&wgpu::BindGroupLayoutDescriptor {
            label: Some("brightkiln.blit_layout"),
            entries: &[
                wgpu::BindGroupLayoutEntry {
                    binding: 0,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Texture {
                        sample_type: wgpu::TextureSampleType::Float { filterable: false },
                        view_dimension: wgpu::TextureViewDimension::D2,
                        multisampled: false,
                    },
                    count: None,
                },
                wgpu::BindGroupLayoutEntry {
                    binding: 1,
                    visibility: wgpu::ShaderStages::FRAGMENT,
                    ty: wgpu::BindingType::Buffer {
                        ty: wgpu::BufferBindingType::Uniform,
                        has_dynamic_offset: false,
                        min_binding_size: None,
                    },
                    count: None,
                },
            ],
        });
        let layout = dev.create_pipeline_layout(&wgpu::PipelineLayoutDescriptor {
            label: Some("brightkiln.blit_pipeline_layout"),
            bind_group_layouts: &[Some(&blit_layout)],
            immediate_size: 0,
        });
        let blit = dev.create_render_pipeline(&wgpu::RenderPipelineDescriptor {
            label: Some("brightkiln.blit_pipeline"),
            layout: Some(&layout),
            vertex: wgpu::VertexState {
                module: &shader,
                entry_point: Some("vs_main"),
                compilation_options: Default::default(),
                buffers: &[],
            },
            fragment: Some(wgpu::FragmentState {
                module: &shader,
                entry_point: Some("fs_main"),
                compilation_options: Default::default(),
                targets: &[Some(wgpu::ColorTargetState {
                    format: config.format,
                    blend: None,
                    write_mask: wgpu::ColorWrites::ALL,
                })],
            }),
            primitive: wgpu::PrimitiveState::default(),
            depth_stencil: None,
            multisample: wgpu::MultisampleState::default(),
            multiview_mask: None,
            cache: None,
        });
        let sizes = dev.create_buffer(&wgpu::BufferDescriptor {
            label: Some("brightkiln.blit_sizes"),
            size: 16,
            usage: wgpu::BufferUsages::UNIFORM | wgpu::BufferUsages::COPY_DST,
            mapped_at_creation: false,
        });
        let canvas = Canvas::new(&ctx, w, h)?;
        Ok(Self {
            canvas,
            surface,
            config,
            blit,
            blit_layout,
            sizes,
            ctx,
            input: Input::new(),
            window,
            event_loop: None,
        })
    }

    /// The canvas you draw on. Its size is the size you passed to [`GpuDisplay::open`]; the window
    /// may be resized freely and the canvas is scaled to fit.
    pub fn canvas(&mut self) -> &mut Canvas {
        &mut self.canvas
    }

    pub fn context(&self) -> &Arc<GpuContext> {
        &self.ctx
    }

    /// Report auto-repeating key presses as repeated `BK_EV_KEYDOWN` events (off by default). Text input
    /// events always repeat.
    pub fn set_key_repeat(&mut self, on: bool) {
        self.input.set_repeat(on);
    }

    /// Is this key held? Answers as of the last event you were given.
    pub fn key_down(&self, key: i32) -> bool {
        self.input.key_down(key)
    }

    /// The keys currently held, in code order.
    pub fn pressed_keys(&self) -> Vec<i32> {
        self.input.pressed_keys()
    }

    /// Where the pointer is, which buttons are held, which modifiers, and whether the window has focus.
    pub fn pointer_state(&self) -> PointerState {
        self.input.pointer()
    }

    pub fn set_cursor_visible(&self, visible: bool) {
        self.window.set_cursor_visible(visible);
    }

    /// 0 free, 1 confined to the window, 2 locked in place. Not every platform supports every mode.
    pub fn set_cursor_grab(&self, mode: u32) -> Result<(), String> {
        set_grab(&self.window, mode)
    }

    /// Ask the window system to resize the window to `w` x `h` (logical pixels); it may decline. The canvas
    /// keeps its size and is scaled to fit.
    pub fn set_size(&self, w: u32, h: u32) {
        let _ = self.window.request_inner_size(winit::dpi::LogicalSize::new(w, h));
    }

    /// Run the callback-driven main loop: `handler` gets input events and a `Frame` event each time a frame
    /// is due (draw on `display.canvas()`; the loop presents it). Return `false` to stop. `fps` 0 means as
    /// fast as vsync allows. Do not call `flip` from the handler.
    pub fn run(&mut self, fps: u32, handler: impl FnMut(&mut GpuDisplay, RunEvent) -> bool) -> Result<(), GpuError> {
        let mut el =
            self.event_loop.take().ok_or_else(|| GpuError::Device("the event loop is already running".into()))?;
        let res = catch_unwind(AssertUnwindSafe(|| run_loop(self, &mut el, fps, handler)));
        self.event_loop = Some(el);
        match res {
            Ok(r) => r,
            Err(p) => std::panic::resume_unwind(p),
        }
    }

    pub fn adapter_name(&self) -> String {
        self.ctx.adapter_name()
    }

    pub fn set_title(&self, title: &str) {
        self.window.set_title(title);
    }

    /// Pump OS events without blocking, then return the next queued event if any.
    pub fn poll(&mut self) -> Option<InputEvent> {
        let logical = (self.canvas.w, self.canvas.h);
        let el = self.event_loop.as_mut()?;
        self.input.poll(el, &self.window, logical)
    }

    /// Send queued drawing to the GPU and present the canvas, scaled to the window. Blocks until the
    /// display is ready for a new frame (vsync).
    pub fn flip(&mut self) -> Result<(), GpuError> {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return Ok(()); // minimised: nothing to show
        }
        if size.width != self.config.width || size.height != self.config.height {
            self.config.width = size.width;
            self.config.height = size.height;
            self.surface.configure(&self.ctx.device, &self.config);
        }
        self.canvas.flush()?;

        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            // Nothing to draw into right now; the next flip tries again.
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => return Ok(()),
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.ctx.device, &self.config);
                return Ok(());
            }
            wgpu::CurrentSurfaceTexture::Lost => return Err(GpuError::Device("the window surface was lost".into())),
            wgpu::CurrentSurfaceTexture::Validation => {
                return Err(GpuError::Validation("acquiring the window surface failed".into()))
            }
        };

        let dev = &self.ctx.device;
        let scope = dev.push_error_scope(wgpu::ErrorFilter::Validation);
        self.ctx.queue.write_buffer(
            &self.sizes,
            0,
            bytemuck::cast_slice(&[self.canvas.w, self.canvas.h, size.width, size.height]),
        );
        let bind = dev.create_bind_group(&wgpu::BindGroupDescriptor {
            label: Some("brightkiln.blit_bind"),
            layout: &self.blit_layout,
            entries: &[
                wgpu::BindGroupEntry { binding: 0, resource: wgpu::BindingResource::TextureView(&self.canvas.view) },
                wgpu::BindGroupEntry { binding: 1, resource: self.sizes.as_entire_binding() },
            ],
        });
        let view = frame.texture.create_view(&wgpu::TextureViewDescriptor::default());
        let mut enc = dev.create_command_encoder(&wgpu::CommandEncoderDescriptor::default());
        {
            let mut pass = enc.begin_render_pass(&wgpu::RenderPassDescriptor {
                label: Some("brightkiln.present"),
                color_attachments: &[Some(wgpu::RenderPassColorAttachment {
                    view: &view,
                    resolve_target: None,
                    ops: wgpu::Operations {
                        load: wgpu::LoadOp::Clear(wgpu::Color::BLACK),
                        store: wgpu::StoreOp::Store,
                    },
                    depth_slice: None,
                })],
                depth_stencil_attachment: None,
                timestamp_writes: None,
                occlusion_query_set: None,
                multiview_mask: None,
            });
            pass.set_pipeline(&self.blit);
            pass.set_bind_group(0, &bind, &[]);
            pass.draw(0..3, 0..1);
        }
        self.ctx.queue.submit([enc.finish()]);
        self.ctx.queue.present(frame);
        match pollster::block_on(scope.pop()) {
            Some(e) => Err(GpuError::Validation(e.to_string())),
            None => Ok(()),
        }
    }
}

impl Shown for GpuDisplay {
    type Error = GpuError;
    fn window_id(&self) -> WindowId {
        self.window.id()
    }
    fn request_redraw(&self) {
        self.window.request_redraw();
    }
    fn translate(&mut self, ev: &WindowEvent) -> Vec<InputEvent> {
        let logical = (self.canvas.w, self.canvas.h);
        let size = self.window.inner_size();
        self.input.set_scale(self.window.scale_factor());
        self.input.translate(ev, (size.width, size.height), logical)
    }
    fn deliver(&mut self, e: &InputEvent) {
        self.input.deliver(e);
    }
    fn present(&mut self) -> Result<(), GpuError> {
        self.flip()
    }
}

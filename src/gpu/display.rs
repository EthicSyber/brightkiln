#![forbid(unsafe_code)]
//! A window that shows a GPU [`Canvas`].
//!
//! You draw on [`GpuDisplay::canvas`] with the GPU renderer and call [`GpuDisplay::flip`]; the canvas
//! is then scaled onto the window by a small full-screen pass (nearest-neighbour, using the same
//! integer mapping as the software window, so the two look identical at any window size).
//!
//! Like the software window, the canvas is either fixed (the default: it keeps its size and is scaled to the
//! window) or follows the window's size ([`BK_SURFACE_FOLLOW`](crate::BK_SURFACE_FOLLOW)): it is then resized,
//! in place, whenever you are given a `BK_EV_RESIZED` event, so the event, the canvas and mouse positions agree.

use super::{Canvas, GpuContext, GpuError};
use crate::cursor::CursorShape;
use crate::display::{
    create_window, current_monitor, is_joined, join_shared, mode_changing, monitor_count, monitor_info, monitor_name,
    next_window_id, poll_input, presented_by_loop, register_window, return_event_loop, run_loop, set_cursor_shape,
    set_driver, set_grab, set_window_mode, take_event_loop, unregister_window, video_modes, window_closing,
    window_mode, with_event_loop, Input, InputEvent, PointerState, RunEvent, Shown, BK_EV_RESIZED,
};
use crate::display::{current_profile, drag_files, monitor_profile};
use crate::window_size::WindowError;
use crate::window_size::{
    check_limits, pick_vsync, CursorGrab, MonitorInfo, SurfaceMode, VideoMode, VsyncMode, WindowMode, WindowOptions,
    BK_SURFACE_FOLLOW,
};
use std::cell::RefCell;
use std::panic::{catch_unwind, AssertUnwindSafe};
use std::rc::Rc;
use std::sync::{Arc, Weak};
use winit::event::WindowEvent;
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

/// A window shown through the GPU: a canvas you draw on and present.
pub struct GpuDisplay {
    // Field order matters: GPU objects are released before the window, and the window before the loop.
    canvas: Canvas,
    surface: wgpu::Surface<'static>,
    config: wgpu::SurfaceConfiguration,
    blit: wgpu::RenderPipeline,
    blit_layout: wgpu::BindGroupLayout,
    sizes: wgpu::Buffer,
    ctx: Arc<GpuContext>,
    input: Rc<RefCell<Input>>,
    // BK_SURFACE_FIXED or BK_SURFACE_FOLLOW, high-DPI, size limits, and the vsync modes the system offers.
    mode: u32,
    high_dpi: bool,
    min: (u32, u32),
    max: (u32, u32),
    vsync_offered: Vec<VsyncMode>,
    vsync: VsyncMode,
    window: Arc<Window>,
}

/// Why a window cannot use the context it was given.
pub(crate) const SHARED_CONTEXT_ERROR: &str = "that GPU context cannot present to this window";

thread_local! {
    // The contexts of the open GPU windows (by window id), oldest first: a new window shares the first that can
    // present to it, so images and canvases work in every window.
    static OPEN_CONTEXTS: RefCell<Vec<(u32, Weak<GpuContext>)>> = const { RefCell::new(Vec::new()) };
}

fn open_contexts() -> Vec<Arc<GpuContext>> {
    OPEN_CONTEXTS.with(|c| c.borrow().iter().filter_map(|(_, w)| w.upgrade()).collect())
}

impl Drop for GpuDisplay {
    fn drop(&mut self) {
        self.window.set_visible(false); // vanish at once, even if releasing the GPU objects takes a moment
        window_closing(&self.window);
        unregister_window(self.window.id());
        let id = self.id();
        let _ = OPEN_CONTEXTS.try_with(|c| {
            if let Ok(mut c) = c.try_borrow_mut() {
                c.retain(|(i, w)| *i != id && w.strong_count() > 0);
            }
        });
    }
}

impl GpuDisplay {
    /// Open a window whose drawing surface is a `w` x `h` GPU canvas. Must be called on the main
    /// thread (a macOS requirement).
    pub fn open(w: u32, h: u32, title: &str) -> Result<Self, GpuError> {
        Self::open_with(&WindowOptions::new(w, h), title)
    }

    /// Open a window as `opts` says (see [`WindowOptions`]): with `BK_SURFACE_FOLLOW` the canvas starts at the
    /// window's size and follows it. `opts.vsync` picks how frames are presented (see [`set_vsync`](Self::set_vsync)).
    /// Must be called on the main thread.
    ///
    /// ```no_run
    /// use brightkiln::gpu::GpuDisplay;
    /// use brightkiln::{SurfaceMode, VsyncMode, WindowOptions};
    /// let opts = WindowOptions {
    ///     surface: SurfaceMode::Follow.into(),
    ///     vsync: VsyncMode::Mailbox.into(),
    ///     ..WindowOptions::new(800, 450)
    /// };
    /// let mut d = GpuDisplay::open_with(&opts, "follows its size").unwrap();
    /// println!("scale {}, canvas {} wide, vsync {:?}", d.scale_factor(), d.canvas().width(), d.vsync());
    /// ```
    ///
    /// A window opened while other GPU windows are open shares the context (the device) of the first of them
    /// that can present to it, so images and canvases made for one work in all; if none can, it makes its own.
    /// [`open_on`](Self::open_on) picks the context instead.
    pub fn open_with(opts: &WindowOptions, title: &str) -> Result<Self, GpuError> {
        Self::open_impl(opts, title, None)
    }

    /// Like [`open_with`](Self::open_with), on the context `ctx` (from another window or
    /// [`GpuContext::new_headless`]): images and canvases made on it work in this window. Fails if that context's
    /// adapter cannot present to the window.
    pub fn open_on(opts: &WindowOptions, title: &str, ctx: &Arc<GpuContext>) -> Result<Self, GpuError> {
        Self::open_impl(opts, title, Some(ctx))
    }

    fn open_impl(opts: &WindowOptions, title: &str, ctx: Option<&Arc<GpuContext>>) -> Result<Self, GpuError> {
        opts.validate().map_err(|e| GpuError::Device(e.message))?;
        let window = with_event_loop(|el| create_window(el, opts, title).map_err(GpuError::Device))?;
        // If anything below fails, the window must not linger on screen.
        let d = Self::build_on(window.clone(), opts, ctx).inspect_err(|_| window.set_visible(false))?;
        register_window(&d.window, &d.input);
        #[cfg(target_os = "macos")]
        crate::platform::fullscreen::watch();
        let id = d.id();
        OPEN_CONTEXTS.with(|c| {
            let mut c = c.borrow_mut();
            c.retain(|(_, w)| w.strong_count() > 0);
            c.push((id, Arc::downgrade(&d.ctx)));
        });
        Ok(d)
    }

    /// A surface for `window` that `ctx` can present to.
    fn surface_on(ctx: &GpuContext, window: &Arc<Window>) -> Option<wgpu::Surface<'static>> {
        let s = ctx.instance().create_surface(window.clone()).ok()?;
        ctx.adapter().is_surface_supported(&s).then_some(s)
    }

    fn build_on(window: Arc<Window>, opts: &WindowOptions, want: Option<&Arc<GpuContext>>) -> Result<Self, GpuError> {
        let shared = match want {
            Some(c) => {
                let s = Self::surface_on(c, &window).ok_or_else(|| GpuError::Device(SHARED_CONTEXT_ERROR.into()))?;
                Some((c.clone(), s))
            }
            None => open_contexts().into_iter().find_map(|c| Self::surface_on(&c, &window).map(|s| (c, s))),
        };
        let (ctx, surface) = match shared {
            Some(cs) => cs,
            None => {
                let instance = wgpu::Instance::default();
                let surface = instance.create_surface(window.clone()).map_err(|e| GpuError::Device(e.to_string()))?;
                let adapter = pollster::block_on(instance.request_adapter(&wgpu::RequestAdapterOptions {
                    compatible_surface: Some(&surface),
                    ..Default::default()
                }))
                .map_err(|_| GpuError::NoAdapter)?;
                (GpuContext::from_adapter(instance, adapter)?, surface)
            }
        };
        let adapter = ctx.adapter().clone();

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
        let vsync_offered: Vec<VsyncMode> = caps.present_modes.iter().filter_map(|m| vsync_of(*m)).collect();
        let wanted = VsyncMode::try_from(opts.vsync).map_err(|e| GpuError::Device(e.message))?;
        let vsync = pick_vsync(wanted, &vsync_offered);
        config.present_mode = present_mode(vsync);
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
        let high_dpi = opts.high_dpi != 0;
        let mut input = Input::new();
        input.set_follow((opts.surface == BK_SURFACE_FOLLOW).then_some(high_dpi));
        input.set_scale(window.scale_factor());
        input.set_max_side(ctx.max_dimension());
        let (w, h) = input.follow_of((size.width, size.height)).unwrap_or((opts.width, opts.height));
        let canvas = Canvas::new(&ctx, w, h)?;
        input.set_id(next_window_id());
        input.shown = (w, h);
        let input = Rc::new(RefCell::new(input));
        Ok(Self {
            canvas,
            surface,
            config,
            blit,
            blit_layout,
            sizes,
            ctx,
            input,
            mode: opts.surface,
            high_dpi,
            min: (opts.min_width, opts.min_height),
            max: (opts.max_width, opts.max_height),
            vsync_offered,
            vsync,
            window,
        })
    }

    /// The canvas you draw on. A fixed canvas keeps the size you opened the window at and is scaled to fit the
    /// window; a following one is resized with the window (the same `Canvas`, so references to it stay good).
    pub fn canvas(&mut self) -> &mut Canvas {
        &mut self.canvas
    }

    /// Whether the surface is fixed or follows the window's size.
    pub fn surface_mode(&self) -> SurfaceMode {
        SurfaceMode::try_from(self.mode).unwrap_or_default()
    }

    /// Whether a following canvas has one pixel per screen pixel (see [`WindowOptions::high_dpi`]).
    pub fn high_dpi(&self) -> bool {
        self.high_dpi
    }

    /// Switch the canvas between fixed and following the window's size. Switching to [`SurfaceMode::Follow`] resizes
    /// it at once and queues a `BK_EV_RESIZED` event with its size; switching to [`SurfaceMode::Fixed`] keeps its
    /// current size (scaled to fill the window from then on). Resizing keeps the top-left pixels.
    pub fn set_surface_mode(&mut self, mode: SurfaceMode, high_dpi: bool) -> Result<(), GpuError> {
        let mode = u32::from(mode);
        (self.mode, self.high_dpi) = (mode, high_dpi);
        let follow = (mode == BK_SURFACE_FOLLOW).then_some(high_dpi);
        self.input.borrow_mut().set_follow(follow);
        if follow.is_some() {
            let size = self.window.inner_size();
            let resized = {
                let mut inp = self.input.borrow_mut();
                inp.set_scale(self.window.scale_factor());
                inp.resized((size.width, size.height))
            };
            if let Some(e) = resized {
                self.resize_canvas(e.a as u32, e.b as u32)?;
                self.input.borrow_mut().push(e);
            }
        }
        Ok(())
    }

    /// The window's scale factor: screen pixels per logical pixel (2 on most high-DPI screens).
    pub fn scale_factor(&self) -> f64 {
        self.window.scale_factor()
    }

    /// The window's inner size in screen (physical) pixels.
    pub fn window_size(&self) -> (u32, u32) {
        let s = self.window.inner_size();
        (s.width, s.height)
    }

    /// Let the user resize the window, or not.
    pub fn set_resizable(&self, resizable: bool) {
        self.window.set_resizable(resizable);
    }

    /// The smallest size the user can make the window, in logical pixels (0 on a side: no limit there). Fails if
    /// it is larger than the maximum.
    pub fn set_min_size(&mut self, w: u32, h: u32) -> Result<(), WindowError> {
        check_limits((w, h), self.max)?;
        self.min = (w, h);
        self.window.set_min_inner_size(crate::display::min_limit((w, h)));
        Ok(())
    }

    /// The largest size the user can make the window, in logical pixels (0 on a side: no limit there). Fails if
    /// it is smaller than the minimum.
    pub fn set_max_size(&mut self, w: u32, h: u32) -> Result<(), WindowError> {
        check_limits(self.min, (w, h))?;
        self.max = (w, h);
        self.window.set_max_inner_size(crate::display::max_limit((w, h)));
        Ok(())
    }

    /// The window's mode now, as the system reports it (the user may have changed it).
    pub fn window_mode(&self) -> WindowMode {
        WindowMode::try_from(window_mode(&self.window)).unwrap_or_default()
    }

    /// Change the window's mode. `monitor` picks the monitor for borderless and exclusive fullscreen (`None`: the
    /// window's own); exclusive fullscreen needs one of that monitor's [`video_modes`](Self::video_modes). A change
    /// asked for while an earlier one is still under way (a fullscreen animation, say) waits until the window has
    /// settled, and only the last one asked for is kept; see [`mode_changing`](Self::mode_changing).
    pub fn set_window_mode(
        &self,
        mode: WindowMode,
        monitor: Option<u32>,
        video: Option<&VideoMode>,
    ) -> Result<(), WindowError> {
        set_window_mode(&self.window, &self.input, mode.into(), monitor, video).map_err(WindowError::from)
    }

    /// Whether a mode change from [`set_window_mode`](Self::set_window_mode) is still under way or waiting for an
    /// earlier one. Changes are carried on while the program polls or runs the window.
    pub fn mode_changing(&self) -> bool {
        mode_changing(&self.input)
    }

    /// How many monitors there are (numbered from 0, in the order the system lists them).
    pub fn monitor_count(&self) -> u32 {
        monitor_count(&self.window)
    }

    /// The number of the monitor the window is on, if the system says.
    pub fn current_monitor(&self) -> Option<u32> {
        current_monitor(&self.window)
    }

    /// Where monitor `i` is and how large.
    pub fn monitor_info(&self, i: u32) -> Result<MonitorInfo, WindowError> {
        monitor_info(&self.window, i)
    }

    /// Monitor `i`'s name ("" if the system gives none).
    pub fn monitor_name(&self, i: u32) -> Result<String, WindowError> {
        monitor_name(&self.window, i)
    }

    /// Monitor `i`'s colour profile as the system keeps it, as ICC bytes (0.36): `None` when it has none.
    pub fn monitor_profile(&self, i: u32) -> Result<Option<Vec<u8>>, WindowError> {
        monitor_profile(&self.window, i)
    }

    /// The profile this window's pixels are shown in (0.36): the monitor's, on every system, as nothing converts a
    /// GPU window's pixels on their way (see [`Display::pixel_profile`](crate::Display::pixel_profile)).
    pub fn pixel_profile(&self) -> Result<Option<crate::imaging::color::Profile>, WindowError> {
        current_profile(&self.window)
    }

    /// Monitor `i`'s video modes for exclusive fullscreen, largest first.
    pub fn video_modes(&self, i: u32) -> Result<Vec<VideoMode>, WindowError> {
        video_modes(&self.window, i)
    }

    /// How frames are presented now.
    pub fn vsync(&self) -> VsyncMode {
        self.vsync
    }

    /// The vsync modes this window's system offers (always including [`VsyncMode::Fifo`]), in number order.
    pub fn vsync_modes(&self) -> Vec<VsyncMode> {
        let mut v = self.vsync_offered.clone();
        v.push(VsyncMode::Fifo);
        v.sort_unstable_by_key(|&m| u32::from(m));
        v.dedup();
        v
    }

    /// Choose how frames are presented: [`VsyncMode::Fifo`] waits for the display's refresh (never tears; always
    /// available), [`VsyncMode::Mailbox`] waits too but drops a waiting frame for a newer one,
    /// [`VsyncMode::Immediate`] presents at once (may tear). A mode the system lacks falls back to
    /// [`VsyncMode::Fifo`]. Returns the mode in use.
    pub fn set_vsync(&mut self, mode: VsyncMode) -> VsyncMode {
        let got = pick_vsync(mode, &self.vsync_offered);
        if got != self.vsync {
            self.vsync = got;
            self.config.present_mode = present_mode(got);
            if self.config.width > 0 && self.config.height > 0 {
                self.surface.configure(&self.ctx.device, &self.config);
            }
        }
        got
    }

    /// A following canvas takes its new size when the program is given the `BK_EV_RESIZED` event.
    fn after_delivery(&mut self, e: &InputEvent) {
        if e.kind == BK_EV_RESIZED && self.mode == BK_SURFACE_FOLLOW && e.a > 0 && e.b > 0 {
            // A size the device cannot make was never reported (see `Input::set_max_side`), so this only fails
            // if the device is lost; the canvas then keeps its size and the next flip reports the error.
            let _ = self.resize_canvas(e.a as u32, e.b as u32);
        }
    }

    /// Resize the canvas if its size differs (an unchanged size keeps its clip, like the software window).
    fn resize_canvas(&mut self, w: u32, h: u32) -> Result<(), GpuError> {
        if (self.canvas.w, self.canvas.h) == (w, h) {
            return Ok(());
        }
        let r = self.canvas.resize(w, h);
        self.input.borrow_mut().shown = (self.canvas.w, self.canvas.h);
        r
    }

    /// This window's id: the `window` field of its events (from 1, never reused while the program runs; software
    /// and GPU windows share the numbering).
    pub fn id(&self) -> u32 {
        self.input.borrow().id()
    }

    /// The GPU context its canvas lives on.
    pub fn context(&self) -> &Arc<GpuContext> {
        &self.ctx
    }

    /// Report auto-repeating key presses as repeated `BK_EV_KEYDOWN` events (off by default). Text input
    /// events always repeat.
    pub fn set_key_repeat(&mut self, on: bool) {
        self.input.borrow_mut().set_repeat(on);
    }

    /// Is this key held? Answers as of the last event you were given.
    pub fn key_down(&self, key: i32) -> bool {
        self.input.borrow().key_down(key)
    }

    /// The keys currently held, in code order.
    pub fn pressed_keys(&self) -> Vec<i32> {
        self.input.borrow().pressed_keys()
    }

    /// Where the pointer is, which buttons are held, which modifiers, and whether the window has focus.
    pub fn pointer_state(&self) -> PointerState {
        self.input.borrow().pointer()
    }

    /// Show or hide the mouse cursor while it is over the window. A hidden cursor keeps its shape
    /// ([`set_cursor`](Self::set_cursor)), which shows again when it is shown.
    pub fn set_cursor_visible(&self, visible: bool) {
        self.window.set_cursor_visible(visible);
    }

    /// Show the cursor as `shape` while it is over the window. Cheap to call every frame: the window system is
    /// asked only when the shape changes.
    pub fn set_cursor(&self, shape: CursorShape) {
        set_cursor_shape(&self.window, &self.input, shape)
    }

    /// The cursor shape set for the window ([`CursorShape::Arrow`] until [`set_cursor`](Self::set_cursor)).
    pub fn cursor(&self) -> CursorShape {
        CursorShape::try_from(self.input.borrow().cursor()).unwrap_or_default()
    }

    /// The full path of a file dropped on (or dragged over) the window, by the serial in its event's `c`. The
    /// window keeps its last 256 paths; `None` for an older or unknown serial.
    pub fn drop_path(&self, serial: u32) -> Option<std::path::PathBuf> {
        self.input.borrow().drop_path(serial)
    }

    /// Free the pointer, confine it to the window or lock it in place. Not every platform supports every mode (an
    /// error of kind `Display`).
    pub fn set_cursor_grab(&self, mode: CursorGrab) -> Result<(), WindowError> {
        set_grab(&self.window, mode)
    }

    /// Ask the window system to resize the window to `w` x `h` (logical pixels); it may decline. A fixed canvas
    /// keeps its size and is scaled to fit; a following one takes the new size.
    pub fn set_size(&self, w: u32, h: u32) {
        let _ = self.window.request_inner_size(winit::dpi::LogicalSize::new(w, h));
    }

    /// Drags files out of the window to another program (0.36), exactly as
    /// [`Display::drag_files`](crate::Display::drag_files).
    pub fn drag_files(&self, files: &[impl AsRef<std::path::Path>]) -> Result<(), WindowError> {
        drag_files(&self.window, &self.input, files)
    }

    /// Run the callback-driven main loop: `handler` gets input events and a `Frame` event each time a frame
    /// is due (draw on `display.canvas()`; the loop presents it). Return `false` to stop. `fps` 0 means as
    /// fast as vsync allows. Windows with a frame callback ([`set_on_frame`](Self::set_on_frame)) are drawn by
    /// the loop too, and their events come to `handler` (check `InputEvent::window`). Windows can be opened and
    /// closed from the handler.
    pub fn run(&mut self, fps: u32, handler: impl FnMut(&mut GpuDisplay, RunEvent) -> bool) -> Result<(), GpuError> {
        let mut el = take_event_loop().map_err(|e| GpuError::Device(e.message))?;
        let res = catch_unwind(AssertUnwindSafe(|| run_loop(self, &mut el, fps, handler)));
        return_event_loop(el);
        match res {
            Ok(r) => r,
            Err(p) => std::panic::resume_unwind(p),
        }
    }

    /// The name of the GPU (or software renderer) in use.
    pub fn adapter_name(&self) -> String {
        self.ctx.adapter_name()
    }

    /// Sets the window's title.
    pub fn set_title(&self, title: &str) {
        self.window.set_title(title);
    }

    /// Return this window's next event if any. When its queue is empty, the window system is pumped once
    /// without blocking, which also fills the queues of every other open window.
    pub fn poll(&mut self) -> Option<InputEvent> {
        let logical = (self.canvas.w, self.canvas.h);
        let e = poll_input(&self.input, logical)?;
        self.after_delivery(&e);
        Some(e)
    }

    /// Send queued drawing to the GPU and present the canvas, scaled to the window. With `BK_VSYNC_FIFO` (the
    /// default) it blocks until the display is ready for a new frame. Inside a `run()` loop this does nothing for a
    /// window the loop presents itself (the one running it, and any with a frame callback).
    pub fn flip(&mut self) -> Result<(), GpuError> {
        if presented_by_loop(self.window.id()) {
            return Ok(());
        }
        self.present_now().map(|_| ())
    }

    /// Have every `run()` loop draw this window too (software windows' loops included): when a frame is due, `f`
    /// is called with the window (draw on its canvas; return `false` to stop the loop) and the loop presents
    /// it, and its events go to the loop's handler. See `Display::set_on_frame`; the same rules apply. With
    /// `BK_VSYNC_FIFO` every present waits for the display, so several such windows at `fps` 0 share the
    /// display's rate between them: give the loop an `fps`, or use `BK_VSYNC_IMMEDIATE` on the extra windows.
    pub fn set_on_frame(
        this: &Rc<RefCell<GpuDisplay>>,
        f: impl FnMut(&mut GpuDisplay) -> bool + 'static,
    ) -> Result<(), GpuError> {
        join_shared(this, Box::new(f)).map_err(|e| GpuError::Device(e.message))
    }

    /// Take away the window's frame callback: `run()` loops leave it alone again (its events queue).
    pub fn clear_on_frame(&self) {
        set_driver(self.window.id(), None);
    }

    /// Does the window have a frame callback (see [`set_on_frame`](Self::set_on_frame))?
    pub fn has_on_frame(&self) -> bool {
        is_joined(self.window.id())
    }

    /// `false`: there was nothing to show the canvas in (see `Shown::present`).
    pub(crate) fn present_now(&mut self) -> Result<bool, GpuError> {
        let size = self.window.inner_size();
        if size.width == 0 || size.height == 0 {
            return Ok(false); // minimised: nothing to show
        }
        if size.width != self.config.width || size.height != self.config.height {
            self.config.width = size.width;
            self.config.height = size.height;
            self.surface.configure(&self.ctx.device, &self.config);
        }
        self.canvas.flush()?;

        // While macOS switches a window into or out of its fullscreen it may show none of what it was given, and waiting
        // for a picture to come free then stops the whole program, the switch included.
        #[cfg(target_os = "macos")]
        if crate::platform::fullscreen::switching(&self.window) {
            return Ok(false);
        }

        let frame = match self.surface.get_current_texture() {
            wgpu::CurrentSurfaceTexture::Success(f) | wgpu::CurrentSurfaceTexture::Suboptimal(f) => f,
            // Nothing to draw into right now; the next flip tries again.
            wgpu::CurrentSurfaceTexture::Timeout | wgpu::CurrentSurfaceTexture::Occluded => return Ok(false),
            wgpu::CurrentSurfaceTexture::Outdated => {
                self.surface.configure(&self.ctx.device, &self.config);
                return Ok(true); // a new size: draw again at once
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
            None => Ok(true),
        }
    }
}

impl Shown for GpuDisplay {
    type Error = GpuError;
    fn window_id(&self) -> WindowId {
        self.window.id()
    }
    fn shown_window(&self) -> &Window {
        &self.window
    }
    fn request_redraw(&self) {
        self.window.request_redraw();
    }
    fn translate(&mut self, ev: &WindowEvent) -> Vec<InputEvent> {
        let logical = (self.canvas.w, self.canvas.h);
        let size = self.window.inner_size();
        let mut inp = self.input.borrow_mut();
        inp.set_scale(self.window.scale_factor());
        inp.translate(ev, (size.width, size.height), logical)
    }
    fn deliver(&mut self, e: &InputEvent) {
        self.input.borrow_mut().deliver(e);
        self.after_delivery(e);
    }
    fn present(&mut self) -> Result<bool, GpuError> {
        self.present_now()
    }
}

/// The vsync mode for a present mode we offer, if it is one.
fn vsync_of(m: wgpu::PresentMode) -> Option<VsyncMode> {
    match m {
        wgpu::PresentMode::Fifo => Some(VsyncMode::Fifo),
        wgpu::PresentMode::Mailbox => Some(VsyncMode::Mailbox),
        wgpu::PresentMode::Immediate => Some(VsyncMode::Immediate),
        _ => None,
    }
}

fn present_mode(vsync: VsyncMode) -> wgpu::PresentMode {
    match vsync {
        VsyncMode::Fifo => wgpu::PresentMode::Fifo,
        VsyncMode::Mailbox => wgpu::PresentMode::Mailbox,
        VsyncMode::Immediate => wgpu::PresentMode::Immediate,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn vsync_numbers_and_present_modes_match() {
        for v in [VsyncMode::Fifo, VsyncMode::Mailbox, VsyncMode::Immediate] {
            assert_eq!(vsync_of(present_mode(v)), Some(v));
        }
        assert_eq!(vsync_of(wgpu::PresentMode::FifoRelaxed), None);
        assert_eq!(vsync_of(wgpu::PresentMode::AutoVsync), None);
    }
}

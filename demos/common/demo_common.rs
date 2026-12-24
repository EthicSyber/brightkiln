//! What the demos with a window share (demo_common.py and demo_common.h are the same for Python and C).
//!
//! The demos have two main loops so you can compare them:
//!
//! - by default the callback loop, `run`: the window system calls the demo, so drawing continues while the operating
//!   system is busy with the window (on macOS, while you hold or drag its edge);
//! - `--poll`, the game-style polling loop: `poll`, draw, `flip`. On macOS this freezes while you hold the window,
//!   because the OS blocks the loop.
//!
//! Other options: `--gpu` opens a GPU window; `--frames N` quits after N frames; `--log-stalls` prints any pause
//! between frames longer than 100 ms, so a freeze shows up as numbers instead of just looking like one; `--fps N` sets
//! the callback loop's frame rate (0 = as fast as the display allows; default 60 for the software window, 0 for the GPU
//! window).
//!
//! `--out FOLDER` opens no window: the demo plays its own script on a fixed step and writes what it drew (PNG files)
//! and what it did (`log.txt`) into the folder. The Rust, C and Python versions write the same files, byte for byte,
//! which is how the tests compare them; [`Golden`] does the writing.
//!
//! A demo works out positions in `f64`, as Python does, and rounds to the library's types only when it calls it.
#![allow(dead_code)] // each demo uses its own part of this file

use brightkiln::camera::Camera2D;
#[cfg(feature = "gpu")]
use brightkiln::gpu::{Canvas, GpuContext, GpuDisplay, GpuImage};
use brightkiln::keys::{BK_K_LALT, BK_K_LCTRL, BK_K_LSHIFT, BK_K_LSUPER};
use brightkiln::particles::{Particle, ParticleShape, ParticleSprite, ParticleStyle};
use brightkiln::tiles::{TileLayer, TileSet};
use brightkiln::*;
use std::path::{Path, PathBuf};
#[cfg(feature = "gpu")]
use std::sync::Arc;
use std::time::Instant;

pub type Result<T> = std::result::Result<T, Box<dyn std::error::Error>>;

/// A colour, opaque.
pub const fn rgb(r: u8, g: u8, b: u8) -> Color {
    Color::new(r, g, b, 255)
}

pub const fn rgba(r: u8, g: u8, b: u8, a: u8) -> Color {
    Color::new(r, g, b, a)
}

pub const fn rect(x: i32, y: i32, w: i32, h: i32) -> Rect {
    Rect { x, y, w, h }
}

/// The nearest whole number, halves up.
pub fn half_up(v: f64) -> i32 {
    (v + 0.5).floor() as i32
}

/// How far (x, y) is from the origin.
pub fn length(x: f64, y: f64) -> f64 {
    (x * x + y * y).sqrt()
}

/// The first `n` characters of a text (labels are cut by characters, as Python's slices are).
pub fn cut(text: &str, n: usize) -> &str {
    text.char_indices().nth(n).map_or(text, |(i, _)| &text[..i])
}

/// `text` in double quotes, with quotes, backslashes and control characters escaped.
pub fn quoted(text: &str) -> String {
    let mut s = String::from("\"");
    for c in text.chars() {
        match c {
            '"' => s.push_str("\\\""),
            '\\' => s.push_str("\\\\"),
            '\n' => s.push_str("\\n"),
            '\r' => s.push_str("\\r"),
            '\t' => s.push_str("\\t"),
            c if (c as u32) < 32 || c as u32 == 127 => s.push_str(&format!("\\x{:02x}", c as u32)),
            c => s.push(c),
        }
    }
    s + "\""
}

// ---- options, frame counts and files

/// The options every demo takes; the rest of the arguments are the demo's own ([`Options::has`], [`Options::value`]).
pub struct Options {
    pub args: Vec<String>,
    pub poll: bool,
    pub gpu: bool,
    pub log_stalls: bool,
    pub frames: Option<u64>,
    pub fps: Option<u32>,
    pub out: Option<PathBuf>,
}

impl Options {
    pub fn read() -> Options {
        let args: Vec<String> = std::env::args().skip(1).collect();
        let mut o = Options { args, poll: false, gpu: false, log_stalls: false, frames: None, fps: None, out: None };
        o.poll = o.has("--poll");
        o.gpu = o.has("--gpu");
        o.log_stalls = o.has("--log-stalls");
        o.frames = o.value("--frames").and_then(|v| v.parse().ok());
        o.fps = o.value("--fps").and_then(|v| v.parse().ok());
        o.out = o.value("--out").map(PathBuf::from);
        o
    }

    pub fn has(&self, name: &str) -> bool {
        self.args.iter().any(|a| a == name)
    }

    /// The argument after `name`.
    pub fn value(&self, name: &str) -> Option<&str> {
        let i = self.args.iter().position(|a| a == name)?;
        self.args.get(i + 1).map(String::as_str)
    }
}

/// Frame counter, live fps, window size, and (optionally) a log of stalls.
pub struct Stats {
    log: bool,
    start: Instant,
    last: Instant,
    fps_t: Instant,
    fps_n: u32,
    pub frames: u64,
    pub resizes: u32,
    pub fps: f64,
    longest: f64,
    pub size: (i32, i32),
}

impl Stats {
    pub fn new(log_stalls: bool, size: (u32, u32)) -> Stats {
        let now = Instant::now();
        Stats {
            log: log_stalls,
            start: now,
            last: now,
            fps_t: now,
            fps_n: 0,
            frames: 0,
            resizes: 0,
            fps: 0.0,
            longest: 0.0,
            size: (size.0 as i32, size.1 as i32),
        }
    }

    /// Call once per frame; gives the (capped) seconds since the previous frame.
    pub fn tick(&mut self) -> f64 {
        let now = Instant::now();
        let gap = (now - self.last).as_secs_f64();
        self.last = now;
        if self.frames > 0 {
            self.longest = self.longest.max(gap);
            if self.log && gap > 0.1 {
                println!("stall: {:.0} ms between frame {} and {}", gap * 1000.0, self.frames, self.frames + 1);
            }
        }
        self.frames += 1;
        self.fps_n += 1;
        let since = (now - self.fps_t).as_secs_f64();
        if since >= 0.25 {
            (self.fps, self.fps_n, self.fps_t) = (f64::from(self.fps_n) / since, 0, now);
        }
        gap.min(0.05)
    }

    /// Seconds since the start.
    pub fn time(&self) -> f64 {
        self.start.elapsed().as_secs_f64()
    }

    pub fn resized(&mut self, w: i32, h: i32) {
        self.size = (w, h);
        self.resizes += 1;
    }

    pub fn label(&self) -> String {
        format!("fps {:.0}   window {}x{}   resizes {}", self.fps, self.size.0, self.size.1, self.resizes)
    }

    pub fn summary(&self) -> String {
        let (n, t, gap) = (self.frames, self.time(), self.longest * 1000.0);
        format!("{n} frames in {t:.2}s, longest gap between frames {gap:.0} ms")
    }
}

/// The files of a run without a window (`--out FOLDER`): pictures, and log.txt's lines.
pub struct Golden {
    folder: PathBuf,
    lines: String,
}

impl Golden {
    pub fn new(folder: &Path) -> Result<Golden> {
        std::fs::create_dir_all(folder)?;
        Ok(Golden { folder: folder.to_path_buf(), lines: String::new() })
    }

    pub fn path(&self, name: &str) -> PathBuf {
        self.folder.join(name)
    }

    /// Writes a surface as `name`.png.
    pub fn shot(&self, name: &str, surface: &Surface) -> Result<()> {
        std::fs::write(self.path(&format!("{name}.png")), brightkiln::imageio::encode_png(surface)?)?;
        Ok(())
    }

    pub fn log(&mut self, line: impl AsRef<str>) {
        self.lines.push_str(line.as_ref());
        self.lines.push('\n');
    }

    /// Writes log.txt.
    pub fn close(self) -> Result<()> {
        std::fs::write(self.path("log.txt"), &self.lines)?;
        Ok(())
    }
}

// ---- drawing on either renderer

/// What a demo draws on: a software surface or a GPU canvas, with the same calls and the same pixels.
pub enum Target<'a> {
    Surface(&'a mut Surface),
    #[cfg(feature = "gpu")]
    Canvas(&'a mut Canvas),
}

/// The same call on either kind of target, whose methods have the same name or two names.
macro_rules! on_target {
    ($t:expr, $s:ident => $a:expr, $c:ident => $b:expr) => {
        match $t {
            Target::Surface($s) => $a,
            #[cfg(feature = "gpu")]
            Target::Canvas($c) => $b,
        }
    };
}
#[allow(unused_imports)] // (only some demos need a call of their own on both)
pub(crate) use on_target;

impl Target<'_> {
    pub fn size(&self) -> (u32, u32) {
        on_target!(self, s => (s.width(), s.height()), c => (c.width(), c.height()))
    }

    pub fn fill(&mut self, c: Color) {
        on_target!(self, s => s.fill(c), v => v.clear(c))
    }

    pub fn rect(&mut self, r: Rect, c: Color) {
        on_target!(self, s => s.rect(r, c), v => v.fill_rect(r, c))
    }

    pub fn rect_outline(&mut self, r: Rect, thickness: i32, c: Color) {
        on_target!(self, s => s.rect_outline(r, thickness, c), v => v.rect_outline(r, thickness, c))
    }

    /// A line `width` pixels thick (1: a one-pixel line).
    pub fn line(&mut self, a: (i32, i32), b: (i32, i32), width: f32, c: Color) {
        if width <= 1.0 {
            on_target!(self, s => s.line(a.0, a.1, b.0, b.1, c), v => v.line(a.0, a.1, b.0, b.1, c))
        } else {
            on_target!(self, s => s.line_thick(a.0, a.1, b.0, b.1, width, c),
                v => v.line_thick(a.0, a.1, b.0, b.1, width, c))
        }
    }

    pub fn circle(&mut self, at: (i32, i32), r: i32, c: Color) {
        on_target!(self, s => s.circle(at.0, at.1, r, c), v => v.fill_circle(at.0, at.1, r, c))
    }

    /// A ring `width` pixels thick inside the radius.
    pub fn ring(&mut self, at: (i32, i32), r: i32, width: i32, c: Color) {
        for k in 0..width.min(r.max(1)) {
            on_target!(self, s => s.circle_outline(at.0, at.1, r - k, c), v => v.circle_outline(at.0, at.1, r - k, c));
        }
    }

    pub fn polygon(&mut self, points: &[(i32, i32)], c: Color) {
        on_target!(self, s => s.polygon(points, c), v => v.fill_polygon(points, c))
    }

    /// The outline of a polygon, a line per side.
    pub fn polygon_outline(&mut self, points: &[(i32, i32)], width: f32, c: Color) {
        for (i, &a) in points.iter().enumerate() {
            self.line(a, points[(i + 1) % points.len()], width, c);
        }
    }

    pub fn text(&mut self, font: &mut Font, text: &str, at: (i32, i32), px: f32, c: Color) {
        on_target!(self, s => font.draw(s, text, at.0, at.1, px, c), v => v.draw_text(font, text, at.0, at.1, px, c))
    }

    pub fn set_clip(&mut self, r: Option<Rect>) {
        on_target!(self, s => s.set_clip(r), v => v.set_clip(r))
    }

    /// Draws a picture made for this kind of target ([`Target::picture`]).
    pub fn blit(&mut self, picture: &Picture, x: f32, y: f32, o: &BlitOptions) {
        match (self, picture) {
            (Target::Surface(s), Picture::Surface(p)) => s.blit_ex(p, x, y, o),
            #[cfg(feature = "gpu")]
            (Target::Canvas(c), Picture::Image(p)) => c.blit_ex(p, x, y, o),
            #[cfg(feature = "gpu")]
            _ => panic!("a picture for the other renderer"),
        }
    }

    /// Tiles for this target: `image` cut into `w` x `h` frames (uploaded to the GPU for a canvas).
    pub fn tile_set(&self, image: &Surface, w: u32, h: u32) -> Result<Tiles> {
        let sheet = SpriteSheet::grid(image.width(), image.height(), w, h).ok_or("no whole frame fits the image")?;
        Ok(match self.picture(image)? {
            Picture::Surface(s) => Tiles::Surface(TileSet::new(s, sheet)),
            #[cfg(feature = "gpu")]
            Picture::Image(i) => Tiles::Image(TileSet::new(i, sheet)),
        })
    }

    /// Draws a tile layer through a camera, with tiles made for this kind of target ([`Target::tile_set`]).
    pub fn tiles(&mut self, layer: &TileLayer, tiles: &Tiles, camera: &Camera2D) {
        match (self, tiles) {
            (Target::Surface(s), Tiles::Surface(t)) => s.draw_tiles(layer, t, camera),
            #[cfg(feature = "gpu")]
            (Target::Canvas(c), Tiles::Image(t)) => c.draw_tiles(layer, t, camera),
            #[cfg(feature = "gpu")]
            _ => panic!("tiles for the other renderer"),
        }
    }

    /// Draws particles as squares or discs through a camera.
    pub fn particles<'p>(
        &mut self,
        particles: impl IntoIterator<Item = &'p Particle>,
        shape: ParticleShape,
        blend: BlendMode,
        camera: &Camera2D,
    ) {
        on_target!(self,
            s => s.draw_particles(particles, &ParticleStyle::solid(shape).with_blend(blend), Some(camera)),
            c => c.draw_particles(particles, &ParticleStyle::solid(shape).with_blend(blend), Some(camera)))
    }

    /// Draws particles as the first `frames` frames of a tile set, each played once over the particle's life.
    pub fn sprite_particles<'p>(
        &mut self,
        particles: impl IntoIterator<Item = &'p Particle>,
        tiles: &Tiles,
        frames: u32,
        camera: &Camera2D,
    ) {
        match (self, tiles) {
            (Target::Surface(s), Tiles::Surface(t)) => {
                let style = ParticleStyle::sprite(ParticleSprite::frames(&t.image, &t.sheet, 0, frames));
                s.draw_particles(particles, &style, Some(camera));
            }
            #[cfg(feature = "gpu")]
            (Target::Canvas(c), Tiles::Image(t)) => {
                let style = ParticleStyle::sprite(ParticleSprite::frames(&t.image, &t.sheet, 0, frames));
                c.draw_particles(particles, &style, Some(camera));
            }
            #[cfg(feature = "gpu")]
            _ => panic!("tiles for the other renderer"),
        }
    }

    /// `surface` as something this target can draw: itself, or uploaded to the GPU (do it once, draw it often).
    pub fn picture(&self, surface: &Surface) -> Result<Picture> {
        Ok(on_target!(self, _s => Picture::Surface(surface.clone()),
            c => Picture::Image(GpuImage::from_surface(c.context(), surface)?)))
    }

    /// An empty target of the same kind to draw on off the screen.
    pub fn offscreen(&self, w: u32, h: u32) -> Result<Offscreen> {
        Ok(on_target!(self, _s => Offscreen::Surface(Surface::new(w, h)),
            c => Offscreen::Canvas(Box::new(Canvas::new(c.context(), w, h)?))))
    }
}

/// Draws a user interface on a target.
pub fn draw_ui(ui: &mut brightkiln::ui::Ui, target: &mut Target) {
    on_target!(target, s => ui.draw(s), c => ui.draw_canvas(c))
}

/// Shows what was drawn off the screen as a registered image of a user interface, of the same size (a GPU canvas stays on
/// the GPU: nothing is read back).
pub fn show_scene(ui: &mut brightkiln::ui::Ui, image: brightkiln::ui::ImageId, scene: &mut Offscreen) -> Result<()> {
    match scene {
        Offscreen::Surface(s) => ui.update_image(image, s)?,
        #[cfg(feature = "gpu")]
        Offscreen::Canvas(c) => ui.set_gpu_image(image, c.to_image()?)?,
    }
    Ok(())
}

/// A picture to draw: a surface, or an image on the GPU.
pub enum Picture {
    Surface(Surface),
    #[cfg(feature = "gpu")]
    Image(GpuImage),
}

/// A tile set to draw with: of a surface, or of an image on the GPU.
pub enum Tiles {
    Surface(TileSet<Surface>),
    #[cfg(feature = "gpu")]
    Image(TileSet<GpuImage>),
}

/// A target off the screen, whose drawing can be drawn elsewhere ([`Offscreen::picture`]).
pub enum Offscreen {
    Surface(Surface),
    #[cfg(feature = "gpu")]
    Canvas(Box<Canvas>),
}

impl Offscreen {
    /// A GPU canvas without a window.
    #[cfg(feature = "gpu")]
    pub fn gpu(context: &Arc<GpuContext>, w: u32, h: u32) -> Result<Offscreen> {
        Ok(Offscreen::Canvas(Box::new(Canvas::new(context, w, h)?)))
    }

    pub fn target(&mut self) -> Target<'_> {
        match self {
            Offscreen::Surface(s) => Target::Surface(s),
            #[cfg(feature = "gpu")]
            Offscreen::Canvas(c) => Target::Canvas(c),
        }
    }

    /// What was drawn, as a picture for the same kind of target.
    pub fn picture(&mut self) -> Result<Picture> {
        Ok(match self {
            Offscreen::Surface(s) => Picture::Surface(s.clone()),
            #[cfg(feature = "gpu")]
            Offscreen::Canvas(c) => Picture::Image(c.to_image()?),
        })
    }

    /// What was drawn, as a surface (read back from the GPU).
    pub fn read(&mut self) -> Result<Surface> {
        Ok(match self {
            Offscreen::Surface(s) => s.clone(),
            #[cfg(feature = "gpu")]
            Offscreen::Canvas(c) => c.read_pixels()?,
        })
    }
}

// ---- a window of either kind and the two loops

/// A window: software, or on the GPU. Their calls have the same names: [`on_win`] makes one on either.
pub enum Win<'a> {
    Software(&'a mut Display),
    #[cfg(feature = "gpu")]
    Gpu(&'a mut GpuDisplay),
}

/// The same call on either kind of window: `on_win!(win, w => w.set_title("a"))`.
macro_rules! on_win {
    ($win:expr, $w:ident => $e:expr) => {
        match $win {
            Win::Software($w) => $e,
            #[cfg(feature = "gpu")]
            Win::Gpu($w) => $e,
        }
    };
}
#[allow(unused_imports)] // (only some demos ask their window for anything)
pub(crate) use on_win;

impl Win<'_> {
    pub fn target(&mut self) -> Target<'_> {
        match self {
            Win::Software(d) => Target::Surface(d.surface()),
            #[cfg(feature = "gpu")]
            Win::Gpu(d) => Target::Canvas(d.canvas()),
        }
    }

    pub fn set_cursor(&self, shape: CursorShape) {
        on_win!(self, w => w.set_cursor(shape))
    }

    pub fn scale(&self) -> f64 {
        on_win!(self, w => w.scale_factor())
    }
}

/// An event as a window gives it, for the runs without one: `kind` (`BK_EV_*`) and its whole numbers.
pub fn event(kind: u32, a: i32, b: i32, c: i32, d: i32) -> InputEvent {
    InputEvent { kind, a, b, c, d, ..InputEvent::default() }
}

/// A text event as a window gives it: `BK_EV_TEXTINPUT`'s characters, a key's text or a drop's path.
pub fn with_text(mut e: InputEvent, text: &str) -> InputEvent {
    let n = text.len().min(e.text.len() - 1);
    e.text[..n].copy_from_slice(&text.as_bytes()[..n]);
    e
}

/// A dropped or hovered file's whole path: its window's while it keeps it, else the event's (cut to fit).
pub fn drop_path(e: &InputEvent, win: Option<&Win>) -> String {
    let kept = win.and_then(|win| on_win!(win, w => w.drop_path(e.c as u32)));
    kept.map_or_else(|| e.text_str().to_string(), |p| p.display().to_string())
}

/// A key's readable name (`left shift`).
pub fn key_name(code: i32) -> String {
    let known = brightkiln::KEYS.iter().find(|k| k.code == code);
    known.map_or_else(|| format!("unknown key ({code})"), |k| k.name.to_string())
}

/// A demo in a window: what to do with an event and with a frame. Either gives false to stop.
pub trait Demo {
    /// Once the window is open, before the loop.
    fn opened(&mut self, _win: &mut Win) -> Result<()> {
        Ok(())
    }
    fn event(&mut self, e: &InputEvent, win: &mut Win) -> bool;
    /// Moves on and draws on `win.target()`.
    fn frame(&mut self, win: &mut Win) -> bool;
    /// After a polled frame was shown; the callback loop shows windows of its own (`set_on_frame`).
    fn flipped(&mut self) -> bool {
        true
    }
    /// After the loop, before the window closes.
    fn finished(&mut self) {}
}

/// Opens a window (`--gpu`: on the GPU) and runs the demo in it with the loop asked for.
pub fn run(o: &Options, title: &str, options: &WindowOptions, demo: &mut impl Demo) -> Result<()> {
    println!("loop: {}", if o.poll { "polling" } else { "callbacks (run)" });
    if o.gpu {
        run_gpu(o, title, options, demo)?;
    } else {
        let mut d = Display::open_with(options, title)?;
        demo.opened(&mut Win::Software(&mut d))?;
        if o.poll {
            let mut next = Instant::now();
            let mut running = true;
            while running {
                while let Some(e) = d.poll() {
                    running = demo.event(&e, &mut Win::Software(&mut d)) && running;
                }
                running = demo.frame(&mut Win::Software(&mut d)) && running;
                d.flip()?;
                running = demo.flipped() && running;
                next = pace(next);
            }
        } else {
            d.run(o.fps.unwrap_or(60), |d, step| match step {
                RunEvent::Input(e) => demo.event(&e, &mut Win::Software(d)),
                RunEvent::Frame => demo.frame(&mut Win::Software(d)),
            })?;
        }
        println!("main loop finished");
        demo.finished();
    }
    println!("window closed");
    Ok(())
}

#[cfg(feature = "gpu")]
fn run_gpu(o: &Options, title: &str, options: &WindowOptions, demo: &mut impl Demo) -> Result<()> {
    let mut d = GpuDisplay::open_with(options, title)?;
    println!("adapter: {}", d.adapter_name());
    demo.opened(&mut Win::Gpu(&mut d))?;
    if o.poll {
        let mut running = true;
        while running {
            while let Some(e) = d.poll() {
                running = demo.event(&e, &mut Win::Gpu(&mut d)) && running;
            }
            running = demo.frame(&mut Win::Gpu(&mut d)) && running;
            d.flip()?;
            running = demo.flipped() && running;
        }
    } else {
        d.run(o.fps.unwrap_or(0), |d, step| match step {
            RunEvent::Input(e) => demo.event(&e, &mut Win::Gpu(d)),
            RunEvent::Frame => demo.frame(&mut Win::Gpu(d)),
        })?;
    }
    println!("main loop finished");
    demo.finished();
    Ok(())
}

#[cfg(not(feature = "gpu"))]
fn run_gpu(_: &Options, _: &str, _: &WindowOptions, _: &mut impl Demo) -> Result<()> {
    Err("this build has no GPU support: build with --features gpu".into())
}

/// Waits until `next`, a sixtieth of a second after the frame before; gives the time of the frame after.
fn pace(next: Instant) -> Instant {
    let now = Instant::now();
    if next > now {
        std::thread::sleep(next - now);
    }
    next.max(now) + std::time::Duration::from_micros(16_667)
}

/// What a demo's `main` ends with: a message and exit code 1 for an error.
pub fn finish(r: Result<()>) {
    if let Err(e) = r {
        eprintln!("{e}");
        std::process::exit(1);
    }
}

// ---- playing a script: the input of a run without a window, one file for the three languages

/// What a game says: printed, shown on the screen (the last few lines) and written into a script's log.
#[derive(Default)]
pub struct Lines {
    pub last: Vec<String>,
    pub said: Vec<String>,
}

impl Lines {
    /// Says a line; the last `keep` stay in `last`.
    pub fn say(&mut self, line: impl Into<String>, keep: usize) {
        let line = line.into();
        println!("{line}");
        self.last.push(line.clone());
        let extra = self.last.len().saturating_sub(keep);
        self.last.drain(..extra);
        self.said.push(line);
    }
}

/// A game that a window ([`run_game`]) or a script ([`play`]) can play.
pub trait Game {
    /// A window's event. Gives false to stop.
    fn handle(&mut self, e: &InputEvent) -> bool;
    /// Moves on by `dt` seconds.
    fn step(&mut self, dt: f64);
    fn draw(&mut self, target: &mut Target);
    /// Whether to go on.
    fn running(&self) -> bool;
    /// Once a window is open, before the first event: its surface's size and its scale factor.
    fn opened(&mut self, _target: &mut Target, _scale: f64) -> Result<()> {
        Ok(())
    }
    /// The cursor to show, if the game picks it.
    fn cursor(&self) -> Option<CursorShape> {
        None
    }
    /// Whether a script draws every frame, as a window does: for a game that drawing moves on (the UI's immediate style
    /// answers for a click until the next draw).
    fn draw_every_frame(&self) -> bool {
        false
    }
    /// A line of text about where the game is.
    fn state(&mut self) -> String;
    /// The lines the game said since they were last taken, which go into the log.
    fn said(&mut self) -> Vec<String>;
    /// A word of the game's own.
    fn word(&mut self, word: &str, _rest: &str) -> Result<()> {
        Err(format!("the script has a word this demo does not know: {word}").into())
    }
}

struct GameApp<'a, G> {
    game: &'a mut G,
    stats: Stats,
    frames: Option<u64>,
}

impl<G: Game> Demo for GameApp<'_, G> {
    fn opened(&mut self, win: &mut Win) -> Result<()> {
        let scale = win.scale();
        self.game.opened(&mut win.target(), scale)
    }

    fn event(&mut self, e: &InputEvent, _: &mut Win) -> bool {
        self.game.handle(e)
    }

    fn frame(&mut self, win: &mut Win) -> bool {
        self.game.step(self.stats.tick());
        self.game.said(); // (printed already)
        if let Some(shape) = self.game.cursor() {
            win.set_cursor(shape);
        }
        self.game.draw(&mut win.target());
        self.game.running() && self.frames.is_none_or(|n| self.stats.frames < n)
    }
}

/// Runs a game in a window; gives its frame counter, whose summary the demo prints last.
pub fn run_game(o: &Options, title: &str, options: &WindowOptions, game: &mut impl Game) -> Result<Stats> {
    let stats = Stats::new(o.log_stalls, (options.width, options.height));
    let mut app = GameApp { game, stats, frames: o.frames };
    run(o, title, options, &mut app)?;
    Ok(app.stats)
}

/// Plays a script (a text file's lines) on a game and writes what comes of it. The words every script may use:
///
/// - `frames N`: N steps of 1/60 s
/// - `tap KEY`, `down KEY`, `up KEY`: a key by its name (`left shift`); tap is down, a frame, up, a frame, and may hold
///   modifiers (`tap ctrl+s`)
/// - `type TEXT`: the text typed
/// - `move X Y`, `press B X Y`, `release B X Y`, `click B X Y`: the pointer and its buttons (1 left, 2 middle, 3 right);
///   click is press, a frame, release, a frame
/// - `wheel DX DY X Y`: the wheel turned with the pointer at X, Y
/// - `resize W H SCALE`: the window's new size in pixels and its scale factor
/// - `shot NAME`: a picture of the game
/// - `state`: the game's state, into the log
pub fn play(golden: &mut Golden, script: &str, game: &mut impl Game, (w, h): (u32, u32)) -> Result<()> {
    let mut surface = Surface::new(w, h);
    let mut held = 0;
    for line in script.lines() {
        let (word, rest) = line.split_once(' ').unwrap_or((line, ""));
        if word.is_empty() || word.starts_with('#') {
            continue;
        }
        let bad = || format!("in the script: {line}");
        let n: Vec<f64> = rest.split(' ').filter_map(|v| v.parse().ok()).collect();
        let int = |i: usize| n.get(i).map(|v| *v as i32).ok_or_else(bad);
        let mut sent = |e: InputEvent| {
            game.handle(&e);
        };
        match word {
            "frames" => frames(golden, game, int(0)?, &mut surface),
            "tap" => {
                let mut parts: Vec<&str> = rest.split('+').collect();
                let key = key_code(parts.pop().unwrap_or_default()).ok_or_else(bad)?;
                let mut mods = Vec::new();
                for part in parts {
                    let (bit, code) = mod_key(part).ok_or_else(bad)?;
                    held |= bit;
                    mods.push((bit, code));
                    sent(key_event(BK_EV_KEYDOWN, code, held));
                }
                sent(key_event(BK_EV_KEYDOWN, key, held));
                frames(golden, game, 1, &mut surface);
                game.handle(&key_event(BK_EV_KEYUP, key, held));
                for (bit, code) in mods.into_iter().rev() {
                    held &= !bit;
                    game.handle(&key_event(BK_EV_KEYUP, code, held));
                }
                frames(golden, game, 1, &mut surface);
            }
            "down" => sent(key_event(BK_EV_KEYDOWN, key_code(rest).ok_or_else(bad)?, held)),
            "up" => sent(key_event(BK_EV_KEYUP, key_code(rest).ok_or_else(bad)?, held)),
            "type" => sent(with_text(event(BK_EV_TEXTINPUT, 0, 0, 0, 0), rest)),
            "move" => sent(event(BK_EV_MOUSEMOTION, int(0)?, int(1)?, 0, 0)),
            "press" => sent(event(BK_EV_MOUSEDOWN, int(0)?, int(1)?, int(2)?, 0)),
            "release" => sent(event(BK_EV_MOUSEUP, int(0)?, int(1)?, int(2)?, 0)),
            "click" => {
                sent(event(BK_EV_MOUSEDOWN, int(0)?, int(1)?, int(2)?, 0));
                frames(golden, game, 1, &mut surface);
                game.handle(&event(BK_EV_MOUSEUP, int(0)?, int(1)?, int(2)?, 0));
                frames(golden, game, 1, &mut surface);
            }
            "wheel" => {
                let (fx, fy) = (*n.first().ok_or_else(bad)? as f32, *n.get(1).ok_or_else(bad)? as f32);
                sent(InputEvent { fx, fy, ..event(BK_EV_MOUSEWHEEL, int(2)?, int(3)?, 0, 0) });
            }
            "resize" => {
                let (w, h, scale) = (int(0)?, int(1)?, *n.get(2).ok_or_else(bad)?);
                surface = Surface::new(w as u32, h as u32);
                let logical = (half_up(f64::from(w) / scale), half_up(f64::from(h) / scale));
                sent(InputEvent { fx: scale as f32, ..event(BK_EV_RESIZED, w, h, logical.0, logical.1) });
            }
            "shot" => {
                game.draw(&mut Target::Surface(&mut surface));
                golden.shot(rest, &surface)?;
            }
            "state" => golden.log(game.state()),
            _ => game.word(word, rest)?,
        }
        take(golden, game);
    }
    Ok(())
}

fn take(golden: &mut Golden, game: &mut impl Game) {
    for line in game.said() {
        golden.log(line);
    }
}

fn frames(golden: &mut Golden, game: &mut impl Game, n: i32, surface: &mut Surface) {
    take(golden, game);
    for _ in 0..n {
        game.step(1.0 / 60.0);
        if game.draw_every_frame() {
            game.draw(&mut Target::Surface(surface));
        }
        take(golden, game);
    }
}

fn key_event(kind: u32, code: i32, mods: u32) -> InputEvent {
    InputEvent { mods, ..event(kind, code, 0, 0, 0) }
}

/// A key's code by its readable name.
pub fn key_code(name: &str) -> Option<i32> {
    brightkiln::KEYS.iter().find(|k| k.name == name).map(|k| k.code)
}

/// A modifier's bit and its key.
fn mod_key(name: &str) -> Option<(u32, i32)> {
    Some(match name {
        "shift" => (BK_MOD_SHIFT, BK_K_LSHIFT),
        "ctrl" => (BK_MOD_CTRL, BK_K_LCTRL),
        "alt" => (BK_MOD_ALT, BK_K_LALT),
        "super" => (BK_MOD_SUPER, BK_K_LSUPER),
        _ => return None,
    })
}

/// The path of a file beside a demo: `beside("tiles", "tilemap_level.txt")`.
pub fn beside(area: &str, name: &str) -> PathBuf {
    Path::new(env!("CARGO_MANIFEST_DIR")).join("demos").join(area).join(name)
}

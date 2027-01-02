![brightkiln: Game & Media Crafting Engine](assets/banner/brightkiln-banner.png)

[![CI](https://github.com/EthicSyber/brightkiln/actions/workflows/ci.yml/badge.svg?branch=main)](https://github.com/EthicSyber/brightkiln/actions/workflows/ci.yml)
[![PyPI](https://img.shields.io/pypi/v/brightkiln?label=PyPI)](https://pypi.org/project/brightkiln/)
[![Website](https://img.shields.io/badge/website-docs_and_tutorials-e8590c)](https://ethicsyber.github.io/brightkiln/)

brightkiln is meant to be a kiln: one library for 2D and 3D games of every scale, the tools to make them (scene
editors, a modeling and animation app, image and video editors) and media processing (images, video, audio, data),
grown one core piece at a time. The core is written in Rust, in-house, and everything it does is reachable from
**Rust**, from **C** (a stable C ABI, so other languages can bind it) and from **Python**.

What is in today:

- **Drawing**: a software-rendered `Surface` with shapes, images (PNG, JPEG), TrueType text with a built-in font
  made in-house, sprites (sprite-sheet frames, scaled, rotated, flipped, tinted, faded or added) and clip
  rectangles; an optional GPU renderer that draws the same pixels.
- **Windows and input**: several windows at once, windowed, borderless, maximized or exclusive fullscreen,
  sharp on high-DPI screens; keyboard, mouse, text, focus, cursor shapes and dropped files; a polling loop or a
  callback loop that keeps drawing while a window is dragged; timers; gamepads with rumble; input actions that
  players can rebind.
- **2D game systems**: collision and rigid-body physics, a camera, tile maps, particles.
- **Text**: brightkiln's own text engine: its own TrueType and OpenType reader and rasterizer, rich text styled as
  CSS styles it, fonts matched and synthesized as CSS matches them, kerning, wrapping by Unicode's line breaking,
  alignment, decorations, hit testing for carets and selections, the same pixels on the software and GPU renderers;
  Unicode 17.0's grapheme clusters, words, line breaks and terminal cell widths; bk_sans, a built-in font for Latin,
  Greek and Cyrillic.
- **UI**: brightkiln's own GUI toolkit, for game menus and HUDs as well as docked tool panels with lists, trees,
  tables, plain and rich text editing with links and find and replace, inspectors, menus and shortcuts.
- **Entities**: an ECS with systems, events, a transform hierarchy, prefabs, and syncs to physics, particles and
  the camera.
- **Data**: JSON, XML, CSV and a binary form in one value tree, streamed or mapped to your own types.
- **Web documents**: HTML read into the same tree as browsers read it, and written; CSS selectors, CSS as data, the web's text
  encodings, URLs and international host names, all checked with the standards' own test suites. Pages and whole sites made from
  code, templates and Markdown, with every link followed, pictures and icons; a sanitizer; and what a page's styles come to.
- **Numbers and charts**: brightkiln's own numerical library, with the same bits on every system: arrays, linear algebra, Fourier
  transforms, random numbers, statistics, roots and integrals, curves and NumPy's files; sparse matrices, exact slopes, fitting,
  differential equations, triangles and shapes, and signals; and charts as SVG, as PNG, on either renderer or in a UI.
- **Images**: rasters in any pixel format with their metadata; PNG and APNG, JPEG, WebP, TIFF, GIF, BMP, QOI and
  PNM read and written; filters, resampling, colour adjustments, compositing, animations, pipelines and batch runs
  over folders.
- **Image editor**: an app in its own window (a dock of panels, documents in tabs, layers, history, selections,
  painting, filters with live previews, rulers and guides, colour management, open and save dialogs with
  thumbnails), over a library of layered documents usable without any window; `.bkimage`, OpenRaster and PSD files;
  scripted with no window for demos and tests.
- **Sound**: decoding WAV, AIFF, CAF, FLAC, Ogg Vorbis and MP3, synthesis, a mixer with buses and effects,
  streaming, a soundboard, and output on macOS, Linux and Windows.
- **Platform services**: the system's time zones, folders watched for changes, monitors' colour profiles, and files
  dragged out of a window to other programs.

A terminal, 3D, animation, modeling, video and more come next: see the [roadmap](ROADMAP.md).

## Quick start

For Python, on macOS (11 or later), Windows (x86_64) and Linux (x86_64 and aarch64, glibc 2.28 or later), with Python 3.9
or later:

```sh
pip install brightkiln
```

Nothing needs building, and the GPU renderer is in it. On Linux a window needs the X11 libraries most desktops have; if one
is missing, the error names the package to install. For the demos, and for Rust and C, build the library in a clone of the
repository:

```sh
cargo build --release                      # X11 window support on Linux by default
cargo build --release --features gpu       # with the GPU renderer and GPU windows (the demos' --gpu)
cargo build --release --features wayland   # Wayland too; needs rustc >= 1.79
python3 demos/windows/bounce.py             # a bouncing ball (arrows, click, Esc)
python3 demos/ecs/ecs_demo.py               # an arena game built on the ECS
python3 demos/ui/ui_demo.py                 # the UI toolkit: a settings panel beside a game in a viewport
python3 demos/editor/image_editor.py        # the image editor app (files to open after it)
```

Python loads the library from `target/release`. The demos are small whole programs, a folder for each area, with their
Rust, C and Python versions side by side; [demos/README.md](demos/README.md) lists them all and says how to run each
language's. Most take `--poll` (the polling loop instead of the callback loop) and `--gpu` (a GPU window; build with
`--features gpu`).

Linux build deps: `libx11-dev libx11-xcb-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev`

There is a tutorial for each language, with the same chapters: [Python](docs/tutorial.md), [Rust](docs/tutorial-rust.md)
and [C](docs/tutorial-c.md). From Rust, a first program (draw with the built-in font and save a PNG):

```rust,no_run
use brightkiln::{imageio, Color, Font, Rect, Surface};

let mut screen = Surface::new(160, 40);
screen.fill(Color::new(20, 24, 32, 255));
screen.rect(Rect { x: 4, y: 4, w: 8, h: 32 }, Color::new(255, 140, 40, 255));
let mut font = Font::builtin();
font.draw(&mut screen, "hello, kiln", 20, 10, 16.0, Color::new(240, 240, 240, 255));
std::fs::write("hello.png", imageio::encode_png(&screen).unwrap()).unwrap();
```

From Python:

```python window
import brightkiln as bk

screen = bk.display.set_mode((640, 480), "demo")
font = bk.Font.builtin()
bk.draw.circle(screen, (240, 170, 60), (320, 240), 40, 3)
bk.draw.polygon(screen, (80, 200, 140), [(10, 10), (120, 20), (60, 90)])
font.draw(screen, "hello", (20, 400), 32)
sprite = bk.Surface((64, 32))
sprite.fill((200, 80, 40))                                  # or bk.image.load("player.png")
screen.blit(sprite, (100, 100))
screen.blit(sprite, (300.5, 200), pivot="center", angle=30, scale=2, flip=(True, False), alpha=200)
sheet = bk.SpriteSheet(sprite, (32, 32)); walk = bk.Animation(sheet, 0.125)   # frames and timing
screen.blit(sprite, (100, 300), sheet[walk.update(1 / 60)])
bk.display.flip()
bk.display.quit()
```

## Main loop: polling or callbacks

Two styles, same windows. **Polling** is game-style polling: `events()`, draw, `flip()`. **Callbacks** hand the loop to
the window system so it can keep drawing when the OS is busy with the window itself:

```python no-run
def on_frame(canvas):                 # called whenever a frame is due; the loop presents it
    canvas.clear((16, 18, 28))
    bk.draw.circle(canvas, (240, 170, 60), (400, 300), 40)

def on_event(e):                      # optional; return False to stop (default: stop when the window closes)
    return e.type != bk.KEYDOWN or e.key != bk.K_ESCAPE

win.run(on_frame, on_event, fps=0)     # gpu.Window: fps=0 follows vsync.  bk.display.run(...): default 60
```

The demos show both styles side by side: `python3 demos/windows/bounce.py` and `python3 demos/windows/bounce_gpu.py` use
the callback loop; add `--poll` for the polling loop, `--fps N` to set the callback loop's frame rate, and
`--log-stalls` to print any pause between frames longer than 100 ms (on macOS, hold the window by its edge or title bar
and watch: the callback loop keeps going, the polling loop stalls).

An exception in a callback stops the loop and is re-raised from `run()`. `win.set_size((w, h))` asks for a resize. From
C: `bk_gpu_window_run` / `bk_display_run` take function pointers and a user-data pointer (`tests/c/run_smoke.c`).

## Windows and displays

A window's surface (or GPU canvas) can follow the window's size at the screen's real pixel density, so it stays sharp on
high-DPI screens and a UI reflows instead of stretching (`follow=True`; resize events carry the surface size and the
scale). Windows can be windowed, borderless fullscreen, maximized or exclusive fullscreen at a video mode picked from a
monitor's list, with size limits and, for GPU windows, vsync control; a mode change asked for while another is still
under way is held, and the window ends in the mode asked for last. Several windows can be open at once (tool windows, a
second view), polled one by one or all driven by one `run()` loop, each with its own events (told apart by
`event.window`). Each window also has its own cursor shape, and files dragged onto a window arrive as `DROPHOVER`,
`DROPFILE` and `DROPCANCEL` events with full paths. The same from Rust (`Display`, `GpuDisplay`, `WindowOptions`) and C
(`bk_display_*`, `bk_gpu_window_*`, `BkWindowOptions`). Try `python3 demos/windows/window_demo.py` (`--tour` steps
through everything by itself). See the [tutorial](docs/tutorial.md#5-opening-a-window), the [Python
reference](docs/reference.md#display) and the [C API](docs/c-api.md#more-than-one-window).

## GPU

Build the library with GPU support (`cargo build --release --features gpu`), then the same `bk.draw` calls work on a
GPU `Canvas`, with the same pixels as the software `Surface`:

```python no-run
import brightkiln as bk

win = bk.gpu.Window((800, 600), "demo")      # on the main thread; more can be open beside it
sprite = win.image(bk.image.load("player.png"))
font = bk.Font.builtin()
running = True
while running:
    for e in win.events():
        running = running and e.type != bk.QUIT
    win.canvas.clear((16, 18, 28))
    bk.draw.circle(win.canvas, (240, 170, 60), (400, 300), 40)
    win.canvas.blit(sprite, (100, 100))
    font.draw(win.canvas, "score: 42", (10, 10), 24, (255, 255, 255))   # text works on a Surface or a Canvas
    win.flip()
```

Without a window, render to a file:

```python gpu
import brightkiln as bk

canvas = bk.gpu.Canvas((256, 256))
bk.draw.polygon(canvas, (80, 200, 140), [(10, 10), (240, 40), (120, 230)])
bk.image.save(canvas.read(), "out.png")
```

`bk.gpu.is_available()` tells you whether a GPU (or software fallback) can be opened. Images and canvases belong to one
GPU context and cannot be mixed across contexts (that raises `BrightkilnError`); GPU windows share one context unless
you give them their own. From Rust, `GpuDisplay` shows a GPU `Canvas` in a window, scaled with the same integer mapping
as the software window (`cargo run --release --features gpu --example bounce_gpu`); Metal, Vulkan and DirectX 12 are
supported. From C, see `include/brightkiln.h` (`bk_gpu_*`, guarded by `BK_GPU`) and `tests/c/gpu_smoke.c`. See the
[tutorial](docs/tutorial.md#10-using-the-gpu).

## Sound and music

Audio (the `audio` feature, on by default) can be used from Rust, C and Python: every decoder is written in this crate,
with no audio libraries underneath. A mixer (voices with volume, pan, pitch and looping, buses, a limiter, and effects on
voices and buses: filters, delay, reverb, compressor, distortion, chorus and flanger) and a soundboard (pads, choke groups,
saved layouts) render to buffers, and `AudioOutput` plays a mixer through the sound card (on macOS, Linux and
Windows). Long files can be streamed: played while they are read, never decoded whole into memory.

Open the output once, load your sounds at the start, and play them when things happen:

```python no-run
from brightkiln import audio

speakers = audio.AudioOutput.default()      # audio.AudioOutput.silent() where there is no sound card
beep = speakers.mixer.load(audio.tone(880, 0.1))                 # or audio.load("jump.wav")
speakers.mixer.play(beep, volume=0.5, pan=-0.3)
music = speakers.mixer.play_stream(audio.AudioStream("music.ogg"), volume=0.6, loops=0)   # loops until stopped
```

In Rust:

```rust
use brightkiln::audio::decode::decode_file;

let sound = decode_file("tests/assets/audio/tone.flac").unwrap(); // the contents decide the format, not the name
println!("{} Hz, {} channel(s), {:.2} s", sound.sample_rate(), sound.channels(), sound.duration_secs());
```

The tutorial's [Sound and music](docs/tutorial.md#21-sound-and-music) chapter walks through playing sounds and
music, buses, effects and the soundboard, and `python3 demos/audio/audio_demo.py` puts them in a small game. See
[the audio guide](docs/audio.md) for the formats, what is and is not supported, and how it is checked.

## Gamepads

Gamepads use game-style polling: call `update()` once a frame, then ask what is held, or look at
the events it returned. No window is needed. Every pad is shown in one standard layout (buttons named by position, sticks
-1 to 1 with *y* down, triggers 0 to 1), with radial deadzones, player slots and rumble; the raw controls stay
readable. Virtual pads, played by the program, behave exactly like real ones, for tests, replays and bots.

```python no-run
from brightkiln import gamepad

pads = gamepad.Gamepads()
while playing:
    pads.update()
    for pad in pads.pads():
        if pads.button_down(pad, "south"):
            jump(pad)
        x, y = pads.stick(pad, "left")
```

The same from Rust (`brightkiln::gamepad::Gamepads`) and C (`bk_gamepads_*`). The system's pads are read through IOKit
HID on macOS (the Xbox Wireless Controller over Bluetooth is known; DualShock 4, DualSense and Switch Pro have tables of
their own), evdev on Linux and XInput on Windows, with no extra libraries; pads the library does not know get a guessed
layout, and any pad's mapping can be fixed with a mapping text of your own. Rumble works on all three (on macOS, the
Xbox Wireless Controller). Try `python3 demos/input/gamepad_demo.py` (add `--virtual` to see it without a pad). See the
[Python reference](docs/reference.md#gamepad) and the [C API](docs/c-api.md#gamepads).

## Input actions

Games can read named actions instead of raw input: buttons (down, pressed, released) and axes (-1 to 1), each bound to
any keys, mouse buttons and pad controls, rebindable while the game runs and saved as text.

```python no-run
from brightkiln import actions

controls = actions.Actions("""
    button jump = key space, pad south
    axis move_x = keys a d, pad left_x
""")
# each frame: controls.handle(event) for every event, controls.update(), then
if controls.pressed("jump"):
    jump()
x = controls.value("move_x")
```

The same from Rust (`brightkiln::actions::Actions`) and C (`bk_actions_*`). Controls screens get `listen` (the next
input the player presses), `conflicts`, labels as the player's pad prints them ("A", "Cross") and `save` / `load`.
Shortcuts are chords (`key ctrl+s`, which a plain `key s` does not also fire on), and for local multiplayer each
player's set can be limited to their own pad (`controls.pad = pad_id`). Try `python3 demos/input/actions_demo.py`, a
game with a controls screen. See the [tutorial](docs/tutorial.md#12-input-actions), the [Python
reference](docs/reference.md#actions) and the [C API](docs/c-api.md#input-actions).

## Collision and physics

`brightkiln.collide` answers the questions a 2D game asks of its shapes: do these overlap and how (rectangles,
circles, convex polygons and segments, with contact normals, depths and points), what does this ray meet first, and
where does a moving shape first touch something. A `SpatialGrid` keeps many shapes and answers queries, swept casts
and **move-and-slide** for characters (sliding along walls and up slopes, with floor, wall and ceiling hits);
collision layers and masks decide who meets whom. A `World` adds rigid bodies (static, kinematic and dynamic, without
rotation) with gravity, bounce, friction, impulses, sensors and contact events, stepped at a fixed rate. Everything is
deterministic: the same steps give the same results, bit for bit, on the same machine.

```python
from brightkiln import collide

world = collide.World(64)                              # gravity (0, 980): down the screen
world.add(collide.Rect(0, 400, 640, 40), "static")     # the floor
ball = world.add(collide.Circle((300, 100), 15), restitution=0.7)
for frame in range(300):                               # five seconds at 60 steps a second
    world.step(1 / 60)
assert abs(ball.position[1] - 385) < 0.5               # bounced, then came to rest on the floor
hit = world.raycast((0, 300), (640, 300))              # a ray across the room
world.close()
```

The same from Rust (`brightkiln::collide`) and C (`bk_collide_*`, `bk_physics_*`). Try `python3
demos/collision/collide_demo.py` (a platformer and a top-down room, with a debug view). See the
[tutorial](docs/tutorial.md#13-collision), the [Python reference](docs/reference.md#collide) and the [C
API](docs/c-api.md#collision).

## Camera and tile maps

A `Camera` decides which part of the world shows in which part of the screen: it scrolls, zooms (about the mouse if
you like), stays inside the level, follows the player with a dead zone and a follow speed, and shakes. A `TileLayer`
is a grid of tile ids, mirrored and turned by flag bits, saved as text and drawn through a camera on either renderer
with no seams. A `TileCollider` keeps a layer's solid cells as merged rectangles in a collision grid or world,
redoing only the chunks you change (crumbling blocks, doors), and `Camera.parallax` gives backdrops that scroll slower
than the level.

```python no-run
import brightkiln as bk
from brightkiln import camera, tiles

level = tiles.TileLayer.load("level.txt")
tileset = tiles.TileSet(bk.image.load("tiles.png"), (16, 16))
cam = camera.Camera((0, 0, 640, 360))
cam.bounds = level.world_bounds
cam.dead_zone = (96, 64)
# each step: cam.follow(player_pos), cam.update(dt); each frame:
screen.draw_tiles(level, tileset, cam)
```

The same from Rust (`Camera2D`, `brightkiln::tiles`, `TileCollider`) and C (`bk_camera_*`, `bk_tile_layer_*`,
`bk_tile_collider_*`). Try
`python3 demos/tiles/tilemap_demo.py`. See the [tutorial](docs/tutorial.md#14-camera-and-tilemaps), the
[Python reference](docs/reference.md#camera) and the [C API](docs/c-api.md#camera).

## Particles

Emitters make sparks, smoke, dust, rain and snow: a spawn shape, a rate or a burst, ranges for speed, life, size and
spin, gravity and drag, and colours over a life; a particle set holds many and plays one-shot effects that clean up
after themselves. Particles draw as squares, discs or animated sprite-sheet frames, see-through or additive, through
a camera, on both renderers, and the same seed replays them bit for bit. Effects save to and load from small preset
text files (`EmitterConfig.save`, `EmitterConfig.load`), and particles can die on or bounce off a collision grid, tile
colliders and physics worlds included, with swept moves so fast sparks never pass through walls.

```python no-run
from brightkiln import particles

sparks = particles.EmitterConfig(rate=0, burst=40, duration=0.05, spread=360, speed=(40, 120), life=(0.3, 0.7),
                                 colors=[(255, 230, 120), (255, 60, 0, 0)])
effects = particles.ParticleSet(seed=1)
effects.spawn(sparks, (320, 200))         # removed by itself when done
# each step: effects.update(1 / 60); each frame:
screen.draw_particles(effects, particles.Style(shape="disc", blend="add"), cam)
```

The same from Rust (`brightkiln::particles`, `brightkiln::rng`) and C (`bk_emitter_*`, `bk_particle_set_*`,
`bk_rng_*`). Try `python3 demos/particles/particles_demo.py`. See the [tutorial](docs/tutorial.md#15-particles), the
[Python reference](docs/reference.md#particles) and the [C API](docs/c-api.md#particles).

## Text

The text engine lays out rich text: a root style and nested spans, each style one field per CSS property
(`font-family`, `font-size`, `font-weight`, `font-style`, `font-stretch`, `color`, `line-height`,
`letter-spacing`, `text-decoration`), written as CSS declarations wherever they are text. A font set holds bk_sans
and any TrueType or OpenType fonts you add, matched per grapheme cluster with fallback, and synthesizes bold and
oblique where a family lacks them. Layouts wrap where Unicode allows, align (start, end, centre, justify), kern,
place decorations from the fonts' own metrics, and answer hit tests by grapheme cluster (the nearest caret to a
point, carets with affinity at wrap points, selection rectangles). They draw onto a `Surface` or a GPU `Canvas`, or
give their glyphs' bitmaps to a renderer of your own. The UI's labels and text fields and the image editor's text
layers are laid out by the same engine.

```python
from brightkiln import image, text
import brightkiln as bk

fonts = text.FontSet()                                   # bk_sans; fonts.add("MyFont.ttf") for more
rich = text.RichText("Hello, bold world", "font-size: 20px; color: #203040")
rich.push_span(7, 11, text.Style(font_weight="bold", text_decoration="underline wavy"))
layout = fonts.layout(rich, width=110, align="center")
print([(line.start, line.end) for line in layout.lines()])   # [(0, 12), (12, 17)]
print(layout.offset_at(1000, 5))                             # the caret past the first line's end
s = bk.Surface((120, 60))
s.fill((255, 255, 255))
layout.draw(s, 4, 4)
image.save(s, "hello.png")
```

The same from Rust (`brightkiln::text`, `brightkiln::unicode`) and C (`bk_font_set_*`, `bk_rich_text_*`,
`bk_layout_*`, `bk_unicode_*`). Try `python3 demos/text/text_lab.py out` (styles, wrapping, hit testing, a renderer of
its own, Unicode's rules, UI labels and text layers; also in Rust and C). See the [text guide](docs/text.md), the
[Python reference](docs/reference.md#text) and the
[C API](docs/c-api.md#laid-out-text-font-sets-rich-text-and-layouts-035).

## UI

brightkiln has its own GUI toolkit, drawn by brightkiln itself: a retained tree of widgets (labels, buttons, images,
checkboxes, sliders, text inputs and viewports that show a render target) in rows, columns, grids and anchor boxes,
with fixed, fit and fill sizes, padding, margins and gaps; focus with keyboard and gamepad navigation (through input
actions); themes and per-widget styles (also as text files); any font; a scale for high-DPI screens; cursor shapes
per widget; and an immediate-style helper (`if im.button("Play"):`) for panels rebuilt from game state each frame.
For tools and editors it has splits, tabs and scroll boxes, docking with floating windows and saved layouts,
virtualized lists, trees and tables fed from your own data, text areas with selection, undo, the clipboard and IME
input (wrapping, alignment, placeholders, styled rich text with links, find and replace with a ready-made bar), labels that wrap, cut with an ellipsis and show rich
text and links, property inspectors, widget animation, and menu bars, context menus and keyboard shortcuts running
shared commands (saved as text for user settings). It draws on a `Surface`, a GPU `Canvas`, or through your own
renderer from its draw list.

```python
import brightkiln as bk
from brightkiln import ui

menu_ui = ui.Ui(320, 200)
menu = menu_ui.add_column(menu_ui.root)
menu_ui.set_anchor(menu, "center")
menu_ui.set_gap(menu, 8)
play = menu_ui.add_button(menu, "Play")
sound = menu_ui.add_checkbox(menu, "Sound", checked=True)
# each frame: skip the events the UI used, then read what happened
#   for event in bk.event.get():
#       if not menu_ui.handle_event(event): game.handle(event)
menu_ui.layout()
x, y, w, h = menu_ui.rect(play)
menu_ui.pointer_button(1, True, (x + 5, y + 5))
menu_ui.pointer_button(1, False, (x + 5, y + 5))
assert menu_ui.poll() == ui.UiEvent(play, "clicked")
screen = bk.Surface((320, 200))
menu_ui.draw(screen)
```

The same from Rust (`brightkiln::ui`) and C (`bk_ui_*`). Try `python3 demos/ui/ui_demo.py` and
`python3 demos/ui/editor_demo.py`. See the
[tutorial](docs/tutorial.md#16-user-interface), the [Python reference](docs/reference.md#ui) and the
[C API](docs/c-api.md#ui).

## Entities (ECS)

`brightkiln.ecs` keeps a game's things as **entities** with **components** (Rust types, or records registered at run
time from any language) and runs the game's logic as **systems**, in a fixed order, once per fixed step. It has
queries (with, without, changed and added), commands for changes made while iterating, events, a parent/child
hierarchy with transforms, and built-in components (names, transforms, velocities, sprites and their animation,
physics bodies and colliders, emitters, a camera follow) with syncs that drive physics, particles and the camera and draw the sprites. A world saves as readable
text or as data (JSON, XML or the binary form) with **prefabs**: templates whose instances are saved as their
differences. Editors get an entity inspector and an outliner built on the UI's views. Hierarchies of any depth save
and load.

```python
from brightkiln import ecs

world = ecs.World()
health = world.register("Health", [("hp", "i32")])
hero = world.spawn()
world.add(hero, ecs.Name, name="hero")
world.add(hero, health, hp=3)


def poison(world, ctx):
    for e in world.query(health):
        hp = world.get_field(e, health, "hp") - 1
        world.set(e, health, hp=hp)
        if hp <= 0:
            ctx.commands.destroy(e)


schedule = ecs.Schedule()
schedule.add("poison", poison)
for step in range(2):
    schedule.run(world, 1 / 60)
assert world.get(hero, health) == {"hp": 1}
saved = world.to_json()                      # or world.save("level.world") as text
```

The same from Rust (`brightkiln::ecs`) and C (`bk_ecs_*`). Try `python3 demos/ecs/ecs_demo.py` (an arena game) and
`python3 demos/ui/editor_demo.py` (a level editor over a world). See the
[tutorial](docs/tutorial.md#17-entities-and-systems), the [Python reference](docs/reference.md#ecs) and the
[C API](docs/c-api.md#entities-and-systems).

## Platform services

What brightkiln asks the operating system itself, with no library in between: the local time zone or any other by name,
with its changes past and to come; whether something in a folder has changed; each monitor's ICC profile; and drags of
files from a window to other programs.

```python
import os, tempfile
from brightkiln import platform

here = platform.TimeZone.local()                       # or .named("Europe/Paris"), .from_posix("CET-1CEST,M3.5.0,M10.5.0/3")
print(here.name, here.at(0))                           # the date and time there when 1970 began in UTC
with tempfile.TemporaryDirectory() as folder, platform.FolderWatch(folder) as watch:
    open(os.path.join(folder, "new.txt"), "w").close()
    assert watch.wait(10)                              # in a frame loop: if watch.changed(): ...
```

The same from Rust (`brightkiln::platform`) and C (`bk_time_zone_*`, `bk_folder_watch_*`); the profiles and the drags are
calls of the windows (`get_monitor_profile`, `drag_files`). See the [Python reference](docs/reference.md#platform) and the
[C API](docs/c-api.md#time-zones).

## Data formats

`brightkiln.data` reads and writes JSON, XML, CSV and brightkiln's own binary form through one value tree, for
configs, documents, datasets, web payloads and pipelines as much as for games. Read straight into plain Python
objects, or into a `Document` that keeps every value's position (line and column) for error messages and editing in
place; errors say where, and limits (depth, string size, node count, input size) keep hostile input in check. Large
files are streamed with pull readers and checked streaming writers. Data maps to your own types (dataclasses, enums
and named tuples in Python; `ToData` / `FromData` in Rust), and ECS components and whole worlds read and write as
data.

```python
import dataclasses
from brightkiln import data

level = data.loads_json('{"name": "cave", "size": [64, 32], "secret": null}')
assert level == {"name": "cave", "size": [64, 32], "secret": None}
rows = data.loads_csv("x,y\n1,2\n3,4\n", header=True, infer=True)
assert rows == [{"x": 1, "y": 2}, {"x": 3, "y": 4}]
print(data.dumps_xml(data.loads_xml("<level name='cave'><exit x='3'/></level>")))


@dataclasses.dataclass
class Exit:
    x: int
    y: int = 0


assert data.from_json(Exit, '{"x": 3}') == Exit(3, 0)
```

The same from Rust (`brightkiln::data`) and C (`bk_data_*`). Try `python3 demos/data/data_demo.py` (a level-data
browser). See the [tutorial](docs/tutorial.md#18-data-formats), the [Python reference](docs/reference.md#data) and
the [C API](docs/c-api.md#data-formats).

## Web documents

Web pages are data too: `brightkiln.data` reads **HTML** as browsers do, so the tree of any page, however broken, is the one
that they make, and writes it as they do. CSS **selectors** find things in it (and in XML), and `brightkiln.web` reads **CSS**
as data, the web's 40 text **encodings**, and **URLs** with international host names. All of it follows the standards and is
checked with their own test suites. No layout, scripts or fetching.

```python
from brightkiln import data, web

page = data.Document.parse("<title>Kiln</title><ul><li><a href=/one>One</a><li><a href='two?a=b c'>Two</a></ul>", "html")
base = web.Url("https://kiln.example/shop/")
links = {a.text_content: str(base.join(a.attr("href"))) for a in page.query_all("li > a[href]")}
assert links == {"One": "https://kiln.example/one", "Two": "https://kiln.example/shop/two?a=b%20c"}
```

And made: elements in code, templates in which a value stays a value, Markdown, HTML from strangers cleaned, and whole sites whose links
are all followed before anything is written:

```python
from brightkiln import web

site = web.Site("https://kiln.example/", "The Kiln")
site.add("", web.Markdown().to_document("# Welcome\n\nSee [the clay](clay.md)."), source="home.md")
site.add("clay/", web.el("p", "Red & wet."), "Clay", source="clay.md")
assert '<a href="clay/">the clay</a>' in site.page_html("")     # site.build("out") writes it all
```

The same from Rust (`brightkiln::data`, `brightkiln::web`; the feature `html`, on by default) and C (`bk_html_*`, `bk_css_*`,
`bk_site_*`, `bk_url_*` and more, with `-DBK_HTML`). Try `python3 demos/web/page_lab.py out` (a page read, checked, cleaned and written) and
`python3 demos/web/site_lab.py out` (a small website built, and what it looks like; both also in Rust and C). See the [web guide](docs/web.md), the tutorial ([reading pages](docs/tutorial.md#19-web-pages), [making a website](docs/tutorial.md#20-making-a-website)), the [Python
reference](docs/reference.md#web) and the [C API](docs/c-api.md#web-documents).

## Numbers and charts

`brightkiln.num` works with numbers: arrays in any number of dimensions, linear algebra, Fourier transforms, random numbers,
statistics, roots and integrals of your functions, smooth curves, and NumPy's `.npy` files. It solves large sparse equations and
differential ones, fits curves to measured values, joins and cuts shapes, and filters signals. Python has NumPy's names, and NumPy is
not needed. The same call gives the same bits on every system. Whole numbers never overflow quietly. And it draws charts, as
SVG, as PNG, on a surface or the GPU, or in a UI:

```python
from brightkiln import num

laps = num.array([[61.2, 60.4, 59.1, 58.7, 57.9], [59.8, 60.1, 59.5, 60.3, 59.7]])
fit = num.stats.linregress(num.arange(5), laps[0])      # -0.83 seconds a lap, p = 0.002

chart = num.Chart("Lap times", xlabel="lap", ylabel="seconds")
chart.line(laps[0], label="Ana", marker="circle")
chart.line(laps[1], label="Ben", marker="square", yerr=0.3)
chart.save("laps.svg")
```

The same from Rust (`brightkiln::num`) and C (`bk_array_*`, `bk_stats_*`, `bk_chart_*` and more). Try `python3 demos/num/firing_lab.py out`
(twelve hours of a kiln's thermometers, from readings to five charts) or `demos/num/kiln_design.py` (a kiln planned with shapes, sparse and
differential equations, fits and limits); both are also in Rust and C. See the [numerics guide](docs/numerics.md), the
[tutorial](docs/tutorial.md#24-numbers-and-charts) and its [next chapter](docs/tutorial.md#25-curves-motion-and-shapes), the [Python reference](docs/reference.md#num) and the [C API](docs/c-api.md#numerics).

## Images

`brightkiln.imaging` reads, changes and writes images: rasters in any pixel format (grey, RGB, RGBA, a palette or
CMYK; 8 or 16 bits or floats; sRGB or linear) with their metadata, and every format brightkiln has, all written
in-house: PNG and APNG, JPEG (baseline, 12-bit, progressive, lossless, arithmetic), WebP (lossless and lossy,
animated), TIFF, GIF, BMP, QOI and PNM. On them: filters, resizing and transforms, colour adjustments, compositing,
dithering and palettes, animations, pipelines of steps saved as documents, and batch runs over whole folders on
every core, with progress, cancelling and a report. Hostile files give errors, never crashes, and results are the
same bytes whatever the thread count.

```python
from brightkiln import imaging

photo = imaging.Raster.new(400, 300, imaging.RGB8)
photo.fill((0.25, 0.45, 0.7))
imaging.save("photo.jpg", photo, quality=92)

pic = imaging.open("photo.jpg")                       # upright, as its EXIF orientation says
thumb = pic.raster.resize(long_edge=160).sharpen()
imaging.save("thumb.webp", thumb, lossy={"quality": 80})

steps = imaging.Pipeline().then("resize", long_edge=120).then("auto_levels")
batch = imaging.Batch(steps, output={"folder": {"path": "small"}})
batch.add_input("photo.jpg")
print(batch.run().summary)                            # 1 item: 1 done
```

The same from Rust (`brightkiln::imaging`) and C (`bk_img_*`), with the same bytes. Try
`python3 demos/imaging/image_lab.py out` (every format, operations, a pipeline and a batch run; also in Rust and C). See
the [imaging guide](docs/imaging.md), the [tutorial](docs/tutorial.md#22-images-and-photos), the
[Python reference](docs/reference.md#imaging) and the [C API](docs/c-api.md#imaging).

## Image editor

brightkiln's image editor is an app in its own window: a dock of panels you arrange (tools, layers, history,
colours, navigator, info), documents in tabs with rulers and guides, every menu with its shortcuts, filters and
adjustments with live previews on a thread of their own, adjustment layers, and open and save dialogs with
thumbnails. Under it is a library you can use without any window: **layered documents** (pixel, text and
adjustment layers, groups, masks, clipping, blend modes) with an undo history and session scripts, selections,
painting, geometry, filters, a canvas view that draws in the background, the tool controller that turns pointer
events into edits, colour management (ICC profiles applied, linear light) and the image browser. Documents are
saved as `.bkimage` (everything kept), OpenRaster and PSD, and exported to every image format.

```python
from brightkiln import editor

# editor.run(settings="editor-settings") opens the window; a script drives the app with no window:
script = editor.SCRIPT_HEADER + """
command file.new
answer 1
command layer.new
screenshot "new.png"
command file.save
answer file "picture.bkimage"
quit
"""
report = editor.run_script(script, "out", width=960, height=600)
print(report.lines, report.screenshots, report.quit)   # 7 1 True
```

The same from Rust (`brightkiln::editor`, `brightkiln::imaging::doc`) and C (`bk_editor_*`, `bk_img_doc_*`). Try
`python3 demos/editor/image_editor.py` (the window) or `python3 demos/editor/image_editor.py --script out` (a landscape
painted by script, with screenshots; also in Rust and C), and `python3 demos/editor/editor_lab.py out` (the library, end
to end). See the [editor guide](docs/editor.md), the [tutorial](docs/tutorial.md#23-an-image-editor), the [Python
reference](docs/reference.md#imagingdocument) and the [C API](docs/c-api.md#the-image-editor-app).

## Documentation

All of it is also a website, with search: <https://ethicsyber.github.io/brightkiln/>.

- [Roadmap](ROADMAP.md): what comes next, version by version.
- Tutorials, one per language with the same chapters: [Python](docs/tutorial.md), [Rust](docs/tutorial-rust.md) and
  [C](docs/tutorial-c.md). From a first picture to whole games, with every example built and run by the test suite
  (Rust's that open a window or the sound card are only built): 1 a first picture, 2 colours, alpha and shapes, 3
  images, 4 text, 5 opening a window (and several), 6 keyboard, mouse and focus, 7 the callback loop, 8 a small
  game, 9 timers, 10 the GPU, 11 sprites and transforms, 12 input actions (and gamepads), 13 collision (and
  physics), 14 camera and tile maps, 15 particles, 16 user interface, 17 entities and systems, 18 data formats, 19
  web pages, 20 making a website, 21 sound and music, 22 images and photos, 23 an image editor, 24 numbers and charts, 25
  curves, motion and shapes, 26 when something goes wrong.
- [Reference](docs/reference.md): every function, class and constant of the Python package, in the tutorials' order.
- [Keys](docs/keys.md): all 194 keys with their constants, codes and names.
- [C API](docs/c-api.md): using the library from C and other languages, with every function described.
- [Imaging](docs/imaging.md): rasters, metadata, every image format, operations, pipelines and batch runs, from
  Rust, C and Python side by side, with examples that the tests run.
- [Image editor](docs/editor.md): layered documents and their files, history and session scripts, selections,
  painting, geometry, text layers, filters and previews, the canvas view, the tool controller, guides, colour
  management, the image browser and the app itself (its menus, panels, settings and app scripts), from Rust, C and
  Python side by side, with examples that the tests run.
- [Text](docs/text.md): font sets, styles as CSS, rich text, layouts, hit testing, drawing (with a renderer of
  your own too), Unicode text, UI labels and text layers, and bk_sans's coverage, from Rust, C and Python side by
  side, with examples that the tests run.
- [Web documents](docs/web.md): pages read, searched, changed and written, streams, selectors, CSS as data; pages made in code, from
  templates and Markdown, whole sites, pictures for them, HTML cleaned; the web's encodings, URLs and host names, limits and safety, from Rust, C and Python, with examples that the tests run.
- [Numerics](docs/numerics.md): functions, arrays, files, linear algebra, sparse matrices, transforms, signals, random numbers, statistics, searches,
  exact slopes, fitting, differential equations, integrals, curves, shapes, surfaces and charts, with their formulas, from Rust, C and Python side by side, with examples that the tests run.
- [Compression](docs/compress.md): DEFLATE in its three wrappers and zip archives read and written (ZIP64, UTF-8
  names, hostile archives refused), from Rust, C and Python side by side, with examples that the tests run.
- [Audio](docs/audio.md): reading audio files, the `AudioBuffer`, synthesis, analysis, resampling, the mixer and its
  effects, the soundboard, sound output and streaming, from Rust, C and Python, with examples that the tests run.
- The Rust API: `cargo doc --open` (the crate root gives an overview; every public item is documented, many with
  runnable examples).

## C

`include/brightkiln.h` is generated (`scripts/gen_header.sh`) and checked in CI; see `tests/c/abi_smoke.c` and the
other smoke tests in `tests/c/`. Functions are prefixed `bk_`, types `Bk`. Every function returns `0` or a negative
`BK_ERR_*` (`bk_last_error_message` explains the last one); most objects are reached through checked handles that are
never reused, so a stale or forged one gives `BK_ERR_HANDLE` instead of a crash; nothing unwinds across the ABI.

## Scripts and generated files

Generated files are committed. The key table and the C header are checked for freshness in CI; the others need outside
tools, so they are regenerated by hand.

| Script | Makes | Needs |
|---|---|---|
| `scripts/test_all.sh` | runs every check available locally | Rust, Python |
| `scripts/mac_scan_check.sh` | nothing: on a Mac, says whether macOS scans every newly built program (`test_all.sh` runs it first) | a C compiler |
| `scripts/gen_keys_rs.py`, `gen_keys.py` | `src/keys.rs`, `python/brightkiln/keys.py`, `docs/keys.md` (`--check` to verify) | Python |
| `scripts/gen_num_tables.py`, `gen_num_reference.py`, `gen_num_stats_reference.py` | `src/num/tables.rs` (the tables of `num`'s functions) and `tests/assets/num/functions.txt`, `distributions.txt` (exact values for its tests) | Python, mpmath |
| `scripts/gen_header.sh`, `check_header.sh` | `include/brightkiln.h` | cbindgen |
| `scripts/build_site.py` | the documentation's website, in `target/site` (`--serve` shows it on this computer, `--rust` adds the Rust reference) | Python, the release library, and Rust for `--rust` |
| `scripts/report.py` | web pages, in `target/reports`: `golden` shows pictures that failed tests beside those expected, `fuzz` what fuzz runs found, `bench` one run of benches or two side by side | Python, the release library |
| `scripts/build_wheel.py` | the Python wheel, GPU renderer included, in `target/wheels` (`pip install .` runs it too) | Rust, Python |
| `scripts/check_wheel.py` | nothing: checks an installed wheel, with the tests that need only the package | Python, the wheel, pytest, hypothesis |
| `scripts/check_c_docs.py` | nothing: lists C functions that `docs/c-api.md` and `docs/audio.md` never name (the doc tests require none) | Python |
| `scripts/mac_check_5b2.py` | nothing: a hand check of 0.31's windows on a real screen (the window demo's tour in both loops and both window kinds, and fast mode changes), printing PASS or FAIL | the release library, a display |
| `scripts/gen_mp3_tables.py`, `gen_mp3_window.py` | `src/audio/mp3_tables.rs`, `mp3_window.rs` (the numbers MP3 needs that have no formula; see [the audio guide](docs/audio.md#where-the-numbers-come-from)) | `minimp3.h`, gcc, numpy |
| `scripts/gen_filter_reference.py` | `src/audio/effects_reference.rs` (filter responses from scipy, for the tests) | numpy, scipy |
| `scripts/make_audio_fixtures.py`, `make_mp3_fixtures.py` | the audio test files in `tests/assets/audio/` | ffmpeg (with libmp3lame), numpy |

## Testing

Run everything available locally: `sh scripts/test_all.sh`

On a Mac, macOS scans each newly built program before its first run, which slows the hundreds of test programs from
under an hour to several. Turn that off for your terminal in System Settings > Privacy & Security > Developer Tools
(if Terminal is not listed: `sudo spctl developer-mode enable-terminal`), then reopen it; the script says when it is on.

| Layer | What | Where |
|---|---|---|
| Unit | clipping, blending (`div255` exhaustive), shapes, size limits | `src/*.rs` |
| Present path | optimised framebuffer-to-window conversion equals the original algorithm for any size/scale | `tests/present.rs` |
| Golden images | shapes / text / alpha blits vs stored PNGs; what differs is saved to `target/golden-failures`, and `scripts/report.py golden` shows it | `tests/golden.rs` (`BRIGHTKILN_UPDATE_GOLDEN=1` to regenerate) |
| Property | no panics on any `i32`; drawing stays inside its bounding box; PNG round-trip | `tests/properties.rs` (proptest) |
| FFI abuse | null handles, absurd sizes/lengths, bad UTF-8, random call sequences | `tests/ffi.rs` |
| Decoder robustness | mutated PNG/fonts, decompression-bomb headers | `tests/decode_robust.rs` |
| C ABI | real C programs built against the generated header, one smoke test per area | `tests/c/*_smoke.c` |
| Built-in font | the font maker's TrueType output, and the built-in font rebuilt from its glyph file matches the committed one | `tests/fontgen.rs` |
| Sprites | transformed blits (pivot, angle, scale, flips, alpha, tint, additive blending) and clip rectangles against a plain model, on both renderers; sprite sheets and frame animation | `tests/sprite.rs`, `python/tests/test_sprite.py` |
| Linear algebra | matrices of 22 kinds that are hard for one method or another (singular, badly conditioned, badly scaled, near the ends of the range), real and complex: factors multiplied back, right angles, solutions put in; known answers; products of every size around the tiles' edges; the same bits with any number of threads, with AVX2 and without; one checksum for each part, the same on every system; random matrices (fuzz) | `tests/num_linalg.rs`, `src/num/linalg/tests.rs`, `src/num/small.rs` |
| Fourier transforms | every length up to 2,048 and large primes, there and back and against the sums that define them; convolutions and correlations in every way, whole numbers exactly; the ends of the range; the same bits with any number of threads, and one checksum for each part, the same on every system; random arrays (fuzz) | `tests/num_fft.rs`, `src/num/fft/tests.rs` |
| Random numbers and statistics | densities, chances and quantiles against 60-digit values; NIST's datasets for the analysis of variance and regression; the common tests against SciPy's results, and their exact chances against all orders counted one by one; raw draws against NumPy's, and draws of each distribution by the tests themselves; running statistics against sorted numbers; noise for smoothness and repetition; one checksum for each part, the same on every system; any numbers at all (fuzz) | `tests/num_stats.rs` |
| Numerical methods | roots, least values, systems and integrals with known answers, many of them Moré, Garbow and Hillstrom's; splines, interpolation and areas against SciPy's results; Bézier curves against known lengths and their own points; searches made to fail (no change of sign, no end, NaN, a new number at each call); one checksum for each part, the same on every system; any functions and points at all (fuzz) | `tests/num_methods.rs` |
| Charts | golden images of all kinds, on both renderers; axes between every pair of numbers from the smallest to the largest, and 60,000 random ones: marks that say where they stand, none twice; places to numbers and back; the SVG read as XML; a million points; random calls of the C API (fuzz) | `tests/charts.rs`, `tests/gpu_golden.rs`, `src/num/chart/axis.rs`, `python/tests/test_num_chart.py` |
| Numerics | the basic functions and the error, gamma and beta functions against 50-digit values, at their special values and on numbers of every kind; one checksum for each function, the same on every system; arrays by random programs against a slow and plain model, every pair of 8-bit numbers, every type's ends, and shapes that no memory holds; `.npy` files byte for byte as NumPy writes them, and damaged ones; the Python module against NumPy and SciPy, by random slices, types and masks, and with functions that raise; random calls of the C API, with nothing left alive (fuzz) | `tests/num_functions.rs`, `tests/num_array.rs`, `tests/num_npy.rs`, `tests/ffi_num.rs`, `tests/c/num_smoke.c`, `python/tests/test_num.py`, `python/tests/test_num_methods.py` |
| Audio from C and Python | the same samples and bytes as the Rust API (bit for bit) for synthesis, editing, WAV, the mixer with effects, and the soundboard; a sine against libm and Python's `math`; WAV files against Python's `wave`; the low-pass against scipy; freed, forged and wrong-kind handles, double frees, stale ids, threads (one mixer from four threads; a free during a render), random call sequences, leaks | `tests/ffi_audio.rs`, `tests/c/audio_smoke.c`, `python/tests/test_audio.py`, `examples/audio_reference.rs` |
| Streaming | every format read in pieces gives exactly the samples of a whole decode, seeks land on the exact frame; a stream voice sounds exactly like the file loaded and played (options, loops, seeks, any block size); underruns, damaged and cut files, threads, misuse; the same from C and Python (a WAV stream also against values read by hand and by Python's `wave`) | `src/audio/stream_tests.rs`, `tests/ffi_audio.rs`, `tests/c/audio_smoke.c`, `python/tests/test_audio.py` |
| Gamepads | the core against a plain model (events and polling agree, deadzones, slots, ids, overflow, removal, rumble, virtual pads); mappings and mapping text; the macOS (IOKit), Linux (evdev) and Windows (XInput) backends against fakes, including a replay of a recorded Xbox pad, hot-plug and leaks; declarations checked against the SDK, kernel and MinGW-w64 headers; the C and Python APIs with virtual pads | `src/gamepad/`, `tests/c/gamepad_smoke.c`, `python/tests/test_gamepad.py`, `scripts/check_*_decls.sh` |
| Input actions | buttons and axes from keys, mouse and pads; the bindings text (written, read, refused); rebinding, conflicts, listening for the next input, labels; chords (the most specific wins); per-player pads; the C and Python APIs | `tests/actions.rs`, `tests/c/actions_smoke.c`, `python/tests/test_actions.py` |
| Collision and physics | every pair of shapes (contacts, depths, normals), raycasts and swept casts against exact answers; the grid against checking every shape; move-and-slide on floors, walls and slopes; layers and masks; rigid bodies (resting, stacking, bouncing, friction, impulses, sensors, contact events, fast bodies against static ones); same-machine bit-identical replays; the C and Python APIs | `src/collide/`, `tests/collide.rs`, `tests/physics.rs`, `tests/c/collide_smoke.c`, `physics_smoke.c`, `python/tests/test_collide.py`, `test_physics.py` |
| Camera and tiles | camera mapping both ways, bounds, follow with dead zone and speed, zoom about a point, shake, parallax; tile ids and flags, the tile text, seamless drawing on both renderers; tile colliders that merge cells and redo only changed chunks | `src/camera.rs`, `tests/camera.rs`, `tests/tiles.rs`, `tests/c/camera_smoke.c`, `tiles_smoke.c`, `tilecollide_smoke.c`, `python/tests/test_camera.py`, `test_tiles.py` |
| Particles | emitters (rates, bursts, shapes, ranges, colours over life), seeded replays bit for bit, drawing on both renderers, presets as text, dying on or bouncing off grids, tile colliders and worlds | `tests/particles.rs`, `particle_draw.rs`, `particle_presets.rs`, `particle_collision.rs`, `ffi_particles.rs`, `tests/c/particles_smoke.c`, `python/tests/test_particles.py` |
| UI | layout, every widget and its events, focus and navigation, themes and their text, immediate style, panels, docking and layouts as text, virtualized views, text editing (selection, undo, IME), inspectors, animation, cursors, menus, context menus and shortcuts; golden images on the software renderer and the GPU within 2 of it; the C and Python APIs | `tests/ui*.rs`, `tests/ffi_ui*.rs`, `tests/c/ui_smoke.c`, `ui_menus_smoke.c`, `python/tests/test_ui.py`, `test_ui_insp_anim.py`, `test_ui_menus.py` |
| ECS | storage, queries, change ticks, systems, commands, events, the hierarchy and transforms, the world text, the built-in components and syncs, prefabs (instances as differences, variants, redefinition), worlds 100 000 entities deep without recursion; the C and Python APIs | `tests/ecs*.rs`, `tests/ffi_ecs.rs`, `ffi_ecs_sync.rs`, `tests/c/ecs_smoke.c`, `ecs_sync_smoke.c`, `python/tests/test_ecs.py`, `test_ecs_sync.py` |
| Data formats | JSON, XML, CSV and the binary form read, written and round-tripped, with the exact position of every error; limits; streaming readers and writers against whole reads; mapping to Rust and Python types; components and worlds as data; random documents and damaged input; the C and Python APIs | `tests/data_*.rs`, `tests/ecs_data.rs`, `ecs_worlddata.rs`, `ffi_data.rs`, `ffi_world_data.rs`, `tests/c/data_smoke.c`, `python/tests/test_data.py`, `test_data_map.py`, `test_world_data.py` |
| Demos | every demo's game runs headless on a fixed step, through its input actions, and in both loops and both window kinds; software and GPU frames agree within 2 per channel | `python/tests/test_demos.py`, `test_window_demo.py` |
| Python | validation, error mapping, hypothesis, window + input under Xvfb | `python/tests` |
| GPU vs software | the headless GPU renderer must match the software renderer: pixel-exact for every opaque shape (rects, lines, circles, polygons, outlines, sprites), within rounding for translucent blends. Includes near-tie cases at huge radii. Runs on a software Vulkan driver in CI and on Metal locally | `tests/gpu_golden.rs` (`--features gpu`) |
| Audio decoding and synthesis | decoding WAV (PCM, float, A-law, µ-law, IMA and Microsoft ADPCM), AIFF/AIFF-C, CAF, FLAC, Ogg Vorbis and MP3 (MPEG-1, 2 and 2.5 Layer III, all nine sample rates; MP3 matches ffmpeg to float rounding, about 2e-6, on 17 files made by an encoder, with gapless trimming from the Xing/LAME header), each checked against reference data (lossless formats sample-exact; ADPCM identical to ffmpeg's output; Vorbis within 5e-7 of ffmpeg's decode, sample-aligned with it, and checked against the true tones the files were made from; the Ogg container, checksums and multi-page packets tested separately); a test-only FLAC encoder covering every channel mode, bit depth, block size and rate code; damaged and truncated files; resampling (pitch, level, anti-aliasing), synthesis (pitch and harmonics of each wave, noise spectra, envelopes), analysis (FFT, pitch) | `src/audio/`, `tests/assets/audio/`, `scripts/make_audio_fixtures.py`, `fuzz/fuzz_targets/decode_audio.rs` |
| Sound output | the platform-independent core (a lock the audio thread only tries, a silent block when it is busy, panic and poisoning, real-time pacing, start and stop); the macOS CoreAudio and Windows WASAPI glue against fakes that check call order, structure sizes, format and cleanup after every failure; ALSA against the real libasound (`null` and `file` devices: the file holds exactly the mixer's sound) and a fake for its error paths; declarations compiled against ALSA's and MinGW-w64's headers; CoreAudio run by hand on a Mac (built-in output at 48 kHz, stereo, 512-frame blocks at real-time pace, no lost blocks, pan moving the right way) | `src/audio/output.rs`, `coreaudio.rs`, `alsa.rs`, `wasapi.rs`, `scripts/check_*_decls.sh` |
| Effects | filters against scipy (`butter`, `iirpeak`, `iirnotch`, `bilinear`; impulse, step and magnitude) and against their transfer functions computed separately; exact echoes, chorus delays, compressor curve and time constants, waveshaper values; reverb decay measured by Schroeder integration; extreme settings and random changes stay finite; no clicks on any change; identical sound in any block size; deliberate breakages | `src/audio/effects.rs`, `effects_tests.rs`, `scripts/gen_filter_reference.py` |
| Mixer and soundboard | exact numbers: a bit-exact copy at unit settings, the pan law, pitch measured and compared with the ideal sine, fades and ramps sample by sample, identical sound however the blocks are sized, voice stealing, buses, the limiter; layouts written, read, refused and loaded from real files; random call sequences; more than 50 deliberate breakages | `src/audio/mixer.rs`, `soundboard.rs`, `json.rs` |
| Audio guide | every Rust example in `docs/audio.md` is compiled and run as a doctest, so the guide cannot go stale | `cargo test` |
| Image codecs | every decoder against reference tools on corpora made by them (libpng and Pillow, libjpeg-turbo and the JPEG committee's reference decoder, libwebp's `dwebp`, libtiff, giflib, gifsicle, apngdis): pixels and metadata equal; every encoder read back exactly by brightkiln and by the reference readers; lossy WebP sizes and PSNR beside cwebp's; damaged, truncated and hostile files; limits; the same bytes for any thread count, with fast paths checked against the slow ones | `tests/imaging_*.rs`, `src/imaging/`, `tests/support/` |
| Image operations | filters, resampling, adjustments, compositing and whole pipelines against Pillow, scipy and scikit-image; operations as steps equal to the functions; batch runs (planning, names, existing files, parallel admission, ordered writes, cancelling, panics caught) and their documents read strictly and written back the same; the golden batch document | `tests/imaging_*.rs`, `python/tests/test_*_reference.py` |
| Imaging from C and Python | every call against the Rust one, byte for byte (files, pixels, metadata, errors with their byte and text place); handles freed, forged and wrong-kind; custom steps on worker threads; cancelling; the image_lab demo in Rust, C and Python writing the same files | `tests/ffi_imaging*.rs`, `tests/c/imaging*_smoke.c`, `python/tests/test_imaging*.py`, `test_image_lab.py`, `tests/image_lab.rs` |
| Zip archives | our archives read by Python's `zipfile` and tested by Info-ZIP's `unzip -t`; `zipfile`'s (ZIP64 forced, data descriptors, other methods) and Info-ZIP's (`zip -fz`, extended timestamps) read by ours; code page 437 and Unicode path names; hand-made damaged and hostile archives (bad CRCs, overlapping entries, every cut and flipped bit, inflating past the recorded size); limits; raw copies; streaming giving the same bytes; C and Python against Rust byte for byte | `tests/compress_zip.rs`, `tests/ffi_compress.rs`, `tests/c/compress_smoke.c`, `python/tests/test_compress.py` |
| Imaging guide | every Rust example in `docs/imaging.md` runs as a doctest, and its C and Python ones run in `test_docs.py` | `cargo test`, `python/tests/test_docs.py` |
| Layered documents | layers, groups, masks, clipping and adjustment layers drawn against a slow model (whole, in part, only what changed); `.bkimage`, OpenRaster and PSD read and written (against psd-tools and pyora), damaged and hostile files; history and session scripts replayed; selections, painting, geometry, text layers and filters inside the selection at both depths; previews on threads with cancel; colour transforms against Little CMS; the same from C and Python, byte for byte | `tests/imaging_doc*.rs`, `tests/ffi_imaging_doc*.rs`, `python/tests/test_imaging_doc*.py` |
| Editor app | the canvas view and its render caches, the tool controller's gestures, the image browser and its dialogs, the app's menus, panels, dialogs, files and settings driven as a user would; app scripts; the editor_lab and image_editor demos writing the same files in Rust, C and Python | `tests/editor_*.rs`, `tests/image_editor.rs`, `python/tests/test_editor*.py`, `test_image_editor.py` |
| Editor guide | the guide's Rust, C and Python examples run; its app chapter names every command, widget and script word, its menu tables match the menus, its app scripts run; the tutorials' scripts are the demo's and their pictures what the demo draws | `cargo test`, `tests/editor_guide.rs`, `python/tests/test_docs.py` |
| Rust API docs | every public item documented (`missing_docs`), the docs built with warnings as errors in every feature set, and their examples run as doctests | `cargo doc`, `cargo test --doc` |
| Timers | the scheduler against a plain model for any sequence of adds, cancels, clock advances and polls; one-shot and repeating timers, late timers skipping missed ticks, ordering, cancelling, limits, huge delays; the Python side with a manual clock (callbacks, events, exceptions, timers made inside callbacks) and the default timer inside `event.get()` and `run()` loops with real windows; C checks | `src/timers.rs`, `tests/properties.rs`, `python/tests/test_timers.py`, `python/tests/test_timer_loops.py`, `tests/c/abi_smoke.c` |
| Keyboard, mouse and focus input | the key table (every window-system key mapped once, unique codes and names, classic codes unchanged, Python and docs generated from it); typed text, repeats, modifiers, state, relative motion, wheel, enter/leave, drops and focus loss in unit tests; real synthetic key, mouse, wheel, text and focus input on both the software and GPU windows (every key group, held and released); state is current inside `run()` callbacks; C key table and state queries | `src/keys.rs`, `src/display.rs`, `python/tests/test_keys.py`, `python/tests/test_input.py`, `tests/c/abi_smoke.c`, `tests/c/run_smoke.c` |
| Documentation | every Python and C example in `docs/` and this README is run (windows and GPU ones with a frame budget, sound on a silent output); every link resolves; every public function, method and constant is described in the reference; every public member has a docstring; every C function is described in the C docs, and every C call written there has the header's arguments; the guides show Rust, C and Python side by side; the three tutorials have the same chapters and sections, with an example in the same ones | `python/tests/test_docs.py`, `python/tests/docs_runner.py`, `scripts/check_c_docs.py` |
| Callback main loop | frames keep coming and a resize requested mid-run is reported; pacing; pixels on the real screen are correct after resizing a running window; callback exceptions propagate; polling still works afterwards; C function-pointer API for both windows | `tests/gpu_window.rs`, `python/tests/test_run.py`, `python/tests/test_demos.py`, `tests/c/run_smoke.c` |
| GPU text | `Font.draw` / `Canvas::draw_text` place every glyph exactly where the software renderer does, across sizes, scripts, clipping, extreme positions, bad sizes and a glyph atlas that overflows and resets | `tests/gpu_golden.rs`, `python/tests/test_gpu.py` |
| Python GPU API | the same `bk.draw` calls give identical pixels on a `Surface` and a `gpu.Canvas`; images, errors, lifetimes; a window driven from Python shows correct screen pixels; a C smoke test of the `bk_gpu_*` ABI | `python/tests/test_gpu.py`, `test_gpu_window.py`, `tests/c/gpu_smoke.c` |
| GPU window | window opens, presents and reopens (smoke test); the captured X screen matches the software renderer at 1:1, 2x, downscaled and odd sizes | `tests/gpu_window.rs`, `python/tests/test_gpu_screen.py` |
| Screen pixels | real X-screen readback after `flip()` at 1:1, 2x and downscaled window sizes (Linux/Xvfb) | `python/tests/test_screen.py` |
| Windows and displays | follow sizes and scale math, size limits, window and vsync modes, video-mode sorting (unit); C display and GPU display smoke tests (follow, modes, monitors, several windows, one `run()` for all, cursors, drops, fast mode changes); several windows polled and run, routing, close buttons, GPU context sharing, cursors, real XDND drops, held mode changes, the window demo and its tour (Linux/Xvfb) | `src/window_size.rs`, `src/display.rs`, `src/cursor.rs`, `tests/c/display_smoke.c`, `tests/c/gpu_display_smoke.c`, `python/tests/test_window.py`, `test_run_many.py`, `test_cursor_drop.py`, `test_mode_change.py`, `test_window_demo.py` |
| Fuzzing (CI, nightly) | libFuzzer on image decode (every format, animations, probing), image round trips (PNG, JPEG, WebP, TIFF, animations), batch documents, imaging option text and C call sequences, audio decode (every format), fonts (faces, CFF, rasterizing, fontgen's glyph text), Unicode
text, text layout, styles as CSS, text layers and the text C API, draw ops, and JSON, XML, CSV, HTML and binary data reading, web encodings; documents (`.bkimage`, OpenRaster, PSD, zip, ICC profiles), session scripts, text layers, strokes, previews, the canvas view, the tools, UI events, the browser and the editor app | `fuzz/` |
| Font reader | TrueType and OpenType (CFF, CID-keyed, collections) read as FreeType reads them unhinted, against stored readings of every glyph and character of the test fonts; kerning against fontTools; damaged fonts by the thousand; synthesized bold and oblique outlines | `src/font/tests.rs`, `src/imaging/doc/text_fonts_tests.rs`, `tests/fontgen.rs`, `tests/assets/fonts/` |
| Web encodings | the WHATWG Encoding Standard's 40 encodings and 228 labels against its data files and its steps written out plainly: every input of one and two bytes, every longer sequence of the East Asian ones, every Unicode character encoded and read back, mixed bytes cut in every way; web-platform-tests' cases | `tests/web_encoding.rs`, `tests/support/encoding_ref.rs`, `scripts/gen_wpt_fixtures.js` |
| HTML | html5lib-tests' 6,816 tokenizer tests that Rust text can hold (tokens, errors and their places) and 82 encoding tests, and web-platform-tests' processing instructions; every named character reference; input cut in every way against input read whole; limits; web-platform-tests' 1,967 tree-building tests, but for 4 that need a live page, and every tree of them written as HTML, XML and binary and read back; the time hostile input takes | `src/data/html/tests.rs`, `tests/web_html.rs`, `tests/web_html_tree.rs`, `scripts/gen_html_fixtures.py` |
| HTML sanitizer | web-platform-tests' 166 tests with the differences listed; the list against the standard's; 45 hostile texts in 9 places with 5 settings, read as browsers do with scripts on and off, and cleaned twice; every setting; the time deep and long texts take | `tests/web_sanitize.rs`, `scripts/gen_sanitizer_fixtures.py` |
| Markdown | CommonMark 0.31.2's 652 examples, with the line ends of every system (fetched when the test runs, as their licence is another; skipped offline); GitHub's additions, every option, HTML from others; the time that 110 texts of 300 KB made to be slow take | `tests/web_markdown.rs` |
| Sites and their pictures | a small site with 30 kinds of links and every kind of mistake planted in it, read back; addresses that clash; links between source files; menus; building again; 50,010 pages; each picture, sprite sheet and icon opened again and compared | `tests/web_site.rs`, `tests/web_pictures.rs` |
| CSS and selectors | css-parsing-tests, and web-platform-tests' pages on CSS syntax and selectors, run in Node and stored as data: 305 cases of syntax, a table of 241 selectors with what they find, 555 selectors read and written back, 301 questions about 40 pages; everything written read back; random selectors on random trees against a search that follows the definitions; the time hostile input takes | `tests/web_css.rs`, `tests/web_selectors.rs`, `scripts/gen_css_fixtures.js` |
| URLs and host names | web-platform-tests' 987 URLs, 284 changes of parts, 2,781 host names (7 need Unicode 18, and are named) and queries in other encodings; Unicode 17's 6,389 cases of IdnaTestV2.txt, each check left out in turn; Punycode against RFC 3492's own steps; every error with its place; everything written read back; the time hostile input takes | `tests/web_url.rs`, `scripts/gen_idna.py` |
| Web documents in C and Python | The C calls against Rust on the same suites: 3,000 pages and fragments with their errors and places, a stream cut anywhere, 300 sheets, 500 selectors, 987 URLs, 284 changes, 2,674 host names, every encoding; the suites' own answers through Python; options, handles and arguments that are wrong; nothing left alive; a C smoke test; random calls (fuzz) | `tests/ffi_web.rs`, `tests/c/web_smoke.c`, `python/tests/test_web.py` |
| Making web documents from C and Python | every call: pages, CSS, templates, the sanitizer, Markdown, sites, pictures; callbacks that answer, refuse, raise, change their own site, or run on several threads; what is wrong comes out as an error, never in the page; nothing left alive, with callbacks that hold their own site too; random calls (fuzz) | `tests/c/web_smoke.c`, `python/tests/test_web_make.py` |
| The page_lab demo | the Rust, C and Python versions write the same ten files, byte for byte, for a page as people write them and for one made odd; twice the same in Rust |
| The site_lab demo | the Rust, C and Python versions write the same 22 files, byte for byte: a site with its pictures and icons, and what its pages look like; twice the same in Rust |
| The firing_lab demo | the Rust, C and Python versions write the same eight files, byte for byte: readings that NumPy opens, five charts and a summary; what was put into the made-up log is found again | `tests/firing_lab.rs`, `python/tests/test_firing_lab.py` |
| The kiln_design demo | the Rust, C and Python versions write the same seven files, byte for byte: a log, four charts (one as a picture too) and a summary; what was put in is found again | `tests/kiln_design.rs`, `python/tests/test_kiln_design.py` |
| Unicode | every case of Unicode 17.0's `GraphemeBreakTest.txt`, `WordBreakTest.txt`, `LineBreakTest.txt` and `NormalizationTest.txt` (NFC and NFD), from Rust, C and Python; finding text against its definition tried plainly; cell widths, scripts and properties | `src/unicode/tests.rs`, `tests/ffi_text.rs`, `python/tests/test_unicode.py` |
| Text engine | styles and their CSS (round trips, strict reading), font matching, shaping and kerning by script, lines, alignment, line boxes, decorations, hit testing (by hand and randomized invariants), drawing on both renderers, a renderer of one's own giving the same pixels; UI labels and text fields on layouts; rich text layers and 0.34's files; the same from C and Python; the guide's pictures and bk_sans's coverage; the text_lab demo in Rust, C and Python writing the same files | `src/text/*_tests.rs`, `tests/text_*.rs`, `tests/ui_text.rs`, `tests/ffi_text.rs`, `tests/ffi_ui_text.rs`, `tests/c/text_smoke.c`, `python/tests/test_text.py`, `test_ui_text.py`, `test_text_lab.py`, `tests/text_lab.rs` |
| Miri / ASan / coverage / cargo-deny | see `.github/workflows/ci.yml` | CI |

`cargo run --release --no-default-features --example bench` prints software-renderer timings,
including before/after numbers for the `flip` conversion at 1x, 1.33x and 2x (Retina) window sizes.

## License

Copyright (c) 2026 EthicSyber. brightkiln is written by EthicSyber.

Licensed under either of

- Apache License, Version 2.0 ([LICENSE-APACHE](LICENSE-APACHE))
- MIT license ([LICENSE-MIT](LICENSE-MIT))

at your option.

Unless you explicitly state otherwise, any contribution intentionally submitted for inclusion in this
project, as defined in the Apache-2.0 license, shall be dual licensed as above, without any additional
terms or conditions.

The examples and demos draw text with brightkiln's built-in font, bk_sans, which is made in-house and licensed like
the rest of brightkiln. The DejaVu Sans font in `tests/assets/` is used only by tests that need a font file or
characters bk_sans lacks, and keeps its own permissive license (`tests/assets/DejaVu-LICENSE.txt`).

`brightkiln::unicode`'s tables (`src/unicode/tables.rs`, `norm_tables.rs` and `fold_tables.rs`, written by `scripts/gen_unicode.py`)
and `brightkiln::web::idna`'s (`src/web/idna/tables.rs`, written by `scripts/gen_idna.py`) hold data derived
from the Unicode Character Database, and the tests read Unicode's test files (`tests/assets/unicode/`): both are
used under the Unicode License v3, Copyright © 1991-2026 Unicode, Inc. (`src/unicode/LICENSE-Unicode.txt`).

`brightkiln::web::encoding`'s tables (`src/web/encoding/tables.rs` and `indexes.bin`, written by `scripts/gen_encoding.py`) are
made from the WHATWG Encoding Standard's data files, Copyright © WHATWG (Apple, Google, Mozilla, Microsoft), used under the
BSD 3-Clause License (`src/web/encoding/LICENSE-WHATWG.txt`). The named character references (`src/data/html/entities.rs`, by
`scripts/gen_entities.py`) are the HTML Standard's, under the same license. The tests also read those files, cases from
web-platform-tests (same license), html5lib-tests (MIT License) and css-parsing-tests (CC0), all in `tests/assets/web/` with their licenses.

These tables are why Cargo.toml's license is `(MIT OR Apache-2.0) AND Unicode-3.0 AND BSD-3-Clause`.

## Known limits

- The GPU renderer is not a default feature: build with `--features gpu` (the Python package from pip has it). It draws rectangles and outlines, image
  sprites, lines (plain and thick), circles and rings, even-odd polygons, text and particles, offscreen or in a window
  (`GpuDisplay`, `bk.gpu.Window`, `bk_gpu_window_*`), matching the software renderer pixel for pixel. The software
  window (`Display`, `bk.display`) and the GPU window are separate types. Large software alpha blits cost about
  1 ns/pixel on an M4.
- Sprites (transformed blits) use nearest-neighbour sampling only: no smoothing when scaled or turned. Scales
  outside 1/1024 to 1024 (`BK_MIN_SCALE`, `BK_MAX_SCALE`) draw nothing, as do positions and pivots beyond
  `BK_MAX_COORD`. The GPU draws the same pixels as the software renderer exactly when the sprite is opaque, and
  within 2 per channel when it is translucent or faded (`alpha`).
- Render to texture (`Canvas::to_image`, `bk.gpu.Canvas.to_image`) makes a new GPU image on each call, a snapshot of
  the canvas; there is no image that follows a canvas live. It is GPU only: on the software side, a `Surface` is
  already an image.
- Text: right-to-left text is laid out left to right in stored order, and there is no GSUB (ligatures, localized
  forms, Arabic and Indic shaping), no mark attachment, no vertical text and no hyphenation; Thai, Lao, Khmer and
  Myanmar break only at spaces (these come with Type II and III). bk_sans has one weight (bold and italic are
  synthesized) and no kerning yet, and covers Latin, Greek, Cyrillic and common symbols; add a font for the rest.
- Bodies in the physics world do not rotate.
- A world of any hierarchy depth saves and loads (world text and every data format, flat or with prefabs) without
  recursion. Indented output (world text, pretty JSON and XML) grows with the square of the depth, though: for
  hierarchies thousands of entities deep, write compact JSON, compact XML or the binary form. An `at` edit of a
  prefab child d levels down is written with its full path of d steps, so edits at every level of a deep prefab
  also grow with the square of the depth. The physics and particle syncs compute world transforms once per pass
  (linear in the hierarchy), except that a body moved by physics under another body moved earlier in the same
  pass, deep down a chain, can make the stretch between them be computed again.
- Data formats: bytes are written to JSON, XML and CSV as base64 strings, one way (the mapping layer decodes them
  back where a field is declared as bytes; a plain read gives the string). Text formats are read into values, not
  kept byte for byte: writing a document back gives the same values, not the same spacing, quoting or number
  spelling. CSV reads as a flat array of rows (lists, or objects with a header), with no nesting. XML DTDs are kept
  as they are, and their entities are not expanded. In Python, plain objects (`loads_*`, `dumps_*`) cost about a
  microsecond per value; use a `Document` or a `Reader` for very large files.
- Web documents are data: styles are worked out as browsers do (0.38), but nothing is laid out or fetched, and no script runs.
  HTML from people you do not trust has to be cleaned before it is shown (`web::sanitize`, `web.Sanitizer`), and so has Markdown from them (`Markdown::sanitize`). Pages may be 4,096 levels deep by default.
- Numerics: large linear algebra takes two to five times as long as with NumPy. Decompositions take one matrix at a time. Triangles are
  for a plane, and tetrahedra for space come with 0.52; linear programming, a search for the least of all valleys, and clustering with 0.54. Charts are flat and still.
- Image files load into surfaces (`bk.image.load`, `bk_surface_load`, `imageio::decode`) through brightkiln's own PNG
  and JPEG codecs as 8-bit sRGB RGBA: 16-bit and 12-bit samples are rounded to 8 bits, CMYK is converted to RGB
  and a PNG tagged as linear keeps its stored values. The `imaging` API keeps all of these as they are.
- Imaging: hierarchical JPEG is not read. TIFF pages are written with JPEG compression at 8 bits and baseline only;
  JPEG files get no DAC segment (default arithmetic conditioning) and scan scripts of at most 32 scans. Decoders and
  encoders check a cancel flag only before they start. Smaller animation frames are chosen one frame at a time from a
  quick estimate, keeping every pixel exact. The C demo is POSIX only. Colour management applies
  ICC matrix/TRC (RGB) and grey TRC profiles; other kinds (lookup tables, CMYK, Lab) are kept, not applied.
- Platform services: a folder watch does not say what changed, and does not look into subfolders. Files are not dragged
  out, nor monitors' profiles read, on Wayland.
- Image editor: the app's window is drawn by the software renderer (no GPU path yet), and its toolbox is text
  buttons. Files are not watched for changes while open. See the guide's limits in each chapter.
- The callback loop never uses timer-based waiting: macOS may not fire timers while a window is held, so it always polls and
  paces frames by sleeping after each one.
- On macOS, borderless fullscreen is the instant kind on the current desktop (menu bar and dock hidden), not a
  fullscreen desktop of its own. Exclusive fullscreen and the title bar's fullscreen button use the system's animated
  fullscreen, which macOS can refuse while another change is under way, so brightkiln spaces those out across all its
  windows (a second apart, none during another).
- On macOS a *polling* loop stutters while the system's fullscreen animation runs, with pauses of up to about a second.
  The callback loop, `run()`, does not.
- On Linux, a notice that a window has been covered or uncovered that arrives while windows are polled, before a
  `run()` loop starts, never reaches that loop: a covered window then keeps being drawn by it, or an uncovered one
  is skipped.
- On macOS a *polling* loop (`events()` + `flip()`) freezes while you drag a window edge, because the OS blocks it. The
  callback loop, `run()`, is built to avoid that: it keeps drawing during the drag. It is tested on Linux for frames,
  events, resizing and screen pixels; the macOS drag itself still needs checking by hand (`cargo run --release --features gpu --example
  bounce_gpu`, or `demos/windows/bounce_gpu.py`).
- Gamepads have been checked on real hardware only on macOS (an Xbox Wireless Controller over Bluetooth). The Linux
  (evdev) and Windows (XInput) backends, and their rumble, are tested against fakes only; on Linux no pad is marked
  known until one is checked. The PlayStation and Switch Pro tables are written from those pads' declared HID usages
  and the kernel's layout, not checked on a pad (a mapping text fixes one that is wrong). On macOS only the Xbox
  Wireless Controller rumbles. XInput gives no pad names, USB ids or Guide button.
- Sound output has been run on real hardware only on macOS (a Mac's built-in output at 48 kHz, stereo, 512-frame blocks at real-time pace, no lost blocks, pan moving the right way); still unchecked there: headphones
  plugged in mid-play, and devices at 44.1 or 96 kHz. ALSA and WASAPI have not yet been run on a real sound card or on Windows.

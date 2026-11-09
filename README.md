# brightkiln

![brightkiln](assets/icon/tile/brightkiln-128.png)

A Rust graphics and game-engine core, exported over a stable C ABI so it can be used from any
language, with a Python API on top. It provides a software-rendered `Surface`, 2D drawing, sprites
(sprite-sheet frames, scaled, rotated, flipped and faded, with sprite-sheet and frame-animation helpers) and clip rectangles, image loading/saving, TrueType text, windows with full keyboard, mouse, text and focus input, timers, a callback
main loop that keeps drawing while a window is dragged, an optional GPU renderer (`wgpu`), and, from Rust, C and Python,
audio: decoding WAV, AIFF, CAF, FLAC, Ogg Vorbis and MP3 (every decoder written here), synthesis, analysis and
resampling, a mixer with effects (filters, delay, reverb, compressor, distortion, chorus) and a soundboard. It comes with a
test suite built to keep all of that honest. 2D collision and physics, a 2D camera, tile maps, particles, brightkiln's own GUI toolkit (with docking, virtual views and inspectors) and an ECS are in; 3D and an editor are planned: see the
[roadmap](ROADMAP.md). Sound output is written for macOS, Linux and Windows.

```
cargo build --release                      # X11 window support on Linux by default
cargo build --release --features wayland   # needs rustc >= 1.79
python3 python/bounce.py                   # interactive demo (arrows, click, Esc)
python3 python/sprite_demo.py              # an animated sprite sheet: walking, flipping, spinning, fading
python3 python/actions_demo.py             # a game read through input actions, with a controls screen
python3 python/collide_demo.py             # collision: a platformer and a top-down room, with a debug view
python3 python/tilemap_demo.py             # a scrolling tile-map platformer through a following, zooming camera
python3 python/particles_demo.py           # particles: a fountain, a carried torch, explosions and snow, with replays
python3 python/ui_demo.py                  # the UI toolkit: a settings panel beside a game in a viewport, with a HUD
python3 python/editor_demo.py              # tool panels: a docked level editor over an ECS world, with an outliner and inspector
python3 python/ecs_demo.py                 # an arena game built on the ECS: systems, syncs, hierarchy, save and load
python3 python/window_demo.py              # windows: modes, exclusive fullscreen, follow, vsync, a second window, cursors, drops
```

Linux build deps: `libx11-dev libx11-xcb-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev`

## Main loop: polling or callbacks

Two styles, same windows. **Polling** is game-style polling: `events()`, draw, `flip()`. **Callbacks** hand the loop to
the window system so it can keep drawing when the OS is busy with the window itself:

```python
def on_frame(canvas):                 # called whenever a frame is due; the loop presents it
    canvas.clear((16, 18, 28))
    bk.draw.circle(canvas, (240, 170, 60), (400, 300), 40)

def on_event(e):                      # optional; return False to stop (default: stop when the window closes)
    return e.type != bk.KEYDOWN or e.key != bk.K_ESCAPE

win.run(on_frame, on_event, fps=0)     # gpu.Window: fps=0 follows vsync.  bk.display.run(...): default 60
```

The demos show both styles side by side: `python3 python/bounce.py` and `python3 python/bounce_gpu.py` use the callback loop;
add `--poll` for the polling loop, `--fps N` to set the callback loop's frame rate, and `--log-stalls` to print any pause between frames longer than 100 ms (on macOS, hold
the window by its edge or title bar and watch: the callback loop keeps going, the polling loop stalls).

An exception in a callback stops the loop and is re-raised from `run()`. `win.set_size((w, h))` asks for a resize. From
C: `bk_gpu_window_run` / `bk_display_run` take function pointers and a user-data pointer (`tests/c/run_smoke.c`).

## Windows and displays

A window's surface (or GPU canvas) can follow the window's size at the screen's real pixel density, so it stays sharp
on high-DPI screens and a UI reflows instead of stretching (`follow=True`; resize events carry the surface size and
the scale). Windows can be windowed, borderless fullscreen, maximized or exclusive fullscreen at a video mode picked
from a monitor's list, with size limits and, for GPU windows, vsync control; a mode change asked for while another
is still under way is held, and the window ends in the mode asked for last. Several windows can be open at once
(tool windows, a second view), polled one by one or all driven by one `run()` loop, each with its own events (told
apart by `event.window`). Each window also has its own cursor shape, and files dragged onto a window arrive as
`DROPHOVER`, `DROPFILE` and `DROPCANCEL` events with full paths. The same from Rust (`Display`, `GpuDisplay`,
`WindowOptions`) and C (`bk_display_*`, `bk_gpu_window_*`, `BkWindowOptions`). Try `python3 python/window_demo.py`
(`--tour` steps through everything by itself). See the [tutorial](docs/tutorial.md#5-opening-a-window), the
[Python reference](docs/reference.md) and the [C API](docs/c-api.md#more-than-one-window).

## GPU from Python

Build the library with GPU support (`cargo build --release --features gpu`), then the same `bk.draw` calls work on a
GPU `Canvas`, with the same pixels as the software `Surface`:

```python
import brightkiln as bk

win = bk.gpu.Window((800, 600), "demo")      # one window at a time, on the main thread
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

# headless: render to a file
canvas = bk.gpu.Canvas((256, 256))
bk.draw.polygon(canvas, (80, 200, 140), [(10, 10), (240, 40), (120, 230)])
bk.image.save(canvas.read(), "out.png")
```

`bk.gpu.is_available()` tells you whether a GPU (or software fallback) can be opened. Images and canvases belong to one
GPU context and cannot be mixed across contexts (that raises `BrightkilnError`). From C, see `include/brightkiln.h` (`bk_gpu_*`,
guarded by `BK_GPU`) and `tests/c/gpu_smoke.c`.

## GPU window (Rust, `--features gpu`)

```
cargo run --release --features gpu --example gpu_bounce
```

`GpuDisplay` shows a GPU `Canvas` in a window: draw with the GPU renderer, call `flip()`, and the canvas is
scaled to the window with the same integer mapping as the software window. Metal, Vulkan and DirectX are
supported by `wgpu`.

## Audio

Audio (the `audio` feature, on by default) can be used from Rust, C and Python: every decoder is written in this crate,
with no audio libraries underneath. A mixer (voices with volume, pan, pitch and looping, buses, a limiter, and effects on
voices and buses: filters, delay, reverb, compressor, distortion, chorus and flanger) and a soundboard (pads, choke groups,
saved layouts) render to buffers, and `AudioOutput` plays a mixer through the sound card (CoreAudio on macOS, ALSA on Linux,
WASAPI on Windows). Long files can be streamed: played while they are read, never decoded whole into memory.

```python
from brightkiln import audio

speakers = audio.AudioOutput.default()      # audio.AudioOutput.silent() where there is no sound card
beep = speakers.mixer.load(audio.tone(880, 0.1))
speakers.mixer.play(beep, volume=0.5, pan=-0.3)
speakers.mixer.play_stream(audio.AudioStream("music.ogg"), volume=0.6, loops=0)   # read as it plays
```

In Rust:

```rust
use brightkiln::audio::decode::decode_file;

let sound = decode_file("tests/assets/audio/tone.flac").unwrap(); // the contents decide the format, not the name
println!("{} Hz, {} channel(s), {:.2} s", sound.sample_rate(), sound.channels(), sound.duration_secs());
```

See [the audio guide](docs/audio.md) for the formats, what is and is not supported, and how it is checked.

## Gamepads

Gamepads use game-style polling: call `update()` once a frame, then ask what is held, or look at
the events it returned. No window is needed. Every pad is shown in one standard layout (buttons named by position, sticks
-1 to 1 with *y* down, triggers 0 to 1), with radial deadzones, player slots and rumble; the raw controls stay
readable. Virtual pads, played by the program, behave exactly like real ones, for tests, replays and bots.

```python
from brightkiln import gamepad

pads = gamepad.Gamepads()
while playing:
    pads.update()
    for pad in pads.pads():
        if pads.button_down(pad, "south"):
            jump(pad)
        x, y = pads.stick(pad, "left")
```

The same from Rust (`brightkiln::gamepad::Gamepads`) and C (`bk_gamepads_*`). The system's pads are read through IOKit HID
on macOS (the Xbox Wireless Controller over Bluetooth is known; DualShock 4, DualSense and Switch Pro have tables of
their own), evdev on Linux and XInput on Windows, with no extra libraries; pads the library does not know get a guessed
layout, and any pad's mapping can be fixed with a mapping text of your own. Rumble works on all three (on macOS, the
Xbox Wireless Controller). Try `python3 python/gamepad_demo.py` (add `--virtual` to see it without a pad). See the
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
player's set can be limited to their own pad (`controls.pad = pad_id`). Try
`python3 python/actions_demo.py`, a game with a controls screen. See the [tutorial](docs/tutorial.md#12-input-actions),
the [Python reference](docs/reference.md#actions) and the [C API](docs/c-api.md#input-actions).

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

The same from Rust (`Camera2D`, `brightkiln::tiles`, `TileCollider`) and C (`bk_camera_*`, `bk_tilelayer_*`,
`bk_tilecollider_*`). Try
`python3 python/tilemap_demo.py`. See the [tutorial](docs/tutorial.md#14-camera-and-tilemaps), the
[Python reference](docs/reference.md#camera) and the [C API](docs/c-api.md#camera).

### Particles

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

The same from Rust (`brightkiln::particles`, `brightkiln::rng`) and C (`bk_emitter_*`, `bk_particleset_*`,
`bk_rng_*`). Try `python3 python/particles_demo.py`. See the [tutorial](docs/tutorial.md#15-particles), the
[Python reference](docs/reference.md#particles) and the [C API](docs/c-api.md#particles).

### UI

brightkiln has its own GUI toolkit, drawn by brightkiln itself: a retained tree of widgets (labels, buttons, images,
checkboxes, sliders, text inputs and viewports that show a render target) in rows, columns, grids and anchor boxes,
with fixed, fit and fill sizes, padding, margins and gaps; focus with keyboard and gamepad navigation (through input
actions); themes and per-widget styles (also as text files); any font; a scale for high-DPI screens; and an
immediate-style helper (`if im.button("Play"):`) for panels rebuilt from game state each frame. For tools and
editors it has splits, tabs and scroll boxes, docking with floating windows and saved layouts, virtualized lists,
trees and tables fed from your own data, and text areas with selection, undo, the clipboard and IME input. It draws
on a `Surface`, a GPU `Canvas`, or through your own renderer from its draw list.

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

The same from Rust (`brightkiln::ui`) and C (`bk_ui_*`). Try `python3 python/ui_demo.py` and
`python3 python/editor_demo.py`. See the
[tutorial](docs/tutorial.md#16-user-interface), the [Python reference](docs/reference.md#ui) and the
[C API](docs/c-api.md#ui).

## Documentation

- [Roadmap](ROADMAP.md): what comes next, version by version.
- [Tutorial](docs/tutorial.md): from a first picture to a small game, with the GPU at the end. Every example is
  run by the test suite.
- [Reference](docs/reference.md): every function, class and constant of the Python package.
- [Keys](docs/keys.md): all 194 keys with their constants, codes and names.
- [C API](docs/c-api.md): using the library from C and other languages.
- [Audio](docs/audio.md): reading audio files, the `AudioBuffer`, synthesis, analysis, resampling, the mixer and its effects, the
  soundboard and sound output, from Rust, C and Python, with examples that the tests run.

## Python

```python
import brightkiln as bk

screen = bk.display.set_mode((640, 480), "demo")
font = bk.Font.builtin()
bk.draw.circle(screen, (240, 170, 60), (320, 240), 40, 3)
bk.draw.polygon(screen, (80, 200, 140), [(10, 10), (120, 20), (60, 90)])
font.draw(screen, "hello", (20, 400), 32)
sprite = bk.image.load("player.png"); screen.blit(sprite, (100, 100))
screen.blit(sprite, (300.5, 200), pivot="center", angle=30, scale=2, flip=(True, False), alpha=200)
sheet = bk.SpriteSheet(sprite, (32, 32)); walk = bk.Animation(sheet, 0.125)   # frames and timing
screen.blit(sprite, (100, 300), sheet[walk.update(1 / 60)])
bk.display.flip()
```

## C

`include/brightkiln.h` is generated (`scripts/gen_header.sh`) and checked in CI; see `tests/c/abi_smoke.c`.
Functions are prefixed `bk_`, types `Bk`. Every function returns `0` or a negative `BK_ERR_*`; handles are
opaque; nothing unwinds across the ABI.

## Scripts and generated files

Generated files are committed. The key table and the C header are checked for freshness in CI; the others need outside
tools, so they are regenerated by hand.

| Script | Makes | Needs |
|---|---|---|
| `scripts/test_all.sh` | runs every check available locally | Rust, Python |
| `scripts/gen_keys_rs.py`, `gen_keys.py` | `src/keys.rs`, `python/brightkiln/keys.py`, `docs/keys.md` (`--check` to verify) | Python |
| `scripts/gen_header.sh`, `check_header.sh` | `include/brightkiln.h` | cbindgen |
| `scripts/mac_check_5b2.py` | nothing: a hand check of 0.31's windows on a real screen (the window demo's tour in both loops and both window kinds, and fast mode changes), printing PASS or FAIL | the release library, a display |
| `scripts/gen_mp3_tables.py`, `gen_mp3_window.py` | `src/audio/mp3_tables.rs`, `mp3_window.rs` (the numbers MP3 needs that have no formula; see [the audio guide](docs/audio.md#where-the-numbers-come-from)) | `minimp3.h`, gcc, numpy |
| `scripts/gen_filter_reference.py` | `src/audio/effects_reference.rs` (filter responses from scipy, for the tests) | numpy, scipy |
| `scripts/make_audio_fixtures.py`, `make_mp3_fixtures.py` | the audio test files in `tests/assets/audio/` | ffmpeg (with libmp3lame), numpy |

## Testing

Run everything available locally: `sh scripts/test_all.sh`

| Layer | What | Where |
|---|---|---|
| Unit | clipping, blending (`div255` exhaustive), shapes, size limits | `src/*.rs` |
| Present path | optimised framebuffer-to-window conversion equals the original algorithm for any size/scale | `tests/present.rs` |
| Golden images | shapes / text / alpha blits vs stored PNGs; diffs saved to `target/golden-failures` | `tests/golden.rs` (`BRIGHTKILN_UPDATE_GOLDEN=1` to regenerate) |
| Property | no panics on any `i32`; drawing stays inside its bounding box; PNG round-trip | `tests/properties.rs` (proptest) |
| FFI abuse | null handles, absurd sizes/lengths, bad UTF-8, random call sequences | `tests/ffi.rs` |
| Decoder robustness | mutated PNG/fonts, decompression-bomb headers | `tests/decode_robust.rs` |
| C ABI | real C program built against the generated header | `tests/c/abi_smoke.c` |
| Audio from C and Python | the same samples and bytes as the Rust API (bit for bit) for synthesis, editing, WAV, the mixer with effects, and the soundboard; a sine against libm and Python's `math`; WAV files against Python's `wave`; the low-pass against scipy; freed, forged and wrong-kind handles, double frees, stale ids, threads (one mixer from four threads; a free during a render), random call sequences, leaks | `tests/ffi_audio.rs`, `tests/c/audio_smoke.c`, `python/tests/test_audio.py`, `examples/audio_reference.rs` |
| Streaming | every format read in pieces gives exactly the samples of a whole decode, seeks land on the exact frame; a stream voice sounds exactly like the file loaded and played (options, loops, seeks, any block size); underruns, damaged and cut files, threads, misuse; the same from C and Python (a WAV stream also against values read by hand and by Python's `wave`) | `src/audio/stream_tests.rs`, `tests/ffi_audio.rs`, `tests/c/audio_smoke.c`, `python/tests/test_audio.py` |
| Gamepads | the core against a plain model (events and polling agree, deadzones, slots, ids, overflow, removal, rumble, virtual pads); mappings and mapping text; the macOS (IOKit), Linux (evdev) and Windows (XInput) backends against fakes, including a replay of a recorded Xbox pad, hot-plug and leaks; declarations checked against the SDK, kernel and MinGW-w64 headers; the C and Python APIs with virtual pads | `src/gamepad/`, `tests/c/gamepad_smoke.c`, `python/tests/test_gamepad.py`, `scripts/check_*_decls.sh` |
| Python | validation, error mapping, hypothesis, window + input under Xvfb | `python/tests` |
| GPU vs software | the headless wgpu renderer must match the software renderer: pixel-exact for every opaque shape (rects, lines, circles, polygons, outlines, sprites), within rounding for translucent blends. Includes near-tie cases at huge radii. Runs on a software Vulkan driver in CI and on Metal locally | `tests/gpu_golden.rs` (`--features gpu`) |
| Audio decoding and synthesis | decoding WAV (PCM, float, A-law, µ-law, IMA and Microsoft ADPCM), AIFF/AIFF-C, CAF, FLAC, Ogg Vorbis and MP3 (MPEG-1, 2 and 2.5 Layer III, all nine sample rates; MP3 matches ffmpeg to float rounding, about 2e-6, on 17 files made by an encoder, with gapless trimming from the Xing/LAME header), each checked against reference data (lossless formats sample-exact; ADPCM identical to ffmpeg's output; Vorbis within 5e-7 of ffmpeg's decode, sample-aligned with it, and checked against the true tones the files were made from; the Ogg container, checksums and multi-page packets tested separately); a test-only FLAC encoder covering every channel mode, bit depth, block size and rate code; damaged and truncated files; resampling (pitch, level, anti-aliasing), synthesis (pitch and harmonics of each wave, noise spectra, envelopes), analysis (FFT, pitch) | `src/audio/`, `tests/assets/audio/`, `scripts/make_audio_fixtures.py`, `fuzz/fuzz_targets/decode_audio.rs` |
| Sound output | the platform-independent core (a lock the audio thread only tries, a silent block when it is busy, panic and poisoning, real-time pacing, start and stop); the macOS CoreAudio and Windows WASAPI glue against fakes that check call order, structure sizes, format and cleanup after every failure; ALSA against the real libasound (`null` and `file` devices: the file holds exactly the mixer's sound) and a fake for its error paths; declarations compiled against ALSA's and MinGW-w64's headers; CoreAudio run by hand on a Mac (built-in output at 48 kHz, stereo, 512-frame blocks at real-time pace, no lost blocks, pan moving the right way) | `src/audio/output.rs`, `coreaudio.rs`, `alsa.rs`, `wasapi.rs`, `scripts/check_*_decls.sh` |
| Effects | filters against scipy (`butter`, `iirpeak`, `iirnotch`, `bilinear`; impulse, step and magnitude) and against their transfer functions computed separately; exact echoes, chorus delays, compressor curve and time constants, waveshaper values; reverb decay measured by Schroeder integration; extreme settings and random changes stay finite; no clicks on any change; identical sound in any block size; deliberate breakages | `src/audio/effects.rs`, `effects_tests.rs`, `scripts/gen_filter_reference.py` |
| Mixer and soundboard | exact numbers: a bit-exact copy at unit settings, the pan law, pitch measured and compared with the ideal sine, fades and ramps sample by sample, identical sound however the blocks are sized, voice stealing, buses, the limiter; layouts written, read, refused and loaded from real files; random call sequences; more than 50 deliberate breakages | `src/audio/mixer.rs`, `soundboard.rs`, `json.rs` |
| Audio guide | every Rust example in `docs/audio.md` is compiled and run as a doctest, so the guide cannot go stale | `cargo test` |
| Timers | the scheduler against a plain model for any sequence of adds, cancels, clock advances and polls; one-shot and repeating timers, late timers skipping missed ticks, ordering, cancelling, limits, huge delays; the Python side with a manual clock (callbacks, events, exceptions, timers made inside callbacks) and the default timer inside `event.get()` and `run()` loops with real windows; C checks | `src/timers.rs`, `tests/properties.rs`, `python/tests/test_timers.py`, `python/tests/test_timer_loops.py`, `tests/c/abi_smoke.c` |
| Keyboard, mouse and focus input | the key table (every winit key mapped once, unique codes and names, classic codes unchanged, Python and docs generated from it); typed text, repeats, modifiers, state, relative motion, wheel, enter/leave, drops and focus loss in unit tests; real synthetic key, mouse, wheel, text and focus input on both the software and GPU windows (every key group, held and released); state is current inside `run()` callbacks; C key table and state queries | `src/keys.rs`, `src/display.rs`, `python/tests/test_keys.py`, `python/tests/test_input.py`, `tests/c/abi_smoke.c`, `tests/c/run_smoke.c` |
| Documentation | every example in `docs/` is run (windows and GPU ones with a frame budget; the C one is compiled and run); every link resolves; every public function, method and constant is described in the reference; every public member has a docstring | `python/tests/test_docs.py`, `python/tests/docs_runner.py` |
| Callback main loop | frames keep coming and a resize requested mid-run is reported; pacing; pixels on the real screen are correct after resizing a running window; callback exceptions propagate; polling still works afterwards; C function-pointer API for both windows | `tests/gpu_window.rs`, `python/tests/test_run.py`, `python/tests/test_demos.py`, `tests/c/run_smoke.c` |
| GPU text | `Font.draw` / `Canvas::draw_text` place every glyph exactly where the software renderer does, across sizes, scripts, clipping, extreme positions, bad sizes and a glyph atlas that overflows and resets | `tests/gpu_golden.rs`, `python/tests/test_gpu.py` |
| Python GPU API | the same `bk.draw` calls give identical pixels on a `Surface` and a `gpu.Canvas`; images, errors, lifetimes; a window driven from Python shows correct screen pixels; a C smoke test of the `bk_gpu_*` ABI | `python/tests/test_gpu.py`, `test_gpu_window.py`, `tests/c/gpu_smoke.c` |
| GPU window | window opens, presents and reopens (smoke test); the captured X screen matches the software renderer at 1:1, 2x, downscaled and odd sizes | `tests/gpu_window.rs`, `python/tests/test_gpu_screen.py` |
| Screen pixels | real X-screen readback after `flip()` at 1:1, 2x and downscaled window sizes (Linux/Xvfb) | `python/tests/test_screen.py` |
| Windows and displays | follow sizes and scale math, size limits, window and vsync modes, video-mode sorting (unit); C display and GPU display smoke tests (follow, modes, monitors, several windows, one `run()` for all, cursors, drops, fast mode changes); several windows polled and run, routing, close buttons, GPU context sharing, cursors, real XDND drops, held mode changes, the window demo and its tour (Linux/Xvfb) | `src/window_size.rs`, `src/display.rs`, `src/cursor.rs`, `tests/c/display_smoke.c`, `tests/c/gpu_display_smoke.c`, `python/tests/test_window.py`, `test_run_many.py`, `test_cursor_drop.py`, `test_mode_change.py`, `test_window_demo.py` |
| Fuzzing (CI, nightly) | libFuzzer on image decode, audio decode (every format), font load, draw ops | `fuzz/` |
| Miri / ASan / coverage / cargo-deny | see `.github/workflows/ci.yml` | CI |

`cargo run --release --no-default-features --example bench` prints software-renderer timings,
including before/after numbers for the `flip` conversion at 1x, 1.33x and 2x (Retina) window sizes.

## License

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

## Known limits

- The GPU renderer is not a default feature: build with `--features gpu`. It draws rectangles and outlines, image
  sprites, lines (plain and thick), circles and rings, even-odd polygons and text, offscreen or in a window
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
- Text (software and GPU) has no kerning, subpixel positioning or complex shaping.
- A world of any hierarchy depth saves and loads (world text and every data format, flat or with prefabs) without
  recursion. Indented output (world text, pretty JSON and XML) grows with the square of the depth, though: for
  hierarchies thousands of entities deep, write compact JSON, compact XML or the binary form. An `at` edit of a
  prefab child d levels down is written with its full path of d steps, so edits at every level of a deep prefab
  also grow with the square of the depth. The physics and particle syncs compute world transforms once per pass
  (linear in the hierarchy), except that a body moved by physics under another body moved earlier in the same
  pass, deep down a chain, can make the stretch between them be computed again.
- Pinned `image =0.25.2` so it builds on older Rust; loosen on a current toolchain.
- The callback loop never uses timer-based waiting: macOS may not fire timers while a window is held, so it always polls and
  paces frames by sleeping after each one.
- On macOS, borderless fullscreen is the instant kind on the current desktop (menu bar and dock hidden), not a
  fullscreen desktop of its own: winit 0.29 deadlocks when macOS refuses a system fullscreen entry, which an animated
  borderless change could trigger. Exclusive fullscreen and the title bar's fullscreen button still use the system's
  animated fullscreen, so brightkiln spaces those out across all its windows (a second apart, none during another);
  that lowers the risk but cannot remove it until brightkiln moves to winit 0.30.
- On macOS, exclusive fullscreen asked for by a polled window after a `run()` loop has ended in the same program
  does not finish (winit 0.29 keeps that loop's exit), and the window then stays fullscreen. Polling alone and
  `run()` alone are fine; this too goes away with winit 0.30.
- On macOS a *polling* loop (`events()` + `flip()`) freezes while you drag a window edge, because the OS blocks it. The callback
  loop, `run()`, is built to avoid that: it keeps drawing during the drag. It is tested on Linux for frames, events, resizing
  and screen pixels; the macOS drag itself still needs checking by hand (`gpu_bounce -- --run`, or `python/bounce_gpu.py`).
- Gamepads have been checked on real hardware only on macOS (an Xbox Wireless Controller over Bluetooth). The Linux
  (evdev) and Windows (XInput) backends, and their rumble, are tested against fakes only; on Linux no pad is marked
  known until one is checked. The PlayStation and Switch Pro tables are written from those pads' declared HID usages
  and the kernel's layout, not checked on a pad (a mapping text fixes one that is wrong). On macOS only the Xbox
  Wireless Controller rumbles. XInput gives no pad names, USB ids or Guide button.
- Sound output has been run on real hardware only on macOS (a Mac's built-in output at 48 kHz, stereo, 512-frame blocks at real-time pace, no lost blocks, pan moving the right way); still unchecked there: headphones
  plugged in mid-play, and devices at 44.1 or 96 kHz. ALSA and WASAPI have not yet been run on a real sound card or on Windows.

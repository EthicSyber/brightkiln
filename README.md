# brightkiln

A Rust graphics and game-engine core, exported over a stable C ABI so it can be used from any
language, with a Python API on top. It currently provides a software-rendered `Surface`, 2D drawing,
image loading/saving, TrueType text, a window with keyboard and mouse input, and a test suite built
to keep all of that honest. A GPU backend, entity/physics layer, 3D, and editor tools are planned.

```
cargo build --release                      # X11 window support on Linux by default
cargo build --release --features wayland   # needs rustc >= 1.79
python3 python/bounce.py                   # interactive demo (arrows, click, Esc)
```

Linux build deps: `libx11-dev libx11-xcb-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev`

## Main loop: polling or callbacks

Two styles, same windows. **Polling** is the pygame-style loop: `events()`, draw, `flip()`. **Callbacks** hand the loop to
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

## GPU from Python

Build the library with GPU support (`cargo build --release --features gpu`), then the same `bk.draw` calls work on a
GPU `Canvas`, with the same pixels as the software `Surface`:

```python
import brightkiln as bk

win = bk.gpu.Window((800, 600), "demo")      # one window at a time, on the main thread
sprite = win.image(bk.image.load("player.png"))
font = bk.Font("DejaVuSans.ttf")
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

## Documentation

- [Tutorial](docs/tutorial.md): from a first picture to a small game, with the GPU at the end. Every example is
  run by the test suite.
- [Reference](docs/reference.md): every function, class and constant of the Python package.
- [Keys](docs/keys.md): all 194 keys with their constants, codes and names.
- [C API](docs/c-api.md): using the library from C and other languages.

## Python

```python
import brightkiln as bk

screen = bk.display.set_mode((640, 480), "demo")
font = bk.Font("DejaVuSans.ttf")
bk.draw.circle(screen, (240, 170, 60), (320, 240), 40, 3)
bk.draw.polygon(screen, (80, 200, 140), [(10, 10), (120, 20), (60, 90)])
font.draw(screen, "hello", (20, 400), 32)
sprite = bk.image.load("player.png"); screen.blit(sprite, (100, 100))
bk.display.flip()
```

## C

`include/brightkiln.h` is generated (`scripts/gen_header.sh`) and checked in CI; see `tests/c/abi_smoke.c`.
Functions are prefixed `bk_`, types `Bk`. Every function returns `0` or a negative `BK_ERR_*`; handles are
opaque; nothing unwinds across the ABI.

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
| Python | validation, error mapping, hypothesis, window + input under Xvfb | `python/tests` |
| GPU vs software | the headless wgpu renderer must match the software renderer: pixel-exact for every opaque shape (rects, lines, circles, polygons, outlines, sprites), within rounding for translucent blends. Includes near-tie cases at huge radii. Runs on a software Vulkan driver in CI and on Metal locally | `tests/gpu_golden.rs` (`--features gpu`) |
| Audio (Rust API so far) | decoding WAV (PCM, float, A-law, µ-law, IMA and Microsoft ADPCM), AIFF/AIFF-C, CAF, FLAC, Ogg Vorbis and MP3 (MPEG-1, 2 and 2.5 Layer III, all nine sample rates; MP3 matches ffmpeg to float rounding, about 2e-6, on 17 files made by an encoder, with gapless trimming from the Xing/LAME header), each checked against reference data (lossless formats sample-exact; ADPCM identical to ffmpeg's output; Vorbis within 5e-7 of ffmpeg's decode, sample-aligned with it, and checked against the true tones the files were made from; the Ogg container, checksums and multi-page packets tested separately); a test-only FLAC encoder covering every channel mode, bit depth, block size and rate code; damaged and truncated files; resampling (pitch, level, anti-aliasing), synthesis (pitch and harmonics of each wave, noise spectra, envelopes), analysis (FFT, pitch) | `src/audio/`, `tests/assets/audio/`, `scripts/make_audio_fixtures.py`, `fuzz/fuzz_targets/decode_audio.rs` |
| Timers | the scheduler against a plain model for any sequence of adds, cancels, clock advances and polls; one-shot and repeating timers, late timers skipping missed ticks, ordering, cancelling, limits, huge delays; the Python side with a manual clock (callbacks, events, exceptions, timers made inside callbacks) and the default timer inside `event.get()` and `run()` loops with real windows; C checks | `src/timers.rs`, `tests/properties.rs`, `python/tests/test_timers.py`, `python/tests/test_timer_loops.py`, `tests/c/abi_smoke.c` |
| Keyboard, mouse and focus input | the key table (every winit key mapped once, unique codes and names, classic codes unchanged, Python and docs generated from it); typed text, repeats, modifiers, state, relative motion, wheel, enter/leave, drops and focus loss in unit tests; real synthetic key, mouse, wheel, text and focus input on both the software and GPU windows (every key group, held and released); state is current inside `run()` callbacks; C key table and state queries | `src/keys.rs`, `src/display.rs`, `python/tests/test_keys.py`, `python/tests/test_input.py`, `tests/c/abi_smoke.c`, `tests/c/run_smoke.c` |
| Documentation | every example in `docs/` is run (windows and GPU ones with a frame budget; the C one is compiled and run); every link resolves; every public function, method and constant is described in the reference; every public member has a docstring | `python/tests/test_docs.py`, `python/tests/docs_runner.py` |
| Callback main loop | frames keep coming and a resize requested mid-run is reported; pacing; pixels on the real screen are correct after resizing a running window; callback exceptions propagate; polling still works afterwards; C function-pointer API for both windows | `tests/gpu_window.rs`, `python/tests/test_run.py`, `python/tests/test_demos.py`, `tests/c/run_smoke.c` |
| GPU text | `Font.draw` / `Canvas::draw_text` place every glyph exactly where the software renderer does, across sizes, scripts, clipping, extreme positions, bad sizes and a glyph atlas that overflows and resets | `tests/gpu_golden.rs`, `python/tests/test_gpu.py` |
| Python GPU API | the same `bk.draw` calls give identical pixels on a `Surface` and a `gpu.Canvas`; images, errors, lifetimes; a window driven from Python shows correct screen pixels; a C smoke test of the `bk_gpu_*` ABI | `python/tests/test_gpu.py`, `test_gpu_window.py`, `tests/c/gpu_smoke.c` |
| GPU window | window opens, presents and reopens (smoke test); the captured X screen matches the software renderer at 1:1, 2x, downscaled and odd sizes | `tests/gpu_window.rs`, `python/tests/test_gpu_screen.py` |
| Screen pixels | real X-screen readback after `flip()` at 1:1, 2x and downscaled window sizes (Linux/Xvfb) | `python/tests/test_screen.py` |
| Fuzzing (CI, nightly) | libFuzzer on image decode, font load, draw ops | `fuzz/` |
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

The DejaVu Sans font in `tests/assets/` is used only by the tests and keeps its own permissive license
(`tests/assets/DejaVu-LICENSE.txt`).

## Known limits

- The GPU backend is in progress. Today (`--features gpu`, Rust API only) it renders rectangles and outlines, image sprites,
  lines (plain and thick), circles and rings, and even-odd polygons offscreen and reads them back, matching the software
  renderer pixel for pixel. GPU text uses the same glyph rasterizer (`swash`) and layout as software, so text lines up pixel for pixel. There is no
  kerning, subpixel positioning or complex shaping yet.
  The window path is still software. Large software alpha blits cost about 1 ns/pixel on an M4.
- Pinned `image =0.25.2` so it builds on older Rust; loosen on a current toolchain.
- The callback loop never uses timer-based waiting: macOS may not fire timers while a window is held, so it always polls and
  paces frames by sleeping after each one.
- On macOS a *polling* loop (`events()` + `flip()`) freezes while you drag a window edge, because the OS blocks it. The callback
  loop, `run()`, is built to avoid that: it keeps drawing during the drag. It is tested on Linux for frames, events, resizing
  and screen pixels; the macOS drag itself still needs checking by hand (`gpu_bounce -- --run`, or `python/bounce_gpu.py`).
- Only common keys are mapped; no audio or gamepads yet; text has no kerning or complex shaping.

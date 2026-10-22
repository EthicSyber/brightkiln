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
  renderer pixel for pixel. GPU text uses the same glyph rasterizer and layout as software, so text lines up pixel for pixel. That rasterizer still
  depends on the unmaintained `ttf-parser` crate (tracked in `deny.toml`); replacing it is next.
  The window path is still software. Large software alpha blits cost about 1 ns/pixel on an M4.
- Pinned `image =0.25.2` / `fontdue =0.9.2` so it builds on older Rust; loosen on a current toolchain.
- On macOS the window pauses while you drag its edge (the OS blocks the event loop); it redraws on release. This needs a
  callback-driven event loop rather than polling, and applies to both the software and the GPU window.
- Only common keys are mapped; no audio or gamepads yet; text has no kerning or complex shaping.

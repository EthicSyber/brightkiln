# The demos

Small whole programs, a folder for each area. Each demo is one program in three languages, `<name>.rs`, `<name>.c` and
`<name>.py`, beside the files it reads. The three do the same things, and run without a window they write the same files,
byte for byte, on the same machine (the tests compare them), so any of them can be read as the reference for the others.

From the root of a clone of the repository, after `cargo build --release` (`--features gpu` for the GPU windows):

```sh
python3 demos/windows/sprite_demo.py               # Python (it loads the library from target/release)
cargo run --release --example sprite_demo          # Rust: the demo's name (add --features gpu for a GPU window)

# C, on Linux and the Mac (add -DBK_GPU for a GPU window, with the library built with --features gpu)
cc -O2 -ffp-contract=off -Iinclude demos/windows/sprite_demo.c -Ltarget/release -lbrightkiln -lm -o sprite_demo
LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release ./sprite_demo
```

`-ffp-contract=off` keeps the C compiler from joining a multiplication and an addition into one rounding (ARM compilers
do), which Rust and Python never do: without it a demo works, but its files can differ in the last bit.

## The list

| Demo | Shows | In |
|---|---|---|
| `windows/bounce` | a bouncing ball: the callback loop beside the polling loop (arrows, click, Esc) | Rust, C, Python |
| `windows/bounce_gpu` | the same in a GPU window | Rust, C, Python |
| `windows/window_demo` | window modes, exclusive fullscreen, following surfaces, vsync, a second window, cursors, dropped files | Rust, C, Python |
| `windows/sprite_demo` | an animated sprite sheet: walking, flipping, spinning, fading, clipping, drawing into an image | Rust, C, Python |
| `input/input_demo` | everything the library reports from the keyboard, the mouse and the window | Rust, C, Python |
| `input/gamepad_demo` | connected pads and their live state (`--virtual`: no pad needed) | Rust, C, Python |
| `input/actions_demo` | a game read through input actions, with a controls screen | Rust, C, Python |
| `collision/collide_demo` | collision and physics: a platformer and a top-down room, with a debug view | Rust, C, Python |
| `tiles/tilemap_demo` | a scrolling tile-map platformer through a following, zooming camera (its level: `tilemap_level.txt`) | Rust, C, Python |
| `particles/particles_demo` | a fountain, a carried torch, explosions and snow, with replays (its effects: `presets/`) | Rust, C, Python |
| `ui/ui_demo` | a settings panel with every kind of widget beside a game in a viewport, with a HUD (its light theme: `themes/`) | Rust, C, Python |
| `ui/editor_demo` | tool panels: a docked level editor over an ECS world, with an outliner, an inspector and a second view | Rust, C, Python |
| `ecs/ecs_demo` | an arena game built on the ECS: systems, syncs, hierarchy, save and load | Rust, C, Python |
| `audio/audio_demo` | effects from where they happen, streamed music, buses, a hum that follows you, drum pads | Rust, C, Python |
| `audio/sound_demo` | an arpeggio and a beat through the default output: whether sound works here (`--silent`: no sound card needed) | Rust, C, Python |
| `data/data_demo` | a level-data browser: JSON, CSV and XML files, streaming, broken files, a saved world | Rust, C, Python |
| `imaging/image_lab` | every image format, operations, a pipeline and a batch run, with no window | Rust, C, Python |
| `web/page_lab` | a web page read, searched, checked, cleaned and written: links, styles, a stream, encodings, addresses, with no window (its page: `page.html`; C needs `-DBK_HTML`) | Rust, C, Python |
| `web/site_lab` | a small café's website built from Markdown, JSON, templates and painted pictures, a guest book cleaned, every link followed; then how its pages look on a screen, a phone in the dark and paper, with no window (its sources: `cafe/`; C needs `-DBK_HTML` and `-lm`) | Rust, C, Python |
| `num/firing_lab` | twelve hours of a kiln's three thermometers worked through: a t test, a Fourier transform, a regression, an integral, 140 equations and five charts, with no window (C needs `-lm`) | Rust, C, Python |
| `num/kiln_design` | a kiln planned before it is built: its wall as shapes and triangles, the heat through it, a firing with its controller, the log filtered and fitted, and the cheapest wall within limits, with four charts and no window (C needs `-lm` and `-ffp-contract=off`) | Rust, C, Python |
| `text/text_lab` | styles, wrapping, hit testing, a renderer of its own, Unicode, with no window | Rust, C, Python |
| `editor/editor_lab` | the image editor's library end to end, with no window | Rust, C, Python |
| `editor/image_editor` | the image editor app: its window, or its demo script (`image_editor.txt`) run with `--script OUT` | Rust, C, Python |

`common/` holds what the demos with a window share, once in each language: `demo_common` has their options, the frame
counter, drawing on either renderer, the two main loops and the runs without a window; `ball` is the two bounce demos'
ball and `pads` names a gamepad's buttons. Their options:

- `--poll`: the polling loop instead of the callback loop. On a Mac a polling loop freezes while you hold the window.
- `--gpu`: a GPU window.
- `--frames N`: quits after N frames; `--fps N`: the callback loop's rate; `--log-stalls`: prints every pause over 100 ms.
- `--out FOLDER`: no window. The demo plays on a fixed step and writes what it drew (PNG files) and what it did
  (`log.txt`) into the folder: the files the tests compare. Several play a script, the text file beside them
  (`actions_demo.txt`): keys, clicks, pad buttons and when to take a picture, the same file for the three languages.
  `demo_common.py`'s `play` lists its words. The audio demos also write what would have been heard (WAV files). (The labs take the folder as their only argument.)

`examples/` keeps what is not a demo: the bench and the programs that write reference files for the tests.

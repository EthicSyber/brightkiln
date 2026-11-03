# Roadmap

What comes next for brightkiln: gameplay foundations (collision, world, effects), then the tool side (a GUI toolkit,
ECS), then 3D and an editor. Every version ships from Rust, C and Python with tests, docs and a demo, in-house with no
new licensed dependencies.

- **0.25.0, 2D collision and physics**: 1 shapes and narrow phase, 2 spatial grid + move-and-slide, 3 C API + Python,
  4 docs + demo, 5 stretch: rigid bodies, layers/masks.
- **0.26.0, 2D camera and tilemaps**: 1 camera (scroll, zoom, follow, shake), 2 tile layers on both renderers,
  3 C + Python, 4 docs + demo, 5 stretch: tile collision with 0.25, parallax.
- **0.27.0, particles** (done): 1 emitters core, 2 GPU/software drawing, 3 C + Python, 4 docs + demo, 5 stretch in
  three parts: 5a presets as text, like bindings text (done); 5b particles colliding with a spatial grid or tile
  collider (dying or bouncing; done); 5c round-to-nearest software blending, then the version bump (done).
- **0.28.0, UI core** (done): brightkiln's own GUI toolkit, drawn by brightkiln on every target (game HUDs and menus, over
  2D or 3D scenes, tool and editor panels). A retained widget tree as the core; widgets emit a renderer-independent
  draw list (shapes, text, images) that a Surface, a GPU Canvas or later a 3D scene draws. 1 core: widget tree, draw
  list, layout (rows, columns, grids, anchors) with DPI scaling, button and label, preceded by 1a: an in-house
  TrueType font maker (`fontgen`) and brightkiln's own font, bk_sans, built in; 2 slider, checkbox, text input,
  focus and keyboard/mouse/gamepad navigation through the actions layer, a viewport widget that shows a
  render-to-texture target and passes input through; 3 C + Python; 4 docs + demo, and rework the actions demo's
  controls screen with the widgets; 5 stretch: themes as text (like presets and bindings; done), an immediate-style helper
  (`if ui.button(...)`) over the retained core, then the version bump (done).
- **0.29.0, UI advanced** (done): docking and splittable panels, tabs, floating windows; virtualized trees, lists and tables
  (outliners, asset browsers); full text editing (selection, clipboard, undo, IME); property inspectors bound to data;
  widget animation and transitions for game menus.
- **0.30.0, ECS** (done): entities with generations, sparse-set components (Rust types and runtime ones), queries
  with change detection, commands, ordered systems on the fixed step, events, a hierarchy with transform propagation,
  world text, built-in components with syncs to physics, animation, particles and the camera, sprite drawing, and an
  entity inspector and outliner for editors; with an ECS demo game and the editor demo rebuilt on it.
- **Later**: 3D; node graphs, curves and timelines with it; then an editor built on the UI.

Each version's pieces are agreed at its start. Done versions are in [CHANGELOG.md](CHANGELOG.md).

CI on GitHub Actions is off until next month (usage limit); until then, `scripts/test_all.sh` passing on the
maintainer's Mac is the bar for every piece.

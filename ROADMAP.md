# Roadmap

What comes next for brightkiln: gameplay foundations (collision, world, effects), then the tool side (UI, ECS), then
3D and an editor. Every version ships from Rust, C and Python with tests, docs and a demo, in-house with no new
licensed dependencies.

- **0.25.0, 2D collision and physics**: 1 shapes and narrow phase, 2 spatial grid + move-and-slide, 3 C API + Python,
  4 docs + demo, 5 stretch: rigid bodies, layers/masks.
- **0.26.0, 2D camera and tilemaps**: 1 camera (scroll, zoom, follow, shake), 2 tile layers on both renderers,
  3 C + Python, 4 docs + demo, 5 stretch: tile collision with 0.25, parallax.
- **0.27.0, particles** (done): 1 emitters core, 2 GPU/software drawing, 3 C + Python, 4 docs + demo, 5 stretch in three parts:
  5a presets as text, like bindings text (done); 5b particles colliding with a spatial grid or tile collider (dying or
  bouncing; done); 5c round-to-nearest software blending, then the version bump (done).
- **0.28.0, UI widgets**: 1 layout + button/label, 2 slider, checkbox, text input, focus and keyboard/pad navigation,
  3 C + Python, 4 docs + rework the actions demo's controls screen with them, 5 stretch: themes.
- **0.29.0, ECS**: design first, informed by the game code of 0.25–0.28; then store, queries, systems.
- **Later**: 3D, then an editor.

Each version's pieces are agreed at its start. Done versions are in [CHANGELOG.md](CHANGELOG.md).

CI on GitHub Actions is off until next month (usage limit); until then, `scripts/test_all.sh` passing on the
maintainer's Mac is the bar for every piece.

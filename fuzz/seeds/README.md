# Seed inputs

Starting inputs for fuzz targets whose inputs are slow to find from nothing (each run of `editor_app` builds a whole
app). Pass a target's folder after its corpus folder, which libFuzzer then grows:

```sh
cargo fuzz run editor_app fuzz/corpus/editor_app fuzz/seeds/editor_app -- -detect_leaks=0 -max_total_time=1800
```

- `editor_app`: app scripts (a first byte of 0, then the lines: the demo's and the editor guide's worked script) and
  user actions (4 bytes each); `text-fields-*` (4c2b2) lean on the target's own labels and text area.
- `session_script`: session scripts as text (a first byte of 0, then a script editor_lab writes) and random sessions
  (an odd first byte).
- `ui_events`: event sequences (4 bytes each); `text-fields-*` (4c2b2) lean on the text fields' events (labels'
  texts and widths, alignment, placeholders, compositions, window focus, caret theme keys, arrows with modifiers).
- `text_layout`: span headers (a first byte giving the span count, 13 bytes each) and mixed text: Latin with
  kerning pairs, accents, Cyrillic and Greek, CJK, emoji sequences and flags, Devanagari, Hebrew and Arabic,
  controls and invisible characters.

- `fontgen_source` (0.35 5a): glyph text: bk_sans's whole source, excerpts leaning on accents and marks below,
  flips and mixed glyphs, nested uses, and a short source with bad uses (a cycle, a mark without its anchor).
- `font_face`, `font_raster` (0.35 5a): bk_sans.ttf with its composites (`font_raster`'s with a first byte picking
  13, 20.25 and 48 px).

They were made by a short script from `examples/image_editor.txt`, `docs/editor.md` and editor_lab's output, with
random bytes from a fixed seed; any input is valid, so they never go stale, only less useful.

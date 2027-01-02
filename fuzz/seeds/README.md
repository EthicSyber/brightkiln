# Seed inputs

Starting inputs for fuzz targets whose inputs are slow to find from nothing (each run of `editor_app` builds a whole
app). Pass a target's folder after its corpus folder, which libFuzzer then grows:

```sh
cargo +nightly fuzz run -O editor_app fuzz/corpus/editor_app fuzz/seeds/editor_app -- -detect_leaks=0 -max_total_time=1800
```

- `editor_app`: app scripts (a first byte of 0, then the lines: the demo's and the editor guide's worked script) and
  user actions (4 bytes each); `text-fields-*` (4c2b2) lean on the target's own labels and text area,
  `text-00` to `text-14` (0.36 3b2) on the Text dialog.
- `session_script`: session scripts as text (a first byte of 0, then a script editor_lab writes) and random sessions
  (an odd first byte).
- `ui_events`: event sequences (4 bytes each); `text-fields-*` (4c2b2) lean on the text fields' events (labels'
  texts and widths, alignment, placeholders, compositions, window focus, caret theme keys, arrows with modifiers).
  `hidden-grid-new-scale` (0.36 2x) is the input that found thumbnail copies kept past a new scale by a grid not
  laid out.
- `stroke_outline`: `straight_back` (0.36.1) is the input that found round joins cancelling a line that turns straight back.
- `parse_html` (0.37 3b): a byte of options and one for the encoding, then a page: SVG, text elements, markup, a declared
  encoding.
- `html_tree` (0.37 3c): a byte of options and one for the element to refill, then a page: misnested formatting, a table with
  things to move out of it, SVG and MathML, a select, templates and framesets.
- `parse_css` (0.37 3d): a byte of options, then a style sheet: nesting, at-rules, custom properties, odd numbers and escapes.
- `css_select` (0.37 3d): a byte of options, a selector on a line of its own, then the page (XML when the byte is odd): lists
  in lists, `:has()`, counting, forms, languages and directions, a template.
- `parse_url` (0.37 3e): a byte of options, then a URL, a base and a value to change parts to, with a byte 1 between: paths with
  dots, a user and a port, files with drives, IPv4 and IPv6, host names in several scripts.
- `web_template` (0.38 2): a template, two components `a` and `b` and a value, with a byte 1 between: loops, slots, a whole page,
  addresses, expressions.
- `web_formula` (0.40 12): a byte, then the text of a formula if four divides it, or else the numbers of TeX's parts, one a byte.
- `web_markdown` (0.38 4): a byte of settings, then the text: lists in quotations, emphasis and links, definitions, tables with bare
  links and task lists, code and HTML.
- `web_site` (0.38 5): a byte of settings, then threes of address, source and text with a byte 1 between; a source that starts with `!`
  makes a file.
- `web_make_ffi_calls` (0.38 6): C calls, each a byte for the call, one for which of a kind, two texts with their lengths in front, and a
  number: pages, templates, the sanitizer, Markdown and sites with callbacks.
- `web_sanitize` (0.38 3): a byte of settings, one that picks the element around, then the text: texts that become others when they
  are read again, foreign elements, tables, addresses and styles.
- `web_cascade` (0.38 9a): a byte of settings, then a style sheet, and a page after a byte 0: layers, nested rules, `var()`, `calc()`,
  `@media` and old attributes.
- `web_cascade_ffi_calls` (0.38 9b): C calls, each a byte for the call, one for which of a kind and a text with its length in front, then
  what the call needs: pages, screens, sheets with a callback, values, rich text.
- `ora_roundtrip`: `nearly_clear_under_masks` (0.36.1), a pixel of alpha 6 whose stored colour a mask's rounding moves by 11.
- `probe_image`: `huge_gif_screen` (0.36.1), 52 bytes that ask for 244 million pixels.
- `text_layout`: span headers (a first byte giving the span count, 13 bytes each) and mixed text: Latin with
  kerning pairs, accents, Cyrillic and Greek, CJK, emoji sequences and flags, Devanagari, Hebrew and Arabic,
  controls and invisible characters.

- `text_chunks` (0.36 2b3): a 6-byte head (wrapping, rich text, the chunk sizes, the line lengths) and 80 to 480
  bytes of steps (4 bytes each), random from a fixed seed: libFuzzer's first inputs are too short to hold a step. `undo-while-composing` (2b3b)
  is the input that found an undo leaving a composition's rows behind.

- `fontgen_source` (0.35): glyph text: bk_sans's whole source, excerpts leaning on accents and marks below,
  flips and mixed glyphs, nested uses, and a short source with bad uses (a cycle, a mark without its anchor).
- `font_face`, `font_raster` (0.35): bk_sans.ttf with its composites (`font_raster`'s with a first byte picking
  13, 20.25 and 48 px).

- `text_layer` (0.35): a 28-byte head (font kind, size, line spacing, alignment, colour, placement, frame,
  span ranges), 64 bytes of text (a `fontgen` source when the head picks a built font) and CSS declarations
  separated by `|` (family `Fuzzed` names the second font).
- `text_style` (0.35): a first byte, then CSS declarations (every property, escapes, colours, and bad values).
- `decode_bkimage`, `session_script` (0.35): 0.34's text-layer files (versions 2, 3 and 4) and session script
  from `tests/assets/text_layers_034/`, and version 5 files of rich text layers (a first byte of 0 before a
  script).
- `time_zone` (0.36 4a1): POSIX rules and three zone files, after a first byte (even or odd) that says which and 8
  bytes of time.
- `num_npy` (0.39 3): four files NumPy made: a table by columns, big-endian complex numbers, one boolean, and an `.npz` file with another
  file in it.

They were made by a short script from `demos/editor/image_editor.txt`, `docs/editor.md` and editor_lab's output, with
random bytes from a fixed seed; any input is valid, so they never go stale, only less useful.

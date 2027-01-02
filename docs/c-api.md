# Using brightkiln from C (and other languages)

The core of brightkiln is a Rust library with a plain C interface, so any language that can call C can use
it. `include/brightkiln.h` is generated from the source and checked by the test suite, so it always matches
the library. This page explains the conventions and then goes area by area (text, drawing, the GPU, input and
windows, audio, gamepads and actions, sprites, collision and physics, cameras and tiles, particles, the UI, the ECS
and data formats), naming every function with runnable examples; the header has each function's own documentation.

## Building and linking

```
cargo build --release                  # add --features gpu for the GPU functions
cc -Iinclude my_program.c -Ltarget/release -lbrightkiln -o my_program
LD_LIBRARY_PATH=target/release ./my_program      # DYLD_LIBRARY_PATH on macOS
```

The GPU and window functions sit behind `#if defined(BK_GPU)` and `#if defined(BK_WINDOW)`. Compile with
`-DBK_GPU` (and `-DBK_WINDOW` for windows) to see them, against a library built with the matching features. Those for [web
documents](#web-documents) want `-DBK_HTML`.

## Conventions

- **Naming.** Functions start with `bk_`, with words separated by underscores; types are opaque handles named
  `Bk...` (`BkSurface`, `BkFont`, `BkDisplay`, `BkGpuCanvas`, ...). A renamed thing keeps its old name for one version,
  as a `#define` of the new one at the end of the header (define `BK_NO_DEPRECATED` before including it to leave them
  out). Now there are none: the last, `BK_UI_MOD_CTRL`, `_SHIFT`, `_ALT` and `_SUPER`, went in 0.38 and are `BK_MOD_CTRL`
  and so on.
- **Colours** are packed as `0xRRGGBBAA` in a `uint32_t`.
- **Status codes.** Most functions return `BK_OK` (0) or a negative `BK_ERR_*` code: `BK_ERR_NULL` (a null
  handle), `BK_ERR_PANIC`, `BK_ERR_DISPLAY`, `BK_ERR_INVALID` (a bad argument), `BK_ERR_DECODE` (bad image, sound or
  data input), `BK_ERR_GPU`, `BK_ERR_HANDLE` (a freed, never-made or wrong-kind handle: see below),
  `BK_ERR_DEVICE` (the sound card), `BK_ERR_IO` (a file), `BK_ERR_UNSUPPORTED` (a device that cannot do that,
  such as a pad that cannot rumble), `BK_ERR_LIMIT` (a size or memory limit, such as an image larger than the
  limits given) and `BK_ERR_CANCELLED` (work stopped through a control handle). Since 0.36 the audio, window,
  actions, gamepad and timer calls give the status of what went wrong rather than one code per call: decoding a
  known but unsupported format (MP4, Opus) is `BK_ERR_UNSUPPORTED`, too many timers `BK_ERR_LIMIT`, an argument
  out of range `BK_ERR_INVALID` (`bk_audio_output_start_silent` with a bad rate, a cursor grab mode that is not one
  of `BK_GRAB_*`), the sound card `BK_ERR_DEVICE`, the window system `BK_ERR_DISPLAY`. After a failure, `bk_last_error_message` copies a human-readable explanation
  into your buffer.
- **Checked handles.** Every object is a handle: a number in a table, never reused, so a freed or made-up handle
  (or one of another kind) is `BK_ERR_HANDLE` rather than a crash, and freeing one twice is an error. Each kind has a
  `*_live_handles()` call counting those not yet freed, for finding leaks: surfaces, fonts and the text engine's
  font sets, rich texts and layouts (`bk_surface_live_handles`, `bk_font_live_handles`, `bk_font_set_live_handles`,
  `bk_rich_text_live_handles`, `bk_layout_live_handles`), animations and timers (`bk_animation_live_handles`,
  `bk_timers_live_handles`), windows (`bk_display_live_handles`, `bk_gpu_window_live_handles`), GPU contexts,
  canvases and images (`bk_gpu_context_live_handles`, `bk_gpu_canvas_live_handles`, `bk_gpu_image_live_handles`),
  byte buffers the library handed out (`bk_buffer_live_handles`), and every other area's objects (audio, gamepads,
  actions, collision, cameras, tiles, particles, the UI, the ECS, data, compress and zip, imaging, arrays). A window's
  surface or canvas is a handle the window owns: `bk_surface_free` and `bk_gpu_canvas_free` refuse it
  (`BK_ERR_INVALID`), and it goes when its window is closed. Each call looks its handles up and, for most kinds,
  locks the object for the call: a few nanoseconds that matter only for the tiniest calls (`bk_surface_set_pixel`
  in a loop over every pixel costs about 12 ns more a call than before 0.36), so work on many pixels at once
  through `bk_surface_pixels`, which gives the pixels' memory directly.
  Sprite sheets (`BkSpriteSheet`) and the option structs are plain C values you own.
- **Paths** are the system's bytes, with their length (`path`, `path_len`), in and out: on Unix any bytes but NUL
  (a name that is not UTF-8 goes through as it is, where the file system takes one: Linux's do, macOS's take
  UTF-8 only and refuse others with an I/O error), on Windows UTF-8, with WTF-8's three-byte form for an unpaired
  surrogate. A path the library gives back (a browser's selection, a report's
  items) can be passed back as it came. An empty path, or one holding a NUL byte, is `BK_ERR_INVALID`; a null
  pointer with a length is `BK_ERR_NULL`. Paths inside JSON or other text documents (batch documents, scripts)
  are text, so UTF-8.
- **Constructors give a status and their handle through an `out_*` pointer**, the last argument (for example
  `bk_surface_new(w, h, &surface)`); on failure the handle is left as it was, with the reason in
  `bk_last_error_message`. Since 0.36 for every call: before, the surface, font, display, GPU, timer and animation
  constructors returned a handle or `NULL`. Calls giving text or a list give a status too, with the full length
  or count in an `out_len` / `out_count` pointer (`bk_display_monitor_name`, `bk_display_video_modes`,
  `bk_display_pressed_keys`, `bk_display_drop_path` and their `bk_gpu_window_` twins, `bk_gpu_window_vsync_modes`,
  the adapter names); pass a null buffer with capacity 0 to ask the length first.
- **Ownership.** You own what a constructor gives and release it with the matching `*_free` or `*_close`, which
  returns a status (`BK_OK` for null). Buffers the library allocates (such as encoded PNG data) are released with
  `bk_buffer_free(data, len)`, never with `free`: a pointer it did not hand out (or one freed already) is
  `BK_ERR_HANDLE`, a wrong length `BK_ERR_INVALID`, and nothing is freed then.
- **Safety.** Every function checks for null handles and bad sizes, never crashes on out-of-range coordinates,
  and never lets a panic cross into your code.
- **Threads.** Windows must be used from the main thread; several can be open at once (see [More than one
  window](#more-than-one-window)). Checked handles lock on every call, so they can be used from any thread (see
  [Audio](#audio)). The message of `bk_last_error_message` belongs to the calling thread. A settings struct read,
  changed and written back with two calls (`bk_img_doc_layer_info` then `_set_info`) can lose another thread's
  change made in between: the `_update` calls (`bk_img_doc_layer_update`, `bk_img_meta_update_fields`,
  `bk_img_anim_update_info`, `bk_physics_world_update_settings`, 0.36) write only the fields their mask names
  (`BK_IMG_LAYER_SET_*`, `BK_IMG_META_SET_*`, `BK_IMG_ANIM_SET_*`, `BK_PHYSICS_SET_*`) in one locked call, and
  `bk_img_meta_set_texts`, `_set_chunks` and `_set_segments` replace a whole list at once.
- **Version.** `bk_version()` gives the library's version as `0x00MMmmpp` (major, minor, patch), to check against the
  header you built with.
- **Long calls and cancelling.** A `BkControl` (`bk_control_new`, `_free`, `_live_handles`) holds the threads to
  use and a cancel flag that any thread may set (`bk_control_cancel`, `_reset`, `_cancelled`, `_set_threads`,
  `_threads`). The imaging calls take one (see [Imaging](#imaging)); the long data, compress, zip and ECS calls
  have `_ctl` forms taking one after their other inputs (`bk_data_parse_ctl`, `bk_data_load_ctl`, `bk_deflate_ctl`,
  `bk_inflate_ctl`, `bk_zip_reader_open_ctl`, `bk_zip_reader_read_ctl`, `bk_zip_writer_add_ctl`,
  `bk_zip_writer_save_ctl`, `bk_ecs_world_load_ctl`, and audio's `bk_audio_decode_ctl`, `bk_audio_decode_file_ctl`,
  `bk_audio_stream_open_ctl`, `bk_audio_stream_open_memory_ctl`, `bk_audio_stream_seek_ctl`), which use its flag
  only, as they run on one thread. Null is the plain call. A call given a control whose flag is set fails with `BK_ERR_CANCELLED`, and one running stops
  soon after it is set (data reads every 64 KiB of input, inflating every 256 KiB of output, deflating every 64 KiB,
  world text every 1024 lines), leaving nothing half made.

## A first program

```c
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkSurface *s = NULL;
  if (bk_surface_new(64, 64, &s) != BK_OK) return 1;
  bk_surface_fill(s, 0x102030ffu);                       /* 0xRRGGBBAA */
  if (bk_draw_circle(s, 32, 32, 10, 0xf0aa3cffu) != BK_OK) return 2;

  uint32_t px = 0;
  bk_surface_get_pixel(s, 32, 32, &px);
  printf("centre pixel: %08x\n", px);                    /* f0aa3cff */

  uint8_t *png = NULL;
  size_t len = 0;
  if (bk_surface_encode_png(s, &png, &len) != BK_OK) return 3;
  printf("encoded %zu bytes of PNG\n", len);
  bk_buffer_free(png, len);                              /* released by the library, not free() */

  bk_surface_free(s);
  return px == 0xf0aa3cffu ? 0 : 4;
}
```

## Text

`BkFont` draws UTF-8 text on a surface (`bk_font_draw`; on a GPU canvas `bk_gpu_font_draw`) and measures it
(`bk_font_measure`, which gives one line's height for empty text). `bk_font_builtin` makes brightkiln's own font,
bk_sans (ASCII, Latin-1, Latin Extended-A, Greek, Cyrillic, and common punctuation, arrows and symbols); `bk_font_load` reads any TrueType or OpenType
file from memory. Both are released with `bk_font_free`. `bk_font_builtin_data` gives the built-in font's file
itself: the bytes belong to the library and stay valid while it is loaded, so never free them.

```c
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkFont *font = NULL;
  bk_font_builtin(&font);
  BkSurface *s = NULL;
  bk_surface_new(200, 40, &s);
  if (!font || !s) return 1;

  int32_t w = 0, h = 0;
  if (bk_font_measure(font, "", 0, 16.0f, &w, &h) != BK_OK || h != 19) return 2;  /* one line at 16 px */
  const char *text = "Score: 120";
  if (bk_font_measure(font, text, 10, 16.0f, &w, &h) != BK_OK) return 3;
  printf("%s is %d x %d pixels\n", text, (int)w, (int)h);
  if (bk_font_draw(font, s, text, 10, 4, 4, 16.0f, 0xffffffffu) != BK_OK) return 4;

  size_t len = 0;
  const uint8_t *ttf = bk_font_builtin_data(&len);    /* the library's own bytes: do not free */
  if (!ttf || len < 4 || ttf[0] != 0 || ttf[1] != 1) return 5;
  BkFont *copy = NULL;
  bk_font_load(ttf, len, &copy);              /* draws exactly like the built-in font */
  if (!copy) return 6;

  bk_font_free(copy);
  bk_font_free(font);
  bk_surface_free(s);
  return 0;
}
```

### Laid-out text: font sets, rich text and layouts (0.35)

The text engine lays rich text out in lines: fonts matched as CSS matches them, synthesized bold and oblique,
kerning, fallback by grapheme cluster, wrapping by Unicode's line breaking, alignment, decorations, and hit testing
by grapheme cluster ([the text guide](text.md) shows each part from C, Rust and Python). Three handles hold it, each freed with its own `*_free` (null is ignored); a freed handle, or
one of another kind, gives `BK_ERR_HANDLE`. Every call copies what it is given, and positions are byte offsets
into UTF-8 text (an offset inside a UTF-8 sequence, or text that is not UTF-8, gives `BK_ERR_INVALID`).

- **Styles** are CSS declaration text, read strictly: `font-family`, `font-size` (`px` or `em`), `font-weight`,
  `font-style`, `font-stretch`, `color`, `line-height`, `letter-spacing`, `text-decoration` and its longhands
  (`-line`, `-color`, `-style`, `-thickness`). `bk_text_css_normalize` checks a style and gives its normal form
  (longhands in a fixed order; numbers as the shortest decimals that read back; colours as `#rrggbb[aa]` when each
  sample is a whole number of 255ths, else `color(srgb r g b / a)`).
- **Font sets** (`BkFontSet`): `bk_font_set_new` (holding bk_sans), `bk_font_set_clone` (glyph bitmaps shared),
  `bk_font_set_add_bytes` (every face of a TrueType or OpenType file or collection, under a family name of your own or the
  names its `name` table gives; consecutive face ids; nothing is added if a face fails to read), `_family_count`
  and `_family`, `_set_generic` (a CSS generic family keyword such as `serif` or `monospace` to one of the set's
  families), `_set_default_family` (what unset generics give) and `_push_fallback` (families tried for characters
  a style's families lack, before bk_sans).
- **Rich text** (`BkRichText`): `bk_rich_text_new` (text and a root style), `_clone`, `_push_span` (a byte range
  and its style; spans nest as elements do, one with the same range as another overriding it), `_set_root`,
  `_replace_range` (spans move with the text as in an editor: edges inside the range go to the new text's end, so
  typing at a span's end joins it; spans left empty go), `_text`, `_root`, `_span_count` and `_span`. A span can
  carry a tag (0.36): `bk_rich_text_push_span_tagged(rich, start, end, css, len, tag)` adds one with a number of
  yours (0 for none; a link's target in a table you keep, say), `bk_rich_text_span_tag` reads it back.
- **Layouts** (`BkLayout`, from `bk_font_set_layout(set, rich, options, len, &layout)`): options are text, `{"width": 200,
  "align": "center", "tab_size": 4}` (`width` in pixels, left out for no wrapping; `align` one of `start` or
  `left`, `end` or `right`, `center`, `justify`; tab stops every `tab_size` spaces, 8 by default). A layout owns a
  copy of its text and its set, so both may be freed first. `bk_layout_relayout` changes the options it is given
  and keeps the rest; `bk_layout_set_width` is the quick way to rewrap (below 0 for no wrapping).
  `bk_layout_size`, `_first_baseline` and `_text` describe it; `_lines` (`BkTextLine`: its bytes, box, baseline,
  `x`, `width`, hanging white space and `end_kind`, a `BK_TEXT_LINE_*`), `_glyphs` (`BkTextGlyph`) and
  `_decorations` (`BkTextDecoration`: `kind` a `BK_TEXT_UNDERLINE`, `_OVERLINE` or `_LINE_THROUGH`, `style` a
  `BK_TEXT_DECORATION_*`, its span, top, thickness and colour) fill arrays. Hit testing: `bk_layout_offset_at`
  (the nearest grapheme boundary to a point, with its affinity, `BK_TEXT_UPSTREAM` past a wrapped line's end),
  `_caret` (a rectangle one pixel wide), `_selection_rects` (one per line) and `bk_layout_span_at(layout, x, y,
  &tag, &start, &end)` (0.36: the innermost tagged span under a point, its tag and whole range, returning 1; 0 off
  the text or over untagged text; layout ignores tags). `bk_layout_draw` draws onto a
  surface; `bk_gpu_draw_layout` (`BK_GPU`) onto a GPU canvas. Layout positions are pixels from the top-left
  corner of the first line box.
- **Glyphs for your own renderer**: each `BkTextGlyph` gives its face, glyph id, size, synthesis (`oblique`
  degrees, `bold`), colour (floats 0 to 1), its cluster's byte offset and line, and its pen already rounded as
  brightkiln rounds it: `pen_x` and `quarter` (x to the nearest quarter pixel) and `pen_y` (the baseline to the
  nearest pixel). `bk_layout_glyph_bitmap` gives its coverage (`width * height` bytes, 0 to 255) with `left` and
  `top`: blend the colour at `(pen_x + left, pen_y - top)`, its alpha times the coverage, and you draw what
  `bk_layout_draw` draws. Key a cache of your own by `face_uid`, `glyph`, `size`, `quarter` and the synthesis.
  Decorations other than solid ones are drawn around their stroke: double a second stroke a thickness away,
  dots a thickness long every two, dashes three long with gaps of two, a wave of period six thicknesses and
  height three.
- The new structs end in `flags` and `reserved` fields (0 now) so later versions can add to them.

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
  BkFontSet *set = NULL;
  BkRichText *rich = NULL;
  BkLayout *layout = NULL;
  const char *text = "Hello, bold world";
  const char *root = "font-size: 20px; color: #203040";
  if (bk_font_set_new(&set) || bk_rich_text_new(text, strlen(text), root, strlen(root), &rich)) return 1;
  const char *bold = "font-weight: bold; text-decoration: underline";
  if (bk_rich_text_push_span(rich, 7, 11, bold, strlen(bold))) return 2;   /* "bold" */
  const char *options = "{\"width\": 110}";
  if (bk_font_set_layout(set, rich, options, strlen(options), &layout)) return 3;
  bk_rich_text_free(rich);  /* the layout keeps its own copies */
  bk_font_set_free(set);

  BkTextLine lines[4];
  size_t n = 0;
  if (bk_layout_lines(layout, lines, 4, &n) || n != 2) return 4;           /* wrapped after "bold " */
  printf("first line: bytes %zu to %zu, baseline %.1f\n", lines[0].start, lines[0].end, lines[0].baseline);

  size_t at = 0;
  uint32_t affinity = 0;
  if (bk_layout_offset_at(layout, 1000.0f, 5.0f, &at, &affinity)) return 5;
  if (at != lines[0].end || affinity != BK_TEXT_UPSTREAM) return 6;      /* past the first line's end */

  BkSurface *s = NULL;
  bk_surface_new(100, 60, &s);
  bk_surface_fill(s, 0xffffffffu);
  if (bk_layout_draw(layout, s, 4, 4)) return 7;
  bk_surface_free(s);
  bk_layout_free(layout);
  return 0;
}
```

### Unicode text (0.35)

Unicode 17.0's rules over UTF-8 text (byte offsets; `BK_ERR_INVALID` for text that is not UTF-8, an offset inside a
UTF-8 sequence or past the end, or a code point that is not a scalar value): `bk_unicode_graphemes` (the grapheme
cluster boundaries from 0 to the text's length), `bk_unicode_words` (word segments, `BkUnicodeSegment`, each with
`word_like` 1 for letters, numbers and connectors), `bk_unicode_line_breaks` (`BkUnicodeBreak`: where a line may
end, `mandatory` 1 after line and paragraph separators and at the end), `bk_unicode_next_grapheme`, `_prev_grapheme`,
`_next_word` and `_prev_word` (the boundaries around an offset), `bk_unicode_width` (the cells text takes in a
terminal, grapheme clusters 0, 1 or 2 wide; ambiguous characters wide when asked) and `bk_unicode_char_width` (one
code point as `wcwidth` counts), `bk_unicode_script` (the ISO 15924 code, `Zyyy` for Common),
`bk_unicode_general_category` (`Lu`, `Nd`, ...), `bk_unicode_east_asian_width` (`N`, `A`, `H`, `F`, `Na`, `W`),
`bk_unicode_combining_class` (0 for letters, 1 to 240 for marks) and `bk_unicode_version`. Normalization (0.36):
`bk_unicode_nfc` and `bk_unicode_nfd` give text in UAX #15's forms C and D (at most 3 times as long),
`bk_unicode_is_nfc` and `_is_nfd` say whether it is in one already. Finding text
(0.36): `bk_unicode_find` gives the matches of a query as `BkFindMatch` byte ranges, ignoring case unless `flags` has
`BK_FIND_MATCH_CASE`, whole words only with `BK_FIND_WHOLE_WORD`, and `bk_unicode_fold_case` folds case away.

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
  const char *s = "Hi \xf0\x9f\x91\x8b\xf0\x9f\x8f\xbd!";          /* "Hi", a waving hand with a skin tone, "!" */
  size_t cuts[16], n = 0, cells = 0;
  if (bk_unicode_graphemes(s, strlen(s), cuts, 16, &n)) return 1;
  if (n != 6 || cuts[4] - cuts[3] != 8) return 2;           /* H, i, a space, the hand (8 bytes), "!" */
  if (bk_unicode_width(s, strlen(s), 0, &cells) || cells != 6) return 3;     /* the hand is two cells wide */

  const char *text = "Stra\xc3\x9f" "e, STRASSE";            /* "Strasse" twice, once with a sharp s */
  BkFindMatch found[4];
  if (bk_unicode_find(text, strlen(text), "strasse", 7, BK_FIND_WHOLE_WORD, found, 4, &n)) return 4;
  return n == 2 && found[0].start == 0 && found[0].end == 7 && found[1].start == 9 ? 0 : 5;
}
```

## Drawing on surfaces

A `BkSurface` is an RGBA image in memory. Every drawing call takes any `int32_t` coordinates (what falls outside the
surface, or outside its clip rectangle from [`bk_surface_set_clip`](#sprites-and-clipping), is skipped), blends
translucent colours over what is there, and returns `BK_OK` or `BK_ERR_NULL`.

- **Making one:** `bk_surface_new(w, h, &s)` (transparent black), `bk_surface_from_rgba(w, h, data, len, &s)`
  (copies `len` bytes of RGBA, which must be `w * h * 4`) and `bk_surface_load(data, len, &s)` (decodes PNG or JPEG
  bytes, as `image.load` in the Python reference describes). Each gives a status: `BK_ERR_INVALID` for a size too
  large or the wrong length, `BK_ERR_DECODE` for bytes that are not an image. Free it with `bk_surface_free`.
  `bk_surface_width` and `bk_surface_height` give the size (0 for a null or dead handle).
- **Pixels:** `bk_surface_set_pixel(s, x, y, rgba)` blends one pixel (outside: nothing happens);
  `bk_surface_get_pixel(s, x, y, &rgba)` reads one exactly (`BK_ERR_INVALID` outside); `bk_surface_fill(s, rgba)`
  replaces every pixel. For exact translucent pixels, build the surface with `bk_surface_from_rgba`.
- **Shapes:** `bk_draw_rect(s, x, y, w, h, rgba)` and `bk_draw_rect_outline(s, x, y, w, h, thickness, rgba)` (the
  outline is drawn inward), `bk_draw_circle(s, cx, cy, r, rgba)` and `bk_draw_circle_outline`, `bk_draw_line(s, x0, y0,
  x1, y1, rgba)` (one pixel wide) and `bk_draw_line_thick(s, x0, y0, x1, y1, width, rgba)` (a filled quad; a width of 1
  or less draws `bk_draw_line`), and `bk_draw_polygon(s, pts, n, rgba)`, filled by the even-odd rule, `pts` holding `n`
  (x, y) pairs (`2 * n` values).
- **Smooth shapes** (0.39), with coordinates between pixels: `bk_draw_smooth_polygon(s, points, n, rgba)` (the nonzero rule),
  `bk_draw_smooth_line(s, points, n, closed, width, rgba)` (round ends and corners) and
  `bk_draw_smooth_ellipse(s, x, y, w, h, rgba)`; on a GPU canvas `bk_gpu_smooth_polygon`, `bk_gpu_smooth_line` and `bk_gpu_smooth_ellipse`.
- **Copying:** `bk_blit(dst, src, x, y)` draws `src` onto `dst` with its top-left at (x, y), blended and clipped
  (`BK_ERR_INVALID` if `dst` and `src` are the same surface). `bk_surface_blit_ex` adds scaling, rotation, flips and
  more (see [Sprites and clipping](#sprites-and-clipping)).

```c
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  uint8_t rgba[2 * 2 * 4] = {255, 0, 0, 255, 0, 255, 0, 255, 0, 0, 255, 255, 255, 255, 255, 128};
  BkSurface *tile = NULL;
  bk_surface_from_rgba(2, 2, rgba, sizeof rgba, &tile);
  BkSurface *s = NULL;
  bk_surface_new(32, 24, &s);
  if (!tile || !s) return 1;
  bk_surface_fill(s, 0x000000ffu);
  bk_draw_rect_outline(s, 0, 0, 32, 24, 2, 0x808080ffu);
  bk_draw_line(s, 2, 2, 29, 21, 0xffff00ffu);
  bk_draw_line_thick(s, 2, 21, 29, 2, 3.0f, 0x00ffffffu);
  bk_draw_circle_outline(s, 16, 12, 6, 0xff00ffffu);
  int32_t tri[] = {4, 20, 10, 20, 7, 14};
  bk_draw_polygon(s, tri, 3, 0xff8000ffu);
  bk_surface_set_pixel(s, 100, 100, 0xffffffffu);        /* outside: nothing happens */
  if (bk_blit(s, tile, 20, 2) || bk_blit(s, s, 0, 0) != BK_ERR_INVALID) return 2;

  uint32_t px = 0;
  bk_surface_get_pixel(s, 21, 3, &px);                    /* the tile's last pixel, half white over black */
  printf("%ux%u, pixel %08x\n", bk_surface_width(s), bk_surface_height(s), px);
  bk_surface_free(tile);
  bk_surface_free(s);
  return px == 0x808080ffu ? 0 : 3;
}
```

## The GPU

With `BK_GPU` defined (and a library built with the `gpu` feature), the same drawing runs on the graphics card.
`bk_gpu_context_new(&ctx)` opens a device without a window (`BK_ERR_GPU` if there is none; free with
`bk_gpu_context_free`), and `bk_gpu_context_adapter_name(ctx, buf, cap, &len)` describes it (copied to `buf`, not
zero-terminated; the full length in `len`). A GPU window has its own context and a canvas (see [More than one window](#more-than-one-window)).

- **Canvases:** `bk_gpu_canvas_new(ctx, w, h, &canvas)` (free with `bk_gpu_canvas_free`, never a window's own
  canvas), `bk_gpu_canvas_width` and `bk_gpu_canvas_height`. Drawing is queued: `bk_gpu_canvas_flush(c)` sends
  it to the GPU, and `bk_gpu_canvas_read(c, &surface)` flushes and copies the canvas into a new `BkSurface`.
  `bk_gpu_canvas_clear(c, rgba)` fills the whole canvas, discarding what was drawn before it.
- **Images:** `bk_gpu_image_new(ctx, surface, &image)` uploads a surface (free with `bk_gpu_image_free`;
  `bk_gpu_image_width` and `bk_gpu_image_height`); `bk_gpu_window_image_new(window, surface, &image)` makes one for a window's
  canvas. `bk_gpu_blit(canvas, image, x, y)` draws it; the image and canvas must belong to the same context
  (`BK_ERR_INVALID` otherwise). `bk_gpu_canvas_blit_ex` is under [Sprites and clipping](#sprites-and-clipping).
- **Shapes,** with the same arguments and the same pixels as the surface calls (within 2 per channel):
  `bk_gpu_fill_rect`, `bk_gpu_rect_outline`, `bk_gpu_fill_circle`, `bk_gpu_circle_outline`, `bk_gpu_line`,
  `bk_gpu_line_thick` and `bk_gpu_fill_polygon` (even-odd); text with `bk_gpu_font_draw`.
- **Particles:** `bk_gpu_canvas_draw_particles(canvas, particles, count, &style, image, camera)`,
  `bk_gpu_canvas_draw_particle_set(canvas, set, &style, image, camera)` and `bk_gpu_canvas_draw_emitter(canvas,
  emitter, &style, image, camera)` draw in one batch what the `bk_surface_draw_*` twins draw (see
  [Particles](#particles)); the image must belong to the canvas's context.
- **The GPU window's twins** of the software window's calls work the same way: `bk_gpu_window_open(w, h, title, &window)`
  (main thread), `bk_gpu_window_set_title`, `bk_gpu_window_set_size` (`bk_display_set_title(d, title)`
  and `bk_display_set_size(d, w, h)` for the software window: a zero-terminated title, and a size in logical pixels
  that the window system may decline), `bk_gpu_window_adapter_name` (like the context's),
  [input](#input) (`bk_gpu_window_key_down`, `bk_gpu_window_pressed_keys`, `bk_gpu_window_pointer_state`,
  `bk_gpu_window_set_key_repeat`, `bk_gpu_window_set_cursor_visible`, `bk_gpu_window_set_cursor_grab`,
  `bk_gpu_window_set_cursor`, `bk_gpu_window_cursor`, `bk_gpu_window_drop_path`) and
  [window modes and monitors](#window-modes-monitors-and-vsync) (`bk_gpu_window_window_mode`,
  `bk_gpu_window_set_window_mode`, `bk_gpu_window_monitor_count`, `bk_gpu_window_current_monitor`,
  `bk_gpu_window_monitor_info`, `bk_gpu_window_monitor_name`, `bk_gpu_window_video_modes`).

```c gpu
#define BK_GPU 1
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkGpuContext *ctx = NULL;
  bk_gpu_context_new(&ctx);
  if (!ctx) { printf("no GPU here\n"); return 0; }
  char name[128];
  size_t n = 0;
  if (bk_gpu_context_adapter_name(ctx, (uint8_t *)name, sizeof name, &n) != BK_OK) return 1;
  printf("%.*s\n", (int)(n < sizeof name ? n : sizeof name), name);

  BkSurface *pic = NULL;
  bk_surface_new(4, 4, &pic);
  bk_surface_fill(pic, 0xff0000ffu);
  BkGpuImage *img = NULL;
  bk_gpu_image_new(ctx, pic, &img);
  BkGpuCanvas *c = NULL;
  bk_gpu_canvas_new(ctx, 32, 32, &c);
  if (!img || !c) return 1;
  bk_gpu_canvas_clear(c, 0x000000ffu);
  bk_gpu_fill_rect(c, 2, 2, 8, 8, 0x00ff00ffu);
  bk_gpu_line_thick(c, 0, 31, 31, 0, 2.0f, 0xffffffffu);
  bk_gpu_blit(c, img, 20, 20);
  BkSurface *back = NULL;
  bk_gpu_canvas_read(c, &back);                /* flushes, then copies */
  uint32_t px = 0;
  bk_surface_get_pixel(back, 21, 21, &px);
  printf("%ux%u canvas, pixel %08x\n", bk_gpu_canvas_width(c), bk_gpu_canvas_height(c), px);   /* ff0000ff */
  bk_surface_free(back);
  bk_gpu_canvas_free(c);
  bk_gpu_image_free(img);
  bk_surface_free(pic);
  bk_gpu_context_free(ctx);
  return 0;
}
```

## Input

Events arrive as a `BkInputEvent` from `bk_display_poll` / `bk_gpu_window_poll` or in the callbacks below. Its `kind`
is one of the `BK_EV_*` values and says which of the fields mean something: key events carry `a` (the key code, a
`BK_K_*` value), `b` (the platform scancode, -1 if there is none; 0 is a real code), `c` (1 for an auto-repeat) and `text`; mouse events carry positions and
buttons; wheel events carry `fx` and `fy` in lines; `text` holds typed characters (`BK_EV_TEXTINPUT`) or a dropped
file's path (`BK_EV_DROPFILE`), as zero-terminated UTF-8 of at most `BK_TEXT_CAP - 1` bytes. `mods` is a mask of
`BK_MOD_SHIFT` (1), `BK_MOD_CTRL` (2), `BK_MOD_ALT` (4) and `BK_MOD_SUPER` (8), the bits every other call with
modifiers takes too (`bk_ui_key`, `bk_ui_set_modifiers`, `BkImgToolInput`). `window` is the id of the window the event belongs to
(see [More than one window](#more-than-one-window)). The comment on `BkInputEvent` in the header lists every field for
every kind.

You can also ask for the current state instead of watching events:

```
int32_t bk_display_key_down(const BkDisplay *d, int32_t key);                          /* 1 held, 0 not */
int32_t bk_display_pressed_keys(const BkDisplay *d, int32_t *out, size_t cap, size_t *out_count); /* the keys held */
int32_t bk_display_pointer_state(const BkDisplay *d, BkPointerState *out);             /* pointer, buttons, mods, focus */
int32_t bk_display_set_key_repeat(BkDisplay *d, int32_t enabled);
int32_t bk_display_set_cursor_visible(const BkDisplay *d, int32_t visible);
int32_t bk_display_set_cursor_grab(const BkDisplay *d, uint32_t mode);                 /* BK_GRAB_* */
int32_t bk_display_set_cursor(const BkDisplay *d, uint32_t shape);                     /* a BK_CURSOR_* shape */
uint32_t bk_display_cursor(const BkDisplay *d);                                        /* the shape set */
int32_t bk_display_drop_path(const BkDisplay *d, uint32_t serial, uint8_t *buf, size_t cap,
                             size_t *out_len);                                         /* a dropped file's path */
```

A polling loop takes the events that came, asks for the state, draws and shows the frame:

```c window
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkDisplay *d = NULL;
  BkSurface *s = NULL;
  if (bk_display_open(320, 240, "arrows move, a click jumps", &d)) {
    fprintf(stderr, "could not open a window\n");
    return 1;
  }
  bk_display_surface(d, &s);                                  /* the window's own: never free it */
  int x = 160, y = 120, running = 1;
  while (running) {
    BkInputEvent e;
    while (bk_display_poll(d, &e) == 1) {
      if (e.kind == BK_EV_QUIT) running = 0;
      if (e.kind == BK_EV_KEYDOWN && e.a == BK_K_ESCAPE) running = 0;
      if (e.kind == BK_EV_MOUSEDOWN) x = e.b, y = e.c;         /* a: the button; b and c: where */
    }
    x += 3 * (bk_display_key_down(d, BK_K_RIGHT) == 1) - 3 * (bk_display_key_down(d, BK_K_LEFT) == 1);
    y += 3 * (bk_display_key_down(d, BK_K_DOWN) == 1) - 3 * (bk_display_key_down(d, BK_K_UP) == 1);
    bk_surface_fill(s, 0x141820ffu);
    bk_draw_circle(s, x, y, 20, 0xf0aa3cffu);
    bk_display_flip(d);
  }
  return bk_display_close(d) == BK_OK ? 0 : 2;
}
```

Every one of these has a `bk_gpu_window_` twin for the GPU window. The state answers as of the last event you were
given, so poll events every frame. When the window loses the focus every key and button counts as released.

**Cursor shapes.** `bk_display_set_cursor` shows one of the `BK_CURSOR_*` shapes while the cursor is over the window:
`BK_CURSOR_ARROW` (0, the default), `_TEXT`, `_HAND`, `_CROSSHAIR`, `_WAIT`, `_RESIZE_EW`, `_RESIZE_NS`, `_RESIZE_NWSE`,
`_RESIZE_NESW`, `_MOVE`, `_NOT_ALLOWED`, `_GRAB` and `_GRABBING` (12); anything else is `BK_ERR_INVALID`. It is cheap to
call every frame (the window system is asked only when the shape changes), and a hidden cursor keeps its shape. The
constants are always built, because a UI reports them without a window (`bk_ui_cursor`, under [UI](#ui));
`BK_CURSOR_AUTO` (255) is only for `bk_ui_set_widget_cursor`.

**Dropped files.** `BK_EV_DROPFILE` comes for each file dropped on the window, `BK_EV_DROPHOVER` (16) for each file as a
drag enters it, and `BK_EV_DROPCANCEL` (17) when the drag leaves without a drop (15 is not used by windows). For the
two file events, `text` holds the path (cut to fit `BK_TEXT_CAP`), `a` the file's place in its drop (0 for the first),
`c` the path's serial and `d` its full length in bytes. When `d` is `BK_TEXT_CAP` or more, fetch the whole path by its
serial with `bk_display_drop_path`, which copies it (no terminator) and gives its length; each window keeps its last
256 paths, and a length of 0 means the serial is not kept. A dropped-file event is never dropped from a full queue. The events
carry no pointer position. They are reported on macOS, Windows and X11, not yet on Wayland.

```
if (e.kind == BK_EV_DROPFILE) {
  size_t n = (size_t)e.d, len = 0;
  char *path = malloc(n + 1);
  if (path && !bk_display_drop_path(d, (uint32_t)e.c, (uint8_t *)path, n, &len) && len == n) {
    path[n] = 0;
    open_file(path);
  }
  free(path);
}
```

**Files dragged out** (0.36). `bk_display_drag_files(d, paths, lens, n)` (`bk_gpu_window_drag_files` for a GPU window) drags
files out of the window to another program. Call it while the primary button is held, when a press on what stands for them
becomes a drag. The program they are dropped on is offered a copy, never to move them. `BK_EV_MOUSEUP` and then
`BK_EV_DRAGEND` (18; `a` is 1 when they were taken) tell the end; on Windows the call returns only then, on macOS and X11
at once. On Wayland it gives `BK_ERR_UNSUPPORTED`.

```
if (e.kind == BK_EV_MOUSEDOWN && e.a == 1) {
  const char *path = "picture.png";
  size_t len = strlen(path);
  bk_display_drag_files(d, &path, &len, 1);
}
```

Keys have one table: `bk_key_count` and `bk_key_info` list every key with its code, its constant's name and a
readable name, which is how the Python constants are generated.

## Timers

A `BkTimers` scheduler holds no function pointers: you add a timer and get an id, and ask which ids are due. Keep your own
table of what each id means. That keeps the interface the same in every language.

```c
#include <stdint.h>
#include "brightkiln.h"

int main(void) {
  BkTimers *t = NULL;
  uint32_t blink = 0, spawn = 0, due[16];
  if (bk_timers_new(1, &t)) return 1;                       /* 0: real time; 1: a clock moved by hand, as here */
  bk_timers_add(t, 500, 500, &blink);                       /* first in 500 ms, then every 500 ms */
  bk_timers_add(t, 1200, 0, &spawn);                        /* once, in 1200 ms (repeat 0) */

  int blinks = 0, spawns = 0;
  for (int frame = 0; frame < 20; frame++) {                /* your loop */
    bk_timers_advance(t, 100);                              /* (a real clock moves by itself) */
    size_t n = bk_timers_poll(t, due, 16);                  /* the ids that are due now, earliest first */
    for (size_t i = 0; i < n; i++) {
      if (due[i] == blink) blinks++;
      if (due[i] == spawn) spawns++;
    }
  }
  bk_timers_free(t);
  return blinks == 4 && spawns == 1 ? 0 : 2;
}
```

A repeating timer that fell behind is reported once and keeps its rhythm (missed ticks are skipped). `bk_timers_cancel`,
`bk_timers_is_active`, `bk_timers_count`, `bk_timers_clear`, `bk_timers_now` and `bk_timers_next_due` (how long your loop may
sleep) complete the set. `bk_timers_advance` moves a manual clock, which is how the tests run timers exactly and instantly.
A scheduler is not thread-safe: use one from one thread.

## Time zones

A `BkTimeZone` says which offset from UTC is in force when (0.36). `bk_time_zone_local` gives the system's: on macOS and
Linux what the `TZ` variable says, else `/etc/localtime`; on Windows the one in its settings; UTC when none can be read.
Others come from the system's by name (`bk_time_zone_named`: `Europe/Paris`, or Windows' own names there), from the
POSIX `TZ` text, from a time zone file's bytes (`bk_time_zone_from_tzif`) or from one offset (`bk_time_zone_fixed`).

```c
#include "brightkiln.h"
#include <stdio.h>
#include <string.h>

int main(void) {
  const char *text = "CET-1CEST,M3.5.0,M10.5.0/3";
  BkTimeZone *paris = NULL;
  if (bk_time_zone_from_posix(text, strlen(text), &paris) != BK_OK) return 1;
  BkLocalTime t;
  bk_time_zone_at(paris, 1782907200, &t);        /* seconds from 1970, UTC */
  printf("%04d-%02u-%02u %02u:%02u, %+d s from UTC\n", (int)t.year, t.month, t.day, t.hour, t.minute, t.utc_offset);
  uint8_t name[16];
  size_t len;
  bk_time_zone_abbreviation(paris, 1782907200, name, sizeof name, &len);    /* CEST */
  bk_time_zone_free(paris);
  return !(t.hour == 14 && t.dst == 1 && len == 4);
}
```

`bk_time_zone_name` gives a zone's name, and `bk_time_zone_live_handles` counts the zones not freed yet. Where a call
takes a `utc_offset` (`bk_img_format_time`, `BkEditorOptions`), `BK_UTC_LOCAL` stands for the system's time zone, each
date shown with the offset in force at its own time.

## Watching a folder

`bk_folder_watch_new(path, len, &watch)` watches a folder through the system (kqueue, inotify,
`ReadDirectoryChangesW`; 0.36). `bk_folder_watch_changed` gives 1 when anything directly inside was added, removed,
renamed or written since it was last asked, and `bk_folder_watch_wait(watch, ms)` waits for that (any thread may; a
thread waiting holds up no other call). They say that something changed, not what: read the folder again, or use
`bk_img_folder_open`, which does and gives the entries added, removed and changed. `bk_folder_watch_is_live` is 0 once
the folder itself is gone; `bk_folder_watch_free` ends the watch (`bk_folder_watch_live_handles` counts those not freed).

```c
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkFolderWatch *watch = NULL;
  if (bk_folder_watch_new(".", 1, &watch)) return 1;
  FILE *f = fopen("new.txt", "w");
  if (!f || fclose(f)) return 2;
  int told = bk_folder_watch_wait(watch, 10000);            /* returns as soon as the system tells of it */
  bk_folder_watch_free(watch);
  return told == 1 ? 0 : 3;
}
```

## Callback main loops

Windows run their main loop through function pointers, so frames keep coming while the OS is busy with the
window:

```c window
#include <stdio.h>
#include "brightkiln.h"

static int32_t on_event(void *user, const BkInputEvent *e) {
  (void)user;
  return e->kind != BK_EV_QUIT;                             /* 0 stops the loop */
}

static int32_t on_frame(void *user, BkDisplay *d) {
  int *x = user;
  BkSurface *s = NULL;
  bk_display_surface(d, &s);
  bk_surface_fill(s, 0x141820ffu);
  bk_draw_circle(s, *x = (*x + 2) % 320, 120, 20, 0xf0aa3cffu);
  return 1;                                                 /* show it and go on; 0 stops the loop */
}

int main(void) {
  BkDisplay *d = NULL;
  int x = 0;
  if (bk_display_open(320, 240, "a run loop", &d)) {
    fprintf(stderr, "could not open a window\n");
    return 1;
  }
  int32_t code = bk_display_run(d, on_event, on_frame, &x, 60);   /* fps; 0: as fast as it can */
  bk_display_close(d);
  return code == BK_OK ? 0 : 2;
}
```

`bk_gpu_window_run` does the same for a GPU window, whose frame callback draws on its canvas (with `fps` 0 at the
display's rate). The frame callback must not call the flip function:
the loop presents the frame itself.

## Window size and high-DPI screens

A window opened with `bk_display_open` has a fixed surface: it keeps the size it was opened at and is scaled to fill
the window. For a surface that follows the window's size, open the window with `bk_display_open_ex` and options made
by `bk_window_options`:

```c
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkWindowOptions o = bk_window_options(800, 450);    /* fixed surface, resizable, high-DPI on, no limits */
  o.surface = BK_SURFACE_FOLLOW;                      /* the surface takes the window's size */
  o.min_width = 400;                                  /* the user cannot make it narrower (0: no limit) */
  o.min_height = 225;
  if (bk_window_options_check(&o) != BK_OK) return 1;

  o.max_width = 300;                                  /* narrower than the minimum: refused */
  if (bk_window_options_check(&o) != BK_ERR_INVALID) return 2;
  printf("checked\n");
  return 0;
}
```

Options can also come from a settings file (0.36): `bk_window_options_from_text(text, len, &o)` reads one JSON
object, `width` and `height` needed and the other keys keeping `bk_window_options`'s defaults: `surface`
(`"fixed"`, `"follow"`), `high_dpi` and `resizable` (`true`, `false`), `min_width`, `min_height`, `max_width`,
`max_height`, `window_mode` (`"windowed"`, `"borderless"`, `"maximized"`) and `vsync` (`"fifo"`, `"mailbox"`,
`"immediate"`). The options read pass `bk_window_options_check`; wrong text is `BK_ERR_INVALID` with the reason and
leaves `o` as it was. `bk_window_options_to_text(&o, buf, cap, &len)` writes them back (the size always, other
defaults left out).

```c
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
  const char *t = "{\"width\": 800, \"height\": 450, \"surface\": \"follow\", \"vsync\": \"mailbox\"}";
  BkWindowOptions o = bk_window_options(1, 1);
  if (bk_window_options_from_text(t, strlen(t), &o) != BK_OK) return 1;
  char back[256];
  size_t len = 0;
  if (bk_window_options_to_text(&o, (uint8_t *)back, sizeof back, &len) != BK_OK) return 2;
  printf("%u x %u, follows: %d; %.*s\n", o.width, o.height, o.surface == BK_SURFACE_FOLLOW, (int)len, back);
  return 0;
}
```

With `BK_SURFACE_FOLLOW` the surface is resized when you are given the `BK_EV_RESIZED` event (by `bk_display_poll`
or the run loop's event callback), so the event and the surface always agree: `a` and `b` are its new size, `c` and
`d` the window's size in logical pixels and `fx` the scale factor. The `BkSurface` pointer stays valid; pointers from
`bk_surface_pixels` do not. With `high_dpi` 1 the surface has one pixel per screen pixel (sharp on high-DPI screens),
with 0 one per logical pixel. Mouse positions are always in the surface's pixels. While the window has no area
(minimized) the surface keeps its size. `bk_surface_resize` resizes any surface the same way.

```
int32_t bk_display_open_ex(const BkWindowOptions *opts, const char *title, size_t title_len, BkDisplay **out_display);
int32_t bk_display_set_surface_mode(BkDisplay *d, uint32_t mode, int32_t high_dpi); /* switch at any time */
int32_t bk_display_surface_mode(const BkDisplay *d);                                /* BK_SURFACE_FIXED or _FOLLOW */
int32_t bk_display_high_dpi(const BkDisplay *d);
int32_t bk_display_scale_factor(const BkDisplay *d, double *out);                  /* screen pixels per logical one */
int32_t bk_display_window_size(const BkDisplay *d, uint32_t *w, uint32_t *h);       /* screen pixels */
int32_t bk_display_set_resizable(BkDisplay *d, int32_t resizable);
int32_t bk_display_set_min_size(BkDisplay *d, uint32_t w, uint32_t h);             /* logical pixels; 0: no limit */
int32_t bk_display_set_max_size(BkDisplay *d, uint32_t w, uint32_t h);
```

Switching to `BK_SURFACE_FOLLOW` resizes the surface at once and queues a `BK_EV_RESIZED` event; switching back to
`BK_SURFACE_FIXED` keeps the current size. Limits that cross are refused with `BK_ERR_INVALID`.

The GPU window (`BK_GPU` and `BK_WINDOW`) has the same options and calls: `bk_gpu_window_open_ex` with the same
`BkWindowOptions`, and `bk_gpu_window_surface_mode`, `_set_surface_mode`, `_high_dpi`, `_scale_factor`, `_window_size`,
`_set_resizable`, `_set_min_size` and `_set_max_size`. A following canvas is resized when the event is delivered; the
`BkGpuCanvas` pointer from `bk_gpu_window_canvas` stays valid. `bk_gpu_canvas_resize` resizes any canvas the same way
as `bk_surface_resize`.

## Window modes, monitors and vsync

`window_mode` in `BkWindowOptions` opens a window `BK_WINDOW_WINDOWED` (the default), `BK_WINDOW_BORDERLESS` (covering
its monitor at the monitor's own video mode) or `BK_WINDOW_MAXIMIZED`. `BK_WINDOW_EXCLUSIVE` (the monitor switched to a
video mode of your choice) needs a mode from the monitor's list, so it is set once the window is open. `vsync` picks how
a GPU window presents frames: `BK_VSYNC_FIFO` (the default, on every system: waits for the display's refresh),
`BK_VSYNC_MAILBOX` (waits too, but a newer frame replaces a waiting one) or `BK_VSYNC_IMMEDIATE` (at once; may tear).
A mode the system lacks falls back to `BK_VSYNC_FIFO`. The software window ignores `vsync`: it paces frames by `fps`.

On macOS `BK_WINDOW_BORDERLESS` is instant: the window covers its monitor on the current desktop (menu bar and dock
hidden) with no animation and no desktop of its own, moving onto the monitor asked for first (`BK_ERR_INVALID` if it
cannot). Exclusive fullscreen and the title bar's fullscreen button are animated by macOS: a new one waits until no
window of the program is in such a change and a second has passed since the last (closing a window in that
fullscreen counts), with `bk_display_window_mode_changing` / `bk_gpu_window_window_mode_changing` returning 1 meanwhile.

```c
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkWindowOptions o = bk_window_options(1280, 720);   /* windowed, BK_VSYNC_FIFO */
  o.window_mode = BK_WINDOW_BORDERLESS;               /* open covering the monitor */
  o.vsync = BK_VSYNC_MAILBOX;                         /* for a GPU window */
  if (bk_window_options_check(&o) != BK_OK) return 1;

  o.window_mode = BK_WINDOW_EXCLUSIVE;                /* needs a video mode: chosen after opening */
  if (bk_window_options_check(&o) != BK_ERR_INVALID) return 2;
  uint8_t why[160];
  size_t n = bk_last_error_message(why, sizeof why);
  printf("%.*s\n", (int)(n < sizeof why ? n : sizeof why), (const char *)why);
  return 0;
}
```

Monitors are numbered from 0 in the order the system lists them. Each call below exists for the software window
(`bk_display_*`, taking a `BkDisplay *`) and the GPU window (`bk_gpu_window_*`, taking a `BkGpuWindow *`):

```
int32_t bk_display_window_mode(const BkDisplay *d);              /* BK_WINDOW_*, as the system reports it now */
int32_t bk_display_set_window_mode(const BkDisplay *d, uint32_t mode, int32_t monitor, const BkVideoMode *video);
int32_t bk_display_window_mode_changing(const BkDisplay *d);     /* 1 while a mode change is under way or held */
int32_t bk_display_monitor_count(const BkDisplay *d);
int32_t bk_display_current_monitor(const BkDisplay *d, uint32_t *out);     /* BK_ERR_INVALID if unknown */
int32_t bk_display_monitor_info(const BkDisplay *d, uint32_t i, BkMonitorInfo *out);
int32_t bk_display_monitor_name(const BkDisplay *d, uint32_t i, uint8_t *buf, size_t cap, size_t *out_len);
int32_t bk_display_video_modes(const BkDisplay *d, uint32_t i, BkVideoMode *out, size_t cap,
                               size_t *out_count);                       /* largest first */
int32_t bk_display_monitor_profile(const BkDisplay *d, uint32_t i, uint8_t **out_data, size_t *out_len); /* ICC bytes */
int32_t bk_display_pixel_profile(const BkDisplay *d, BkImgProfile **out_profile);

int32_t bk_gpu_window_vsync(const BkGpuWindow *d);                 /* BK_VSYNC_* in use */
int32_t bk_gpu_window_set_vsync(BkGpuWindow *d, uint32_t mode);    /* returns the mode now in use */
int32_t bk_gpu_window_vsync_modes(const BkGpuWindow *d, uint32_t *out, size_t cap,
                                  size_t *out_count);              /* always has BK_VSYNC_FIFO */
```

A mode change asked for while an earlier one is still under way (going in and out of fullscreen is animated on some
systems, and a change asked for meanwhile would be lost there) waits until the window has settled (it has stopped
resizing). Only the last change asked for is kept, and if the window settles in another mode it is given again, so
the window ends in the mode asked for last. `bk_display_window_mode_changing` (`bk_gpu_window_window_mode_changing`) is 1 until then; changes are
carried on while the program polls or runs the window, and `bk_display_window_mode` keeps reporting what the window
is meanwhile.

`monitor` is -1 for the window's own monitor. For `BK_WINDOW_EXCLUSIVE`, `video` must be one of the monitor's modes
from `bk_display_video_modes` (`BK_ERR_INVALID` otherwise); the other modes ignore it, and it may be null. A
`BkVideoMode` is `width`, `height` (screen pixels), `bit_depth` and `refresh_millihertz` (59940 is 59.94 Hz); a
`bk_display_monitor_profile` gives a monitor's colour profile as the system keeps it (0.36), to free with `bk_buffer_free`
(null when there is none). `bk_display_pixel_profile` gives the one the window's pixels are shown in, to convert colours to
(`bk_img_view_set_display_profile`): sRGB for a software window on macOS, where the system matches its pixels to the
screen itself, else the monitor's; null when there is none, `BK_ERR_UNSUPPORTED` when brightkiln cannot convert to it. The same calls for a GPU window, `bk_gpu_window_monitor_profile` and
`bk_gpu_window_pixel_profile`, give the monitor's on every system.

`BkMonitorInfo` is the monitor's `x`, `y`, `width`, `height` on the desktop, its `refresh_millihertz` (0 if unknown)
and its `scale`. The window answers a change of mode with a `BK_EV_RESIZED` event.

## More than one window

Any number of windows can be open at once, software (`BkDisplay`) and GPU (`BkGpuWindow`) alike: tool windows, a
second view of a scene. Open them on the main thread. Each has an id from 1 (`bk_display_window_id`,
`bk_gpu_window_id`; 0 for null), never reused while the program runs and shared between the two kinds, and every
`BkInputEvent` carries it in `window`.

Each window has its own event queue and its own key and pointer state. `bk_display_poll` and `bk_gpu_window_poll`
return only that window's events; when its queue is empty, the call checks the window system once for every window
and puts each event in the queue of the window it belongs to, so a window polled less often loses nothing. A window
nobody polls keeps a bounded backlog: from 1024 waiting events on, mouse motion and size changes in a row merge into
one; beyond 4096 the oldest event is dropped, after its effect on the key and pointer state has been recorded
(`BK_EV_QUIT` and `BK_EV_RESIZED` are never dropped). A window's close button gives a `BK_EV_QUIT` for that window
only; nothing closes until you call `bk_display_close` / `bk_gpu_window_close`.

GPU windows share one GPU context (device) where they can: `bk_gpu_window_open_ex` uses the context of the first open
GPU window that can present to the new one, so a `BkGpuImage` or canvas made for one window draws in the others (if
none can, the window gets a context of its own; `bk_gpu_window_context` tells you which). `bk_gpu_window_open_shared`
names the context instead (one from `bk_gpu_context_new` gives the window a device of its own) and fails if that
context cannot present to the window.

One run loop (`bk_display_run` or `bk_gpu_window_run`) can drive every window. Give a window a frame callback with
`bk_display_set_on_frame` / `bk_gpu_window_set_on_frame` (a `BkDisplayFrameFn` / `BkGpuFrameFn`: `user`, `frame`,
`release`, copied by the call) and every run loop draws it: when a frame is due, `frame(user, window)` is called and
the loop presents the window (return 0 to stop the loop). A window is drawn at most once per frame of the loop and
again at once after it is resized; while it is hidden, minimised or covered it is skipped, so keep game logic in the
loop's own frame callback. Its events go to the loop's event callback, so check `window`; with a null event
callback, the loop stops when the window running it is closed, and a window with a frame callback whose close button
is pressed is hidden and leaves the loop (close it yourself afterwards). Windows without a frame callback are left
alone: their events wait in their queues. Outside a loop a frame callback changes nothing, and `bk_display_flip` /
`bk_gpu_window_flip` do nothing for the windows a running loop presents.

`release(user)` (may be null) is called exactly once: when the callback is replaced or cleared (a null `BkDisplayFrameFn
*`), or its window is closed; if that happens from inside the callback itself, after it returns. A call that fails
(a null `frame` gives `BK_ERR_INVALID`) takes nothing, so `release` is not called.

Windows can be opened from the loop's callbacks (they join once they have a frame callback) and closed from them,
even from their own frame callback: such a window vanishes at once and is freed when the callback returns. The window
running the loop cannot be closed inside it: `bk_display_close` / `bk_gpu_window_close` (which now return a status)
give `BK_ERR_INVALID`; return 0 to stop the loop, then close it. Calling a run call from inside a running loop fails.
All windows share the loop's `fps`; with `fps` 0, GPU windows using `BK_VSYNC_FIFO` each wait for the display, so
several of them share its rate: give the loop an `fps`, or use `BK_VSYNC_IMMEDIATE` on the extra windows.

```c window
#include <stdio.h>
#include "brightkiln.h"

static int32_t draw_tool(void *user, BkDisplay *tool) {
  (void)user;
  BkSurface *s = NULL;
  bk_display_surface(tool, &s);
  bk_surface_fill(s, 0x285aa0ffu);
  return 1;
}

static int32_t draw_game(void *user, BkDisplay *game) {
  (void)user;
  BkSurface *s = NULL;
  bk_display_surface(game, &s);
  bk_surface_fill(s, 0x141414ffu);
  return 1;
}

int main(void) {
  BkDisplay *game = NULL, *tool = NULL;
  if (bk_display_open(320, 180, "game", &game) || bk_display_open(160, 120, "tool", &tool)) {
    fprintf(stderr, "could not open the windows\n");
    return 1;
  }
  BkDisplayFrameFn f = {NULL, draw_tool, NULL};
  bk_display_set_on_frame(tool, &f);
  bk_display_run(game, NULL, draw_game, NULL, 60);  /* closing the tool hides it; closing the game stops */
  bk_display_close(tool);
  bk_display_close(game);
  return 0;
}
```

```
uint32_t bk_display_window_id(const BkDisplay *d);
uint32_t bk_gpu_window_id(const BkGpuWindow *d);
int32_t bk_gpu_window_open_shared(const BkWindowOptions *opts, const char *title, size_t title_len,
                                  const BkGpuContext *ctx, BkGpuWindow **out_window);
int32_t bk_display_set_on_frame(BkDisplay *d, const BkDisplayFrameFn *cb);
int32_t bk_display_has_on_frame(const BkDisplay *d);
int32_t bk_gpu_window_set_on_frame(BkGpuWindow *d, const BkGpuFrameFn *cb);
int32_t bk_gpu_window_has_on_frame(const BkGpuWindow *d);
int32_t bk_display_close(BkDisplay *d);
int32_t bk_gpu_window_close(BkGpuWindow *d);
```

## Audio

Define `BK_AUDIO` before including `brightkiln.h` to see these declarations (the library has them when it is built with the
`audio` feature, which is on by default). What each part does is explained in [the audio guide](audio.md), and its
[From C](audio.md#from-c) section describes every audio call, with examples the tests compile and run.

- **Five handle types:** `BkAudioBuffer`, `BkMixer`, `BkSoundboard`, `BkAudioOutput` and `BkAudioStream`. They are made
  by functions that write the new handle through their last argument and return a status, and freed with
  `bk_audio_buffer_free`, `bk_mixer_free`, `bk_sound_board_free`, `bk_audio_output_free` and `bk_audio_stream_free`.
- **Handles are checked.** An audio handle is not an address but a number the library looks up, and numbers are never
  reused. Using a freed handle, freeing one twice, or passing a mixer where a buffer belongs gives `BK_ERR_HANDLE` and a
  message saying which; it never touches freed memory. Freeing `NULL` does nothing.
- **Any thread.** Each call locks the object it works on, so one mixer can be played on one thread and rendered on
  another. A call never holds two locks of the same kind, so calls cannot deadlock each other. Freeing a handle while
  another thread is in the middle of a call with it is safe: that call finishes, and later calls get `BK_ERR_HANDLE`.
- **Ids.** Sounds, voices and effects are `uint64_t` ids, never 0; buses are `uint32_t` numbers (`BK_BUS_MASTER` is
  0). An id that refers to nothing any more (a finished voice, an unloaded sound) is harmless: functions that look one
  up return 1 for found and 0 for not found, and actions on it do nothing.
- **Structures** are filled with defaults first: `bk_play_options_default`, `bk_effect_default` (or `bk_effect_flanger`)
  and `bk_pad_default`; then change the fields you need. `BkEffect` holds the fields of every kind of effect, and `kind`
  says which are used. `BkPad`'s strings are zero-terminated UTF-8 in fixed arrays.
- **Text out** (a bus's name, a soundboard's problems) is written like `bk_last_error_message`: not zero-terminated,
  with the full length returned. **Bytes out** (WAV files, layout JSON) are released with `bk_buffer_free`.
- **An output's mixer.** `bk_audio_output_mixer` gives a `BkMixer` for the mixer the output plays; every `bk_mixer_*`
  call on it changes what you hear. Keep those calls short: while one runs, the audio thread's next block is silent.
  `bk_mixer_load` converts the sound before it takes the mixer. The mixer handle stays usable after the output is
  freed.
- **Streams.** `bk_audio_stream_open` (a path) or `bk_audio_stream_open_memory` (bytes, copied) reads only a file's
  headers. Until it is played, a `BkAudioStream` is a decoder: `bk_audio_stream_read` fills your array with the next
  frames (exactly the samples `bk_audio_decode` gives) and `bk_audio_stream_seek` goes to any frame.
  `bk_mixer_play_stream(mixer, stream, play_options, stream_options, &voice)` hands it to a voice (fill
  `BkStreamOptions` with `bk_stream_options_default`: half a second read ahead by a reader thread, or
  `BK_STREAM_READ_MANUAL` and call `bk_audio_stream_pump` yourself). It reads the start of the stream before it takes
  the mixer. Options it refuses leave the stream a decoder; a stream plays once. From then on `bk_audio_stream_status`
  fills a `BkStreamStatus` (state, read-ahead, underruns, whether it reached the end or an error) and
  `bk_audio_stream_error` gives the message. `bk_mixer_seek` moves any voice, a stream's included. Freeing the stream
  handle leaves its voice playing.
- `bk_audio_live_handles` counts the audio handles that are alive, for finding leaks.

## Gamepads

Game-style polling from C, with no window needed. `bk_gamepads_new` sees the system's pads (IOKit HID on macOS, evdev on Linux, XInput on Windows) plus virtual
ones; `bk_gamepads_new_virtual_only` sees only virtual ones. Each frame, call `bk_gamepads_update`, then take the events
with `bk_gamepads_poll_event` until it returns 0; then ask for the state. The state changes as events are taken, so it
always agrees with the events seen, and a loop that only polls must still take them.

```c
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkGamepads *pads = NULL;
  if (bk_gamepads_new_virtual_only(&pads) != BK_OK) return 1;
  uint64_t bot = 0;                                   /* a pad the program plays */
  bk_gamepads_add_virtual(pads, "bot", 3, BK_PAD_KIND_XBOX, &bot);
  bk_gamepads_virtual_button(pads, bot, BK_PAD_BUTTON_SOUTH, 1);
  bk_gamepads_virtual_axis(pads, bot, BK_PAD_AXIS_LEFTY, -1.0f);  /* full up: y is positive down */

  uint32_t player = 0;
  bk_gamepads_update(pads);                           /* once a frame */
  BkGamepadEvent e;
  while (bk_gamepads_poll_event(pads, &e) == 1) {
    if (e.kind == BK_PAD_EV_ADDED) {
      BkGamepadInfo info;
      bk_gamepads_info(pads, e.pad, &info);
      printf("player %d: %s\n", e.control + 1, (const char *)info.name);  /* control = slot */
      player = e.pad;
    }
  }
  float y = 0;
  bk_gamepads_axis(pads, player, BK_PAD_AXIS_LEFTY, &y);
  int jump = bk_gamepads_button_down(pads, player, BK_PAD_BUTTON_SOUTH);
  printf("jump %d, left stick y %.1f\n", jump, y);
  bk_gamepads_free(pads);
  return jump == 1 && y == -1.0f ? 0 : 2;
}
```

- **The standard layout.** Buttons are `BK_PAD_BUTTON_*`, named by position (`BK_PAD_BUTTON_SOUTH` is the bottom face
  button, whatever its label); axes are `BK_PAD_AXIS_*`: sticks -1 to 1 with *y* positive down, triggers 0 to 1. Each
  device's raw controls stay readable with `bk_gamepads_raw_button`, `bk_gamepads_raw_axis` and `bk_gamepads_raw_hat`
  (`BK_PAD_HAT_*` bits); `BkGamepadInfo` says how many it has. `bk_gamepads_buttons(pads, pad, &mask)` gives every
  standard button held at once, bit `n` for `BK_PAD_BUTTON_*` number `n` (0 for a pad not connected).
- **Names.** `bk_gamepad_button_name(button, buf, cap, &len)` and `bk_gamepad_axis_name` give a standard control's name as
  bindings and mapping texts write it (`south`, `dpad_up`, `left_x`), like `bk_last_error_message`: not zero-terminated,
  full length in `len`. A number that is no standard control is `BK_ERR_INVALID`.
- **Events** (`BkGamepadEvent`): `kind` is `BK_PAD_EV_ADDED` (`control` = the slot), `BK_PAD_EV_REMOVED`,
  `BK_PAD_EV_BUTTONDOWN`/`UP` (`control` = the button) or `BK_PAD_EV_AXIS` (`control` = the axis, `value` after the
  deadzone). A press and release between two updates both show; axis events are coalesced to one per axis per update.
  Before a pad's `BK_PAD_EV_REMOVED`, its held buttons are released and its moved axes return to 0, with events. At most
  `BK_PAD_QUEUE_CAP` events wait; `bk_gamepads_queue` says how many wait and how many were skipped (they still count
  toward the state).
- **Pads** are named by a `uint32_t` id from 1, never reused; `bk_gamepads_pads` lists them. A pad's slot is the lowest
  number from 0 not taken by another connected pad ("player 1" is slot 0). The state of a pad that is not connected is
  at rest (buttons up, axes 0), not an error, so a game loop needs no checks; the "is it there" functions
  (`bk_gamepads_info`, `bk_gamepads_raw_*`, `bk_gamepads_deadzone`) return 1 or 0.
- **Deadzones** are per pad: `bk_gamepads_set_deadzone(pads, pad, stick, trigger)`, radial for sticks
  (`BK_PAD_DEFAULT_STICK_DEADZONE`, 0.15; triggers `BK_PAD_DEFAULT_TRIGGER_DEADZONE`, 0.05).
- **Rumble.** `bk_gamepads_rumble(pads, pad, low, high, ms)` returns `BK_ERR_UNSUPPORTED` for a pad that cannot rumble
  (on macOS, any but the Xbox Wireless Controller; on Linux, one without force feedback or whose device node is not
  writable). On Windows the motors are stopped by `bk_gamepads_update` when the time is up, so keep calling it; on
  macOS rumbles longer than 2.55 s are sent again by it.
- **Mappings.** `bk_gamepads_add_mappings(pads, text, len, &count)` reads a mapping text (brightkiln's own format, in
  the [Python reference](reference.md#mapping-text)) to fix or add pads' mappings, at once for connected pads and later
  for new ones; a wrong text is `BK_ERR_INVALID`, its line named in the message, and changes nothing.
  `bk_gamepads_mapping(pads, pad, buf, cap, &len)` writes a pad's current mapping in that form (like
  `bk_last_error_message`: not zero-terminated, full length in `len`).
- **System backends.** macOS: IOKit HID. Linux: evdev (`/dev/input/event*`, no extra library). Windows: XInput (four
  slots; no names, USB ids or Guide button from it). See the Python reference for what each knows about pads.
- **Virtual pads** (`bk_gamepads_add_virtual`) are named by a `uint64_t` handle of their own, and behave exactly like
  real ones: `bk_gamepads_virtual_button`, `bk_gamepads_virtual_axis`, `bk_gamepads_remove_virtual`, and
  `bk_gamepads_virtual_rumble` to see what rumble a program asked for. Their controls are the standard ones.
- **Handles** follow the audio rules: checked numbers, never reused (a freed or wrong-kind handle is `BK_ERR_HANDLE`),
  usable from any thread (each call locks the handle). `bk_gamepads_live_handles` counts the live ones.

## Input actions

Named actions that a game reads instead of raw input, as in the [Python reference](reference.md#actions): button
actions (down, pressed, released) and axis actions (-1 to 1), each bound to keys, mouse buttons and gamepad controls,
rebindable at run time and saved as text. A `BkActions` needs no window or gamepad handle of its own: you give it
input. Each frame, pass it every event (`bk_actions_handle_event` for a `BkInputEvent` from either kind of window or
either loop, `bk_actions_handle_pad` for each `BkGamepadEvent`, `bk_actions_handle_input` for input from anywhere
else), call `bk_actions_update` once, then read.

```c
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
  BkActions *a = NULL;
  if (bk_actions_new(&a) != BK_OK) return 1;
  const char *text = "axis move_x (deadzone 0.1) = keys left right, pad left_x\n"
                     "button jump = key space, pad south\n";
  if (bk_actions_load(a, text, strlen(text)) != BK_OK) return 2;
  uint32_t move_x = 0, jump = 0, fire = 0;
  bk_actions_id(a, "move_x", 6, &move_x);
  bk_actions_id(a, "jump", 4, &jump);
  bk_actions_add_button(a, "fire", 4, &fire);
  bk_actions_bind(a, fire, "mouse left", 10);

  /* One frame: the input (made up here), one update, then the reads. */
  bk_actions_handle_input(a, BK_ACTION_INPUT_KEY, 0, BK_K_RIGHT, 1.0f);
  bk_actions_handle_input(a, BK_ACTION_INPUT_KEY, 0, BK_K_SPACE, 1.0f);
  bk_actions_handle_input(a, BK_ACTION_INPUT_KEY, 0, BK_K_SPACE, 0.0f);  /* a tap inside one frame */
  bk_actions_update(a);
  float x = 0;
  bk_actions_value(a, move_x, &x);
  int pressed = bk_actions_pressed(a, jump), down = bk_actions_down(a, jump);
  printf("move_x %.1f, jump pressed %d, down %d\n", x, pressed, down);

  /* Rebinding: listen for the next input, which suits the action: a stick is the whole axis for move_x. */
  BkGamepads *pads = NULL;
  uint64_t pad = 0;
  bk_gamepads_new_virtual_only(&pads);
  bk_gamepads_add_virtual(pads, "pad", 3, BK_PAD_KIND_XBOX, &pad);
  bk_actions_listen_for(a, move_x);
  bk_gamepads_virtual_axis(pads, pad, BK_PAD_AXIS_RIGHTX, 0.9f);
  bk_gamepads_update(pads);
  BkGamepadEvent e;
  while (bk_gamepads_poll_event(pads, &e) == 1) bk_actions_handle_pad(a, &e);
  char heard[64], label[64];
  size_t heard_len = 0, label_len = 0, clashes = 0;
  if (bk_actions_take_listened(a, (uint8_t *)heard, sizeof heard, &heard_len) != 1) return 3;
  bk_actions_conflicts(a, heard, heard_len, NULL, 0, &clashes);           /* who uses it already: nobody */
  bk_actions_bind(a, move_x, heard, heard_len);
  bk_actions_label(heard, heard_len, BK_PAD_KIND_XBOX, (uint8_t *)label, sizeof label, &label_len);
  printf("heard \"%.*s\" (shown as %.*s), %zu clashes\n", (int)heard_len, heard, (int)label_len, label, clashes);

  /* Save the bindings; a wrong text is refused whole, with the line in the message. */
  char saved[512];
  size_t saved_len = 0;
  bk_actions_save(a, (uint8_t *)saved, sizeof saved, &saved_len);
  printf("%.*s", (int)saved_len, saved);
  int bad = bk_actions_load(a, "button jump = key spcae", 23);
  char msg[256];
  size_t msg_len = bk_last_error_message((uint8_t *)msg, sizeof msg);
  printf("%.*s\n", (int)(msg_len < sizeof msg ? msg_len : sizeof msg), msg);

  bk_gamepads_free(pads);
  bk_actions_free(a);
  int ok = x == 1.0f && pressed == 1 && down == 0 && clashes == 0 &&
           heard_len == 11 && memcmp(heard, "pad right_x", 11) == 0 && bad == BK_ERR_INVALID;
  return ok ? 0 : 4;
}
```

- **Actions** are named by a `uint32_t` id, from 0 in the order they were added (`bk_actions_add_button`,
  `bk_actions_add_axis`, or `bk_actions_load` for actions it does not know yet); `bk_actions_id` finds one by name,
  and `bk_actions_count`, `bk_actions_name` and `bk_actions_kind` (`BK_ACTION_KIND_*`) list them. An id that names no
  action is `BK_ERR_INVALID`.
- **Bindings are text**, one at a time: `bk_actions_bind`, `bk_actions_unbind` (1 if it was there),
  `bk_actions_clear_bindings`, and `bk_actions_binding_count` / `bk_actions_binding` to list them. The spelling
  (`"key space"`, `"mouse left"`, `"pad left_y-"`, `"keys a d"`, `"pads dpad_left dpad_right"`) is the one save files
  use, described with every name in the [bindings text](reference.md#bindings-text) section of the reference, so C,
  Python and saved files agree. Names are passed with their length and need no terminating zero.
- **Reads** answer as of the last `bk_actions_update`: `bk_actions_down`, `bk_actions_pressed`, `bk_actions_released`
  (1 or 0), `bk_actions_value` and `bk_actions_vector`. How buttons, axes, deadzones (`bk_actions_set_deadzone`, read
  back with `bk_actions_deadzone(a, id, &deadzone)`), thresholds (`bk_actions_set_threshold`, `bk_actions_threshold(a,
  id, &threshold)`), pads, focus loss and binding changes behave is in [How actions
  behave](reference.md#how-actions-behave); it is the same library underneath.
- **Raw input** for `bk_actions_handle_input(a, kind, pad, code, value)`: `BK_ACTION_INPUT_KEY` (`code` a `BK_K_*`,
  down if `value` is not 0), `BK_ACTION_INPUT_MOUSE` (`code` 1 to 5), `BK_ACTION_INPUT_PAD_BUTTON` (`code` a
  `BK_PAD_BUTTON_*`), `BK_ACTION_INPUT_PAD_AXIS` (`code` a `BK_PAD_AXIS_*`, `value` its new position),
  `BK_ACTION_INPUT_PAD_ADDED`, `BK_ACTION_INPUT_PAD_REMOVED` (releases what that pad held) and
  `BK_ACTION_INPUT_FOCUS_LOST` (releases every key and mouse button). This is the way in from another windowing
  library or a replay. `bk_actions_handle_event` is behind `BK_WINDOW`, like the windows.
- **Players.** `bk_actions_set_pad(a, pad)` limits a set to one pad id (0, the default, means every pad; pad ids
  start at 1), so each player can have their own set: feed every set every event. `bk_actions_pad` gives it back and
  `bk_actions_pad_lost` is 1 once that pad has gone away; no other pad takes its place, and a pad that comes back has
  a new id to assign. **Chords** need nothing new: they are bindings text (`"key ctrl+s"`, `"mouse shift+left"`),
  and the modifiers come from the key events you already feed. See Players and Chords in
  [How actions behave](reference.md#how-actions-behave).
- **Controls screens.** `bk_actions_listen` / `bk_actions_listen_for(a, id)` wait for the next fresh input,
  `bk_actions_listening` says whether they still are, `bk_actions_take_listened` gives what was heard (once) and
  `bk_actions_cancel_listen` gives up. `bk_actions_conflicts` lists the ids already using an input (call it with
  `cap` 0 to ask how many). `bk_actions_label(binding, len, pad_kind, ...)` gives the text to show a player (UTF-8,
  such as "Left Stick ←" or "Cross"), and needs no handle. `bk_actions_save` and `bk_actions_load` keep the bindings as
  text; a wrong text is `BK_ERR_INVALID`, names its line in the message, and changes nothing.
- **Text out** (`bk_actions_name`, `bk_actions_binding`, `bk_actions_save`, `bk_actions_take_listened`,
  `bk_actions_label`) is written like `bk_gamepads_mapping`: no terminating zero, cut to `cap` bytes, its full length
  in `*len`, so a call with `cap` 0 asks for the length. A binding's text is never longer than 64 bytes.
- **Handles** follow the gamepad rules: checked numbers, never reused (a freed handle is `BK_ERR_HANDLE`), usable from
  any thread (each call locks the handle). `bk_actions_live_handles` counts the live ones.

## Sprites and clipping

`bk_surface_blit_ex` draws an image, or part of it, scaled, rotated (degrees, clockwise on screen), flipped and
faded about a pivot; `bk_gpu_canvas_blit_ex` takes the same `BkBlitOptions` and draws the same pixels on a GPU
canvas. Start from `bk_blit_options_init` (or pass `NULL` for the defaults, which give a plain blit), then set what
you need: `area_*` with the `BK_BLIT_AREA` flag, `pivot_x`/`pivot_y` (in the drawn part's pixels; the point placed
at the position), `scale_x`/`scale_y`, `angle`, `BK_BLIT_FLIP_X`/`BK_BLIT_FLIP_Y`, `alpha`, a `tint` colour with
the `BK_BLIT_TINT` flag (multiplied into every texel, alpha included; ignored without the flag, so a zeroed struct
draws untinted), and `blend` (`BK_BLEND_ALPHA` or `BK_BLEND_ADD`, additive for glows). Scales outside
`BK_MIN_SCALE`..`BK_MAX_SCALE` and positions or pivots beyond `BK_MAX_COORD` draw nothing; unknown flag bits are
`BK_ERR_INVALID`.

For settings files (0.36), `bk_blit_options_from_text(text, len, &o)` fills the struct from one JSON object, keys
left out keeping `bk_blit_options_init`'s defaults: `area` (`[x, y, w, h]`), `pivot` and `scale` (`[x, y]`),
`angle`, `flip_x`, `flip_y`, `alpha` (0 to 255), `tint` (`[r, g, b, a]`) and `blend` (`"alpha"` or `"add"`).
`bk_blit_options_to_text(&o, buf, cap, &len)` writes it back on one line with the defaults left out (null with 0 to
learn the length). Wrong text is `BK_ERR_INVALID` with the reason, and the struct is left as it was. Rust and Python
read and write the same text (`BlitOptions::from_text`, `bk.BlitOptions.from_text`).

A clip rectangle limits all drawing, fills and clears included: `bk_surface_set_clip`, `bk_surface_reset_clip`,
`bk_surface_clip`, and `bk_gpu_canvas_set_clip`, `bk_gpu_canvas_reset_clip`, `bk_gpu_canvas_clip`.

```c
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkSurface *sprite = NULL, *screen = NULL;
  if (bk_surface_new(8, 4, &sprite) != BK_OK || bk_surface_new(64, 64, &screen) != BK_OK) return 1;
  bk_surface_fill(sprite, 0xf0aa3cffu);

  BkBlitOptions o;
  bk_blit_options_init(&o);
  o.pivot_x = 4.0f;                                     /* turn about the centre */
  o.pivot_y = 2.0f;
  o.scale_x = o.scale_y = 3.0f;
  o.angle = 90.0f;                                      /* a quarter turn clockwise */
  o.flags = BK_BLIT_FLIP_X;

  bk_surface_set_clip(screen, 0, 0, 64, 32);            /* only the top half can be drawn on */
  if (bk_surface_blit_ex(screen, sprite, 32.0f, 32.0f, &o) != BK_OK) return 2;
  bk_surface_reset_clip(screen);

  uint32_t above = 0, below = 0;
  bk_surface_get_pixel(screen, 32, 25, &above);        /* inside the turned sprite, inside the clip */
  bk_surface_get_pixel(screen, 32, 40, &below);        /* inside the turned sprite, outside the clip */
  printf("%08x %08x\n", above, below);                  /* f0aa3cff 00000000 */
  bk_surface_free(sprite);
  bk_surface_free(screen);
  return above == 0xf0aa3cffu && below == 0 ? 0 : 3;
}
```

### Sheets, animations and render to texture

`bk_sprite_sheet_init` fills a `BkSpriteSheet` with the grid of equal frames that fits on an image (with a margin
round the edges and spacing between frames, 0 for none); `bk_sprite_sheet_frame` gives frame `n`'s rectangle (left
to right, then top to bottom), ready for `area_*`. A `BkAnimation` is a sequence of frame numbers, each shown for
its own time: `bk_animation_new(frames, seconds, n, BK_ANIM_LOOP, &anim)` (or `BK_ANIM_ONCE`, `BK_ANIM_PINGPONG`),
then `bk_animation_update` with the seconds that passed and `bk_animation_frame(anim, &frame)` for the frame to draw;
`bk_animation_finished`, `bk_animation_step`, `bk_animation_time` and `bk_animation_set_time` do the rest. Free it
with `bk_animation_free`. Time is kept in whole microseconds, so the same updates always give the same frames.

```c
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkSpriteSheet sheet;
  if (bk_sprite_sheet_init(&sheet, 128, 32, 32, 32, 0, 0) != BK_OK) return 1;   /* four 32 x 32 frames */
  uint32_t frames[4] = {0, 1, 2, 3};
  double seconds[4] = {0.125, 0.125, 0.125, 0.125};
  BkAnimation *walk = NULL;
  if (bk_animation_new(frames, seconds, 4, BK_ANIM_LOOP, &walk) != BK_OK) return 2;
  bk_animation_update(walk, 0.3);                                  /* 0.3 s in: the third frame */

  BkBlitOptions o;
  bk_blit_options_init(&o);
  o.flags = BK_BLIT_AREA;
  uint32_t frame = 0;
  if (bk_animation_frame(walk, &frame) != BK_OK) return 4;
  bk_sprite_sheet_frame(&sheet, frame, &o.area_x, &o.area_y, &o.area_w, &o.area_h);
  printf("frame %u at x=%d\n", frame, o.area_x);                   /* frame 2 at x=64 */
  int ok = frame == 2 && o.area_x == 64;
  bk_animation_free(walk);
  return ok ? 0 : 3;
}
```

On the GPU, `bk_gpu_canvas_to_image` copies a canvas, as it is now, into a new `BkGpuImage` without leaving the GPU
(render to texture): draw something once, then blit it scaled, turned or faded like any image, even onto the same
canvas. For a window, make the offscreen canvas on `bk_gpu_window_context(window, &ctx)` (a new context handle; free
it with `bk_gpu_context_free`) so its images can be drawn on the window's canvas.

## Collision

Shapes are plain values: a `BkCollideShape` holds a kind (`BK_COLLIDE_RECT`, `BK_COLLIDE_CIRCLE`,
`BK_COLLIDE_POLYGON` or `BK_COLLIDE_SEGMENT`), a point count, a radius and up to `BK_COLLIDE_MAX_POLYGON_POINTS`
points. Fill one with a builder (`bk_collide_rect`, `_circle`, `_segment`, `_polygon`, `_rotated_rect`, `_regular`),
which checks it; a shape you fill by hand is checked on every call that takes it (`bk_collide_check` asks first).
`bk_collide_aabb(&shape, &out)` writes the smallest axis-aligned rectangle holding a shape (`out` may be the shape
itself).
Coordinates are `float` screen coordinates with y down, angles degrees clockwise on screen. Every shape includes its
edge, so shapes that only touch overlap with depth 0.

Calls that answer yes or no (`bk_collide_contact`, `_overlaps`, `_raycast`, `_cast`, `_contains_point`, and the grid's
`_raycast`, `_cast`, `_set_shape`, `_translate`, `_remove`, `_get`, `_user_data`, `_set_user_data`, `_layers`,
`_set_layers`) return 1 or 0, and
fill their out-parameters only on 1; any other failure is a negative `BK_ERR_*`:

| Return | Means |
| --- | --- |
| `1` / `0` | yes / no (an id the grid does not hold is a no, not an error) |
| `BK_ERR_NULL` | a pointer that must not be null was |
| `BK_ERR_INVALID` | a bad shape (NaN, negative radius, a polygon that is not strictly convex, a bad count or kind) or argument |
| `BK_ERR_HANDLE` | a `BkCollideGrid` that was freed (handles are never reused) |

Lists follow one pattern: `(array, cap, *count)`. At most `cap` items are written and `*count` is set to how many
there are, which may be more than `cap`; call again with a bigger array, or first with `cap` 0 (and a null array) to
size it. Every list comes back sorted by id. Ids are `uint32_t` counting up from 1, never reused (even after
`bk_collide_grid_clear`); 0 is never an id, so `ignore = 0` passes nothing through.

Each shape is on layers (a bit set, `BK_COLLIDE_DEFAULT_LAYER` at first) and collides with the layers in its mask
(`BK_COLLIDE_ALL_LAYERS` at first); `bk_collide_grid_set_layers(grid, id, layer, mask)` changes both. Pairs and
contacts list two shapes only when each one's mask holds a layer of the other. Queries, casts and slides take `ignore`
and then `mask`: only shapes on a layer in `mask` are looked at, and when `ignore` names a shape, its own mask applies
too. Pass `BK_COLLIDE_ALL_LAYERS` to look at every layer.

A character moves with `bk_collide_grid_move_and_slide`: the grid is not changed, so move the character's own shape
with `bk_collide_grid_translate` by the result's `delta`, and pass its id as `ignore`. `NULL` options mean the
defaults (`bk_collide_slide_defaults`: up `(0, -1)`, 4 sweeps, a 0.01 skin, floors up to 45 degrees).
`bk_collide_clip` takes the hits and a velocity and removes what pushes into them, so standing builds up no falling
speed.

Besides inserting, getting, translating, sliding and the queries the example shows, a `BkCollideGrid` has:

- **Editing**: `bk_collide_grid_set_shape(g, id, &shape)` replaces a shape; `bk_collide_grid_remove(g, id, &shape)`
  takes one out, writing it to `shape` (which may be null; the id is never handed out again).
- **About a shape**: `bk_collide_grid_user_data(g, id, &u)` and `bk_collide_grid_set_user_data(g, id, u)` read and
  change the number given at insert; `bk_collide_grid_layers(g, id, &layer, &mask)` reads what
  `bk_collide_grid_set_layers` set (either pointer may be null). All four answer 1, or 0 for an id the grid does not
  hold.
- **Lists**: `bk_collide_grid_ids(g, ids, cap, &count)` every id; `bk_collide_grid_query_point(g, p, ignore, mask,
  ids, cap, &count)` the shapes holding point `p` (edges count); `bk_collide_grid_query_aabb(g, x, y, w, h, ids, cap,
  &count)` the shapes whose bounding rectangles overlap a rectangle (a quick broad check: no layers, no exact shapes);
  `bk_collide_grid_pairs(g, pairs, cap, &count)` every overlapping pair whose layers match as `BkCollidePair { a, b }`
  with `a < b`, sorted by `a` then `b`; `bk_collide_grid_contacts(g, contacts, cap, &count)` the same pairs with how
  they meet (`BkCollidePairContact { a, b, contact }`).
- **Casting**: `bk_collide_grid_cast(g, &shape, motion, ignore, mask, &id, &hit)` answers 1 if the shape moved by
  `motion` meets a shape of the grid, with the first one's id and a `BkCollideCastHit` (both may be null), else 0.
- **The rest**: `bk_collide_grid_cell_size(g, &size)`, and `bk_collide_grid_live_handles()` counts grids not yet freed.

```c
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkCollideGrid *world = NULL;
  if (bk_collide_grid_new(64.0f, &world) != BK_OK) return 1;
  BkCollideShape floor_shape, wall, box;
  bk_collide_rect(0.0f, 400.0f, 800.0f, 40.0f, &floor_shape);
  bk_collide_rect(300.0f, 300.0f, 20.0f, 100.0f, &wall);
  bk_collide_rect(100.0f, 300.0f, 24.0f, 36.0f, &box);
  uint32_t floor_id = 0, wall_id = 0, box_id = 0;
  bk_collide_grid_insert(world, &floor_shape, 0, &floor_id);
  bk_collide_grid_insert(world, &wall, 0, &wall_id);
  bk_collide_grid_insert(world, &box, 0, &box_id);

  /* Two seconds at 60 steps a second: fall, land, walk right into the wall. */
  BkVec2 v = {150.0f, 0.0f};
  BkSlideResult r;
  BkSlideHit hits[8];
  size_t n = 0;
  for (int step = 0; step < 120; step++) {
    v.y += 1500.0f / 60.0f;                                  /* gravity */
    bk_collide_grid_get(world, box_id, &box);
    BkVec2 motion = {v.x / 60.0f, v.y / 60.0f};
    if (bk_collide_grid_move_and_slide(world, &box, motion, NULL, box_id, BK_COLLIDE_ALL_LAYERS, &r, hits, 8, &n) != BK_OK) return 2;
    bk_collide_grid_translate(world, box_id, r.delta);
    bk_collide_clip(hits, n < 8 ? n : 8, v, &v);              /* standing stops the fall, the wall stops the walk, so
                                                               the last steps go nowhere and hit only the floor */
  }
  BkVec2 at;
  bk_collide_grid_get(world, box_id, &box);
  bk_collide_center(&box, &at);
  printf("box at (%.2f, %.2f), floor %u, wall %u\n", at.x, at.y, r.on_floor, r.on_wall);   /* (287.99, 382.00), floor 1, wall 0 */

  /* What does a ray from above the floor, going right, meet first? The wall, at x = 300. */
  uint32_t id = 0;
  BkCollideRayHit hit;
  int found = bk_collide_grid_raycast(world, (BkVec2){0.0f, 350.0f}, (BkVec2){800.0f, 350.0f}, box_id, BK_COLLIDE_ALL_LAYERS, &id, &hit);
  printf("ray: %d, shape %u at x = %.1f\n", found, id, hit.point.x);

  /* Which shapes touch the box? Ask for the count first, then the ids. */
  size_t count = 0;
  bk_collide_grid_query_shape(world, &box, box_id, BK_COLLIDE_ALL_LAYERS, NULL, 0, &count);
  uint32_t ids[4] = {0};
  bk_collide_grid_query_shape(world, &box, box_id, BK_COLLIDE_ALL_LAYERS, ids, 4, &count);
  printf("%zu shapes overlap the box\n", count);              /* 0: the slide keeps a skin's width away */

  /* Where the wall stands on the floor, both hold the point; touching counts as a pair. */
  size_t at_point = 0, npairs = 0;
  bk_collide_grid_query_point(world, (BkVec2){310.0f, 400.0f}, 0, BK_COLLIDE_ALL_LAYERS, ids, 4, &at_point);
  BkCollidePair pairs[4];
  bk_collide_grid_pairs(world, pairs, 4, &npairs);
  printf("%zu shapes hold (310, 400); %zu pair: %u and %u\n", at_point, npairs, pairs[0].a, pairs[0].b);

  /* Cast the box to the right, tag it, then take the wall out. */
  uint32_t first = 0;
  int meets = bk_collide_grid_cast(world, &box, (BkVec2){100.0f, 0.0f}, box_id, BK_COLLIDE_ALL_LAYERS, &first, NULL);
  bk_collide_grid_set_user_data(world, box_id, 42);
  uint64_t tag = 0;
  bk_collide_grid_user_data(world, box_id, &tag);
  bk_collide_grid_remove(world, wall_id, NULL);
  size_t left = 0;
  bk_collide_grid_ids(world, ids, 4, &left);
  printf("cast meets %u: %d; box tagged %u; left: %u and %u\n", first, meets, (unsigned)tag, ids[0], ids[1]);

  int ok = r.on_floor && at.y > 381.9f && at.y < 382.0f && at.x > 287.9f && at.x < 288.0f && found == 1 &&
           id == wall_id && hit.point.x == 300.0f && count == 0 && floor_id == 1 && at_point == 2 && npairs == 1 &&
           pairs[0].a == floor_id && pairs[0].b == wall_id && meets == 1 && first == wall_id && tag == 42 &&
           left == 2 && ids[0] == floor_id && ids[1] == box_id;
  bk_collide_grid_free(world);
  return ok && bk_collide_grid_live_handles() == 0 ? 0 : 3;
}
```

`tests/c/collide_smoke.c` goes through every call, misuse included.

### Rigid bodies: the physics world

A `BkPhysicsWorld` is a grid of bodies with physics on top, stepped at a fixed rate; bodies do not rotate. It follows
the grid's handle rules (`bk_physics_world_new(cell_size, &w)`, `bk_physics_world_free`, `BK_ERR_HANDLE` once
freed, every call locks, so one world may be used from several threads). A body is `BK_BODY_STATIC` (level geometry,
never moves), `BK_BODY_KINEMATIC` (moves only by its velocity; pushes dynamic bodies, is never pushed back) or
`BK_BODY_DYNAMIC` (falls, bounces, is pushed). Its id is a `uint32_t` from 1, never reused, and is also its shape's id
in the world's grid; its position is its shape's center.

Describe a body in a `BkBodyDef`: `bk_body_def_defaults(&def, kind, &shape)` fills in velocity 0, mass 0 (for a
dynamic body: density times the shape's area), density 1, restitution 0, friction 0.5, gravity scale 1, layer
`BK_COLLIDE_DEFAULT_LAYER`, mask `BK_COLLIDE_ALL_LAYERS`, not a sensor and user data 0; change what you need and pass
it to `bk_physics_world_add(w, &def, &id)`. A sensor (`def.sensor = 1`) reports overlaps and pushes nothing.

The world's settings are a `BkPhysicsSettings` (`gravity` (0, 980), `fixed_step` 1/60, `max_substeps` 8,
`iterations` 8, `bounce_threshold` 20): `bk_physics_world_settings` reads them, `bk_physics_world_set_settings`
changes all of them or, on a bad value, none (0 substeps or iterations count as 1), and `bk_physics_world_set_gravity`
changes just gravity. `bk_physics_world_step(w, dt, &substeps)` runs as many fixed steps as `dt` plus the saved-up
time allows (at most `max_substeps`, dropping the rest), `bk_physics_world_step_once` runs exactly one, and
`bk_physics_world_alpha` says how far the saved-up time is into the next step, for drawing between steps.

Each body has a getter and setter pair; every getter's pointers may be null:

- `bk_physics_world_position(w, id, &p)` / `bk_physics_world_set_position(w, id, p)`, and
  `bk_physics_world_velocity(w, id, &v)` / `bk_physics_world_set_velocity(w, id, v)`.
- `bk_physics_world_shape(w, id, &shape)` gives the shape where it is now; `bk_physics_world_set_shape(w, id, &shape)`
  gives the body a new one (to turn or resize it; the mass is kept).
- `bk_physics_world_mass(w, id, &m)` (0 for static and kinematic bodies) / `bk_physics_world_set_mass(w, id, m)`
  (dynamic bodies only; finite, above 0).
- `bk_physics_world_material(w, id, &restitution, &friction)` / `bk_physics_world_set_material(w, id, restitution,
  friction)` (finite, not negative).
- `bk_physics_world_gravity_scale(w, id, &scale)` / `bk_physics_world_set_gravity_scale(w, id, scale)` (how much of
  the gravity it feels; finite, not negative).
- `bk_physics_world_sensor(w, id, &sensor)` (1 or 0) / `bk_physics_world_set_sensor(w, id, sensor)`.
- `bk_physics_world_layers(w, id, &layer, &mask)` / `bk_physics_world_set_layers(w, id, layer, mask)`.
- `bk_physics_world_user_data(w, id, &u)` / `bk_physics_world_set_user_data(w, id, u)`: a number of yours.

`bk_physics_world_kind(w, id, &kind)` gives its `BK_BODY_*`. `bk_physics_world_apply_impulse(w, id, impulse)` changes a
dynamic body's velocity by `impulse / mass` at once; `bk_physics_world_apply_force(w, id, force)` pushes it through each
fixed step of the next `bk_physics_world_step` that runs one, then is cleared. These calls return 1, or 0 for an id the
world does not hold or a call that does not apply to the body's kind (a static body's velocity, a kinematic body's
mass, an impulse on anything but a dynamic body); a non-finite or out-of-range value is `BK_ERR_INVALID`.
`bk_physics_world_len(w, &n)` counts the bodies and `bk_physics_world_ids(w, ids, cap, &count)` lists them;
`bk_physics_world_clear(w)` removes them all (ids keep counting up); `bk_physics_world_live_handles()` counts worlds not
yet freed. `bk_physics_world_contacts` (`BkBodyContact`:
`a < b`, the `BkCollideContact` with its normal from `a` to `b`, `sensor`, and the impulses used) and
`bk_physics_world_events` (`BkContactEvent`: `a`, `b`, `begin` 1 or 0) are lists in the usual `(array, cap, *count)`
form. Removing a body reports no end event for it. `bk_physics_world_raycast`, `_cast`, `_query_shape` and
`_query_point` take the same arguments as the grid's.

`bk_physics_world_move_and_slide(w, id, motion, opts, mask, &result, hits, cap, &count)` slides body `id`'s shape as
the grid's slide does, passing through the body itself; it returns 0 for an unknown id, and does not move the body.
For a character, make the body kinematic, slide it with a mask that leaves out what it should push, give it the
velocity of the move for one fixed step, then put it exactly where the slide said:

```c
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

enum { LEVEL = 1, HERO = 2, CRATES = 4, COINS = 8 };

static uint32_t add(BkPhysicsWorld *w, uint32_t kind, BkCollideShape shape, uint32_t layer, uint32_t mask) {
  BkBodyDef def;
  bk_body_def_defaults(&def, kind, &shape);
  def.layer = layer;
  def.mask = mask;
  uint32_t id = 0;
  bk_physics_world_add(w, &def, &id);
  return id;
}

int main(void) {
  BkPhysicsWorld *w = NULL;
  if (bk_physics_world_new(64.0f, &w) != BK_OK) return 1;
  BkCollideShape s;
  bk_collide_rect(0.0f, 400.0f, 640.0f, 40.0f, &s);
  add(w, BK_BODY_STATIC, s, LEVEL, BK_COLLIDE_ALL_LAYERS);                 /* the floor, its top at y = 400 */
  bk_collide_rect(100.0f, 364.0f, 24.0f, 36.0f, &s);
  uint32_t hero = add(w, BK_BODY_KINEMATIC, s, HERO, BK_COLLIDE_ALL_LAYERS);
  bk_collide_rect(160.0f, 300.0f, 30.0f, 30.0f, &s);
  uint32_t crate = add(w, BK_BODY_DYNAMIC, s, CRATES, BK_COLLIDE_ALL_LAYERS);   /* falls onto the floor */
  bk_collide_circle((BkVec2){250.0f, 380.0f}, 8.0f, &s);
  BkBodyDef def;
  bk_body_def_defaults(&def, BK_BODY_STATIC, &s);
  def.sensor = 1;                                                          /* a coin: reports, pushes nothing */
  def.layer = COINS;
  def.mask = HERO;                                                         /* and notices only the hero */
  uint32_t coin = 0;
  bk_physics_world_add(w, &def, &coin);

  BkPhysicsSettings set;
  bk_physics_world_settings(w, &set);
  float step = set.fixed_step;
  int coins = 0;
  BkSlideResult r;
  BkSlideHit hits[4];
  size_t n = 0;
  for (int frame = 0; frame < 90; frame++) {                               /* walk right for a second and a half */
    BkVec2 at, motion = {frame < 30 ? 0.0f : 200.0f * step, 0.0f};         /* wait for the crate to land first */
    bk_physics_world_move_and_slide(w, hero, motion, NULL, LEVEL, &r, hits, 4, &n);   /* crates don't stop it */
    bk_physics_world_position(w, hero, &at);
    bk_physics_world_set_velocity(w, hero, (BkVec2){r.delta.x / step, r.delta.y / step});
    bk_physics_world_step_once(w);
    bk_physics_world_set_position(w, hero, (BkVec2){at.x + r.delta.x, at.y + r.delta.y});
    BkContactEvent events[8];
    size_t count = 0;
    bk_physics_world_events(w, events, 8, &count);
    for (size_t i = 0; i < count && i < 8; i++) {
      if (events[i].begin && (events[i].a == coin || events[i].b == coin)) {
        coins++;
        bk_physics_world_remove(w, coin, NULL);                            /* collected */
      }
    }
  }
  BkVec2 h, c;
  bk_physics_world_position(w, hero, &h);
  bk_physics_world_position(w, crate, &c);
  printf("hero at x %.1f, crate at (%.1f, %.1f), %d coin\n", h.x, c.x, c.y, coins);   /* shoved along the floor */

  /* Kick the crate up: an impulse of 100 on a mass of 2 adds 50 to its speed at once. */
  BkVec2 before, after;
  bk_physics_world_set_mass(w, crate, 2.0f);
  bk_physics_world_velocity(w, crate, &before);
  bk_physics_world_apply_impulse(w, crate, (BkVec2){0.0f, -100.0f});
  bk_physics_world_velocity(w, crate, &after);
  float kick = after.y - before.y;
  uint32_t kind = 0;
  bk_physics_world_kind(w, crate, &kind);
  size_t bodies = 0;
  bk_physics_world_len(w, &bodies);
  printf("kick %.1f, %zu bodies left\n", kick, bodies);
  int ok = h.x > 300.0f && c.x > h.x + 20.0f && fabsf(c.y - 385.0f) < 0.5f && coins == 1 &&
           bk_physics_world_contains(w, coin) == 0 && kick > -50.01f && kick < -49.99f &&
           kind == BK_BODY_DYNAMIC && bodies == 3;
  bk_physics_world_free(w);
  return ok ? 0 : 3;
}
```

`tests/c/physics_smoke.c` goes through every world call, misuse included.

## Camera

A `BkCamera` is a handle (`bk_camera_new(viewport, &cam)`, freed with `bk_camera_free`) for a centre-based 2D camera:
world point `center` shows at the middle of the screen rectangle `viewport`, magnified by `zoom` screen pixels per
world unit, with no rotation. Two plain value types go with it: `BkRect {x, y, w, h}` (`int32_t`, a screen rectangle)
and `BkAabb {min, max}` (two `BkVec2`, a world rectangle). World and screen both have y down. A new camera shows world
point (w/2, h/2) at the viewport's middle, so world and screen agree until it moves, at zoom 1, with no bounds and pixel
snapping on.

Every setter checks its values: a NaN or infinity, a value beyond ±`BK_MAX_COORD`, a negative dead zone, follow
speed, amplitude, duration or frequency, a zoom of 0 or less, a viewport of width or height 0, or bounds whose `min`
is past their `max` is `BK_ERR_INVALID` and changes nothing. Zooms are held between `BK_MIN_SCALE` and `BK_MAX_SCALE`.
A freed handle is `BK_ERR_HANDLE` (handles are never reused) and a null pointer `BK_ERR_NULL`. The calls that answer
yes or no return 1 or 0: `bk_camera_bounds`, `bk_camera_target`, `bk_camera_pixel_snap`, `bk_camera_is_shaking` and
`bk_camera_place`.

- **Where it looks.** `bk_camera_viewport`/`_set_viewport` (the centre stays on its world point),
  `_center`/`_set_center`, `_scroll(delta)`, `_zoom`/`_set_zoom`, and `_zoom_about(screen, zoom)`, which keeps the world
  point under screen point `screen` where it is, for zooming toward the mouse.
- **Bounds.** `bk_camera_set_bounds(cam, &rect)` keeps the view inside a world rectangle (`NULL` lets it go anywhere).
  On an axis where the bounds are smaller than the view, the view is centred on them. A tile layer's
  `bk_tile_layer_world_bounds` is a ready-made value. `bk_camera_bounds` returns 1 and writes them, or 0 if there are
  none.
- **Pixel snap.** `bk_camera_set_pixel_snap(cam, 1)` (the default) rounds `bk_camera_origin`, the screen point that
  world (0, 0) lands on, to whole pixels without revealing anything outside the bounds. Scrolled pixel art stays
  crisp.
- **Converting.** `bk_camera_world_to_screen`, `_screen_to_world` (what is under the mouse) and `_visible_world` (the
  world rectangle on screen now, shake included: draw only what overlaps it). `_world_rect_to_screen` rounds each edge
  of a world rectangle on its own, so neighbours share edges on screen at any zoom.
- **Drawing a sprite.** `bk_camera_place(cam, img_w, img_h, pos, &opts, &x, &y, &out)` turns blit options for an image
  at world point `pos` into a position and options for `bk_surface_blit_ex` or `bk_gpu_canvas_blit_ex`. The pivot
  lands on `pos` and the zoom is multiplied into the scale. It returns 0 when nothing of it can show, so you can skip
  the blit. `opts` may be `NULL` for the defaults, and `out` may be the same pointer as `opts`. Clip the target to the
  viewport.
- **Following.** `bk_camera_follow(cam, point)` every frame, then `bk_camera_update(cam, dt)`.
  `bk_camera_set_dead_zone(cam, size)` is a world-sized rectangle around the centre the target can move in without
  the camera moving. `bk_camera_set_follow_speed(cam, s)` moves the camera `s * dt` of the way (at most all of it) on
  each update, never overshooting; 0, the default, follows at once. `bk_camera_dead_zone(cam, &size)` and
  `bk_camera_follow_speed(cam, &s)` read them back. `bk_camera_target` (1/0) and
  `bk_camera_unfollow` complete the set.
- **Shake.** `bk_camera_shake(cam, amplitude_px, duration_s, frequency_hz)` wobbles the view with seeded noise that
  fades with the square of the time left. A shake weaker than the running one is ignored. `_stop_shake`, `_is_shaking`,
  `_shake_offset` (pixels, not rounded) and `_shake_seed`/`_set_shake_seed` complete the set; the same seed and calls
  give the same shake. `bk_camera_update` runs the shake and ignores a negative or non-finite `dt`.

- **Parallax.** `bk_camera_parallax(dst, src, fx, fy)` makes `dst` the camera for a layer that scrolls `fx` times as
  fast as `src` across and `fy` times as fast down: 0 stays put (a sky), below 1 is behind (hills), 1 is `src`
  itself, above 1 in front. `dst` gets `src`'s viewport, zoom, pixel snapping and current shake, no bounds and no
  target, and looks at `src`'s centre (after its bounds) times the factors, so all layers line up at world (0, 0);
  move a layer with its offset to line it up elsewhere. Draw that layer and place its sprites through `dst`, and call
  this again each frame after `bk_camera_update(src, ...)`: one spare handle serves every backdrop. `dst` may be
  `src`. Factors must be finite and not negative. With both factors 1 and pixel snapping on, `dst` draws exactly like
  `src`.
`bk_camera_live_handles` counts the cameras not yet freed.

```c
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkCamera *cam = NULL;
  if (bk_camera_new((BkRect){0, 0, 320, 180}, &cam) != BK_OK) return 1;
  BkAabb level = {{0.0f, 0.0f}, {1000.0f, 400.0f}};
  bk_camera_set_bounds(cam, &level);                         /* never show past the level's edges */
  bk_camera_set_dead_zone(cam, (BkVec2){64.0f, 48.0f});
  bk_camera_set_follow_speed(cam, 8.0f);

  BkVec2 hero = {100.0f, 300.0f};
  for (int frame = 0; frame < 180; frame++) {                 /* run right for two seconds, then stand */
    if (frame < 120) hero.x += 4.0f;
    bk_camera_follow(cam, hero);
    bk_camera_update(cam, 1.0f / 60.0f);
  }
  BkVec2 c, seen;
  bk_camera_center(cam, &c);
  bk_camera_world_to_screen(cam, hero, &seen);                /* settled on the dead zone's corner */
  printf("hero %.0f, camera (%.1f, %.1f), hero on screen (%.1f, %.1f)\n", hero.x, c.x, c.y, seen.x, seen.y);
  int ok = fabsf(seen.x - 192.0f) < 0.5f && fabsf(seen.y - 114.0f) < 0.5f;

  BkVec2 mouse = {200.0f, 110.0f}, before, after;             /* zoom in 2x toward the mouse */
  bk_camera_screen_to_world(cam, mouse, &before);
  bk_camera_zoom_about(cam, mouse, 2.0f);
  bk_camera_screen_to_world(cam, mouse, &after);
  ok = ok && fabsf(after.x - before.x) < 0.5f && fabsf(after.y - before.y) < 0.5f;   /* within snapping */

  BkBlitOptions o;                                            /* a 16 x 16 sprite centred on the hero */
  bk_blit_options_init(&o);
  o.pivot_x = o.pivot_y = 8.0f;
  float x = 0.0f, y = 0.0f;
  ok = ok && bk_camera_place(cam, 16, 16, hero, &o, &x, &y, &o) == 1 && o.scale_x == 2.0f;
  ok = ok && bk_camera_place(cam, 16, 16, (BkVec2){0.0f, 0.0f}, NULL, &x, &y, &o) == 0;   /* off screen: skip */

  bk_camera_set_shake_seed(cam, 7);
  bk_camera_shake(cam, 6.0f, 0.5f, 20.0f);                    /* a landing thump */
  bk_camera_update(cam, 0.1f);
  BkVec2 wobble;
  bk_camera_shake_offset(cam, &wobble);
  ok = ok && bk_camera_is_shaking(cam) == 1 && fabsf(wobble.x) <= 6.0f && fabsf(wobble.y) <= 6.0f;
  bk_camera_update(cam, 0.5f);
  ok = ok && bk_camera_is_shaking(cam) == 0;

  BkCamera *far = NULL;                                       /* a backdrop scrolling half as fast */
  bk_camera_new((BkRect){0, 0, 1, 1}, &far);
  bk_camera_stop_shake(cam);
  bk_camera_parallax(far, cam, 0.5f, 0.5f);
  BkVec2 a, b, near0, near1;
  bk_camera_origin(far, &a);
  bk_camera_origin(cam, &near0);
  bk_camera_scroll(cam, (BkVec2){40.0f, 0.0f});
  bk_camera_parallax(far, cam, 0.5f, 0.5f);                   /* again after every update */
  bk_camera_origin(far, &b);
  bk_camera_origin(cam, &near1);
  ok = ok && 2.0f * (b.x - a.x) == near1.x - near0.x && b.y == a.y;   /* it moves half as far on screen */
  ok = ok && bk_camera_parallax(far, cam, -1.0f, 0.5f) == BK_ERR_INVALID;
  bk_camera_free(far);

  ok = ok && bk_camera_set_zoom(cam, NAN) == BK_ERR_INVALID;   /* refused, nothing changed */
  bk_camera_free(cam);
  ok = ok && bk_camera_update(cam, 0.1f) == BK_ERR_HANDLE && bk_camera_live_handles() == 0;
  return ok ? 0 : 2;
}
```

`tests/c/camera_smoke.c` goes through every camera call, misuse included.

## Tile layers

A `BkTileLayer` handle (`bk_tile_layer_new(width, height, tile_w, tile_h, &layer)`, freed with `bk_tile_layer_free`) is
a grid of `uint32_t` tile ids with 1 to `BK_MAX_TILE_CELLS` cells, each `tile_w` by `tile_h` world units, with its
top-left corner at the layer's offset. Id 0 is an empty cell, and id n shows frame n - 1 of the tile set's sheet. The
top bits turn the tile: `BK_TILE_FLIP_X` (mirror left to right), `BK_TILE_FLIP_Y` (top to bottom) and `BK_TILE_DIAG`
(across the main diagonal, done before the flips). So a quarter turn clockwise is `BK_TILE_DIAG | BK_TILE_FLIP_X`, a
half turn `BK_TILE_FLIP_X | BK_TILE_FLIP_Y` and a quarter turn anticlockwise `BK_TILE_DIAG | BK_TILE_FLIP_Y`.
`BK_TILE_FRAME_MASK` keeps the frame bits. `bk_tile_id(frame, flip_x, flip_y, diag, &id)` and
`bk_tile_frame(id, &frame)` convert, returning 1, or 0 for a frame too big for an id or an empty cell.

- **Settings.** `bk_tile_layer_size`, `_tile_size`/`_set_tile_size`, `_offset`/`_set_offset`, `_opacity`/`_set_opacity`
  (0 to 255, multiplied into every tile) and `_visible`/`_set_visible` (1/0; a hidden layer draws nothing).
- **Cells.** `bk_tile_layer_get(layer, x, y, &id)` returns 1, or 0 outside the layer. `_set` outside the layer is
  `BK_ERR_INVALID`. `_fill_rect(x, y, w, h, id)` ignores the part outside, and `_clear` empties every cell.
  `_tiles(ids, cap, &count)` copies the whole grid row by row (cell (x, y) at `y * width + x`), the usual list pattern.
  `_set_tiles(ids, len)` replaces it, and needs exactly `width * height` ids.
- **Geometry.** `bk_tile_layer_cell_rect(layer, x, y, &aabb)` (1, or 0 outside the layer; `aabb` may be null),
  `bk_tile_layer_world_bounds`, and `bk_tile_layer_cell_at(layer, point, &x, &y)` (1/0; a point on an edge belongs to
  the cell right of or below it). `bk_tile_layer_cells_in(layer, rect, &x0, &y0, &x1, &y1)` gives the block of cells
  touching a world rectangle: columns `x0..x1` and rows `y0..y1`, half-open, inside the layer (empty when the rectangle
  misses it); it may hold one extra cell on each side.
- **Text.** `_to_text(buf, cap, &len)` writes the layer in the tile layer text format (UTF-8, not zero-terminated;
  ask with a null buffer and `cap` 0 for the length first). `bk_tile_layer_from_text(text, len, &line, &layer)` reads
  it back. Wrong text is `BK_ERR_INVALID`, with the line (from 1) in `*line` and the problem in
  `bk_last_error_message`. `bk_tile_layer_load(path, len, &line, &layer)` and `bk_tile_layer_save(layer, path, len)`
  use files, with `BK_ERR_IO` when a file cannot be read or written. The format is a `brightkiln tiles 1` line,
  `size W H`, `tile TW TH`, optional `offset X Y`, `opacity A` and `visible 0|1` lines, `rows`, then H lines of W
  cells. Each cell is `.` or an id followed by any of the letters `x`, `y`, `d` in that order; `#` starts a comment.
- **Drawing.** A tile set is not a handle. `bk_surface_draw_tiles(dst, layer, image, &sheet, camera)` borrows a
  `BkSurface` image and a `BkSpriteSheet` filled by `bk_sprite_sheet_init`. `bk_gpu_canvas_draw_tiles(canvas, layer,
  gpu_image, &sheet, camera)` does the same on a canvas, with the same pixels (exact for opaque tiles, within 2 per
  channel where they blend) and each layer in one batch. Only cells the camera can see are drawn, inside its viewport
  and the target's clip. Each frame is stretched to fill its cell's screen rectangle, and neighbours share edges, so
  there are no seams at any zoom.

`bk_tile_layer_live_handles` counts the layers not yet freed.

```c
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "brightkiln.h"

#define RED 0xff0000ffu
#define BLUE 0x0000ffffu

int main(void) {
  const char *text =
      "brightkiln tiles 1\n"
      "size 4 2\n"
      "tile 8 8\n"
      "rows\n"
      ". 1 2 2x     # an empty cell, red, blue, blue mirrored\n"
      "1 1 1 2d\n";
  BkTileLayer *layer = NULL;
  uint32_t line = 0;
  if (bk_tile_layer_from_text(text, strlen(text), &line, &layer) != BK_OK) return 1;

  uint32_t id = 0, frame = 0, turned = 0;
  bk_tile_layer_get(layer, 3, 0, &id);
  int ok = id == (2u | BK_TILE_FLIP_X) && bk_tile_frame(id, &frame) == 1 && frame == 1;
  bk_tile_id(1, 0, 0, 1, &turned);
  bk_tile_layer_get(layer, 3, 1, &id);
  ok = ok && id == turned;

  BkSurface *image = NULL, *screen = NULL;                   /* frame 0 red, frame 1 blue */
  if (bk_surface_new(16, 8, &image) != BK_OK || bk_surface_new(64, 32, &screen) != BK_OK) return 2;
  bk_draw_rect(image, 0, 0, 8, 8, RED);
  bk_draw_rect(image, 8, 0, 8, 8, BLUE);
  BkSpriteSheet sheet;
  bk_sprite_sheet_init(&sheet, 16, 8, 8, 8, 0, 0);

  BkCamera *cam = NULL;                                      /* the whole 32 x 16 layer, zoomed in 2x */
  bk_camera_new((BkRect){0, 0, 64, 32}, &cam);
  bk_camera_set_zoom(cam, 2.0f);
  bk_camera_set_center(cam, (BkVec2){16.0f, 8.0f});
  if (bk_surface_draw_tiles(screen, layer, image, &sheet, cam) != BK_OK) return 3;
  uint32_t empty = 1, red = 0, blue = 0;
  bk_surface_get_pixel(screen, 4, 4, &empty);                /* cell (0, 0) */
  bk_surface_get_pixel(screen, 20, 4, &red);                 /* cell (1, 0) */
  bk_surface_get_pixel(screen, 60, 28, &blue);               /* cell (3, 1) */
  printf("%08x %08x %08x\n", empty, red, blue);              /* 00000000 ff0000ff 0000ffff */
  ok = ok && empty == 0 && red == RED && blue == BLUE;

  BkVec2 hit = {20.0f, 12.0f};                               /* which cell is this world point in? */
  uint32_t cx = 0, cy = 0;
  ok = ok && bk_tile_layer_cell_at(layer, hit, &cx, &cy) == 1 && cx == 2 && cy == 1;

  size_t len = 0;                                            /* save to text and read it back */
  bk_tile_layer_to_text(layer, NULL, 0, &len);
  char *buf = malloc(len);
  bk_tile_layer_to_text(layer, (uint8_t *)buf, len, &len);
  BkTileLayer *copy = NULL;
  ok = ok && bk_tile_layer_from_text(buf, len, NULL, &copy) == BK_OK;
  uint32_t a[8], b[8];
  size_t na = 0, nb = 0;
  bk_tile_layer_tiles(layer, a, 8, &na);
  bk_tile_layer_tiles(copy, b, 8, &nb);
  ok = ok && na == 8 && nb == 8 && memcmp(a, b, sizeof a) == 0;
  free(buf);

  const char *bad = "brightkiln tiles 1\nsize 2 1\ntile 8 8\nrows\n1 2q\n";
  BkTileLayer *none = NULL;
  ok = ok && bk_tile_layer_from_text(bad, strlen(bad), &line, &none) == BK_ERR_INVALID && line == 5;
  char msg[128] = {0};
  bk_last_error_message((uint8_t *)msg, sizeof msg - 1);
  printf("line %u: %s\n", line, msg);

  bk_tile_layer_free(copy);
  bk_tile_layer_free(layer);
  bk_camera_free(cam);
  bk_surface_free(image);
  bk_surface_free(screen);
  return ok && bk_tile_layer_live_handles() == 0 ? 0 : 4;
}
```

`tests/c/tiles_smoke.c` goes through every tile call, the GPU one included, and misuse.

## Tile collision

A `BkTileCollider` handle merges a tile layer's solid cells into rectangles and keeps them in a collision grid (as
plain shapes) or a physics world (as static bodies), so characters can move and slide over a level. Make one with
`bk_tile_collider_new(layer, mode, items, count, chunk, &out)`, where `mode` says which cells are solid:
`BK_TILE_SOLID_ANY` (every non-empty cell; `items` may be `NULL`), `BK_TILE_SOLID_FRAMES` (cells showing one of the
`count` frame numbers in `items`, flipped or turned any way) or `BK_TILE_SOLID_IDS` (exactly one of the `count` ids,
flag bits included). `bk_tile_collider_new_fn(layer, solid, user, chunk, &out)` asks a function of yours instead: a
`BkTileSolidFn`, `int32_t solid(uint32_t id, void *user)`, answering 1 for solid. It is asked at most once per
distinct id each rebuild, never for id 0, and must not call brightkiln. Free the collider with `bk_tile_collider_free`.
Its shapes stay in the grid or world; detach first to remove them.

- **The merge.** The layer is cut into chunks of `chunk` x `chunk` cells (`bk_tile_collider_chunk`; 0 makes the whole
  layer one chunk, and 16 suits most levels). Within a chunk the cells are scanned row by row from the top, left to
  right. Each solid cell no rectangle has claimed yet starts one, which takes the longest run of unclaimed solid cells
  to its right, then grows down one row at a time while every cell under that run is solid and unclaimed. Rectangles
  never cross a chunk's edge, and their edges are the cells' edges. They are listed chunk by chunk, each chunk's in the
  order they were made, so the same cells always give the same rectangles, whatever the history of edits. Bodies slide
  across the seams without catching. `bk_tile_collider_rects` lists them as `BkAabb`s (the usual list pattern).
- **Syncing.** `bk_tile_collider_sync_grid(c, layer, grid, &options)` or `_sync_world(c, layer, world, &options)`
  rebuilds what is out of date and brings the grid or world in line. `options` is a `BkTileBodyOptions`
  `{layer, mask, friction, restitution, user_data}`, filled with the defaults (layer 1, all layers, 0.5, 0, 0) by
  `bk_tile_body_options_default`; `NULL` means the defaults. Changed options re-add every shape. For settings files,
  `bk_tile_body_options_from_text(text, len, &options)` reads them from one JSON object (`layer`, `mask`,
  `friction`, `restitution`, `user_data`; keys left out keep the defaults) and `bk_tile_body_options_to_text`
  writes them back (defaults left out).
  `bk_tile_collider_ids` lists the shapes' (or bodies') ids in the order of the rectangles, and
  `bk_tile_collider_owns(c, id)` (1/0) tells whether an id is one of them: whether a slide hit or contact was the level.
- **Edits.** After changing cells, call `bk_tile_collider_invalidate(c, x, y, w, h)` with them (clipped to the layer),
  or `_invalidate_all`, then sync again. Only the chunks marked are merged again. A chunk whose rectangles come out the
  same keeps its shapes and their ids; the others' old shapes are removed and their new ones added. A change to the
  layer's size, tile size or offset is noticed by itself. `bk_tile_collider_rebuild(c, layer, &changed)` merges without
  touching a grid or world and says how many chunks changed. `_set_solid(c, mode, items, count)` and
  `_set_solid_fn(c, solid, user)` change the solid cells, and everything is rebuilt on the next sync.
- **One target.** A collider remembers the grid or world it fed. Syncing it with a different one that is still live is
  `BK_ERR_INVALID` until you `bk_tile_collider_detach_grid` or `_detach_world` it, which removes its shapes; a freed
  grid or world is simply forgotten.

`bk_tile_collider_live_handles` counts the colliders not yet freed.

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

/* Frame 2 (id 3, in any flip or turn) is solid; also counts how often it is asked. */
static int32_t is_brick(uint32_t id, void *user) {
  uint32_t frame = 0;
  (*(int *)user)++;
  return bk_tile_frame(id, &frame) == 1 && frame == 2;
}

int main(void) {
  const char *text =
      "brightkiln tiles 1\n"
      "size 8 4\n"
      "tile 16 16\n"
      "rows\n"
      "1 . . . . . . 1\n"
      "1 . . . 3 . . 1     # 3 is a brick\n"
      "1 . . . . . . 1\n"
      "1 1 1 2 2 1 1 1     # 2 is a crumbling block\n";
  BkTileLayer *level = NULL;
  if (bk_tile_layer_from_text(text, strlen(text), NULL, &level) != BK_OK) return 1;

  uint32_t solid[] = {0, 1};                                 /* grass and crumbling blocks, by frame */
  BkTileCollider *walls = NULL;
  BkCollideGrid *grid = NULL;
  if (bk_tile_collider_new(level, BK_TILE_SOLID_FRAMES, solid, 2, 16, &walls) != BK_OK) return 2;
  if (bk_collide_grid_new(32.0f, &grid) != BK_OK) return 3;
  BkTileBodyOptions opts;
  bk_tile_body_options_default(&opts);
  opts.user_data = 7;                                         /* to know the level's shapes by */
  if (bk_tile_collider_sync_grid(walls, level, grid, &opts) != BK_OK) return 4;
  size_t n = 0, shapes = 0;
  bk_tile_collider_rects(walls, NULL, 0, &n);                  /* two walls and one floor */
  bk_collide_grid_len(grid, &shapes);
  int ok = n == 3 && shapes == 3;

  BkCollideShape hero;                                        /* standing on the crumbling blocks */
  bk_collide_rect(58.0f, 34.0f, 10.0f, 12.0f, &hero);
  BkSlideResult r;
  BkSlideHit hits[4];
  size_t nh = 0;
  bk_collide_grid_move_and_slide(grid, &hero, (BkVec2){0.0f, 2.0f}, NULL, 0, BK_COLLIDE_ALL_LAYERS, &r, hits, 4, &nh);
  ok = ok && r.on_floor == 1 && nh >= 1 && bk_tile_collider_owns(walls, hits[0].id) == 1;

  bk_tile_layer_fill_rect(level, 3, 3, 2, 1, 0);               /* they crumble: change the cells, then say which */
  bk_tile_collider_invalidate(walls, 3, 3, 2, 1);
  bk_tile_collider_sync_grid(walls, level, grid, &opts);
  bk_tile_collider_rects(walls, NULL, 0, &n);
  bk_collide_grid_len(grid, &shapes);
  bk_collide_grid_move_and_slide(grid, &hero, (BkVec2){0.0f, 2.0f}, NULL, 0, BK_COLLIDE_ALL_LAYERS, &r, hits, 4, &nh);
  printf("%zu rectangles, %zu shapes, on the floor: %u\n", n, shapes, r.on_floor);   /* 4 rectangles, 4 shapes, 0 */
  ok = ok && n == 4 && shapes == 4 && r.on_floor == 0;

  int asked = 0;                                              /* the bricks only, by a function of yours */
  BkTileCollider *bricks = NULL;
  if (bk_tile_collider_new_fn(level, is_brick, &asked, 0, &bricks) != BK_OK) return 5;
  BkAabb brick;
  bk_tile_collider_rects(bricks, &brick, 1, &n);
  ok = ok && n == 1 && brick.min.x == 64.0f && brick.min.y == 16.0f && asked == 2;   /* asked about ids 1 and 3 */

  ok = ok && bk_tile_collider_sync_grid(bricks, level, grid, NULL) == BK_OK;
  bk_collide_grid_len(grid, &shapes);
  ok = ok && shapes == 5;
  bk_tile_collider_detach_grid(walls, grid);                   /* take the level's shapes out again */
  bk_collide_grid_len(grid, &shapes);
  ok = ok && shapes == 1 && bk_tile_collider_owns(walls, hits[0].id) == 0;

  bk_tile_collider_free(bricks);
  bk_tile_collider_free(walls);
  bk_collide_grid_free(grid);
  bk_tile_layer_free(level);
  return ok && bk_tile_collider_live_handles() == 0 ? 0 : 6;
}
```

`tests/c/tilecollide_smoke.c` goes through every tile collider call, both kinds of target, the camera's parallax and
misuse.

## Particles

An emitter (`BkEmitter`) makes particles from a `BkEmitterConfig` (a plain struct: fill it with
`bk_emitter_config_init`, change what you need; every call checks it and refuses bad values with `BK_ERR_INVALID`).
The spawn shape is `shape` (`BK_SPAWN_POINT`, `_RECT`, `_CIRCLE`, `_RING`, `_LINE`) with its size in `shape_a`
(and a rectangle's height in `shape_b`); `(min, max)` pairs are `BkParticleRange`s; colours are `0xRRGGBBAA`, up to
`BK_MAX_COLOR_STOPS`; `space` is `BK_SPACE_WORLD` or `BK_SPACE_LOCAL`; `collision`, `restitution`, `friction` and
`collision_mask` set how particles meet shapes (see [Particle collision](#particle-collision)). `bk_emitter_start`, `_stop`, `_burst`,
`_update`, `_set_position`, `_set_angle`, `_rng_state`/`_set_rng_state` and the rest follow the Rust `Emitter`;
`bk_emitter_particles` reads the live particles out as `BkParticle`s, oldest first.

- **Reading an emitter**: `bk_emitter_position(e, &p)` (where new particles appear) and `bk_emitter_angle(e,
  &degrees)` (clockwise); `bk_emitter_config(e, &config)` copies its config and `bk_emitter_set_config(e, &config)`
  changes it (live particles keep what they were born with but take the new gravity, drag and colours; if
  `max_particles` shrinks below the live count, the oldest go); `bk_emitter_count(e, &n)` counts live particles and
  `bk_emitter_dropped(e, &n)` (a `uint64_t`) those not made because `max_particles` were live.
- **Its state**: `bk_emitter_is_emitting(e)` answers 1 between start and stop (or the end of `duration`), else 0;
  `bk_emitter_is_done(e)` answers 1 once it is stopped and has no particles left (a one-shot has finished).
  `bk_emitter_clear(e)` removes every live particle (emission carries on if it was on); `bk_emitter_clone(e, &copy)`
  makes a new, separate emitter with the same particles, state and randomness. `bk_emitter_live_handles()` counts
  emitter handles not yet freed, views of emitters in sets included.
- **Configs**: `bk_emitter_config_validate(&config)` answers `BK_OK` for a config every call accepts, else
  `BK_ERR_INVALID` with the message; `bk_emitter_config_color_at(&config, t, &color)` gives the colour `t` of the way
  through a life (0 at birth, 1 at death; clamped). For one particle, `bk_particle_progress(&particle, &p)` gives `age /
  life`, from 0 up to 1.

A `BkParticleSet` holds emitters with ids from 1: `bk_particle_set_add` adds a copy of an emitter,
`bk_particle_set_spawn` makes a one-shot that removes itself when done, and `bk_particle_set_emitter` gives a
`BkEmitter` handle that refers to an emitter inside the set, so every `bk_emitter_*` call works on it (free that handle
with `bk_emitter_free`; once the emitter leaves the set, calls on it are `BK_ERR_INVALID`).
`bk_particle_set_len(set, &n)` counts the emitters and `bk_particle_set_ids(set, ids, cap, &count)` lists them, lowest
first; `bk_particle_set_particles(set, arr, cap, &count)` reads every live particle in drawing order (emitters lowest id
first, each emitter's oldest first). `bk_particle_set_is_one_shot(set, id)` answers 1 for an emitter made by
`bk_particle_set_spawn`, else 0 (also for no such id). `bk_particle_set_remove(set, id, &emitter)` takes an emitter out,
particles and all: 1 with a new handle owning it (pass null if you do not want it), or 0 for no such id.
`bk_particle_set_clear(set)` removes every emitter (ids are still never reused); `bk_particle_set_live_handles()` counts
sets not yet freed.

`bk_surface_draw_emitter`, `bk_surface_draw_particle_set` and `bk_surface_draw_particles` (a `BkParticle` array) draw
in a `BkParticleStyle` (`bk_particle_style_init`, or `NULL` for solid squares): `shape` is `BK_PARTICLE_SQUARE` or
`BK_PARTICLE_DISC`, `blend` `BK_BLEND_ALPHA` or `BK_BLEND_ADD`; pass an image to draw it (or frames `first` to
`first + frames` of `sheet`) scaled to each particle's size, turned and tinted by its colour, and a camera (or `NULL`)
for world coordinates. `bk_gpu_canvas_draw_*` take a `BkGpuImage` and draw the same pixels in one batch. `BkRng` is
the same seeded generator as plain value calls (`bk_rng_init`, `bk_rng_next_u32`, `_next_f32`, `_range`, `_below`,
`_chance`): the same seed gives the same numbers in Rust, C and Python.

```c
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkEmitterConfig sparks;
  bk_emitter_config_init(&sparks);
  sparks.rate = 0.0f;
  sparks.burst = 40;
  sparks.duration = 0.05f;
  sparks.spread = 360.0f;
  sparks.speed.min = 30.0f;
  sparks.speed.max = 80.0f;
  sparks.life.min = 0.3f;
  sparks.life.max = 0.6f;
  sparks.colors[0] = 0xffdc50ffu;                       /* yellow, fading to clear red */
  sparks.colors[1] = 0xff3c0000u;
  sparks.color_count = 2;

  BkParticleSet *effects = NULL;
  uint32_t id = 0;
  BkVec2 at = {64.0f, 48.0f};
  if (bk_particle_set_new(1, &effects) != BK_OK) return 1;
  if (bk_particle_set_spawn(effects, &sparks, at, &id) != BK_OK) return 2;

  BkSurface *screen = NULL;
  bk_surface_new(128, 96, &screen);
  BkParticleStyle style;
  bk_particle_style_init(&style);
  style.shape = BK_PARTICLE_DISC;
  style.blend = BK_BLEND_ADD;
  for (int frame = 0; frame < 10; frame++) {
    bk_particle_set_update(effects, 1.0f / 60.0f);
    bk_surface_fill(screen, 0x00001eff);
    bk_surface_draw_particle_set(screen, effects, &style, NULL, NULL);
  }
  size_t live = 0;
  bk_particle_set_particle_count(effects, &live);
  printf("%zu sparks\n", live);                         /* 40 sparks */

  /* Look inside: the first spark's age, the colour half way, the emitter's state. */
  BkParticle first[1];
  size_t n = 0;
  float progress = 0.0f;
  uint32_t half = 0;
  bk_particle_set_particles(effects, first, 1, &n);
  bk_particle_progress(&first[0], &progress);
  bk_emitter_config_color_at(&sparks, 0.5f, &half);
  int one_shot = bk_particle_set_is_one_shot(effects, id);
  BkEmitter *view = NULL, *copy = NULL;
  bk_particle_set_emitter(effects, id, &view);
  int emitting = bk_emitter_is_emitting(view);
  bk_emitter_clone(view, &copy);                        /* a separate emitter, sparks and all */
  bk_emitter_free(view);
  printf("%zu particles, the first %.2f through its life; half-way colour %08x; one-shot %d, emitting %d\n", n,
         progress, (unsigned)half, one_shot, emitting);

  for (int frame = 0; frame < 60; frame++) bk_particle_set_update(effects, 1.0f / 60.0f);
  int gone = bk_particle_set_contains(effects, id) == 0;  /* the one-shot removed itself */
  size_t emitters = 1, copied = 0;
  bk_particle_set_len(effects, &emitters);
  bk_emitter_count(copy, &copied);                      /* the copy was not updated: all 40 still there */
  bk_emitter_clear(copy);
  int done = bk_emitter_is_done(copy);
  bk_emitter_free(copy);
  bk_surface_free(screen);
  bk_particle_set_free(effects);
  return live == 40 && n == 40 && progress > 0.0f && progress < 1.0f && one_shot == 1 && emitting == 0 && gone &&
                 emitters == 0 && copied == 40 && done == 1 && bk_emitter_live_handles() == 0
             ? 0
             : 3;
}
```

### Particle presets

A config saves to and loads from particle preset text (the same format in Rust, C and Python): a
`brightkiln particles 1` line, then one setting per line named as the `BkEmitterConfig` fields are, with `shape`
written as `point`, `rect W H`, `circle R`, `ring R` or `line LEN`, `(min, max)` pairs as `MIN MAX` (or one number for
both), `gravity` as `X Y`, `colors` as 1 to 4 stops of 8 hex digits `RRGGBBAA` (setting `color_count`), `space` as
`world` or `local`, `collision` as `off`, `die` or `bounce`, and `collision_mask` as 8 hex digits. Settings may come in any order, each at most once; ones left out keep the
`bk_emitter_config_init` defaults. `#` starts a comment.

`bk_emitter_config_to_text(&config, buf, cap, &len)` writes every setting with numbers that read back exactly (ask with
a null buffer and `cap` 0 for the length first; the text is not zero-terminated). `bk_emitter_config_from_text(text,
len, &line, &config)` reads text; `bk_emitter_config_load(path, len, &line, &config)` and
`bk_emitter_config_save(&config, path, len)` use files (`BK_ERR_IO` if one cannot be read or written). Wrong text is
`BK_ERR_INVALID` with the line (from 1) in `*line` (which may be `NULL`) and the problem in `bk_last_error_message`; `*config`
is then unchanged. Colour stops past the last one given copy it. Saving or writing an invalid config is
`BK_ERR_INVALID`.

```c
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
  const char *text =
      "brightkiln particles 1\n"
      "shape circle 6            # a puff of smoke\n"
      "rate 30\n"
      "life 1 2\n"
      "gravity 0 -20\n"
      "colors 5a5a5ac8 3c3c3c00\n";
  BkEmitterConfig smoke;
  uint32_t line = 0;
  if (bk_emitter_config_from_text(text, strlen(text), &line, &smoke) != BK_OK) return 1;
  int ok = smoke.shape == BK_SPAWN_CIRCLE && smoke.shape_a == 6.0f && smoke.life.max == 2.0f;
  ok = ok && smoke.color_count == 2 && smoke.colors[1] == 0x3c3c3c00u;

  /* Write it back out: ask for the length, then fill a buffer. */
  size_t len = 0;
  if (bk_emitter_config_to_text(&smoke, NULL, 0, &len) != BK_OK) return 2;
  char *buf = malloc(len);
  if (!buf || bk_emitter_config_to_text(&smoke, (uint8_t *)buf, len, &len) != BK_OK) return 3;
  BkEmitterConfig copy;
  ok = ok && bk_emitter_config_from_text(buf, len, NULL, &copy) == BK_OK;
  ok = ok && memcmp(&copy, &smoke, sizeof copy) == 0;
  printf("%.*s", (int)len, buf);
  free(buf);

  /* A wrong line is reported by number, and the config is left alone. */
  const char *bad = "brightkiln particles 1\nrate 30\nspread 400\n";
  ok = ok && bk_emitter_config_from_text(bad, strlen(bad), &line, &copy) == BK_ERR_INVALID && line == 3;
  char msg[256] = {0};
  bk_last_error_message((uint8_t *)msg, sizeof msg - 1);
  printf("line %u: %s\n", (unsigned)line, msg);
  return ok ? 0 : 4;
}
```


### Particle collision

Set `collision` in the config to `BK_COLLISION_DIE` (particles are removed where they hit) or `BK_COLLISION_BOUNCE`
(they keep `restitution`, 0 to 1, of the speed into a surface and lose `friction`, 0 to 1, of the speed along it), and
update with `bk_emitter_update_grid(emitter, dt, grid)` or `bk_emitter_update_world(emitter, dt, world)` (and
`bk_particle_set_update_grid` / `_world` for a set). Plain `bk_emitter_update` never collides. Each particle is a
point whose move each step is cast as a segment through the grid, so it cannot pass through a wall however fast it
goes; at most 4 hits are followed per particle per step. `collision_mask` picks the layers it collides with (every
layer by default, 0 for none). A particle whose move starts inside a shape dies with `BK_COLLISION_DIE` and moves
freely for that step with `BK_COLLISION_BOUNCE`. `bk_emitter_hits` counts bounces and deaths. Feed a tile layer in with
`bk_tile_collider_sync_grid`.

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
  /* A 16-cell floor along the bottom row of a tile layer, kept in a grid. */
  const char *text = "brightkiln tiles 1\nsize 16 2\ntile 16 16\nrows\n"
                     ". . . . . . . . . . . . . . . .\n1 1 1 1 1 1 1 1 1 1 1 1 1 1 1 1\n";
  BkTileLayer *layer = NULL;
  BkTileCollider *solid = NULL;
  BkCollideGrid *grid = NULL;
  if (bk_tile_layer_from_text(text, strlen(text), NULL, &layer) != BK_OK) return 1;
  if (bk_tile_collider_new(layer, BK_TILE_SOLID_ANY, NULL, 0, 0, &solid) != BK_OK) return 2;
  if (bk_collide_grid_new(32.0f, &grid) != BK_OK) return 3;
  if (bk_tile_collider_sync_grid(solid, layer, grid, NULL) != BK_OK) return 4;

  BkEmitterConfig sparks;
  bk_emitter_config_init(&sparks);
  sparks.rate = 0.0f;
  sparks.burst = 30;
  sparks.duration = 0.01f;
  sparks.spread = 50.0f;
  sparks.speed.min = 100.0f;
  sparks.speed.max = 200.0f;
  sparks.gravity.y = 500.0f;
  sparks.life.min = sparks.life.max = 2.0f;
  sparks.collision = BK_COLLISION_BOUNCE;
  sparks.restitution = 0.4f;
  sparks.friction = 0.5f;

  BkEmitter *e = NULL;
  BkVec2 at = {128.0f, 4.0f};
  if (bk_emitter_new(&sparks, 1, &e) != BK_OK) return 5;
  bk_emitter_set_position(e, at);
  bk_emitter_start(e);
  for (int step = 0; step < 60; step++) bk_emitter_update_grid(e, 1.0f / 60.0f, grid);

  BkParticle ps[64];
  size_t n = 0;
  uint64_t hits = 0;
  bk_emitter_particles(e, ps, 64, &n);
  bk_emitter_hits(e, &hits);
  int ok = n == 30 && hits > 0;
  for (size_t i = 0; i < n; i++) ok = ok && ps[i].pos.y < 16.0f; /* resting on the floor, none through it */
  printf("%zu sparks, %llu hits\n", n, (unsigned long long)hits);
  bk_emitter_free(e);
  bk_tile_collider_free(solid);
  bk_collide_grid_free(grid);
  bk_tile_layer_free(layer);
  return ok ? 0 : 6;
}
```

## UI

A `BkUi` (`bk_ui_new`, `bk_ui_free`) is brightkiln's own GUI toolkit: a retained widget tree laid out in logical
pixels and drawn by brightkiln itself, with the same rules as the Rust `brightkiln::ui` module (its docs are the
guide). Widgets are `uint32_t` ids from 1, never reused; `BK_UI_ROOT` (1) is an anchor box that always fills the
viewport, and a removed or never-made id is `BK_ERR_INVALID` (as is a call that does not apply to a widget's kind:
`bk_last_error_message` says which); `bk_ui_contains(ui, id)` answers 1 for a live widget, else 0.
`bk_ui_live_handles()` counts the `BkUi` handles not yet freed. The calls mirror the Rust ones:

- **Tree**: `bk_ui_add_row`, `_column`, `_grid` (an array of `BkUiSize` column tracks), `_anchor_box`, `_label`,
  `_button`, `_image`, `_checkbox`, `_slider`, `_text_input` and `_viewport` give the new id through their last
  argument; `bk_ui_remove`, `_parent` (0 for the root), `_children` (`(array, cap, *count)`), `_kind`
  (`BK_UI_KIND_*`), `_text` (buffer, cap, `*len`; a null buffer asks for the length) and `_set_text`.
- **Layout**: `BkUiSize` is `{kind, value}` with `BK_UI_SIZE_FIT`, `_FIXED` (logical pixels) or `_FILL` (a weight).
  `bk_ui_set_size` / `bk_ui_size(ui, id, &width, &height)` (either pointer may be null), `_set_min_max` (`INFINITY`
  for no maximum), `_set_padding` (a `BkUiEdges`, or null for the theme's), `_set_margin`, `_set_gap`, `_set_align`
  (`BK_UI_ALIGN_*`), `_set_columns`, `_set_anchor` (`BK_UI_ANCHOR_*` and an offset), `_set_visible`/`_is_visible`,
  `_set_enabled`/`_is_enabled`, `_is_hovered`, `_is_pressed`, `_layout`, and `_rect` (1 with the physical rectangle, 0
  if the widget is not shown). `bk_ui_set_viewport` / `bk_ui_viewport(ui, &width, &height)` (physical pixels; either
  pointer may be null) and `bk_ui_set_scale` / `bk_ui_scale(ui, &scale)` (physical pixels per logical pixel) set and
  read the size and scale.
- **Look**: `BkUiStyle` holds four `BkUiStateColors` (normal, hovered, pressed, disabled; `0xRRGGBBAA`), the default
  padding, `text_px` and `border_width`; `BkUiTheme` holds one style per kind and part (panels, splits, tabs, scroll
  boxes and scrollbars, docks, floating windows and drop targets, views, rows and column headers, menus, dialogs and
  their title bars, colour pickers), the focus, selection (`selection_inactive` while the window is unfocused), search (`find_match`, `find_current`) and
  `dim` colours, the theme-wide lengths, and the text caret's `caret_blink` (seconds per phase on `bk_ui_step`'s
  clock, 0.5; 0 steady) and `caret_width` (logical pixels, 1). Its first field, `struct_size`, is set by the caller
  before any call (`BkUiTheme t = {.struct_size = sizeof(BkUiTheme)};`), so later versions can add fields at the
  end (0.36).
  `bk_ui_theme_default` fills one; `bk_ui_set_theme` / `bk_ui_theme(ui,
  &theme)`, `bk_ui_set_style` (null goes back to the theme) / `bk_ui_style(ui, id, &style)` (its own style, or the
  theme's for its kind) and `_style` read and change them. `bk_ui_register_font` copies a `BkFont` (it stays yours;
  the built-in font is `BK_UI_BUILTIN_FONT`), `_set_font` picks one per widget; `bk_ui_register_image` copies a
  surface's pixels, `_update_image` replaces them (any size), `_set_image` and `_set_tint` change image widgets and
  viewports, and `_set_gpu_image` (`BK_GPU`) draws an image from a `BkGpuImage` of the same size on canvases of its
  context.
- **Controls**: `bk_ui_checked` (1 or 0)/`_set_checked`; `bk_ui_value`/`_set_value`, `_slider_range`,
  `_set_slider_step` (null for none)/`_slider_step` (1 with the step, 0 for none); `bk_ui_caret` (a byte offset),
  `_set_max_chars` (null for no limit)/`_max_chars`, `_type_text`; `bk_ui_viewport_point` maps a physical pixel to
  image pixels (1 inside, 0 outside). Your own `set` calls queue no events.
- **Focus and input**: `bk_ui_focus`, `_focused` (1 with the id, 0 for none), `_clear_focus`,
  `_set_key_nav`/`_key_nav`; `bk_ui_key(ui, code, down, mods)` with `BK_K_*` codes and `BK_MOD_*` bits (an event's
  `mods` as they are; the constants need no `BK_WINDOW`); `bk_ui_pointer_moved`, `_pointer_button`, `_pointer_left`;
  `bk_ui_handle_event` (`BK_WINDOW`) takes a whole `BkInputEvent`; `bk_ui_handle_actions` reads a `BkActions` through a `BkUiNav` of action ids. Each input call
  returns 1 if the UI consumed it (the game should skip it). `bk_ui_poll` gives `BkUiEvent`s (`BK_UI_EVENT_CLICKED`,
  `_CHANGED`, `_SUBMITTED`, `_BACK`, and the panel, dock and view events below, some with `data`) oldest first;
  `bk_ui_clicked` says whether a widget was clicked this frame and `bk_ui_submitted` whether a text input was
  submitted.
- **Cursor**: `bk_ui_cursor` gives the `BK_CURSOR_*` shape the UI wants now (from a drag in progress, else the widget
  under the pointer: its own cursor, its kind's, then an ancestor's), to show with `bk_display_set_cursor` once a
  frame; `bk_ui_set_widget_cursor` gives a widget its own (`BK_CURSOR_AUTO` takes it away) and `bk_ui_widget_cursor`
  reads it.

```c
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
  BkUi *ui = NULL;
  uint32_t name, shape = 99;
  if (bk_ui_new(320, 200, &ui) != BK_OK) return 1;
  bk_ui_add_text_input(ui, BK_UI_ROOT, "Ada", 3, &name);
  bk_ui_set_size(ui, name, (BkUiSize){BK_UI_SIZE_FIXED, 150}, (BkUiSize){BK_UI_SIZE_FIXED, 30});
  bk_ui_layout(ui);
  bk_ui_pointer_moved(ui, 10, 10);
  if (bk_ui_cursor(ui, &shape) != BK_OK || shape != BK_CURSOR_TEXT) return 2;
  bk_ui_set_widget_cursor(ui, name, BK_CURSOR_HAND);          /* its own beats its kind's */
  if (bk_ui_cursor(ui, &shape) != BK_OK || shape != BK_CURSOR_HAND) return 3;
  printf("cursor %u\n", shape);
  return bk_ui_free(ui);
}
```
- **Drawing**: `bk_ui_draw` (a `BkSurface`), `bk_ui_draw_canvas` (`BK_GPU`, a `BkGpuCanvas`: the same pixels within 2
  per channel) and `bk_ui_draw_list` (an array of `BkUiDrawCmd`, `kind` one of `BK_UI_DRAW_*`) each end the frame.
  `bk_ui_last_draw_list` copies the last built list again without ending another frame, and `bk_ui_draw_text` gives
  a text command's text by index. Laid-out text (a label that wraps, 0.35) comes as `BK_UI_DRAW_LAYOUT`, one command
  per line with its text, position, font and size: `bk_ui_draw` and `bk_ui_draw_canvas` draw it fully, and a renderer
  of your own can draw each line as it draws `BK_UI_DRAW_TEXT`, or exactly: `bk_ui_draw_layout_glyphs` gives the
  line's glyphs (`BkTextGlyph`, placed in physical pixels, their colours as drawn), `bk_ui_draw_layout_decorations`
  its underlines and the like, and `bk_ui_glyph_bitmap` each glyph's coverage, as the text engine's layouts give
  them (above, "Laid-out text"); `bk_ui_draw_layout_to` draws one line onto a surface. `bk_ui_font_set` gives a copy
  of the UI's font set (bk_sans and the registered fonts) to lay text out as the UI does.
- **Labels and text fields' text** (0.35): `bk_ui_set_wrap_width` (a label wraps at a fixed width in logical
  pixels, 1 to 1e6; 0 stops) and `bk_ui_wrap_width`; `bk_ui_set_text_align` and `bk_ui_text_align` (labels, text
  inputs and text areas, a `BK_TEXT_ALIGN_*`); `bk_ui_set_text_overflow` and `bk_ui_text_overflow`
  (`BK_UI_TEXT_OVERFLOW_CLIP` or `_ELLIPSIS`, cut at a grapheme cluster with U+2026); `bk_ui_set_max_lines` and
  `bk_ui_max_lines` (0 for all); `bk_ui_is_truncated` (1 when the last draw did not show all of a label's text);
  rich labels from a `BkRichText`, copied: `bk_ui_add_rich_label`, `bk_ui_set_rich_text` and `bk_ui_rich_text` (a
  new handle, or null for a plain label); `bk_ui_set_placeholder` and `bk_ui_placeholder` (a text input's or area's
  text shown while it is empty); `bk_ui_set_window_focus` (the window lost or got the keyboard focus: the caret is
  hidden meanwhile; `bk_ui_handle_event` does it for the focus events). The UI's text calls count bytes, as the
  text engine does (0.36; see [Text editing](#text-editing)).
- **Links** (0.36): a rich label's tagged spans (`bk_rich_text_push_span_tagged`) are links, drawn in the theme's
  `link` colour where their own style sets none (`link_hover` under the pointer). Over one the cursor is
  `BK_CURSOR_HAND` and `bk_ui_hovered_link(ui, &label, &tag)` gives 1 (0 over none); a click on it (pressed and
  released on the same link) queues `BK_UI_EVENT_LINK` with the tag in `data`. A label with links takes the
  keyboard focus: Tab walks its links one by one (the focus outline goes around the link), and Enter, Space or
  accept opens the focused one. Links are hit tested where the label was last drawn.
- **Rich text areas** (0.36): `bk_ui_add_rich_text_area`, or `bk_ui_set_rich_text` on a text area, folds a
  `BkRichText`'s spans into flat runs (one style and one tag each) under its root style; `bk_ui_rich_text` reads
  the area back flat (one span per run, links as tagged spans around them; null for a plain area). Typed text takes
  the style of the character before it (at a line's start, the one after), and a link's tag only inside the link.
  `bk_ui_apply_text_style(ui, area, start, end, css, len)` applies CSS declarations property by property (what they
  set replaces, what they leave out stays; `em` sizes of the area's root size), `bk_ui_style_selection` to the
  selection (with nothing selected, to the next typed text); `bk_ui_clear_text_style` takes off a comma-separated
  list of properties (`font`, `text-decoration` and the longhands; empty for all); `bk_ui_set_text_link` makes a
  range a link (tag 0: none). Each is one undo step when it changes something. `bk_ui_text_style_at` gives a range's
  style as CSS text for a toolbar: every property resolved to its value there, left out where the text differs. A
  rich area's links show in the link colours; Ctrl+click (Command+click on a Mac) or Ctrl+Enter with the caret in one
  queues `BK_UI_EVENT_LINK` (the hand cursor only while the modifier is held), and `bk_ui_hovered_link` reports them.
  Copying from a rich area keeps its styles beside the text, and pasting that same text into a rich area brings them
  along (Ctrl+Shift+V: plain). The text guide's "Rich text areas" has an example.

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkUi *ui = NULL;
  if (bk_ui_new(320, 240, &ui) != BK_OK) return 1;
  uint32_t menu, play, volume;
  bk_ui_add_column(ui, BK_UI_ROOT, &menu);
  bk_ui_set_anchor(ui, menu, BK_UI_ANCHOR_CENTER, 0, 0);
  bk_ui_set_gap(ui, menu, 8);
  bk_ui_add_label(ui, menu, S("Main menu"), &(uint32_t){0});
  bk_ui_add_button(ui, menu, S("Play"), &play);
  bk_ui_add_slider(ui, menu, 0, 10, 5, &volume);
  float step = 1;
  bk_ui_set_slider_step(ui, volume, &step);

  /* A click: press and release inside the button. */
  BkUiRect r;
  bk_ui_layout(ui);
  if (bk_ui_rect(ui, play, &r) != 1) return 2;
  if (bk_ui_pointer_button(ui, 1, 1, r.x + 2, r.y + 2) != 1) return 3; /* consumed: the game skips it */
  bk_ui_pointer_button(ui, 1, 0, r.x + 2, r.y + 2);
  BkUiEvent e;
  if (bk_ui_poll(ui, &e) != 1 || e.widget != play || e.kind != BK_UI_EVENT_CLICKED) return 4;

  /* Keys: the click focused Play; Tab moves on to the slider and Right steps it. */
  bk_ui_key(ui, BK_K_TAB, 1, 0);
  bk_ui_key(ui, BK_K_RIGHT, 1, 0);
  float v;
  bk_ui_value(ui, volume, &v);
  printf("volume %.0f\n", v); /* 6 */

  BkSurface *screen = NULL;
  bk_surface_new(320, 240, &screen);
  bk_surface_fill(screen, 0x0a0a14ffu);
  bk_ui_draw(ui, screen); /* also ends the frame */
  size_t n;
  bk_ui_last_draw_list(ui, NULL, 0, &n);
  printf("%zu draw commands\n", n);
  bk_surface_free(screen);
  bk_ui_free(ui);
  return v == 6 ? 0 : 5;
}
```

### Themes as text

A `BkUiTheme` can be kept in a text file, one `name = value` per line after the header `brightkiln theme 1`
(`button.hovered.background = 70 80 116`, `button.padding = 12 6`, `button.text_px = 16`, `focus = 255 196 64`,
`slider_length = 120`; `#` starts a comment). Settings left out keep the `bk_ui_theme_default` values; the full list
of names is in the tutorial's section 16 and the Rust UI guide. A colour is `R G B` (opaque) or `R G B A`, 0 to 255;
padding is 1, 2 or 4 numbers (all sides; X Y; left top right bottom).

`bk_ui_theme_to_text(&theme, buf, cap, &len)` writes every setting in a fixed order with numbers that read back
exactly (ask with a null buffer and `cap` 0 for the length; the text is not zero-terminated).
`bk_ui_theme_from_text(text, len, &line, &theme)` reads text; `bk_ui_theme_load(path, len, &line, &theme)` and
`bk_ui_theme_save(&theme, path, len)` use files (`BK_ERR_IO` if one cannot be read or written). Wrong text is
`BK_ERR_INVALID` with the line (from 1) in `*line` (may be `NULL`) and the problem in `bk_last_error_message`;
`*theme` is then unchanged. Writing or saving an invalid theme is `BK_ERR_INVALID`.

```c
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
  const char *text =
      "brightkiln theme 1\n"
      "# A warmer button; the rest stays dark.\n"
      "button.normal.background = 120 60 40\n"
      "button.hovered.background = 150 80 50\n"
      "button.text_px = 18\n";
  BkUiTheme warm = {.struct_size = sizeof(BkUiTheme)};
  uint32_t line = 0;
  if (bk_ui_theme_from_text(text, strlen(text), &line, &warm) != BK_OK) return 1;
  int ok = warm.button.normal.background == 0x783c28ffu && warm.button.text_px == 18.0f;

  BkUi *ui = NULL;
  if (bk_ui_new(320, 240, &ui) != BK_OK || bk_ui_set_theme(ui, &warm) != BK_OK) return 2;

  /* Write it back out: ask for the length, then fill a buffer. */
  size_t len = 0;
  if (bk_ui_theme_to_text(&warm, NULL, 0, &len) != BK_OK) return 3;
  char *buf = malloc(len);
  if (!buf || bk_ui_theme_to_text(&warm, (uint8_t *)buf, len, &len) != BK_OK) return 4;
  BkUiTheme copy = {.struct_size = sizeof(BkUiTheme)};
  ok = ok && bk_ui_theme_from_text(buf, len, NULL, &copy) == BK_OK;
  ok = ok && memcmp(&copy, &warm, sizeof copy) == 0;
  free(buf);

  /* A wrong line is reported by number, and the theme is left alone. */
  const char *bad = "brightkiln theme 1\nbutton.text_px = 900\n";
  ok = ok && bk_ui_theme_from_text(bad, strlen(bad), &line, &copy) == BK_ERR_INVALID && line == 2;
  char msg[256] = {0};
  bk_last_error_message((uint8_t *)msg, sizeof msg - 1);
  printf("line %u: %s\n", (unsigned)line, msg);
  bk_ui_free(ui);
  return ok ? 0 : 5;
}
```

### Immediate style

For panels rebuilt from your own state each frame (debug overlays, quick tools), describe the panel as calls
between `bk_ui_imm_begin(ui, panel)` (a row, column, grid or anchor box, or a dock panel) and `bk_ui_imm_end(ui)`, once per frame
after input and before drawing. They make ordinary widgets the first time and reuse them afterwards: a call takes
last frame's widget with the same kind and place among the same-kind calls in its scope, or the same id given just
before it with `bk_ui_imm_id(ui, s, len)` (use one for list items that come and go). Widgets not called in a frame are
removed, and the panel's children follow the call order.

- `bk_ui_imm_label(ui, s, len, &id)` and `bk_ui_imm_image(ui, image, &id)` (the id pointer may be null).
- `bk_ui_imm_button(ui, s, len)` returns 1 when the button was clicked this frame (since the last draw).
- `bk_ui_imm_checkbox(ui, s, len, &checked)` and `bk_ui_imm_slider(ui, min, max, &value)` show your value and return 1
  when the user changed it since the last call, writing the new value back; when your value changed instead, the
  widget follows it. `bk_ui_imm_text_input(ui, s, len)` works the same way but leaves the text with the widget:
  after a 1, read it with `bk_ui_text` on `bk_ui_imm_last`.
- `bk_ui_imm_begin_row`, `_begin_column` and `_begin_grid(ui, columns, count, &id)` open nested scopes, closed by
  `bk_ui_imm_end_scope` (`bk_ui_imm_end` closes any left open).
- `bk_ui_imm_last(ui, &id)` gives the last call's widget (0 before the first) for any other `bk_ui_*` call, and
  `bk_ui_imm_created` is 1 when that call made it (style it then); `bk_ui_imm_active` is 1 inside a frame.

A call outside a frame, a second `bk_ui_imm_begin`, or an id used twice by same-kind calls in one scope is
`BK_ERR_INVALID`.

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

typedef struct {
  int sound;
  float volume;
  int plays;
} Settings;

/* One frame of the panel: the same calls every frame. */
static int frame(BkUi *ui, uint32_t panel, Settings *st) {
  if (bk_ui_imm_begin(ui, panel) != BK_OK) return -1;
  bk_ui_imm_label(ui, S("Settings"), NULL);
  if (bk_ui_imm_created(ui)) {
    uint32_t title;
    bk_ui_imm_last(ui, &title);
    bk_ui_set_margin(ui, title, (BkUiEdges){0, 0, 0, 8});
  }
  bk_ui_imm_checkbox(ui, S("Sound"), &st->sound);
  bk_ui_imm_begin_row(ui, NULL);
  bk_ui_imm_label(ui, S("Volume"), NULL);
  bk_ui_imm_slider(ui, 0, 1, &st->volume);
  bk_ui_imm_end_scope(ui);
  if (bk_ui_imm_button(ui, S("Play")) == 1) st->plays++;
  uint32_t play;
  bk_ui_imm_last(ui, &play);
  bk_ui_imm_end(ui);
  return (int)play;
}

int main(void) {
  BkUi *ui = NULL;
  uint32_t panel;
  if (bk_ui_new(320, 240, &ui) != BK_OK || bk_ui_add_column(ui, BK_UI_ROOT, &panel) != BK_OK) return 1;
  Settings st = {1, 0.5f, 0};
  int play = frame(ui, panel, &st);

  /* The player clicks Play; the next frame's call answers it, with the same widget. */
  BkUiRect r;
  bk_ui_layout(ui);
  bk_ui_rect(ui, (uint32_t)play, &r);
  bk_ui_pointer_button(ui, 1, 1, r.x + 2, r.y + 2);
  bk_ui_pointer_button(ui, 1, 0, r.x + 2, r.y + 2);
  int again = frame(ui, panel, &st);
  size_t ncmd = 0;
  bk_ui_draw_list(ui, NULL, 0, &ncmd); /* drawing ends the frame: the click is answered once */

  /* The game turns the sound off itself: the checkbox follows. */
  st.sound = 0;
  frame(ui, panel, &st);
  uint32_t kids[8];
  size_t n = 0;
  bk_ui_children(ui, panel, kids, 8, &n);
  int ok = again == play && st.plays == 1 && n == 4 && bk_ui_checked(ui, kids[1]) == 0;
  printf("plays: %d\n", st.plays);
  bk_ui_free(ui);
  return ok ? 0 : 2;
}
```

#### Immediate panels: splits, scroll boxes and tabs

Panel scopes work like rows, closed by `bk_ui_imm_end_scope`, and keep what the user changes in their widgets:

- `bk_ui_imm_begin_split(ui, BK_UI_HORIZONTAL or BK_UI_VERTICAL, &id)`: each call inside is a pane, in call order.
  `bk_ui_imm_pane_weight(ui, weight)` gives the current pane (the last call's widget when it is a pane, else the
  innermost open scope that is one) its weight only in the frame that made it, so the user's bar drags persist.
- `bk_ui_imm_begin_scroll(ui, &id)`: a scroll box; its offset persists.
- `bk_ui_imm_begin_tabs(ui, &id)` and, inside, `bk_ui_imm_begin_tab(ui, title, len)` for each page (a column; the
  page is `bk_ui_imm_last`). The tab call returns 1 when its page is the one shown (as of the call), else 0: call the
  page's content either way, since a page whose calls are skipped loses its widgets, and use the result to skip
  expensive updates. Closing a tabs scope keeps the pages in the order they have, so tab drags persist: a new page
  goes at the end, a page not called is removed, and the selected page stays selected.

For docked tools, keep the dock retained and run one immediate frame per dock panel (from `bk_ui_add_dock_panel`),
one after another; `bk_ui_imm_begin` on the dock itself or its stacks is `BK_ERR_INVALID`. A tab page outside a tabs
scope, or a pane weight with no pane, is `BK_ERR_INVALID` too.

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

/* One frame: an outliner beside tabs; returns which tab shows (0 or 1). */
static int frame(BkUi *ui, uint32_t panel, uint32_t *tabs) {
  int shown = -1;
  bk_ui_imm_begin(ui, panel);
  uint32_t split;
  bk_ui_imm_begin_split(ui, BK_UI_HORIZONTAL, &split);
  if (bk_ui_imm_created(ui)) bk_ui_set_size(ui, split, (BkUiSize){BK_UI_SIZE_FILL, 1}, (BkUiSize){BK_UI_SIZE_FILL, 1});
  bk_ui_imm_begin_scroll(ui, NULL);
  bk_ui_imm_pane_weight(ui, 1.0f);
  for (int i = 0; i < 20; i++) bk_ui_imm_label(ui, S("object"), NULL);
  bk_ui_imm_end_scope(ui);
  bk_ui_imm_begin_tabs(ui, tabs);
  bk_ui_imm_pane_weight(ui, 3.0f);
  const char *titles[2] = {"Scene", "Assets"};
  for (int i = 0; i < 2; i++) {
    if (bk_ui_imm_begin_tab(ui, S(titles[i])) == 1) shown = i;
    bk_ui_imm_label(ui, S(titles[i]), NULL); /* always called */
    bk_ui_imm_end_scope(ui);
  }
  bk_ui_imm_end(ui);
  return shown;
}

int main(void) {
  BkUi *ui = NULL;
  uint32_t panel, tabs;
  if (bk_ui_new(480, 240, &ui) != BK_OK || bk_ui_add_column(ui, BK_UI_ROOT, &panel) != BK_OK) return 1;
  bk_ui_set_size(ui, panel, (BkUiSize){BK_UI_SIZE_FILL, 1}, (BkUiSize){BK_UI_SIZE_FILL, 1});
  int first = frame(ui, panel, &tabs);
  uint32_t pages[2];
  size_t n = 0;
  bk_ui_children(ui, tabs, pages, 2, &n);
  bk_ui_select_tab(ui, pages[1]); /* as a click on its header would */
  int second = frame(ui, panel, &tabs);
  float w = 0;
  bk_ui_pane_weight(ui, tabs, &w);
  printf("shown: %d then %d, weight %.0f\n", first, second, w);
  bk_ui_free(ui);
  return first == 0 && second == 1 && w == 3.0f ? 0 : 2;
}
```

### Panels

Splits, tabs and scroll boxes are containers like rows and columns, so widgets go in them with the usual `bk_ui_add_*`
calls.

- **Splits**: `bk_ui_add_split(ui, parent, BK_UI_HORIZONTAL or BK_UI_VERTICAL, &id)`; its children are panes with a
  draggable bar between each pair (`BkUiTheme.split_width` thick). `bk_ui_set_pane_weight`/`_pane_weight` share the
  room (the user's drags change the weights; `BK_UI_EVENT_CHANGED`), `bk_ui_split_orientation` reads it back.
- **Tabs**: `bk_ui_add_tabs`; each child is a page with a header (`bk_ui_set_tab_title` / `bk_ui_tab_title(ui, page,
  buf, cap, &len)`, read like `bk_ui_text`). `bk_ui_select_tab(ui, page)` shows one, `bk_ui_selected_tab(ui, tabs,
  &page)` (1, or 0 with no pages) reads it, `bk_ui_tab_rect` gives a header's rectangle. A click picks a page
  (`BK_UI_EVENT_CHANGED`) and a drag along the strip reorders them (`BK_UI_EVENT_REORDERED`; read the order with
  `bk_ui_children`).
- **Scroll boxes**: `bk_ui_add_scroll` (children laid out as a column), `bk_ui_set_scroll_axes` /
  `bk_ui_scroll_axes(ui, id, &x, &y)` (1 or 0 each; either pointer may be null). These also work on views and text
  areas: `bk_ui_set_scroll_offset`/`_scroll_offset` (logical pixels), `_scroll_content_size`, and
  `bk_ui_scroll_into_view(ui, widget)`. `bk_ui_pointer_wheel(ui, dx, dy, x, y)` scrolls the innermost scroller under
  the pointer by lines of 40 logical pixels (positive: right / up, as window events report it; 1 if the UI consumed
  it); user scrolling queues `BK_UI_EVENT_SCROLLED`.

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkUi *ui = NULL;
  uint32_t split, tabs, scroll, scene, log, id;
  BkUiSize fill = {BK_UI_SIZE_FILL, 1};
  if (bk_ui_new(640, 360, &ui) != BK_OK) return 1;
  bk_ui_add_split(ui, BK_UI_ROOT, BK_UI_HORIZONTAL, &split);
  bk_ui_set_size(ui, split, fill, fill);
  bk_ui_add_tabs(ui, split, &tabs);
  bk_ui_add_scroll(ui, split, &scroll);
  bk_ui_set_pane_weight(ui, tabs, 2); /* two thirds of the width */
  bk_ui_add_column(ui, tabs, &scene);
  bk_ui_set_tab_title(ui, scene, S("Scene"));
  bk_ui_add_column(ui, tabs, &log);
  bk_ui_set_tab_title(ui, log, S("Log"));
  bk_ui_select_tab(ui, log);
  for (int i = 0; i < 50; i++) bk_ui_add_label(ui, scroll, S("a long list of labels"), &id);
  bk_ui_layout(ui);

  BkUiRect r;
  bk_ui_rect(ui, scroll, &r);
  int moved = bk_ui_pointer_wheel(ui, 0, -2, r.x + 10, r.y + 10); /* two lines down */
  float x, y;
  bk_ui_scroll_offset(ui, scroll, &x, &y);
  BkUiEvent e;
  while (bk_ui_poll(ui, &e) == 1)
    if (e.kind == BK_UI_EVENT_SCROLLED) printf("scrolled to %.0f\n", y);
  uint32_t shown;
  bk_ui_selected_tab(ui, tabs, &shown);
  bk_ui_free(ui);
  return moved == 1 && y == 80 && shown == log ? 0 : 1;
}
```

### Docking

A dock (`bk_ui_add_dock`) holds named panels in a tree of splits and stacks of tabs, plus floating windows; the user
rearranges them by dragging tabs (a tab dragged `dock_tear` pixels out of its strip tears off and shows drop targets),
and each change queues `BK_UI_EVENT_DOCKED` on the dock.

- `bk_ui_add_dock_panel(ui, dock, name, name_len, title, title_len, &panel)` adds a panel (put its content in it as in
  a column) to the first stack. Names are 1 to 64 of `A-Z a-z 0-9 _ - .`, unique in the dock.
- `bk_ui_dock_move(ui, panel, &target)` moves one: a `BkUiDockTarget` with `kind` `BK_UI_DOCK_TAB` (into stack
  `node` at page `index`), `BK_UI_DOCK_SPLIT` (a new stack on `side`, `BK_UI_SIDE_*`, of `node`: a stack, split,
  floating window or the dock itself) or `BK_UI_DOCK_FLOAT` (a new floating window at `rect`, x, y, width, height).
- Queries: `bk_ui_dock_panel` (by name: 1, or 0), `_dock_panel_name`, `_dock_panels` and `_dock_floats` (lists),
  `_dock_root` and `_dock_of` (1, or 0 for none); floating windows: `bk_ui_raise_float`, `_set_float_rect`,
  `_float_rect`.
- Layouts as text (`brightkiln dock 1`, the format in the tutorial's section 16): `bk_ui_dock_layout_text` (buffer,
  cap, `*len`), `bk_ui_set_dock_layout_text(ui, dock, s, len, &line)`, `bk_ui_save_dock_layout` and
  `_load_dock_layout(ui, dock, path, len, &line)`. Wrong text is `BK_ERR_INVALID` with its line (the pointer may be
  null) and changes nothing; a file that cannot be read or written is `BK_ERR_IO`.

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkUi *ui = NULL;
  uint32_t dock, scene, tree, props, root, floats[4];
  size_t n, len;
  BkUiSize fill = {BK_UI_SIZE_FILL, 1};
  if (bk_ui_new(800, 600, &ui) != BK_OK) return 1;
  bk_ui_add_dock(ui, BK_UI_ROOT, &dock);
  bk_ui_set_size(ui, dock, fill, fill);
  bk_ui_add_dock_panel(ui, dock, S("scene"), S("Scene"), &scene);
  bk_ui_add_dock_panel(ui, dock, S("tree"), S("Outline"), &tree);
  bk_ui_add_dock_panel(ui, dock, S("props"), S("Properties"), &props);

  BkUiDockTarget to = {0};
  bk_ui_dock_root(ui, dock, &root);
  to.kind = BK_UI_DOCK_SPLIT; /* the outline beside the scene */
  to.node = root;
  to.side = BK_UI_SIDE_LEFT;
  bk_ui_dock_move(ui, tree, &to);
  to.kind = BK_UI_DOCK_FLOAT; /* the properties in a window of their own */
  to.rect[0] = 500, to.rect[1] = 60, to.rect[2] = 240, to.rect[3] = 300;
  bk_ui_dock_move(ui, props, &to);
  bk_ui_dock_floats(ui, dock, floats, 4, &n);

  char text[1024];
  bk_ui_dock_layout_text(ui, dock, (uint8_t *)text, sizeof text, &len);
  printf("%.*s", (int)len, text);
  /* ... later (or after the user moved things): put it all back */
  uint32_t line = 0;
  int back = bk_ui_set_dock_layout_text(ui, dock, text, len, &line);
  int bad = bk_ui_set_dock_layout_text(ui, dock, S("brightkiln dock 1\nnonsense\n"), &line);
  bk_ui_free(ui);
  return n == 1 && back == BK_OK && bad == BK_ERR_INVALID && line == 2 ? 0 : 1;
}
```

### Views

Lists, trees and tables (`bk_ui_add_list`, `_tree`, `_table`) show rows from your data, making only the visible ones,
so they handle millions. Rows come from a `BkUiRowSource`: a `user` pointer plus callbacks. `count(user, has_parent,
parent)` says how many rows a parent has (`has_parent` 0: the top level, else `parent` is a row's key), and `row(user,
has_parent, parent, index, row)` fills one with `bk_ui_row_set_key` (unique and stable; it comes set to the index),
`bk_ui_row_add_cell` (one per column), `bk_ui_row_set_icon`, `bk_ui_row_set_check` (null: no check box) and
`bk_ui_row_set_has_children`. Trees and tables with children also give `parent(user, key, &parent)` (1 with the
parent, 0 at the top level); `key` and `find` are optional shortcuts, and `release(user)` (optional) is called once
when the Ui lets go of the source. `bk_ui_set_view_source(ui, view, &source)` copies the struct (null: no rows);
`bk_ui_view_invalidate` makes the view ask again after your data changed.

A text input made to complete with `bk_ui_set_tab_completes(ui, input, 1)` (`bk_ui_tab_completes` reads it) queues
`BK_UI_EVENT_COMPLETE` for Tab instead of moving the focus on (Shift+Tab still moves back): complete its text there.

Text typed while a view has focus (`bk_ui_type_text`) finds a row: the cursor goes to the first row from it whose
first cell begins with the text, case ignored, and the same letter again steps on through the rows starting with it;
a pause of a second of `bk_ui_step` starts again (plain printable keys are not taken as shortcuts while a view has
focus). In views that select several, a drag from empty space, or from a row past its text, draws a rubber band
selecting what it meets (Shift adds, Ctrl toggles, Escape puts the selection back; `bk_ui_step` scrolls while the
pointer is past the top or bottom). A row marked with `bk_ui_row_set_movable(row, 1)` can be dragged among its
siblings: `BK_UI_EVENT_ROW_MOVED` gives its key in `data` and its new index among them (counted with it taken out)
in `ascending`; move it in your data and call `bk_ui_view_invalidate`. In a tree or table given
`bk_ui_set_rows_move_anywhere(ui, view, 1)` (0.34), movable rows also go between any two rows or into a row
marked `bk_ui_row_set_holds_rows(row, 1)` (its middle third), never into themselves: a move under another parent is
`BK_UI_EVENT_ROW_MOVED_TO`, with the key in `data`, its index among the new parent's rows in `ascending` and the
parent in `parent` when `has_parent` is 1 (0: the top level). In a view given `bk_ui_set_rows_drag_out(ui, view, 1)` (0.36)
a press on a row that becomes a drag queues `BK_UI_EVENT_DRAG_OUT`: what is dragged is the view's selection, to give to
the system while the button is held (`bk_display_drag_files` for files). `bk_ui_row_set_dim(row, 1)` draws a row's text dimmed
(undone steps in a history list).

The callbacks run inside Ui calls (layout, drawing, input and the row queries), on the calling thread, while the Ui
is locked: a callback that calls into the same Ui gets `BK_ERR_INVALID` ("inside a row callback"). Other Uis are fine.

- Rows: `bk_ui_view_row_count` (rows shown, expanded children included), `_view_row_at` (key of a shown row: 1, or 0),
  `_view_row_index`, `_view_row_at_point`, `bk_ui_scroll_to_row`.
- Selection by key: `bk_ui_set_selection_mode` / `bk_ui_selection_mode(ui, id, &mode)` (`BK_UI_SELECT_NONE`, `_SINGLE`
  the default, `_MULTI`), `_selection_mode`, `_selection` (`uint64_t` keys, smallest first), `_is_selected`,
  `_set_selection` (no event); the cursor: `bk_ui_view_cursor` (1 with its key, 0 for none), `_set_view_cursor`.
- Trees and tables: `bk_ui_set_expanded`/`_is_expanded`. Tables: `bk_ui_add_table_column(ui, table, title, len,
  width, &column)`, `_remove_table_column`, `_table_column_count`, `_set_column_width`/`_column_size` (a `BkUiSize`),
  `_column_width` (logical pixels as laid out), `_set_column_title`/`_column_title`, `_set_sort_indicator` (a column
  pointer, null for none, and an ascending flag)/`_sort_indicator`.
- Input: clicks (with `bk_ui_set_modifiers` when keys do not come through `bk_ui_key`), the arrows, Home/End, Page
  Up/Down, Space, Enter, Ctrl+A, Left/Right to collapse and expand; double clicks need `bk_ui_step(ui, dt)` on your
  fixed step (`bk_ui_time` reads the clock). Events: `BK_UI_EVENT_CHANGED` (selection), `_SUBMITTED` (read the
  cursor), and these with `BkUiEvent.data`: `_EXPANDED`, `_COLLAPSED` and `_TOGGLED` (the row's key), `_SORTED` (the
  column, with `ascending`) and `_COLUMN_RESIZED` (the column).

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

/* A scene outline: 3 groups (keys 1 to 3), each with 1000 objects (key group * 10000 + index). */
static size_t count(void *user, int32_t has_parent, uint64_t parent) {
  (void)user;
  if (!has_parent) return 3;
  return parent <= 3 ? 1000 : 0;
}

static void row(void *user, int32_t has_parent, uint64_t parent, size_t index, BkUiRow *r) {
  (void)user;
  char name[32];
  if (has_parent) {
    bk_ui_row_set_key(r, parent * 10000 + index);
    snprintf(name, sizeof name, "object %zu", index);
  } else {
    bk_ui_row_set_key(r, index + 1);
    bk_ui_row_set_has_children(r, 1);
    snprintf(name, sizeof name, "group %zu", index + 1);
  }
  bk_ui_row_add_cell(r, S(name));
}

static int32_t parent_of(void *user, uint64_t key, uint64_t *parent) {
  (void)user;
  if (key <= 3) return 0;
  *parent = key / 10000;
  return 1;
}

int main(void) {
  BkUi *ui = NULL;
  uint32_t tree;
  BkUiSize fill = {BK_UI_SIZE_FILL, 1};
  if (bk_ui_new(400, 300, &ui) != BK_OK) return 1;
  bk_ui_add_tree(ui, BK_UI_ROOT, &tree);
  bk_ui_set_size(ui, tree, fill, fill);
  BkUiRowSource src = {0};
  src.count = count;
  src.row = row;
  src.parent = parent_of;
  bk_ui_set_view_source(ui, tree, &src);

  bk_ui_focus(ui, tree);
  bk_ui_set_view_cursor(ui, tree, 2);
  bk_ui_key(ui, BK_K_RIGHT, 1, 0); /* expand group 2 */
  bk_ui_key(ui, BK_K_DOWN, 1, 0);  /* select its first object */
  BkUiEvent e;
  while (bk_ui_poll(ui, &e) == 1)
    if (e.kind == BK_UI_EVENT_EXPANDED) printf("expanded %llu\n", (unsigned long long)e.data);
  size_t shown, n;
  uint64_t picked[1];
  bk_ui_view_row_count(ui, tree, &shown);
  bk_ui_selection(ui, tree, picked, 1, &n);
  printf("%zu rows shown, picked %llu\n", shown, (unsigned long long)picked[0]);
  bk_ui_free(ui);
  return shown == 1003 && n == 1 && picked[0] == 20000 ? 0 : 1;
}
```

### Text editing

Text inputs (one line) and text areas (`bk_ui_add_text_area`, many lines) share one editor: selection, undo,
the clipboard, word and line keys, double and triple clicks, and IME composition. Positions are byte offsets into
the whole text's UTF-8, on character boundaries, as the text engine counts (a line break is 1; 0.36: before, they were
character offsets). An offset inside a character is refused with `BK_ERR_INVALID`.

- `bk_ui_text_chars` gives the length in characters (what `bk_ui_set_max_chars` limits, the one count in characters),
  and `bk_ui_text_bytes_to_chars` / `bk_ui_text_chars_to_bytes` turn offsets from one unit to the other (a language
  whose strings count characters, as Python's do, uses them; each counts within one line).

- `bk_ui_text`/`_set_text` read and replace the whole text; `bk_ui_caret`, `bk_ui_text_selection(ui, id, &anchor,
  &caret)`, `_set_text_selection`, `_selected_text`, `_text_len` (bytes), `_text_line_count`.
- `bk_ui_replace_range(ui, id, start, end, s, len)` edits (undoable on its own, no event); `bk_ui_type_text` types
  into the focused one, replacing its selection. `bk_ui_set_max_chars`/`_max_chars`, `bk_ui_set_wrap` /
  `bk_ui_wrap(ui, id)` (text areas, and labels since 0.35, which then wrap at the width the layout gives them and
  grow to their lines; 1 or 0), `bk_ui_set_undo_limit` / `bk_ui_undo_limit(ui, id, &limit)` (1000 by
  default), `bk_ui_undo`/`_redo` (1 if there was a step, no event), `_can_undo`/`_can_redo`. Typing groups into one
  undo step until a pause of a second on `bk_ui_step`'s clock.
- Find and replace (0.36): `bk_ui_set_find(ui, id, query, len, flags)` looks for text in a field (an empty query ends
  it; `BK_FIND_MATCH_CASE`, `BK_FIND_WHOLE_WORD`; text matches as `bk_unicode_find` says), underlaying its matches
  with the theme's `find_match` and the one selected with `find_current` as the text changes; `bk_ui_find_next(ui,
  id, forward, &found)` selects the next or the one before, round the ends, and scrolls to it, `bk_ui_find_status(ui,
  id, &current, &count)` says which of how many it is (from 1; 0 for none), `bk_ui_replace_match(ui, id, s, len,
  &replaced)` replaces the one selected and goes on, `bk_ui_replace_all(ui, id, s, len, in_selection, &count)` replaces
  them all as one undo step, and `bk_ui_find_query` gives the query back. None queues an event; the pointers but the
  length may be null.
- A ready-made find bar (0.36): `bk_ui_add_find_bar(ui, parent, field, &bar)` for one text field, hidden until
  `bk_ui_open_find_bar(ui, bar, replace)` or Ctrl+F in the field (the text guide lists its keys) opens it;
  `bk_ui_close_find_bar`, `bk_ui_is_find_bar_open` (1 or 0), and `bk_ui_find_bar_part(ui, bar, part, &widget)` for its
  widgets (`BK_UI_FIND_QUERY`, `_COUNT`, `_PREVIOUS`, `_NEXT`, `_CLOSE`, `_MATCH_CASE`, `_WHOLE_WORD`,
  `_IN_SELECTION`, `_REPLACEMENT`, `_REPLACE`, `_REPLACE_ALL`), to style them or set their texts. What it replaces
  queues `BK_UI_EVENT_CHANGED` on the field.
- The clipboard: by default a string kept in the Ui. `bk_ui_set_clipboard(ui, &clipboard)` gives your own as a
  `BkUiClipboard`: `get(user, buf, cap, &len)` writes at most `cap` bytes and the full length and returns 1 (or 0 if
  empty; it is called again with a larger buffer when the text did not fit), and `set(user, s, len)`. Null goes back to
  the Ui's own. The same callback rules as for row sources apply ("inside a clipboard callback").
- IME: `bk_ui_ime_wanted` (1 while a text widget has focus: turn the platform's text input on),
  `bk_ui_ime_preedit(ui, s, len, &range)` (the composition and its cursor range in bytes of `s`, a `BkUiRange`, or null),
  `_ime_commit`, `_ime_cancel`, and `bk_ui_ime_rect` (the caret's rectangle as of the last draw, for the IME window).

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

typedef struct {
  char text[256];
  size_t len;
} Board;

static int32_t get(void *user, uint8_t *buf, size_t cap, size_t *len) {
  Board *b = user;
  if (b->len == 0) return 0;
  *len = b->len;
  if (b->len <= cap) memcpy(buf, b->text, b->len);
  return 1;
}

static void set(void *user, const char *s, size_t len) {
  Board *b = user;
  b->len = len < sizeof b->text ? len : sizeof b->text;
  memcpy(b->text, s, b->len);
}

int main(void) {
  BkUi *ui = NULL;
  uint32_t area;
  Board board = {"", 0};
  BkUiClipboard clip = {&board, get, set, NULL};
  if (bk_ui_new(400, 300, &ui) != BK_OK) return 1;
  bk_ui_set_clipboard(ui, &clip);
  bk_ui_add_text_area(ui, BK_UI_ROOT, S("first line\nsecond line"), &area);
  bk_ui_set_wrap(ui, area, 1);
  bk_ui_focus(ui, area);

  bk_ui_set_text_selection(ui, area, 0, 5);  /* "first" */
  bk_ui_key(ui, BK_K_X, 1, BK_MOD_CTRL);   /* cut it to the board */
  bk_ui_set_text_selection(ui, area, 12, 12); /* after "second" */
  bk_ui_type_text(ui, S(" and "));
  bk_ui_key(ui, BK_K_V, 1, BK_MOD_CTRL);
  char text[64];
  size_t len, lines;
  bk_ui_text(ui, area, (uint8_t *)text, sizeof text, &len);
  bk_ui_text_line_count(ui, area, &lines);
  printf("%.*s (%zu lines)\n", (int)len, text, lines);
  int undone = bk_ui_undo(ui, area); /* takes the paste back */
  bk_ui_free(ui);
  return len == 27 && memcmp(text, " line\nsecond and first line", 27) == 0 && undone == 1 ? 0 : 1;
}
```

### Property inspectors

An inspector (`bk_ui_add_inspector`) shows your data as name and editor rows: a checkbox, a slider (bounded numbers)
or number input, a text input, a choice button, a colour swatch and input, 2 to 4 vector inputs, and foldable group
headers. The data comes from a `BkUiPropertySource` of callbacks, given with `bk_ui_set_inspector_source` (the Ui keeps
a copy; `release(user)` runs when the source is replaced, cleared with null, or its inspector or Ui goes):

- `count(user)` says how many properties there are, and `property(user, index, p)` fills one. `p` arrives as a group
  at depth 0 with key 0 and no name; set its key (unique and stable), name and depth with `bk_ui_property_set_key`,
  `_set_name`, `_set_depth` (rows deeper than a group just before them belong to it) and `_set_read_only`, and its
  value with one of `bk_ui_property_group`, `_bool`, `_number(value, min, max, step)` (`INFINITY` for no bound, step 0
  for any value), `_text`, `_choice(index)` then `_add_option` per option, `_color` (`0xRRGGBBAA`) or `_vector(values,
  len, min, max, step)`.
- `set(user, key, value)` gets each edit as a `BkUiPropValue` (`kind` says which fields hold it: `number`, `text` and
  `text_len`, `index` for a choice or 1/0 for a bool, `color`, or `values` and `len`); return 1 to accept it
  (`BK_UI_EVENT_EDITED` follows, `data` the key) or 0 to refuse it. A null `set` refuses every edit. The property is
  read again either way.
- The source is read only when it is given and on `bk_ui_inspector_refresh` (call it after your data changes): rows
  are matched by key, so focus, hover and folding carry over. `bk_ui_inspector_widget` gives a row's editor (to focus
  or style it; 0 when the row is folded away), `bk_ui_set_inspector_name_width` / `bk_ui_inspector_name_width(ui, id,
  &width)` the name column's width, and `bk_ui_set_inspector_expanded` / `bk_ui_inspector_expanded(ui, id, key,
  &expanded)` (1, or 0 with `expanded` 0 for no such group) fold groups (the user's folding queues
  `BK_UI_EVENT_EXPANDED`/`_COLLAPSED` with the key).
- The callbacks run inside Ui calls: calling back into the same Ui from one gives `BK_ERR_INVALID` ("inside a property
  callback").

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

typedef struct {
  char name[32];
  float speed;
  int32_t visible;
} Player;

static size_t count(void *user) {
  (void)user;
  return 4;
}

static void property(void *user, size_t index, BkUiProperty *p) {
  Player *pl = user;
  bk_ui_property_set_key(p, index + 1);
  bk_ui_property_set_depth(p, index == 0 ? 0 : 1);
  switch (index) {
  case 0:
    bk_ui_property_set_name(p, S("Player")); /* a group header (the default value) */
    break;
  case 1:
    bk_ui_property_set_name(p, S("Name"));
    bk_ui_property_text(p, pl->name, strlen(pl->name));
    break;
  case 2:
    bk_ui_property_set_name(p, S("Speed"));
    bk_ui_property_number(p, pl->speed, 0, 10, 0.5f); /* bounded: a slider */
    break;
  default:
    bk_ui_property_set_name(p, S("Visible"));
    bk_ui_property_bool(p, pl->visible);
  }
}

static int32_t set(void *user, uint64_t key, const BkUiPropValue *v) {
  Player *pl = user;
  if (key == 2 && v->kind == BK_UI_PROP_TEXT && v->text_len > 0 && v->text_len < sizeof pl->name) {
    memcpy(pl->name, v->text, v->text_len);
    pl->name[v->text_len] = 0;
    return 1;
  }
  if (key == 3 && v->kind == BK_UI_PROP_NUMBER) {
    pl->speed = v->number;
    return 1;
  }
  if (key == 4 && v->kind == BK_UI_PROP_BOOL) {
    pl->visible = v->index == 1;
    return 1;
  }
  return 0; /* empty names and anything else: refused */
}

int main(void) {
  BkUi *ui = NULL;
  uint32_t insp, name, box, slider;
  Player player = {"Ada", 4, 1};
  BkUiPropertySource src = {&player, count, property, set, NULL};
  BkUiSize fill = {BK_UI_SIZE_FILL, 1};
  BkUiRect r;
  BkUiEvent e;
  if (bk_ui_new(400, 300, &ui) != BK_OK) return 1;
  bk_ui_add_inspector(ui, BK_UI_ROOT, &insp);
  bk_ui_set_size(ui, insp, fill, fill);
  bk_ui_set_inspector_source(ui, insp, &src);
  bk_ui_layout(ui);

  /* Rename: select the text, type, and commit with Enter. */
  bk_ui_inspector_widget(ui, insp, 2, &name);
  bk_ui_focus(ui, name);
  bk_ui_set_text_selection(ui, name, 0, 3);
  bk_ui_type_text(ui, S("Grace"));
  bk_ui_key(ui, BK_K_RETURN, 1, 0);
  bk_ui_key(ui, BK_K_RETURN, 0, 0);
  /* Hide: click the checkbox. */
  bk_ui_inspector_widget(ui, insp, 4, &box);
  bk_ui_rect(ui, box, &r);
  bk_ui_pointer_button(ui, 1, 1, r.x + 3, r.y + 3);
  bk_ui_pointer_button(ui, 1, 0, r.x + 3, r.y + 3);
  int edits = 0;
  while (bk_ui_poll(ui, &e) == 1)
    if (e.kind == BK_UI_EVENT_EDITED) edits++;

  /* The game changes the data: read it again. */
  player.speed = 7;
  bk_ui_inspector_refresh(ui, insp);
  float speed = 0;
  bk_ui_inspector_widget(ui, insp, 3, &slider);
  bk_ui_value(ui, slider, &speed);
  printf("%s visible=%d speed=%g edits=%d\n", player.name, (int)player.visible, speed, edits);
  bk_ui_free(ui);
  return strcmp(player.name, "Grace") == 0 && player.visible == 0 && speed == 7 && edits == 2 ? 0 : 1;
}
```

### Animation

`bk_ui_animate(ui, widget, prop, to, duration, delay, ease, &anim)` moves one property of a widget from where it is
to the 4 floats at `to` (unused ones ignored) over `duration` seconds after `delay`, eased `ease` (`BK_UI_EASE_LINEAR`,
`_IN_QUAD`, `_OUT_QUAD`, `_IN_OUT_QUAD`, `_OUT_BACK`, `_STEP`). The properties (`BK_UI_ANIM_*`): `OFFSET` (dx, dy:
where the widget and its children are drawn; hit tests keep the layout), `OPACITY` (0 to 1, children included),
`TINT` (a background tint, 0 to 255 per channel; alpha 0 is none), `SIZE` (width, height: the sizes become fixed),
`SCROLL` (a scroll box's offset) and `VALUE` (a slider's value, with no `BK_UI_EVENT_CHANGED`).

- Animations move only with `bk_ui_step` (no wall time): the same steps give the same values on the same machine.
  A new animation of a property replaces the running one from its current value; a zero duration lands on the next
  step. `BK_UI_EVENT_ANIM_DONE` (`data` the animation's id) comes when one ends, so animations chain from events.
- `bk_ui_cancel_anim` stops one where it is (no event), `bk_ui_finish_anims` jumps all of a widget's to their ends,
  `bk_ui_animating` asks, and `bk_ui_anim_value` reads a property now (0 if the widget does not have it).
- In immediate style, `bk_ui_imm_animate` animates the last call's widget, starting only when `to` is new, so it can
  run every frame.
- The theme's transitions are durations in seconds, 0 (off) by default: `hover_fade` blends state colours,
  `tab_slide` slides a newly shown tab page in, `float_fade` fades a new floating window in.

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkUi *ui = NULL;
  uint32_t play, fade, panel;
  BkUiEvent e;
  BkUiTheme theme = {.struct_size = sizeof(BkUiTheme)};
  float v[4];
  const float gone[4] = {0, 0, 0, 0};
  const float right[4] = {40, 0, 0, 0};
  const float down[4] = {0, 8, 0, 0};
  if (bk_ui_new(320, 200, &ui) != BK_OK) return 1;
  bk_ui_theme_default(&theme);
  theme.hover_fade = 0.12f; /* hovered buttons blend their colours */
  bk_ui_set_theme(ui, &theme);
  bk_ui_add_button(ui, BK_UI_ROOT, S("Play"), &play);

  bk_ui_animate(ui, play, BK_UI_ANIM_OPACITY, gone, 0.5f, 0, BK_UI_EASE_LINEAR, &fade);
  bk_ui_animate(ui, play, BK_UI_ANIM_OFFSET, right, 0.4f, 0.1f, BK_UI_EASE_OUT_QUAD, NULL);
  bk_ui_step(ui, 0.25f);
  bk_ui_anim_value(ui, play, BK_UI_ANIM_OPACITY, v);
  float half = v[0];
  bk_ui_step(ui, 0.3f); /* both are over */
  int done = 0, faded = 0;
  while (bk_ui_poll(ui, &e) == 1)
    if (e.kind == BK_UI_EVENT_ANIM_DONE) {
      done++;
      faded |= e.data == fade;
    }
  bk_ui_anim_value(ui, play, BK_UI_ANIM_OFFSET, v);
  float x = v[0];

  /* Immediate style: called every frame, the animation starts once. */
  bk_ui_add_column(ui, BK_UI_ROOT, &panel);
  for (int frame = 0; frame < 3; frame++) {
    bk_ui_imm_begin(ui, panel);
    bk_ui_imm_button(ui, S("Quit"));
    bk_ui_imm_animate(ui, BK_UI_ANIM_OFFSET, down, 0.2f, 0, BK_UI_EASE_OUT_QUAD);
    bk_ui_imm_end(ui);
    bk_ui_step(ui, 0.1f);
  }
  uint32_t quit;
  size_t n;
  bk_ui_children(ui, panel, &quit, 1, &n);
  bk_ui_anim_value(ui, quit, BK_UI_ANIM_OFFSET, v);
  printf("opacity at 0.25 s: %g, offset %g, %d done, quit at %g\n", half, x, done, v[1]);
  bk_ui_free(ui);
  return half == 0.5f && x == 40 && done == 2 && faded && v[1] == 8 ? 0 : 1;
}
```

### Menus, context menus and shortcuts

Commands are what menu items and shortcuts run: `bk_ui_command_add(ui, name, len, &id)` adds one (a name of 1 to 64
ASCII letters, digits, `.`, `_` or `-`, or null for none), `bk_ui_command_find` looks one up by name (1 and the id,
or 0), `bk_ui_command_name` and `bk_ui_command_count` read them. `bk_ui_command_set_enabled` / `bk_ui_command_enabled`
grey out a command's items and turn off its shortcuts; `bk_ui_command_set_check(ui, id, kind, group)` makes it plain
(`BK_UI_CHECK_NONE`), checkable (`BK_UI_CHECK_CHECK`) or one of radio group `group` (`BK_UI_CHECK_RADIO`), read back
with `bk_ui_command_check`; `bk_ui_command_set_checked` / `bk_ui_command_checked` set and read the mark. Running a
command (choosing an item, pressing a shortcut) flips a checkable one and queues `BK_UI_EVENT_COMMAND` with the id in
`data` (the widget is the item, or the focused widget or the root for a shortcut).

- Menus: `bk_ui_add_menu_bar(ui, parent, &bar)`, then `bk_ui_add_menu(ui, parent, title, len, &menu)` into the bar,
  into a menu (a submenu) or into another container (a context menu); `bk_ui_add_menu_item(ui, menu, text, len,
  command, &item)` (command 0 makes a new unnamed one: `bk_ui_menu_item_command` gives it) and
  `bk_ui_add_menu_separator`. `&` in a title or item marks its mnemonic. `bk_ui_set_menu_icon` / `bk_ui_menu_icon`
  show a registered image before an item's text. Items are widgets: `bk_ui_set_text`, `bk_ui_set_enabled` and
  `bk_ui_set_visible` work on them. Kinds: `BK_UI_KIND_MENU_BAR`, `_MENU`, `_MENU_ITEM`, `_MENU_SEPARATOR`.
- Context menus: `bk_ui_set_context_menu(ui, widget, menu)` (0 takes it away; `bk_ui_context_menu` reads it); a
  right click, the Menu key or Shift+F10 opens it, and `bk_ui_menu_target` says on which widget.
  `bk_ui_open_menu(ui, menu, x, y)` opens one from code, `bk_ui_close_menus` closes all, `bk_ui_open_menus` lists the
  open ones (outermost first), `bk_ui_menu_highlight` gives the highlighted row and `bk_ui_menus_active` says whether
  menus hold the keyboard. `BK_UI_EVENT_MENU_OPENED` and `BK_UI_EVENT_MENU_CLOSED` follow the user's opening and
  closing. `bk_ui_menu_title_rect`, `bk_ui_menu_popup_rect` and `bk_ui_menu_row_rect` give where a bar title, an open
  menu and one of its rows are (1, or 0 when not shown).
- Shortcuts are text: `"primary+s"`, `"ctrl+shift+z"`, `"f5"` (`primary` is Cmd on a Mac and Ctrl elsewhere).
  `bk_ui_shortcut_bind(ui, command, text, len, scope)` binds one, `scope` 0 for global or a widget (while the focus
  is inside it; inner scopes win); keys already bound in that scope on either platform are `BK_ERR_INVALID` naming
  the other command. `bk_ui_shortcut_unbind` (1 if it was there), `bk_ui_shortcut_clear`, `bk_ui_shortcut_count` and
  `bk_ui_shortcut_get` (its text and scope) manage them; `bk_ui_shortcut_label` gives a menu's label ("Ctrl+S").
  A focused text input keeps the keys typing needs. `bk_ui_set_platform` (`BK_UI_PLATFORM_MAC`, `_OTHER`) and
  `bk_ui_platform` set and read the conventions.
- For settings files, `bk_ui_shortcuts_text` writes every named command's shortcuts as shortcuts text and
  `bk_ui_set_shortcuts_text(ui, text, len, &line)` reads it back (`BK_ERR_INVALID` with the line on an error, nothing
  changed); `bk_ui_set_scope_name` / `bk_ui_scope_name` name scopes for it. The format:

```text
brightkiln shortcuts 1
file.save = primary+s
edit.redo = primary+shift+z, primary+y
[canvas] tool.brush = b
view.grid = none
```

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkUi *ui = NULL;
  uint32_t bar, file, edit, item, save, undo, grid;
  BkUiEvent e;
  if (bk_ui_new(640, 400, &ui) != BK_OK) return 1;
  bk_ui_set_platform(ui, BK_UI_PLATFORM_OTHER);
  bk_ui_add_menu_bar(ui, BK_UI_ROOT, &bar);
  bk_ui_command_add(ui, S("file.save"), &save);
  bk_ui_command_add(ui, S("edit.undo"), &undo);
  bk_ui_command_add(ui, S("view.grid"), &grid);
  bk_ui_command_set_check(ui, grid, BK_UI_CHECK_CHECK, 0);
  bk_ui_shortcut_bind(ui, save, S("primary+s"), 0);
  bk_ui_shortcut_bind(ui, undo, S("primary+z"), 0);
  bk_ui_add_menu(ui, bar, S("&File"), &file);
  bk_ui_add_menu_item(ui, file, S("&Save"), save, &item); /* shows Ctrl+S */
  bk_ui_add_menu_item(ui, file, S("Show &grid"), grid, &item);
  bk_ui_add_menu(ui, bar, S("&Edit"), &edit);
  bk_ui_add_menu_item(ui, edit, S("&Undo"), undo, &item);

  bk_ui_key(ui, BK_K_F, 1, BK_MOD_ALT); /* Alt+F opens File */
  bk_ui_key(ui, BK_K_G, 1, 0);             /* G chooses Show grid */
  bk_ui_key(ui, BK_K_Z, 1, BK_MOD_CTRL); /* Ctrl+Z runs Undo */
  int ran = 0;
  while (bk_ui_poll(ui, &e) == 1)
    if (e.kind == BK_UI_EVENT_COMMAND) ran = ran * 10 + (int)e.data;
  char text[256];
  size_t len = 0;
  bk_ui_shortcuts_text(ui, (uint8_t *)text, sizeof text - 1, &len);
  text[len < sizeof text ? len : sizeof text - 1] = 0;
  printf("ran %d, grid %d\n%s", ran, bk_ui_command_checked(ui, grid), text);
  int ok = ran == 32 && bk_ui_command_checked(ui, grid) == 1 &&
           strcmp(text, "brightkiln shortcuts 1\nfile.save = primary+s\nedit.undo = primary+z\nview.grid = none\n") == 0;
  bk_ui_free(ui);
  return ok ? 0 : 1;
}
```

### Modal dialogs

A dialog is a window over the UI that takes the keyboard and the pointer until it closes. `bk_ui_add_dialog(ui, title,
len, &dialog)` makes one, closed; fill its body (`bk_ui_dialog_body`, a scroll box) with any widgets and give it
buttons with `bk_ui_add_dialog_button(ui, dialog, text, len, result, &button)`, each answering its `result`.
`bk_ui_dialog_button_row` gives the row they are in, `bk_ui_dialog_button_result` a button's result (1, or 0 for any
other widget). `bk_ui_set_dialog_default` / `bk_ui_dialog_default` pick the button Enter presses (0: none), and
`bk_ui_set_dialog_cancel(ui, dialog, on, result)` / `bk_ui_dialog_cancel` the result Escape answers (`on` 0: Escape
does nothing). The kind is `BK_UI_KIND_DIALOG`, and `bk_ui_set_text` changes its title.

- `bk_ui_open_dialog` opens it on top of any open ones, centred, with the theme's `dim` under it: presses, the wheel
  and motion outside are taken and reach nothing, Tab and the arrows stay inside, only shortcuts scoped inside it run,
  and menu bars outside cannot be reached (context menus inside work). The focus moves to its first focusable widget
  (or the default button) and comes back when it closes. `bk_ui_dialogs` lists the open ones, bottom first, and
  `bk_ui_is_dialog_open` asks about one.
- A button, Enter (unless the focus is on another button, a text area or a view; a focused text input is submitted
  first) or Escape closes it with its result: `BK_UI_EVENT_DIALOG_CLOSED`, the result in `data`. With
  `bk_ui_set_dialog_hold(ui, dialog, 1)` (read with `bk_ui_dialog_hold`) they queue `BK_UI_EVENT_DIALOG_RESPONSE`
  instead and it stays open until `bk_ui_close_dialog(ui, dialog, result)`, which closes any open dialog. Removing an
  open dialog closes it with no event.
- Built in: `bk_ui_message_dialog(ui, title, len, text, len, &dialog)` (one label per line of `text`, and OK) and
  `bk_ui_question_dialog(ui, title, len, text, len, buttons, &dialog)` with `BK_UI_BUTTONS_OK`, `_OK_CANCEL`,
  `_YES_NO` or `_YES_NO_CANCEL` (the first is the default, Escape answers the last); their buttons answer
  `BK_UI_ANSWER_OK`, `_CANCEL`, `_YES` and `_NO`, and they are removed once closed.

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkUi *ui = NULL;
  uint32_t open_button, dialog, body, name, ok, cancel, q, w;
  BkUiEvent e;
  if (bk_ui_new(640, 400, &ui) != BK_OK) return 1;
  bk_ui_add_button(ui, BK_UI_ROOT, S("Rename..."), &open_button);
  bk_ui_add_dialog(ui, S("Rename layer"), &dialog);
  bk_ui_dialog_body(ui, dialog, &body);
  bk_ui_add_text_input(ui, body, S("Layer 1"), &name);
  bk_ui_add_dialog_button(ui, dialog, S("OK"), 1, &ok);
  bk_ui_add_dialog_button(ui, dialog, S("Cancel"), 0, &cancel);
  bk_ui_set_dialog_default(ui, dialog, ok);
  bk_ui_set_dialog_cancel(ui, dialog, 1, 0);

  bk_ui_focus(ui, open_button);
  bk_ui_open_dialog(ui, dialog);           /* the text input has the focus */
  bk_ui_key(ui, BK_K_END, 1, 0);
  bk_ui_type_text(ui, S(" copy"));
  bk_ui_key(ui, BK_K_RETURN, 1, 0);        /* submits the input, then presses OK */
  uint64_t result = 99;
  while (bk_ui_poll(ui, &e) == 1)
    if (e.kind == BK_UI_EVENT_DIALOG_CLOSED && e.widget == dialog) result = e.data;
  char text[64];
  size_t len = 0;
  bk_ui_text(ui, name, (uint8_t *)text, sizeof text - 1, &len);
  text[len] = 0;
  bk_ui_focused(ui, &w);                   /* back on the button */
  printf("result %d, name \"%s\", focus back %d\n", (int)result, text, w == open_button);

  bk_ui_question_dialog(ui, S("Delete"), S("Delete the layer?"), BK_UI_BUTTONS_YES_NO, &q);
  bk_ui_key(ui, BK_K_ESCAPE, 1, 0);        /* Escape answers No */
  bk_ui_poll(ui, &e);
  int ok_all = result == 1 && strcmp(text, "Layer 1 copy") == 0 && w == open_button &&
               e.kind == BK_UI_EVENT_DIALOG_CLOSED && e.data == BK_UI_ANSWER_NO;
  bk_ui_free(ui);
  return ok_all ? 0 : 1;
}
```

### Colour pickers and the UI's own images

`bk_ui_add_color_picker(ui, parent, rgba, depth, &picker)` adds a colour picker holding `rgba` (four `uint16_t` codes:
red, green, blue, alpha) at `depth` bits (8 or 16, a document's depth) exactly: an HSV square with hue and alpha
strips, the old and new colours, preset swatches (`bk_ui_set_color_picker_swatches(ui, picker, colors, n)`, up to 16
`0xRRGGBBAA` colours) and the recent colours, and R, G, B, A, H, S, V and hex fields. Each change the user makes queues
`BK_UI_EVENT_CHANGED` on the picker (its own widgets' events stay inside it). The kind is `BK_UI_KIND_COLOR_PICKER`.

- `bk_ui_color_picker_value(ui, picker, rgba, &depth)` reads the codes (and the depth; null to skip),
  `bk_ui_set_color_picker_value` sets them (they also become the old colour; no event); `bk_ui_color_picker_float` /
  `bk_ui_set_color_picker_float` give and take four floats from 0 to 1 (code / largest code, exact at both depths;
  NaN refused), `bk_ui_color_picker_hsv` gives `double hsv[3]` (degrees, 0 to 1, 0 to 1), and
  `bk_ui_set_color_picker_depth` converts the codes (16 to 8 rounds to the nearest).
- `bk_ui_color_picker_part(ui, picker, BK_UI_PICKER_*, &widget)` gives the widgets it is made of
  (`BK_UI_PICKER_SQUARE`, `_HUE`, `_ALPHA`, `_OLD`, `_NEW`, `_RED`, `_GREEN`, `_BLUE`, `_OPACITY`, `_HUE_FIELD`,
  `_SATURATION`, `_VALUE`, `_HEX`); they cannot be removed or added to.
- `bk_ui_parse_color(text, len, depth, rgba)` reads colour text (`#rrggbb`, `#rrggbbaa`, `#rrrrggggbbbb`,
  `#rrrrggggbbbbaaaa`) at a depth, as the hex field does.
- Recent colours are 16-bit codes shared by every picker of a `BkUi`: `bk_ui_recent_colors(ui, rgba, cap, &count)`
  (`4 * cap` values), `bk_ui_add_recent_color`, `bk_ui_set_recent_colors(ui, rgba, n)`, and as text (one
  `#rrrrggggbbbb` per line, `aaaa` after it when not opaque) `bk_ui_recent_colors_text` / `bk_ui_set_recent_colors_text`.
- `bk_ui_color_dialog(ui, title, len, rgba, depth, &dialog)` opens a colour dialog (OK answers 1, Cancel 2); OK adds
  its colour to the recent ones, and `bk_ui_dialog_color_picker(ui, dialog, &picker)` gives its picker to read after
  `BK_UI_EVENT_DIALOG_CLOSED`. It stays until removed.
- The UI draws its widgets' own pictures (a picker's square, strips and swatches) in images it owns, numbered from
  `0x80000000` (the lowest free id first) and freed with their widget. Draw lists name them like registered images:
  `bk_ui_image_size(ui, image, &w, &h)` and `bk_ui_image_read(ui, image, surface)` (the surface takes the image's
  size and pixels) read both kinds, `bk_ui_image_owner` gives an owned image's widget (1, or 0), and
  `bk_ui_owned_image_count` counts them. `bk_ui_update_image` refuses them.

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkUi *ui = NULL;
  uint32_t picker, hex, dialog, dp, depth = 0;
  uint16_t orange[4] = {65535, 32768, 0, 65535}, c[4];
  BkUiEvent e;
  if (bk_ui_new(640, 480, &ui) != BK_OK) return 1;
  bk_ui_add_color_picker(ui, BK_UI_ROOT, orange, 16, &picker);
  bk_ui_color_picker_part(ui, picker, BK_UI_PICKER_HEX, &hex);
  bk_ui_focus(ui, hex);
  bk_ui_set_text(ui, hex, S("#2060a0"));
  bk_ui_key(ui, BK_K_RETURN, 1, 0);          /* 8-bit digits scale up exactly */
  bk_ui_color_picker_value(ui, picker, c, &depth);
  int changed = bk_ui_poll(ui, &e) == 1 && e.kind == BK_UI_EVENT_CHANGED && e.widget == picker;
  printf("%04x %04x %04x %04x at %u bits\n", c[0], c[1], c[2], c[3], depth);

  bk_ui_color_dialog(ui, S("Fill colour"), c, 16, &dialog);
  bk_ui_key(ui, BK_K_RETURN, 1, 0);          /* OK */
  while (bk_ui_poll(ui, &e) == 1 && e.kind != BK_UI_EVENT_DIALOG_CLOSED) {
  }
  bk_ui_dialog_color_picker(ui, dialog, &dp);
  uint16_t recent[64];
  size_t n = 0;
  bk_ui_recent_colors(ui, recent, 16, &n);
  uint32_t w = 0, h = 0;
  bk_ui_image_size(ui, 0x80000000u, &w, &h); /* the picker's square, drawn at its size */
  int ok = changed && c[0] == 0x2020 && c[1] == 0x6060 && c[2] == 0xa0a0 && depth == 16 && e.data == 1 && dp != 0 &&
           n == 1 && recent[0] == 0x2020 && w == 160 && h == 160;
  bk_ui_free(ui);
  return ok ? 0 : 1;
}
```

### Thumbnail grids

`bk_ui_add_thumbnail_grid(ui, parent, &grid)` adds a thumbnail grid: a view (`BK_UI_KIND_THUMBNAILS`) whose items, from
the `BkUiRowSource` given with `bk_ui_set_view_source` (the top level only), show as square thumbnails with a label
under each (a row's first cell; its icon shows until the thumbnail comes), in rows that wrap to the width and scroll
down. Only the rows that show are asked for, laid out and drawn. The views' calls work on it: `bk_ui_selection` and
`bk_ui_set_selection` (multiple selection at first: `BK_UI_SELECT_MULTI`), `bk_ui_view_cursor`, `bk_ui_scroll_to_row`,
`bk_ui_view_row_at_point`, `bk_ui_view_invalidate`; and the events are a list's. The arrows move the cursor by an
item or a row, Page Up and Page Down by the rows that show; a right press on an item moves the cursor there (selecting
it unless it is selected already) before a context menu opens, and the Menu key opens it at the cursor's item.

- An item that comes into view without a thumbnail queues `BK_UI_EVENT_THUMBNAIL_WANTED` (its key in `data`) after
  the layout; answer with `bk_ui_set_thumbnail(ui, grid, key, surface)`, now or later. The grid keeps a copy that
  fits its box at the physical size (shrunk by an area average, never enlarged; the surface stays yours), as an image
  the UI owns: `bk_ui_thumbnail_image(ui, grid, key, &image)` gives it (1, or 0), read with `bk_ui_image_read`.
- `bk_ui_set_thumbnail_size` / `bk_ui_thumbnail_size`: the box's side, 16 to 1024 logical pixels (96 at first). After
  a change of size or scale the copies are dropped and the items that show asked for again.
- `bk_ui_set_thumbnail_budget` / `bk_ui_thumbnail_budget`: the bytes the copies may take (64 MiB at first), the least
  recently shown dropped first and never one that shows; `bk_ui_thumbnail_usage(ui, grid, &count, &bytes)` says what
  they take now. `bk_ui_forget_thumbnail(ui, grid, key)` and `bk_ui_forget_thumbnails(ui, grid)` drop copies whose
  pictures changed.
- `bk_ui_thumbnail_rect(ui, grid, key, &rect)` gives an item's box as of the last layout (1, or 0 when it does not
  show) and `bk_ui_grid_columns` how many items fit across.
- `bk_ui_set_thumbnail_display(ui, grid, transform)` shows the copies through a colour transform (null: as they are;
  see Colour management): each copy is mapped when it is made, so a new transform drops them and the items that show
  are asked for again.

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

static size_t count(void *user, int32_t has_parent, uint64_t parent) {
  (void)user, (void)has_parent, (void)parent;
  return 5000;
}

static void row(void *user, int32_t has_parent, uint64_t parent, size_t index, BkUiRow *r) {
  char name[32];
  (void)user, (void)has_parent, (void)parent;
  snprintf(name, sizeof name, "IMG_%04zu.png", index);
  bk_ui_row_add_cell(r, name, strlen(name)); /* the key stays the index */
}

int main(void) {
  BkUi *ui = NULL;
  uint32_t grid, image = 0, w = 0, h = 0;
  BkUiRowSource src = {NULL, count, row, NULL, NULL, NULL, NULL};
  BkUiSize fill = {BK_UI_SIZE_FILL, 1.0f};
  BkUiEvent e;
  if (bk_ui_new(480, 320, &ui) != BK_OK) return 1;
  bk_ui_add_thumbnail_grid(ui, BK_UI_ROOT, &grid);
  bk_ui_set_size(ui, grid, fill, fill);
  bk_ui_set_view_source(ui, grid, &src);
  bk_ui_layout(ui);
  BkSurface *photo = NULL;
  bk_surface_new(640, 480, &photo); /* a photo, loaded when asked for */
  bk_surface_fill(photo, 0x4080c0ffu);
  int asked = 0;
  while (bk_ui_poll(ui, &e) == 1)
    if (e.kind == BK_UI_EVENT_THUMBNAIL_WANTED) {
      bk_ui_set_thumbnail(ui, grid, e.data, photo);
      asked++;
    }
  bk_surface_free(photo);
  bk_ui_thumbnail_image(ui, grid, 0, &image);
  bk_ui_image_size(ui, image, &w, &h);
  printf("%d asked for, the first copy %ux%u\n", asked, w, h);
  int ok = asked == 12 && w == 96 && h == 72;
  bk_ui_free(ui);
  return ok ? 0 : 1;
}
```

## Entities and systems

The ECS (`bk_ecs_*`) works on a `BkEcsWorld` handle. Entities are `uint64_t` (0 is none), component ids and event
kinds `uint32_t`: the built-ins are `BK_ECS_C_*` (`BK_ECS_C_NAME`, `BK_ECS_C_TRANSFORM2D`, ... `BK_ECS_C_CAMERA_FOLLOW`)
and `BK_ECS_EV_*`, and registered ones count up from 11 and 7. A call about an entity that is not alive is
`BK_ERR_INVALID`, except `bk_ecs_alive`, `bk_ecs_has_id` and `bk_ecs_destroy`, which answer 0.

- **Components**: `bk_ecs_register(w, name, len, fields, n, &id)` with `BkEcsFieldDef { name, name_len, kind,
  options, options_len }` (`kind` a `BK_ECS_FIELD_*`; an enum's options in one string separated by `\n`). A
  registered component's bytes are laid out like a C struct of its fields, little-endian (bool 1 byte, enum
  `uint32_t`, entity `uint64_t`, vec2 two floats, colour 4 bytes r, g, b, a; text kept apart): `bk_ecs_bytes`,
  `bk_ecs_set_bytes`. `bk_ecs_component_named`, `_ids`, `_info`, `_name`, `_field`, `_field_name`, `_option_name`
  and `bk_ecs_field_index` describe any component, the built-ins included.
- **Values**: `bk_ecs_get_field` / `bk_ecs_set_field` take a `BkEcsValue`, whose `kind` says which member holds the
  value (`i` for bool and i32, `u` for u32 and enums, `f`, `v`, `color` as `0xRRGGBBAA`, `entity`). Text goes in
  as `text` and `text_len`; coming out, only `text_len` is set: read it with `bk_ecs_get_text`.
- **Entities**: `bk_ecs_spawn`, `_alive`, `_destroy` (with its descendants), `_destroy_keep_children`, `_len`,
  `_entities`, `_clear`; `bk_ecs_add_id`, `_remove_id`, `_has_id`, `_components_of`.
- **Queries and ticks**: `bk_ecs_query` with a `BkEcsQuery` (`with`, `without`, and `BkEcsSince { component, tick }`
  arrays for `changed` and `added`). `bk_ecs_tick`, `_advance_tick`, `_added_tick`, `_changed_tick`.
- **Commands**: `bk_ecs_commands_new(w, &c)` records `bk_ecs_cmd_spawn` (made at once), `_destroy`, `_add_id`,
  `_remove_id`, `_set_field` (copied now), `_set_parent`, `_send_event` and `_push` (a `BkEcsCommandFn { user, run,
  release }`) for `bk_ecs_apply(w, c)`, which applies them in order and empties them (`BK_ERR_INVALID` for commands
  made for another world). `bk_ecs_cmd_destroy_keep_children(c, e)` records `bk_ecs_destroy_keep_children`.
  `bk_ecs_commands_len(c, &n)` counts the changes waiting (spawns are not counted: they happened already). Free with
  `bk_ecs_commands_free`.
- **Systems**: a `BkEcsSchedule` holds `BkEcsSystem { user, run, release }` callbacks by name
  (`bk_ecs_schedule_add`, `_add_before`, `_add_after`, `_remove`, `_contains`, `_len`, `_name`, `_last_run`).
  `bk_ecs_schedule_run(s, w, dt)` starts a new step for events, then for each system advances the tick, calls
  `run(user, w, ctx)` and applies its commands. A system may call any `bk_ecs_*` function on `w`; running a schedule
  on `w`, freeing it, or using the running schedule from inside is `BK_ERR_INVALID`. The `BkEcsSystemCtx` is valid
  only during the call: `bk_ecs_ctx_dt`, `_ticks` (last and this run), `_commands` (the system's own, never freed)
  and `_read_events` (its own cursor).
- **Events**: `bk_ecs_register_event`, `bk_ecs_send_event(w, kind, values, n, &seq)` (the first `n` fields; the rest
  default), `bk_ecs_read_events(w, kind, &cursor, arr, cap, &count)` with a `BkEcsEventCursor` that starts at `{0}`
  (moved only if all fit), `bk_ecs_event_value`, `_event_text`, and `bk_ecs_update_events`. Events live for the step
  they are sent in and the next.
- **Event kinds** are described like components, the built-in `BK_ECS_EV_*` included: `bk_ecs_event_kinds(w, arr,
  cap, &count)` lists them in order; `bk_ecs_event_named(w, name, len, &kind)` answers 1, or 0 (kind 0) if there is
  no such kind; `bk_ecs_event_info(w, kind, &info)` fills a `BkEcsTypeInfo { field_count, size, is_rust }`;
  `bk_ecs_event_name(w, kind, buf, cap, &len)`; `bk_ecs_event_field(w, kind, field, &info)` fills a `BkEcsFieldInfo`;
  `bk_ecs_event_field_name(w, kind, field, buf, cap, &len)`; `bk_ecs_event_field_index(w, kind, name, len, &index)`
  answers 1 or 0; `bk_ecs_event_option_name(w, kind, field, option, buf, cap, &len)` names an enum field's option.
- **Hierarchy and transforms**: `bk_ecs_parent`, `_children`, `_child_count`, `_roots`, `_sibling_index`,
  `_descendants`, `bk_ecs_set_parent(w, child, parent or 0, index)` (`SIZE_MAX` for last), and
  `bk_ecs_set_parent_keep_global` with the same arguments, which also rewrites the child's `Transform2D` (if it has
  one) so it stays where it is in the world.
  `bk_ecs_get_transform` / `_set_transform` / `_get_global_transform` with `BkEcsTransform { pos, angle, scale }`,
  `bk_ecs_propagate_transforms`, and the math as `bk_ecs_transform_apply`, `_compose` and `_local_of`.
- **World text**: `bk_ecs_world_to_text`, `bk_ecs_world_load_text(w, text, len, roots, cap, &count, &line)` (adds
  nothing if the text is bad: `BK_ERR_INVALID` with the line), `bk_ecs_world_save` and `bk_ecs_world_load`
  (`BK_ERR_IO` with line 0 for file errors; `bk_ecs_world_load_ctl` takes a `BkControl` after the path, and a
  cancel is `BK_ERR_CANCELLED` with line 0 and the world as it was). `bk_ecs_world_text_error_position(&line, &column)` gives 1 with the
  line and column (0 when the error is about a whole line) when the last of these calls on this thread failed at a
  place in the text. `bk_ecs_world_to_text_flat` writes every entity in full, with no prefabs.
- **Prefabs**: `bk_ecs_prefab_define(w, name, len, root)` makes an entity and its children the prefab `name` (any
  characters, not empty; redefining one updates its instances), `bk_ecs_prefab_instantiate(w, name, len, parent,
  &entity)` (parent 0: a new root), `bk_ecs_prefab_remove` and `bk_ecs_prefab_unlink(w, entity)` (1, or 0 when there
  was nothing to do), `bk_ecs_prefab_count` + `bk_ecs_prefab_name(w, index, buf, cap, &len)` (name order), and
  `bk_ecs_prefab_of(w, entity, buf, cap, &len)` (1 for an instance root). Errors are `BK_ERR_INVALID` with the
  message (`no prefab "x"`). World text and world data keep prefabs and write instances as their differences.
- **Leaks**: `bk_ecs_world_live_handles()`, `bk_ecs_commands_live_handles()`, `bk_ecs_schedule_live_handles()` and
  `bk_ecs_inspector_live_handles()` count the handles of each kind not yet freed.

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

static uint32_t health;

/* Each step: lose 1 hp; at 0, destroy through the system's commands. */
static void poison(void *user, BkEcsWorld *w, BkEcsSystemCtx *ctx) {
    (void)user;
    uint32_t with[1] = {health};
    BkEcsQuery q = {with, 1, NULL, 0, NULL, 0, NULL, 0};
    uint64_t ents[8];
    size_t n = 0;
    BkEcsCommands *cmds = NULL;
    bk_ecs_query(w, &q, ents, 8, &n);
    bk_ecs_ctx_commands(ctx, &cmds);
    for (size_t i = 0; i < n && i < 8; i++) {
        BkEcsValue v;
        bk_ecs_get_field(w, ents[i], health, 0, &v);
        v.i -= 1;
        bk_ecs_set_field(w, ents[i], health, 0, &v);
        if (v.i <= 0) bk_ecs_cmd_destroy(cmds, ents[i]);
    }
}

int main(void) {
    BkEcsWorld *w = NULL;
    bk_ecs_world_new(&w);
    BkEcsFieldDef hp = {S("hp"), BK_ECS_FIELD_I32, NULL, 0};
    bk_ecs_register(w, S("Health"), &hp, 1, &health);

    uint64_t hero = 0;
    bk_ecs_spawn(w, &hero);
    bk_ecs_add_id(w, hero, health);
    BkEcsValue three = {BK_ECS_FIELD_I32, 3, 0, 0, {0, 0}, 0, 0, NULL, 0};
    bk_ecs_set_field(w, hero, health, 0, &three);
    BkEcsTransform t = {{100, 50}, 0, {1, 1}};
    bk_ecs_set_transform(w, hero, &t);

    BkEcsSchedule *s = NULL;
    bk_ecs_schedule_new(&s);
    BkEcsSystem sys = {NULL, poison, NULL};
    bk_ecs_schedule_add(s, S("poison"), &sys);
    int steps = 0;
    while (bk_ecs_alive(w, hero) == 1) {
        bk_ecs_schedule_run(s, w, 1.0f / 60);
        steps++;
    }

    BkEcsEventCursor cur = {0};
    uint64_t seqs[4];
    size_t n = 0;
    bk_ecs_read_events(w, BK_ECS_EV_DESTROYED, &cur, seqs, 4, &n);
    printf("gone after %d steps (%zu Destroyed event)\n", steps, n);

    /* Describe a registered event kind. */
    BkEcsFieldDef dmg = {S("damage"), BK_ECS_FIELD_I32, NULL, 0};
    uint32_t hit = 0, found = 0;
    bk_ecs_register_event(w, S("Hit"), &dmg, 1, &hit);
    int named = bk_ecs_event_named(w, S("Hit"), &found);
    BkEcsTypeInfo info;
    bk_ecs_event_info(w, found, &info);
    uint8_t fname[16];
    size_t flen = 0;
    bk_ecs_event_field_name(w, found, 0, fname, sizeof fname, &flen);
    printf("event Hit: kind %u, %zu field (%.*s)\n", (unsigned)found, info.field_count, (int)flen, (const char *)fname);

    /* Destroy a parent through commands, keeping its child. */
    uint64_t parent = 0, child = 0, up = 1;
    bk_ecs_spawn(w, &parent);
    bk_ecs_spawn(w, &child);
    bk_ecs_set_parent(w, child, parent, SIZE_MAX);
    BkEcsCommands *c = NULL;
    bk_ecs_commands_new(w, &c);
    bk_ecs_cmd_destroy_keep_children(c, parent);
    size_t waiting = 0;
    bk_ecs_commands_len(c, &waiting);
    bk_ecs_apply(w, c);
    int root = bk_ecs_parent(w, child, &up) == 0 && up == 0;
    printf("%zu command waited; child alive %d, now a root %d\n", waiting, bk_ecs_alive(w, child), root);
    bk_ecs_commands_free(c);
    bk_ecs_schedule_free(s);
    bk_ecs_world_free(w);
    int ok = steps == 3 && n == 1 && named == 1 && found == hit && info.field_count == 1 && waiting == 1 && root;
    return ok && bk_ecs_world_live_handles() == 0 ? 0 : 1;
}
```

### Built-ins, syncs, sprite drawing and the editor

- **Built-in components**: every one is reachable by id and field, and the common ones have typed calls:
  `bk_ecs_get_velocity` / `_set_velocity` (`BkEcsVelocity { linear, angular }`), `bk_ecs_get_sprite` /
  `_set_sprite` (`BkEcsSprite`; `bk_ecs_sprite_init(&s, image)` for the defaults), `bk_ecs_get_collider` /
  `_set_collider` (`BkEcsCollider`, `shape` a `BK_ECS_COLLIDER_*`, `kind` a `BK_BODY_*`; `bk_ecs_collider_init`,
  `_rect`, `_circle`), `bk_ecs_get_camera_follow` / `_set_camera_follow` (`bk_ecs_camera_follow_init`),
  `bk_ecs_get_name` / `_set_name` and `bk_ecs_get_body` (the body id a physics sync made). A get answers 1, or 0 if
  the entity does not have the component; a set adds it if missing. `SpriteAnim` and `Emitter` hold text: use
  `bk_ecs_set_field` / `bk_ecs_get_text`.
- **Built-in systems**: `bk_ecs_integrate_velocity(w, dt)` moves entities with a `Velocity` and no `Body`;
  `bk_ecs_velocity_system(&sys)` and `bk_ecs_propagate_system(&sys)` fill a `BkEcsSystem` for
  `bk_ecs_schedule_add` that runs it (or `bk_ecs_propagate_transforms`) with the step's dt.
- **Syncs** keep the ECS and another object in step. Each is a handle sharing that object (made with `_new`, freed
  with `_free`, counted by `_live_handles` for finding leaks), usable through its plain calls or as a system: its
  `_system(sync, &sys)` fills a `BkEcsSystem` for `bk_ecs_schedule_add` that runs its `_update` with the step's dt and
  keeps its own reference, so the handle can be freed while the schedule still runs it.
- **The physics sync** `BkEcsPhysicsSync`: `bk_ecs_physics_sync_new(physics, &s)` over a `BkPhysicsWorld` (shared: the
  world stays usable through its own handle), `bk_ecs_physics_sync_free`, `bk_ecs_physics_sync_live_handles`.
  `bk_ecs_physics_sync_push(s, w)` brings the physics world up to date with world `w` (removes bodies of dead or
  collider-less entities, makes bodies for new colliders, applies changed colliders and velocities, moves bodies whose
  entity was moved); `bk_ecs_physics_sync_step(s, dt, &steps)` steps the physics world (`steps`, which may be null,
  gets the number of fixed steps taken); `bk_ecs_physics_sync_pull(s, w)` copies moving bodies' positions and
  velocities back and sends `Contact` events; `bk_ecs_physics_sync_update(s, w, dt)` does all three.
  `bk_ecs_physics_sync_entity_of(s, body, &e)` answers 1, or 0 for a body it did not make;
  `bk_ecs_physics_sync_bodies(s, arr, cap, &count)` lists `BkEcsBody { body, entity }` by body id;
  `bk_ecs_physics_sync_system`. Bodies it did not make are never touched.
- **The animation sync** `BkEcsAnimSync`: `bk_ecs_anim_sync_new(&s)` (no clips), `bk_ecs_anim_sync_free`,
  `bk_ecs_anim_sync_live_handles`. Clips by name: `bk_ecs_anim_sync_add_clip(s, name, len, anim)` adds or replaces a
  copy of a `BkAnimation` (its own time is not used), `bk_ecs_anim_sync_remove_clip` answers 1, or 0 if there was
  none, `bk_ecs_anim_sync_clip(s, name, len, &anim)` gives a new copy (free it with `bk_animation_free`; 1, or 0 and
  null), `bk_ecs_anim_sync_clip_count(s, &n)` and `bk_ecs_anim_sync_clip_name(s, index, buf, cap, &len)` (name order).
  `bk_ecs_anim_sync_update(s, w, dt)` advances every playing `SpriteAnim` by `dt` times its speed and sets its
  `Sprite.frame`; `bk_ecs_anim_sync_system`.
- **The emitter sync** `BkEcsEmitterSync`: `bk_ecs_emitter_sync_new(set, &s)` over a `BkParticleSet` (shared), with no
  presets, `bk_ecs_emitter_sync_free`, `bk_ecs_emitter_sync_live_handles`. Presets by name:
  `bk_ecs_emitter_sync_add_preset(s, name, len, &config)` adds or replaces a copy of a `BkEmitterConfig` (validated
  first), `bk_ecs_emitter_sync_remove_preset` (1, or 0), `bk_ecs_emitter_sync_preset(s, name, len, &config)` (1, or 0
  if there is none), `bk_ecs_emitter_sync_preset_count(s, &n)` and `bk_ecs_emitter_sync_preset_name(s, index, buf,
  cap, &len)` (name order). `bk_ecs_emitter_sync_update(s, w, dt)` makes, moves and ends emitters for the world's
  `Emitter` components, then updates the particle set by `dt`; `bk_ecs_emitter_sync_entity_of(s, emitter, &e)` answers
  1 with the entity that owns an emitter of the set, or 0; `bk_ecs_emitter_sync_system`.
- **The camera sync** `BkEcsCameraSync`: `bk_ecs_camera_sync_new(camera, &s)` over a `BkCamera` (shared),
  `bk_ecs_camera_sync_free`, `bk_ecs_camera_sync_live_handles`. `bk_ecs_camera_sync_update(s, w, dt, &followed)` makes
  the camera follow the world's target and updates it by `dt`: 1 with `followed` (which may be null) set to the target,
  or 0 if there is none (the camera then stops following only if this sync made it follow).
  `bk_ecs_camera_target(w, &e)` tells which entity it would follow; `bk_ecs_camera_sync_system`.
- **Locks**: a call that takes a world and a sync locks the world first, then the sync, then what the sync drives. A
  sync call from inside a system works on the lent world.
- **Sprite drawing**: `bk_ecs_sprite_draws(w, arr, cap, &count)` lists the visible sprites as `BkEcsSpriteDraw
  { entity, image, frame, z, pos, opts }` in drawing order. `bk_ecs_draw_sprites(surface, draws, n, camera, images,
  image_count)` draws them, each with the picture of its image key from a `BkEcsSpriteImage { key, surface, sheet }`
  table (a null sheet: one frame; a key not in the table: skipped; a null camera: world = screen).
  `bk_ecs_draw_sprites_gpu` does the same onto a GPU canvas with `BkEcsGpuSpriteImage`. `bk_ecs_place_sprite` gives
  the position and options of one draw, for drawing it yourself.
- **Editor views**: `bk_ecs_inspector_new(w, entity, &insp)` (`_entity`, `_set_entity`, `_free`) and
  `bk_ecs_inspector_source(insp, &src)` fill a `BkUiPropertySource` for `bk_ui_set_inspector_source`: a group per
  component, then its fields (property keys `component << 32 | (field + 1) << 8`). `bk_ecs_outliner_source(w, &src)`
  fills a `BkUiRowSource` for a tree (`bk_ui_set_view_source`): the roots, then children; key = entity. The sources
  keep their own references; if the `bk_ui_set_*` call fails, call `src.release(src.user)`. While the world is busy
  on another thread they answer from what they last read and refuse edits.

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkEcsWorld *w = NULL;
    bk_ecs_world_new(&w);
    uint64_t e = 0;
    bk_ecs_spawn(w, &e);
    BkEcsTransform t = {{10.0f, 10.0f}, 0.0f, {1.0f, 1.0f}};
    bk_ecs_set_transform(w, e, &t);
    BkEcsVelocity v = {{60.0f, 0.0f}, 0.0f};
    bk_ecs_set_velocity(w, e, &v);
    BkEcsSprite sprite;
    bk_ecs_sprite_init(&sprite, 1);
    bk_ecs_set_sprite(w, e, &sprite);

    BkEcsSchedule *s = NULL;
    bk_ecs_schedule_new(&s);
    BkEcsSystem sys;
    bk_ecs_velocity_system(&sys);
    bk_ecs_schedule_add(s, "velocity", 8, &sys);
    bk_ecs_propagate_system(&sys);
    bk_ecs_schedule_add(s, "transforms", 10, &sys);
    for (int i = 0; i < 30; i++) {
        bk_ecs_schedule_run(s, w, 1.0f / 60.0f);
    }

    BkSurface *pic = NULL;
    bk_surface_new(4, 4, &pic);
    bk_surface_fill(pic, 0xFF0000FF);
    BkEcsSpriteImage images[1] = {{1, pic, NULL}};
    BkEcsSpriteDraw draws[8];
    size_t n = 0;
    bk_ecs_sprite_draws(w, draws, 8, &n);
    BkSurface *screen = NULL;
    bk_surface_new(64, 32, &screen);
    bk_ecs_draw_sprites(screen, draws, n, NULL, images, 1);
    uint32_t px = 0;
    bk_surface_get_pixel(screen, 41, 11, &px);
    printf("sprite at (%g, %g), pixel %08x\n", draws[0].pos.x, draws[0].pos.y, (unsigned)px);
    bk_surface_free(screen);
    bk_surface_free(pic);
    bk_ecs_schedule_free(s);
    bk_ecs_world_free(w);
    return px == 0xFF0000FF ? 0 : 1;
}
```

The syncs through their plain calls: a body made for a collider, an animation clip and an emitter preset by name.

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
    BkEcsWorld *w = NULL;
    bk_ecs_world_new(&w);
    uint64_t box = 0;
    bk_ecs_spawn(w, &box);
    BkEcsTransform t = {{100.0f, 50.0f}, 0.0f, {1.0f, 1.0f}};
    bk_ecs_set_transform(w, box, &t);
    BkEcsCollider k;
    bk_ecs_collider_rect(&k, BK_BODY_DYNAMIC, 16.0f, 16.0f);
    bk_ecs_set_collider(w, box, &k);
    BkEcsVelocity v = {{120.0f, 0.0f}, 0.0f};
    bk_ecs_set_velocity(w, box, &v);

    BkPhysicsWorld *pw = NULL;
    bk_physics_world_new(64.0f, &pw);
    BkEcsPhysicsSync *ps = NULL;
    bk_ecs_physics_sync_new(pw, &ps);
    bk_ecs_physics_sync_push(ps, w);
    uint32_t steps = 0;
    bk_ecs_physics_sync_step(ps, 0.5f, &steps);
    bk_ecs_physics_sync_pull(ps, w);
    BkEcsBody bodies[4];
    size_t nb = 0;
    bk_ecs_physics_sync_bodies(ps, bodies, 4, &nb);
    uint64_t owner = 0;
    int mine = bk_ecs_physics_sync_entity_of(ps, bodies[0].body, &owner);
    bk_ecs_get_transform(w, box, &t);
    printf("%zu body after %u steps, owned by the box %d, x %g\n", nb, (unsigned)steps, mine && owner == box,
           t.pos.x);

    uint32_t frames[3] = {0, 1, 2};
    double seconds[3] = {0.1, 0.1, 0.1};
    BkAnimation *walk = NULL;
    bk_animation_new(frames, seconds, 3, BK_ANIM_LOOP, &walk);
    BkEcsAnimSync *as = NULL;
    bk_ecs_anim_sync_new(&as);
    bk_ecs_anim_sync_add_clip(as, S("walk"), walk);
    bk_animation_free(walk);
    size_t clips = 0, len = 0;
    uint8_t name[16];
    bk_ecs_anim_sync_clip_count(as, &clips);
    bk_ecs_anim_sync_clip_name(as, 0, name, sizeof name, &len);
    printf("%zu clip: %.*s\n", clips, (int)len, (const char *)name);

    BkParticleSet *set = NULL;
    bk_particle_set_new(7, &set);
    BkEcsEmitterSync *es = NULL;
    bk_ecs_emitter_sync_new(set, &es);
    BkEmitterConfig smoke;
    bk_emitter_config_init(&smoke);
    bk_ecs_emitter_sync_add_preset(es, S("smoke"), &smoke);
    BkEmitterConfig back;
    int has = bk_ecs_emitter_sync_preset(es, S("smoke"), &back);
    int gone = bk_ecs_emitter_sync_remove_preset(es, S("fire"));
    size_t presets = 0;
    bk_ecs_emitter_sync_preset_count(es, &presets);
    printf("%zu preset (smoke %d, fire removed %d)\n", presets, has, gone);

    bk_ecs_emitter_sync_free(es);
    bk_particle_set_free(set);
    bk_ecs_anim_sync_free(as);
    bk_ecs_physics_sync_free(ps);
    bk_physics_world_free(pw);
    bk_ecs_world_free(w);
    size_t live = bk_ecs_physics_sync_live_handles() + bk_ecs_anim_sync_live_handles() +
                  bk_ecs_emitter_sync_live_handles();
    return nb == 1 && mine == 1 && owner == box && clips == 1 && has == 1 && gone == 0 && live == 0 ? 0 : 1;
}
```

## Data formats

`bk_data_*` reads and writes JSON, XML, CSV and brightkiln's binary form (`BK_DATA_JSON`, `_XML`, `_CSV`,
`_BINARY`) as one tree of nodes. A `BkDataDoc` handle holds a document; its nodes are `uint32_t` ids from 1 (0 is
none), never reused: a removed node's id stays invalid (`BK_ERR_INVALID`).

- **Options**: one `BkDataOptions` for reading and writing; fill it with `bk_data_options_default` and change what you
  need (flags are 0 or 1, limits of 0 mean none; `csv` is a `BkDataCsvOptions` with code points for `separator`,
  `quote` and `comment`). Every call that takes options accepts null for the defaults.
- **Reading**: `bk_data_parse(format, bytes, len, opts, &doc)` and `bk_data_load(format, path, path_len, opts, &doc)`
  (`BK_ERR_IO` when the file cannot be read); `bk_data_parse_ctl` and `bk_data_load_ctl` take a `BkControl` before
  `&doc` (a cancel is `BK_ERR_CANCELLED`). XML gives an array root of the top-level nodes; CSV an array of rows
  (arrays, or objects with `csv.header`). Free with `bk_data_doc_free`; `bk_data_doc_new` makes one with a null root.
- **Errors**: input that cannot be read gives `BK_ERR_DECODE`; anything wrong with what was asked (building, writing,
  streaming order, a removed node) `BK_ERR_INVALID`. `bk_last_error_message` has the whole text (`line 3, column 14:
  expected ':'`); `bk_data_error_position(&line, &column, &offset)` answers 1 with the place (line 0 with a byte
  offset for the binary form), `bk_data_error_path` gives a mapping path (`players[2].hp`) and `bk_data_error_text`
  the bare message, all about the last data call on this thread.
- **Nodes**: `bk_data_root`, `bk_data_node_kind` (a `BK_DATA_K_*`), `_len`, `_parent`, `_child(doc, node, index,
  &child)` (array items, object values, element children), `_key` (an object entry's key), `_pos` (a `BkDataPos`),
  `bk_data_node_count`, `bk_data_object_find` (1 or 0) and `_find_all` (repeated keys). `bk_data_node_get` fills a
  `BkDataValue`: `kind`, `b`, `i`, `f` (also set for ints and bignums), and the lengths of `text` and `name`, read
  with `bk_data_node_text` (strings, bignum digits, bytes, comments, CDATA, doctypes, instruction data) and
  `bk_data_node_name` (element names, instruction targets). `bk_data_node_text_content` joins all
  the text under a node (0.37). `bk_data_same` compares two subtrees.
- **Elements**: `bk_data_element_attr_count`, `_attr_name(index)`, `_attr_value(index)`, `_attr(name)` and
  `_attr_pos(name)` (1 or 0), `_set_attr`, `_remove_attr`, `_text` (its strings and CDATA joined),
  `bk_data_element_namespace` and `_attr_namespace` (1 with the URI, or 0), and `bk_data_normalize_text`.
- **Building**: `bk_data_add(doc, parent, key, key_len, &value, &node)` pushes into an array or element (null key) or
  inserts into an object (an existing key's value is replaced in place, keeping its id); `BK_DATA_K_ARRAY`,
  `_OBJECT` and `_ELEMENT` add empty ones. `bk_data_append` adds a repeated key, `bk_data_set` replaces a node's value
  in place, `bk_data_remove` removes a subtree (not the root) and `bk_data_add_copy` copies a subtree from any
  document (parent 0: as the new root).
- **Writing**: `bk_data_write(doc, node, format, opts, buf, cap, &len)` writes up to `cap` bytes (not
  zero-terminated) and sets `len` to the full length: call again with a bigger buffer when `len > cap`.
  `bk_data_save` writes a file. Bytes are written as base64 strings in the text formats; the binary form keeps them.
  Every format reads back to the same tree (`bk_data_same`).
- **HTML** is a fifth format, `BK_DATA_HTML`: see [Web documents](#web-documents).

Every string goes in as a pointer and a length and comes out through `(buf, cap, &len)`, so a call with a null
buffer asks for the length first:

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
    const char *json = "{\"name\": \"Ship\", \"hp\": 100, \"tags\": [\"fast\"]}";
    BkDataDoc *doc = NULL;
    bk_data_parse(BK_DATA_JSON, (const uint8_t *)json, strlen(json), NULL, &doc);
    uint32_t root = 0, hp = 0, tags = 0, added = 0;
    bk_data_root(doc, &root);
    bk_data_object_find(doc, root, S("hp"), &hp);
    BkDataValue v;
    bk_data_node_get(doc, hp, &v);
    printf("hp %lld\n", (long long)v.i);

    /* Change hp in place, add a tag and a nested object. */
    BkDataValue hp2 = {BK_DATA_K_INT, 0, 90, 0, NULL, 0, NULL, 0};
    bk_data_set(doc, hp, &hp2);
    bk_data_object_find(doc, root, S("tags"), &tags);
    BkDataValue tag = {BK_DATA_K_STRING, 0, 0, 0, S("shiny"), NULL, 0};
    bk_data_add(doc, tags, NULL, 0, &tag, &added);
    BkDataValue obj = {BK_DATA_K_OBJECT, 0, 0, 0, NULL, 0, NULL, 0};
    uint32_t pos = 0;
    bk_data_add(doc, root, S("pos"), &obj, &pos);
    BkDataValue x = {BK_DATA_K_FLOAT, 0, 0, 1.5, NULL, 0, NULL, 0};
    bk_data_add(doc, pos, S("x"), &x, &added);

    char buf[256];
    size_t len = 0;
    bk_data_write(doc, root, BK_DATA_JSON, NULL, (uint8_t *)buf, sizeof buf, &len);
    printf("%.*s\n", (int)len, buf);
    int ok = len == strlen("{\"name\":\"Ship\",\"hp\":90,\"tags\":[\"fast\",\"shiny\"],\"pos\":{\"x\":1.5}}");

    /* The same tree as XML: written pretty, read back the same. */
    BkDataOptions opts;
    bk_data_options_default(&opts);
    opts.indent = 2;
    BkDataDoc *xml = NULL;
    BkDataValue ship = {BK_DATA_K_ELEMENT, 0, 0, 0, NULL, 0, S("ship")};
    bk_data_doc_new(&xml);
    uint32_t xroot = 0;
    bk_data_root(xml, &xroot);
    bk_data_set(xml, xroot, &ship);
    bk_data_element_set_attr(xml, xroot, S("hp"), S("90"));
    bk_data_write(xml, xroot, BK_DATA_XML, &opts, (uint8_t *)buf, sizeof buf, &len);
    printf("%.*s\n", (int)len, buf);
    ok = ok && len == strlen("<ship hp=\"90\"/>");

    /* A mistake in the input: the code, the place and the message. */
    BkDataDoc *bad = NULL;
    int32_t r = bk_data_parse(BK_DATA_JSON, (const uint8_t *)"{\"a\": 1,\n \"b\" 2}", 16, NULL, &bad);
    uint32_t line = 0, column = 0;
    bk_data_error_position(&line, &column, NULL);
    len = bk_last_error_message((uint8_t *)buf, sizeof buf);
    printf("%d at %u:%u: %.*s\n", r, line, column, (int)len, buf);
    ok = ok && r == BK_ERR_DECODE && line == 2 && column == 6;

    bk_data_doc_free(xml);
    bk_data_doc_free(doc);
    return ok ? 0 : 1;
}
```

### Streaming

- **Readers**: `bk_data_reader_new(format, opts, &r)`; `bk_data_reader_feed(r, bytes, len)` as data arrives (pieces
  of any size give the same events as the whole) and `bk_data_reader_finish(r)` at the end. `bk_data_reader_next(r,
  &event)` answers `BK_DATA_EVENT` with a `BkDataEvent`, `BK_DATA_NEED_MORE` (feed more, or finish) or
  `BK_DATA_END`; an error stays. JSON, XML and the binary form give the shared `BK_DATA_EV_*` events, CSV its raw
  `BK_DATA_EV_FIELD` (`b` 1 if quoted) and `BK_DATA_EV_END_ROW`. An event's text, name and attributes come out as
  lengths: read them with `bk_data_reader_text`, `_name`, `_attr_name(index)` and `_attr_value(index)` before the
  next call. `bk_data_reader_depth` tells how many containers are open.
- **Documents from a stream**: `bk_data_reader_next_document(r, &doc)` instead gives whole documents (each freed by
  the caller): one per top-level value (JSON Lines with `multiple`, several binary values; in XML each top-level
  node), and for CSV one per row, so a file of any size is read a row at a time. A reader gives events or documents,
  not both.
- **Writers**: `bk_data_writer_new(format, opts, &w)` writes to memory (`bk_data_writer_pending`, and
  `bk_data_writer_take(w, buf, cap, &len)` moves out and removes up to `cap` bytes; they arrive in pieces as the
  writer's buffer fills, and all of them after `bk_data_writer_finish`). `bk_data_writer_new_file` writes a file;
  `bk_data_writer_new_lines` (JSON Lines) and `_new_multiple` (several binary values) take a path or null for memory.
  Give it `BkDataEvent`s with `bk_data_writer_write` (strings as pointers and lengths, an element's attributes as
  `BkDataAttr`s) or whole subtrees with `bk_data_writer_write_node`; the order is checked as it goes and the first
  error stays. A CSV writer takes an array of rows (arrays or objects), with `bk_data_writer_columns` up front if you
  like; an XML writer one node, or a document: `BK_DATA_EV_START_ARRAY`, the top-level nodes (one element among them),
  `BK_DATA_EV_END_ARRAY`. `bk_data_writer_depth` tells how many containers are open, and `bk_data_writer_finish`
  checks that everything is closed.
- **Leaks**: `bk_data_doc_live_handles`, `bk_data_reader_live_handles` and `bk_data_writer_live_handles` count the
  documents, readers and writers not yet freed (`bk_ecs_entity_map_live_handles` the entity maps).

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
  /* JSON arriving in pieces, as from a network: add up its numbers without keeping it */
  const char *pieces[] = {"{\"scores\": [12, 3", "0, 8", "], \"name\": \"Ada\"}"};
  BkDataReader *r = NULL;
  BkDataEvent e;
  if (bk_data_reader_new(BK_DATA_JSON, NULL, &r)) return 1;
  int64_t sum = 0;
  for (size_t next = 0;;) {
    int32_t got = bk_data_reader_next(r, &e);
    if (got == BK_DATA_END) break;
    if (got < 0) return 2;                                  /* bk_data_error_position says where */
    if (got == BK_DATA_NEED_MORE) {
      if (next < 3) bk_data_reader_feed(r, (const uint8_t *)pieces[next], strlen(pieces[next])), next++;
      else bk_data_reader_finish(r);
    } else if (e.kind == BK_DATA_EV_INT) {
      sum += e.i;
    }
  }
  bk_data_reader_free(r);

  BkDataWriter *w = NULL;
  BkDataEvent list = {.kind = BK_DATA_EV_START_ARRAY}, value = {.kind = BK_DATA_EV_INT, .i = sum};
  BkDataEvent end = {.kind = BK_DATA_EV_END_ARRAY};
  uint8_t text[32];
  size_t n = 0;
  if (bk_data_writer_new(BK_DATA_JSON, NULL, &w)) return 3;
  if (bk_data_writer_write(w, &list) || bk_data_writer_write(w, &value) || bk_data_writer_write(w, &end)) return 4;
  if (bk_data_writer_finish(w) || bk_data_writer_take(w, text, sizeof text, &n)) return 5;
  bk_data_writer_free(w);
  return sum == 50 && n >= 4 && memcmp(text, "[50]", 4) == 0 ? 0 : 6;
}
```

### Components as data

An entity field is written as a small number from a `BkEcsEntityMap` (`bk_ecs_entity_map_new`, `_insert(map, entity,
&n)`, `_bind(map, n, entity)`, `_local`, `_entity`, `_len`, `_entries`, `_free`), so saved data never holds raw
entity bits. `bk_ecs_component_to_data(world, entity, component, map, doc, parent, key, key_len, &node)` adds the
component as an object of its fields (vec2 `[x, y]`, colour `"#rrggbbaa"`, enums by option name, entities by
number or null) under `parent`, or as the root with `parent` 0. `bk_ecs_component_from_data(world, entity,
component, doc, node, map, &map_opts)` reads it back from an object or an XML element, adding the component if
needed; missing fields keep their values, and on an error (`BK_ERR_DECODE` with a position and a path) nothing
changes. `BkDataMapOptions { unknown_fields, from_text }` may be null. A null map is an empty one.

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
    /* A CSV file read one row at a time, each row an object with typed fields. */
    const char *csv = "name,hp\nslime,12\ndragon,900\n";
    BkDataOptions opts;
    bk_data_options_default(&opts);
    opts.csv.header = 1;
    opts.csv.infer = 1;
    BkDataReader *r = NULL;
    bk_data_reader_new(BK_DATA_CSV, &opts, &r);
    bk_data_reader_feed(r, (const uint8_t *)csv, strlen(csv));
    bk_data_reader_finish(r);
    int64_t total = 0;
    BkDataDoc *row = NULL;
    while (bk_data_reader_next_document(r, &row) == BK_DATA_EVENT) {
        uint32_t root = 0, hp = 0;
        BkDataValue v;
        bk_data_root(row, &root);
        bk_data_object_find(row, root, S("hp"), &hp);
        bk_data_node_get(row, hp, &v);
        total += v.i;
        bk_data_doc_free(row);
    }
    bk_data_reader_free(r);
    printf("total hp %lld\n", (long long)total);

    /* A component written as JSON events, then read back onto another entity. */
    BkEcsWorld *w = NULL;
    bk_ecs_world_new(&w);
    BkEcsFieldDef fields[2] = {{S("hp"), BK_ECS_FIELD_I32, NULL, 0}, {S("target"), BK_ECS_FIELD_ENTITY, NULL, 0}};
    uint32_t stats = 0;
    bk_ecs_register(w, S("Stats"), fields, 2, &stats);
    uint64_t hero = 0, foe = 0, copy = 0;
    bk_ecs_spawn(w, &hero);
    bk_ecs_spawn(w, &foe);
    bk_ecs_spawn(w, &copy);
    bk_ecs_add_id(w, hero, stats);
    BkEcsValue hp = {BK_ECS_FIELD_I32, 30, 0, 0, {0, 0}, 0, 0, NULL, 0};
    BkEcsValue target = {BK_ECS_FIELD_ENTITY, 0, 0, 0, {0, 0}, 0, foe, NULL, 0};
    bk_ecs_set_field(w, hero, stats, 0, &hp);
    bk_ecs_set_field(w, hero, stats, 1, &target);

    BkEcsEntityMap *map = NULL;
    uint32_t n = 0;
    bk_ecs_entity_map_new(&map);
    bk_ecs_entity_map_insert(map, hero, &n);
    bk_ecs_entity_map_insert(map, foe, &n);
    BkDataDoc *doc = NULL;
    uint32_t node = 0;
    bk_data_doc_new(&doc);
    bk_ecs_component_to_data(w, hero, stats, map, doc, 0, NULL, 0, &node);

    BkDataWriter *out = NULL;
    char buf[128];
    size_t len = 0;
    bk_data_writer_new(BK_DATA_JSON, NULL, &out);
    bk_data_writer_write_node(out, doc, node);
    bk_data_writer_finish(out);
    bk_data_writer_take(out, (uint8_t *)buf, sizeof buf, &len);
    bk_data_writer_free(out);
    printf("%.*s\n", (int)len, buf);

    bk_ecs_component_from_data(w, copy, stats, doc, node, map, NULL);
    BkEcsValue got;
    bk_ecs_get_field(w, copy, stats, 1, &got);
    int ok = total == 912 && len == strlen("{\"hp\":30,\"target\":2}") && got.entity == foe;
    bk_data_doc_free(doc);
    bk_ecs_entity_map_free(map);
    bk_ecs_world_free(w);
    return ok ? 0 : 1;
}
```

### The world as data

A whole world (prefabs and entities) goes to and from JSON, XML and the binary form. `format` chooses the shape:
`BK_DATA_JSON` and `BK_DATA_BINARY` an object (`{"format": "brightkiln-world", "version": 1, "prefabs": {..},
"entities": [..]}`), `BK_DATA_XML` a `<world>` element; CSV cannot hold a world (`BK_ERR_INVALID`). `flat` 1 writes
every entity in full with no prefabs.

- `bk_ecs_world_to_data(world, format, flat, doc, parent, key, key_len, &node)` adds the world under `parent` of a
  document as `bk_data_add` does (or as its root with `parent` 0), so it can sit inside a larger save file.
- `bk_ecs_world_write_data(world, format, flat, &opts, buf, cap, &len)` and `bk_ecs_world_save_data(world, format,
  flat, path, path_len, &opts)` write bytes or a file.
- `bk_ecs_world_load_data(world, doc, node, &map_opts, roots, cap, &count)` adds the world at `node` (the object, the
  `<world>` element, or an array holding it) after the existing roots, defines its prefabs and lists the new roots.
  Null map options ignore unknown component fields.
- `bk_ecs_world_read_data(world, format, bytes, len, &read_opts, &map_opts, roots, cap, &count)` and
  `bk_ecs_world_load_data_file(world, format, path, path_len, ...)` read bytes or a file; null read options are the
  defaults with no depth limit (each entity nests two levels deeper than its parent in JSON, so the default limit of
  256 would stop at about 127), and null map options make unknown component fields errors too. Saving and loading
  never recurse, so any depth works.

The world's own keys, elements and attributes are always checked. A load error is `BK_ERR_DECODE` with the place:
`bk_data_error_position`, `bk_data_error_path` and `bk_data_error_text` give its line, column, path
(`entities[0].components.Stats.hp`) and message, and nothing is added. Reading or writing a file that fails is
`BK_ERR_IO`.

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
    BkEcsWorld *w = NULL;
    bk_ecs_world_new(&w);
    BkEcsFieldDef field = {S("hp"), BK_ECS_FIELD_I32, NULL, 0};
    uint32_t stats = 0;
    bk_ecs_register(w, S("Stats"), &field, 1, &stats);

    /* A prefab with 10 hp, and two instances of it: one keeps the prefab's value, one changes it. */
    uint64_t proto = 0, a = 0, b = 0;
    bk_ecs_spawn(w, &proto);
    bk_ecs_add_id(w, proto, stats);
    BkEcsValue hp = {BK_ECS_FIELD_I32, 10, 0, 0, {0, 0}, 0, 0, NULL, 0};
    bk_ecs_set_field(w, proto, stats, 0, &hp);
    bk_ecs_prefab_define(w, S("Slime"), proto);
    bk_ecs_prefab_instantiate(w, S("Slime"), 0, &a);
    bk_ecs_prefab_instantiate(w, S("Slime"), 0, &b);
    hp.i = 25;
    bk_ecs_set_field(w, b, stats, 0, &hp);

    /* Written as JSON (only differences from the prefab are kept), then read into a new world. */
    char buf[512];
    size_t len = 0;
    bk_ecs_world_write_data(w, BK_DATA_JSON, 0, NULL, (uint8_t *)buf, sizeof buf, &len);
    printf("%.*s\n", (int)len, buf);

    BkEcsWorld *w2 = NULL;
    bk_ecs_world_new(&w2);
    uint32_t stats2 = 0;
    bk_ecs_register(w2, S("Stats"), &field, 1, &stats2);
    uint64_t roots[8];
    size_t count = 0;
    int read = bk_ecs_world_read_data(w2, BK_DATA_JSON, (const uint8_t *)buf, len, NULL, NULL, roots, 8, &count);
    char name[16];
    size_t name_len = 0;
    int is_instance = bk_ecs_prefab_of(w2, roots[2], (uint8_t *)name, sizeof name, &name_len);
    BkEcsValue got;
    bk_ecs_get_field(w2, roots[2], stats2, 0, &got);

    /* A typo in a component field: an error with its place, and nothing added. */
    const char *bad = "{\"format\": \"brightkiln-world\", \"version\": 1,\n"
                      " \"entities\": [{\"components\": {\"Stats\": {\"hp\": \"lots\"}}}]}";
    int err = bk_ecs_world_read_data(w2, BK_DATA_JSON, (const uint8_t *)bad, strlen(bad), NULL, NULL, roots, 8,
                                     &count);
    uint32_t line = 0, column = 0;
    uint64_t offset = 0;
    bk_data_error_position(&line, &column, &offset);
    char path[64];
    size_t path_len = 0;
    bk_data_error_path((uint8_t *)path, sizeof path, &path_len);
    printf("line %u, column %u: %.*s\n", line, column, (int)path_len, path);

    int ok = read == BK_OK && count == 3 && is_instance == 1 && name_len == 5 && got.i == 25 &&
             err == BK_ERR_DECODE && line == 2 && path_len == strlen("entities[0].components.Stats.hp");
    bk_ecs_world_free(w2);
    bk_ecs_world_free(w);
    return ok ? 0 : 1;
}
```

## Web documents

HTML, the web's encodings, CSS as data, selectors, URLs and international host names (0.37), as browsers have them; and
[pages, templates, Markdown, sites and pictures](#web-documents-making-them) (0.38). These functions sit behind `#if defined(BK_HTML)`: compile with `-DBK_HTML`, against a library built with the `html` feature, which
is on by default. Trees are `BkDataDoc`s, so everything under [Data formats](#data-formats) works on them, and where a call
takes `const BkDataOptions *data` that is for the limits, null for the defaults.

- **HTML documents**: `BK_DATA_HTML` is a format like the others for `bk_data_parse`, `_load`, `_write`, `_save` and
  `bk_data_reader_new`. Bad markup is never an error, only the limits are. `bk_html_parse(bytes, len, data, html, control,
  &doc, &report)` and `bk_html_load(path, path_len, ...)` also take a `BkHtmlOptions` (fill it with
  `bk_html_options_default`: `encoding`, `fallback`, `max_errors`, `scripting`) and, unless `out_report` is null, give a second
  document: `{encoding, decode_errors, errors: [{code, line, column, offset}]}`. `bk_html_parse_fragment(s, len, context,
  context_len, data, html, &doc)` reads a piece of a page as what is in a `context` element. `bk_html_quirks(doc, &quirks)`
  gives a `BK_HTML_QUIRKS_*`.
- **Elements of a page** are `BK_DATA_K_ELEMENT` nodes whose `BkDataValue.i` is a `BK_HTML_NS_*`: HTML, SVG or MathML, and 0
  in XML. To make one, give `bk_data_add` or `bk_data_set` a value of the kind `BK_DATA_K_HTML_ELEMENT` with that in `i`.
  `bk_html_inner(doc, elem, buf, cap, &len)` and `bk_html_set_inner(doc, elem, s, len, data, html)` are `innerHTML`; if setting
  fails, nothing changes.
- **Writing**: `bk_html_write(doc, node, data, html, buf, cap, &len)` and `bk_html_save(doc, node, path, path_len, data, html)`
  write as `bk_data_write` and `bk_data_save` do with `BK_DATA_HTML`, with `scripting` (whether a `<noscript>` holds plain text)
  from `html`. A saved page is UTF-8, with a byte order mark if the page does not say so itself.
- **HTML as a stream**: `bk_data_reader_new_html(data, html, &r)` makes a `BkDataReader` whose events are the tags, texts and
  comments as they were written, not a tree: `BK_DATA_EV_END_ELEMENT` has a name and may have no start, and `b` is 1 for a start
  that ends in `/>`. `bk_data_reader_html_report(r, &report)` gives the report so far. HTML has no streaming writer. In the binary
  form of a page, elements are `BK_DATA_EV_START_HTML_ELEMENT` with the namespace in `i`.
- **Selectors**: `bk_data_query(doc, node, selector, len, &found)` finds the first element under a node (0: in the whole
  document) that a CSS selector matches (1, or 0 for none), `bk_data_query_all(doc, node, selector, len, arr, cap, &count)` all of
  them, `bk_data_matches` asks about one element and `bk_data_closest` looks from it upwards. They work on XML too. A selector
  used often, or with namespace prefixes, is read once with `bk_css_selector_new(s, len, namespaces, count, max_length,
  max_depth, &selector)` (`BkDataAttr`s as prefix and namespace; limits of 0 are the usual ones), for `bk_css_selector_query`,
  `_query_all`, `_matches` and `_closest`; `bk_css_selector_text` writes it, `bk_css_selector_specificities` fills
  `BkCssSpecificity`s (`ids`, `classes`, `types`), `bk_css_selector_free` frees it.
- **CSS**: `bk_css_parse(bytes, len, data, css, &doc)` reads a sheet into `{encoding, rules, errors}`, where rules, declarations and
  components are objects with a `type` (the header lists them) that keep their places. `bk_css_parse_declarations` reads a
  `style` attribute, `bk_css_parse_components` any value. `BkCssOptions` (`bk_css_options_default`) has `encoding`, `fallback`
  and `max_errors`. `bk_css_quote_ident` and `bk_css_quote_string` write any text as a name or a string.
- **Encodings** are `BK_ENCODING_*` numbers. `bk_encoding_from_label` finds one by any of its labels (1 or 0),
  `bk_encoding_from_bom` by a byte order mark, `bk_encoding_from_html` by a page's `<meta>`; `bk_encoding_name` and
  `bk_encoding_labels` (a line each) give its names, and `bk_encoding_output` the one to write in. `bk_encoding_decode` and
  `bk_encoding_encode` do as browsers do and fill a `BkEncodingResult` (the encoding used, how many errors); the `_strict` ones,
  `bk_encoding_decode_strict` and `bk_encoding_encode_strict`, fail at the first error with its place in
  `bk_data_error_position`. For data that comes in pieces, `bk_encoding_stream_new(encoding, BK_ENCODING_DECODE, &stream)` (or
  `BK_ENCODING_ENCODE`), then `bk_encoding_stream_feed`, `bk_encoding_stream_finish`, `bk_encoding_stream_info` (the bytes that
  wait, the errors) and `bk_encoding_stream_take`; `bk_encoding_stream_free` frees it.
- **URLs**: `bk_url_parse(s, len, base, encoding, &url)` reads one, relative to `base` unless that is null (`encoding` is the
  page's, 0 for UTF-8). `bk_url_get(url, part, buf, cap, &len)` and `bk_url_set(url, part, s, len)` work on a `BK_URL_*` part as
  JavaScript's `URL` has it; `bk_url_info` fills a `BkUrlInfo` (ports, the kind of host, an address's bytes); `bk_url_display`
  writes the URL for people, `bk_url_segments` gives the path as an array. Text that is no URL gives `BK_ERR_DECODE`, a part that
  cannot be so `BK_ERR_INVALID`, and `bk_url_error_code` the name of the error in the standard. `bk_url_check` lists all that is
  wrong with a URL. `bk_url_clone` copies one, `bk_url_free` frees it.
- **Queries**: `bk_url_params_parse` reads a query into an array of `[name, value]`, `bk_url_params_write` writes `BkDataAttr`s as
  one; `bk_url_percent_encode` and `bk_url_percent_decode` are for one value.
- **Host names**: `bk_idna_to_ascii(name, len, flags, buf, cap, &len)` and `bk_idna_to_unicode` (1, or 0 with what is wrong in
  `bk_last_error_message`), with `BK_IDNA_DEFAULT`, which is what browsers ask, `BK_IDNA_STRICT` or any `BK_IDNA_*` flags;
  `bk_idna_punycode_encode` and `bk_idna_punycode_decode` are Punycode alone.
- **Leaks**: `bk_css_selector_live_handles`, `bk_url_live_handles` and `bk_encoding_stream_live_handles`.

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  const char *page = "<nav><a href='a b.html'>A</a><a class=external href='//x.example'>X</a></nav>";
  BkDataDoc *doc = NULL;
  BkUrl *base = NULL, *link = NULL;
  if (bk_html_parse((const uint8_t *)page, strlen(page), NULL, NULL, NULL, &doc, NULL)) return 1;
  if (bk_url_parse(S("https://example.com/docs/"), NULL, 0, &base)) return 2;

  uint32_t found[16];
  size_t count = 0, len = 0;
  char text[256];
  if (bk_data_query_all(doc, 0, S("nav a[href]:not(.external)"), found, 16, &count)) return 3;
  for (size_t i = 0; i < count && i < 16; i++) {
    if (bk_data_element_attr(doc, found[i], S("href"), (uint8_t *)text, sizeof text, &len) != 1) return 4;
    if (len > sizeof text || bk_url_parse(text, len, base, 0, &link)) return 5;
    bk_url_get(link, BK_URL_HREF, (uint8_t *)text, sizeof text, &len);
    bk_url_free(link);
    printf("%.*s\n", (int)len, text);                       /* https://example.com/docs/a%20b.html */
  }
  int ok = count == 1 && len == strlen("https://example.com/docs/a%20b.html");

  /* A change, and the page as text again. */
  uint32_t nav = 0;
  bk_data_query(doc, 0, S("nav"), &nav);
  bk_html_set_inner(doc, nav, S("<b>Gone"), NULL, NULL);
  bk_html_write(doc, nav, NULL, NULL, (uint8_t *)text, sizeof text, &len);
  ok = ok && len == strlen("<nav><b>Gone</b></nav>");

  bk_url_free(base);
  bk_data_doc_free(doc);
  return ok ? 0 : 6;
}
```

## Web documents: making them

Pages are `BkDataDoc`s, so what reads, searches and writes a page (above) works on these too. Texts are UTF-8 with their lengths; where a
text may be left out, that is null and 0. The [web guide](web.md) has an example of each part, and says what templates can do.

- **Pages**: `bk_html_page(title, title_len, lang, lang_len, &doc, &head, &body)` makes a whole page with an empty `<body>`.
  `bk_html_add(doc, parent, name, name_len, attrs, attr_count, text, len, &node)` adds an element at the end of what is in
  `parent`: `p`, or `svg circle` and `math mi`, with `BkDataAttr`s and a text (null for none). `parent` 0 is the top of a document: a new
  one from `bk_data_doc_new` then holds a part of a page. `bk_html_add_text` and `bk_html_add_comment` add these,
  `bk_html_add_trusted` ready-made HTML that you trust, and `bk_html_add_document` a copy of all that is in another document.
  What HTML has no way to write is `BK_ERR_INVALID`, and nothing is added.
- **Changes**: `bk_html_add_class`, `bk_html_remove_class` and `bk_html_has_class`; `bk_html_set_style(doc, elem, property, len, value,
  value_len)`, `bk_html_remove_style`, and `bk_html_style(doc, elem, property, len, buf, cap, &len, &important)`, which reads the
  element's own `style`. `bk_html_check(doc, node, buf, cap, &len)` is 1 if browsers read the page as the same tree once it is
  written, else 0 with the first place that comes out otherwise.
- **CSS**: `bk_css_rule(selectors, len, properties, count, inside, inside_len, buf, cap, &len)` writes a rule as text and
  `bk_css_at_rule(name, len, prelude, prelude_len, properties, ...)` one such as `@media`; `inside` is the text of rules in it. A sheet is its
  rules, one after the other. A selector or value that would end the rule is `BK_ERR_INVALID`. `bk_css_style_text` writes a sheet
  as the text for a `<style>` element.
- **What elements look like**: `bk_css_cascade_new(media, browser, &c)` makes a list of style sheets for a `BkCssMedia` (`bk_css_media_default`, then the
  size, `scale`, `print` and other `features` by name; null is a desktop computer's screen); with `browser` 1 it has HTML's own sheet.
  `bk_css_cascade_add(c, css, len, BK_CSS_ORIGIN_AUTHOR, media, len, address, len, files)` adds a sheet and `bk_css_cascade_add_page(c, doc,
  address, len, files)` those of a page. `files` is a `BkCssFiles`, whose `read` gives the bytes of a sheet that an `@import` or a `<link>`
  asks for, or null. `bk_css_cascade_styles(c, doc, &styles)` works out the styles of the document as it is now; free both with
  `bk_css_cascade_free` and `bk_css_styles_free`. `bk_css_media_matches` asks a media query alone.
- **An element's style**: `bk_css_styles_get(styles, node, name, len, buf, cap, &len)` gives a value as CSS, `bk_css_styles_px` a length
  in pixels (a percentage is of `*whole`), `bk_css_styles_number` a number and `bk_css_styles_color` four floats: 1, or 0 for what is
  none. `bk_css_styles_values` gives all of them and `bk_css_styles_declarations` the declarations that set a property, the strongest
  first, each as a document. `bk_css_styles_has` says whether a node has a style, `bk_css_styles_count` how many have. `bk_css_styles_text_style`
  gives what the text engine needs, and `bk_css_styles_rich_text(styles, doc, node, &rich, &links)` a page's text as a `BkRichText`
  with its links as tags. `bk_css_cascade_live_handles` and `bk_css_styles_live_handles` count.
- **Templates**: `bk_templates_new`, `bk_templates_add(set, name, len, text, len, context, context_len)` (the context is for parts that go into a
  `tbody` or the like) and `bk_templates_load` for a folder of `.html` files; `bk_templates_render(set, name, len, data, &doc)` fills one
  in from a document's data. `bk_templates_names`, `bk_templates_check` (are all components there?), `bk_templates_set_options` (the
  schemes that addresses from values may have, comments, limits), `bk_templates_free`. Mistakes have their place in
  `bk_data_error_position`.
- **The sanitizer**: `bk_sanitizer_new(empty, &s)` starts with the HTML Standard's list, or with nothing. `bk_sanitizer_allow_element(s, name, len,
  attributes, len)`, `bk_sanitizer_remove_element` (with `keep_inside`), `bk_sanitizer_allow_attributes`,
  `bk_sanitizer_remove_attributes`, `bk_sanitizer_allow_styles`, `bk_sanitizer_allow_scheme`, `bk_sanitizer_remove_scheme` and
  `bk_sanitizer_link_rel` change it (names have spaces between them), `bk_sanitizer_set_flags` takes `BK_SANITIZE_*` and `bk_sanitizer_set_limits` a
  `BkDataOptions`. Asking for what is never kept is `BK_ERR_INVALID`, and changes nothing. `bk_sanitizer_clean(s, html, len, context, len,
  buf, cap, &len, &report)` cleans a text, with a document of what was taken out unless `report` is null; `bk_sanitizer_clean_node`
  cleans what is in an element. `bk_sanitizer_allows` asks about an element, `bk_sanitizer_free` frees it.
- **Markdown**: `bk_markdown_new(flags, &md)` with `BK_MARKDOWN_DEFAULT`, `BK_MARKDOWN_COMMONMARK` or any `BK_MARKDOWN_*`;
  `bk_markdown_to_html(md, text, len, buf, cap, &len)` and `bk_markdown_to_document(md, text, len, &doc)`;
  `bk_markdown_set_sanitizer` (it takes a copy), `bk_markdown_set_limits`, `bk_markdown_free`. `bk_markdown_set_code_blocks` takes a
  `BkMarkdownCode`, whose `make` gives a document for a block of code. If `bk_markdown_to_html` had too little room, the second call runs it again.
- **Formulas**: `BK_MARKDOWN_FORMULAS` has Markdown read `$x^2$` and `$$x^2$$`; `bk_formula_to_mathml(tex, len, display, buf, cap, &len)` writes
  the MathML for one. `bk_data_error_position` has the place in one that cannot be read.
- **Sites**: `bk_site_new(address, len, name, len, &site)`; `bk_site_add_page(site, address, len, title, len, content, page)` with a
  `BkSitePage` (`bk_site_page_default`) or null; `bk_site_add_file`, `bk_site_add_files`, `bk_site_copy`, `bk_site_copy_folder` and
  `bk_site_set_folder`; `bk_site_set_lang`, `bk_site_add_head`, `bk_site_stylesheet`; `bk_site_allow`, `bk_site_set_search_index` and
  `bk_site_set_sitemap`. `bk_site_set_templates` or `bk_site_set_layout` (a `BkSiteLayout`) say what is around each page's text, and
  `bk_site_set_elsewhere` (a `BkSiteElsewhere`) where links to files lead that are no pages. `bk_site_check(site, &report)` is 1 if
  every link leads somewhere, `bk_site_page_html` gives one page, and `bk_site_build(site, folder, len, &result)` writes all of it.
  `bk_site_free` frees it.
- **Pictures**: `bk_web_picture_make(raster, name, len, alt, len, options, &files)` (`BkWebPicture`, `bk_web_picture_default`),
  `bk_web_sprites_make(address, len, sprites, count, scale, png, &files)` (`BkWebSprite`s) and `bk_web_icons_make(raster, name, len, options,
  &files)` (`BkWebIcons`, `bk_web_icons_default`) give a `BkWebFiles`. `bk_web_files_count`, `bk_web_files_address` and
  `bk_web_files_bytes` give its files, `bk_web_files_element` the `<picture>` or the icons' links, `bk_web_sprite_element` what shows a
  sprite and `bk_web_sprite_place` where it is; `bk_web_files_free` frees it. `bk_web_picture_open` opens a file as pages show it.
- **Callbacks** run on the thread of the call that needs them, and no handle is locked meanwhile: they may use the whole library. A document that one
  puts in its `out` argument is the library's. A negative number ends the call with an error. `release` is called once, when the library
  needs the callback no more: another took its place, or its handle was freed.
- **Leaks**: `bk_templates_live_handles`, `bk_sanitizer_live_handles`, `bk_markdown_live_handles`, `bk_site_live_handles` and
  `bk_web_files_live_handles`.

```c
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

/* A layout: the title and the page's text, in a page of its own. */
static int32_t lay_out(void *user, const BkDataDoc *view, BkDataDoc **out_page) {
  uint32_t root = 0, page = 0, title = 0, text = 0, body = 0;
  char name[100], html[2000];
  size_t name_len = 0, html_len = 0;
  *(int *)user += 1;
  if (bk_data_root(view, &root) || bk_data_object_find(view, root, S("page"), &page) != 1) return -1;
  if (bk_data_object_find(view, page, S("title"), &title) != 1 || bk_data_object_find(view, root, S("body"), &text) != 1) return -1;
  if (bk_data_node_text(view, title, (uint8_t *)name, sizeof name, &name_len) || name_len > sizeof name) return -1;
  if (bk_data_node_text(view, text, (uint8_t *)html, sizeof html, &html_len) || html_len > sizeof html) return -1;
  if (bk_html_page(name, name_len, NULL, 0, out_page, NULL, &body)) return -1;
  return bk_html_add_trusted(*out_page, body, html, html_len, NULL) ? -1 : 1;
}

int main(void) {
  int pages = 0;
  BkSite *site = NULL;
  BkDataDoc *home = NULL;
  BkSiteLayout layout = {&pages, lay_out, NULL};
  if (bk_site_new(S("https://example.com/"), S("Kiln"), &site) || bk_site_set_layout(site, &layout)) return 1;
  if (bk_data_doc_new(&home) || bk_html_add(home, 0, S("p"), NULL, 0, S("Red & blue"), NULL)) return 2;
  if (bk_site_add_page(site, NULL, 0, S("Home"), home, NULL)) return 3;
  char html[2000];
  size_t len = 0;
  if (bk_site_page_html(site, NULL, 0, (uint8_t *)html, sizeof html, &len)) return 4;
  bk_data_doc_free(home);
  bk_site_free(site);
  const char *end = "<title>Home</title></head><body><p>Red &amp; blue</p></body></html>";
  return pages == 1 && len > strlen(end) && memcmp(html + len - strlen(end), end, strlen(end)) == 0 ? 0 : 5;
}
```

## Numerics

brightkiln's own numerical library (`brightkiln::num`, 0.39), always built: functions with the same bits on every
system, arrays of numbers in any number of dimensions, linear algebra, statistics and more, charts, and NumPy's files. The
[numerics guide](numerics.md) has an example of each part.

**Functions** of `double`s, which take and give plain values: NaN goes through, and where there is no answer the
answer is NaN. `bk_num_exp`, `bk_num_exp2`, `bk_num_exp10`, `bk_num_exp_m1` (`exp(x) - 1`), `bk_num_ln`,
`bk_num_log2`, `bk_num_log10`, `bk_num_ln_1p` (`ln(1 + x)`), `bk_num_pow`, `bk_num_cbrt`, `bk_num_hypot`; of angles in
radians `bk_num_sin`, `bk_num_cos`, `bk_num_tan`, and in half turns `bk_num_sin_pi`, `bk_num_cos_pi`; back to angles
`bk_num_asin`, `bk_num_acos`, `bk_num_atan`, `bk_num_atan2(y, x)`; `bk_num_sinh`, `bk_num_cosh`, `bk_num_tanh`,
`bk_num_asinh`, `bk_num_acosh`, `bk_num_atanh`; and for statistics `bk_num_erf`, `bk_num_erfc`, `bk_num_gamma`,
`bk_num_ln_gamma`, `bk_num_beta`, `bk_num_ln_beta`, and the incomplete ones as parts of the whole, `bk_num_gamma_p`,
`bk_num_gamma_q` and `bk_num_beta_inc`.

**Arrays.** A `BkArray` holds numbers of one type, a `BK_DTYPE_*`: `_BOOL`, `_I8` to `_I64`, `_U8` to `_U64`, `_F32`,
`_F64`, and the complex `_C64` and `_C128`, in up to 64 dimensions. Every call that makes one gives it through its last
argument, to be freed with `bk_array_free`; `bk_array_live_handles` counts those not freed.

```c
#include "brightkiln.h"
#include <stdio.h>

int main(void) {
  /* two rows of three; each less the mean of its column */
  const double numbers[6] = {1, 2, 3, 4, 5, 9};
  const size_t shape[2] = {2, 3};
  const int64_t down = 0;
  BkArray *table = NULL, *means = NULL, *off = NULL, *last = NULL;
  int32_t ok = bk_array_new(BK_DTYPE_F64, shape, 2, numbers, &table);
  if (ok >= 0) ok = bk_array_reduce(BK_ARRAY_MEAN, table, &down, 0, &means);
  if (ok >= 0) ok = bk_array_binary(BK_ARRAY_SUB, table, means, &off);

  /* the last column of that: every row, and place -1 */
  const BkSlice column[2] = {{BK_SLICE_ALL, 0, 0, 0}, {BK_SLICE_AT, -1, 0, 0}};
  if (ok >= 0) ok = bk_array_slice(off, column, 2, &last);
  double got[2] = {0, 0};
  if (ok >= 0) ok = bk_array_read(last, got, sizeof got);
  printf("%g %g\n", got[0], got[1]); /* -3 3 */

  bk_array_free(last);
  bk_array_free(off);
  bk_array_free(means);
  bk_array_free(table);
  return ok >= 0 && got[0] == -3 && got[1] == 3 ? 0 : 1;
}
```

- **An array is a value.** `bk_array_clone` and the calls that pick or turn (`bk_array_slice`, `bk_array_permute` and
  so on) copy no numbers, but a later change to one array never shows in another. Two calls change an array:
  `bk_array_assign` a part of it, and `bk_array_assign_where` where a mask is true.
- **Shapes are matched as NumPy does**, from the last axis: an axis of length 1, or one that is not there, is repeated.
  Shapes that do not match are `BK_ERR_INVALID`. An `axis` below 0 counts from the last.
- **Whole numbers never go wrong quietly.** One that does not fit its type is `BK_ERR_LIMIT`, a division by 0
  `BK_ERR_INVALID`; `BK_ARRAY_WRAPPING_ADD`, `_WRAPPING_SUB` and `_WRAPPING_MUL` wrap. Arrays of two types are worked on
  in the type NumPy would take.
- **Making them:** `bk_array_new` from elements in memory (or zeros, for a null pointer), `bk_array_full` (one value),
  `bk_array_arange`, `bk_array_linspace`, `bk_array_eye`, and `bk_array_cast` into another type (`clamp` for the nearest
  number that fits, in place of an error).
- **Reading them:** `bk_array_info` (`BkArrayInfo`: type, shape, number of elements, size of one), `bk_array_read` (all
  elements in order, into your memory), `bk_array_text` (as text, long ones shortened), `bk_array_same`.
- **Counting:** `bk_array_binary` with a `BK_ARRAY_*` below 100 (`_ADD` to `_POW`, `_MINIMUM`, `_MAXIMUM`, comparisons,
  `_AND`, `_OR`, `_XOR`, and the functions of two numbers), `bk_array_unary` with one from 100 (`_NEG`, `_ABS`, `_NOT`,
  roundings, `_SQRT` and the functions of one number), `bk_array_reduce` with one from 200 (`_SUM`, `_PRODUCT`, `_MEAN`,
  `_VAR`, `_STD`, `_MIN`, `_MAX`, `_ARGMIN`, `_ARGMAX`, `_ANY`, `_ALL`, `_COUNT`; a null `axis` is the whole array),
  `bk_array_running` (sums or products so far), and `bk_array_close` (equal but for rounding).
- **Sorting:** `bk_array_sort` and `bk_array_argsort` along an axis (NaN last, equal ones in their order),
  `bk_array_unique` with how often each is there, and `bk_array_search_sorted`.
- **Shapes:** `bk_array_reshape`, `bk_array_permute`, `bk_array_swap_axes`, `bk_array_flip`, `bk_array_roll`,
  `bk_array_insert_axis`, `bk_array_remove_axis`, `bk_array_broadcast_to`, `bk_array_diagonal`, `bk_array_concat` and
  `bk_array_stack`.
- **Parts:** `bk_array_slice` with one `BkSlice` an axis (`BK_SLICE_ALL`, `_AT`, `_RANGE`, `_NEW`, `_REST`; ends may be
  `BK_SLICE_OPEN`), `bk_array_take` (places along an axis), `bk_array_select` (where a mask is true),
  `bk_array_choose` (from one array or another by a mask) and `bk_array_places` (where the elements are not 0).

**Linear algebra.** `bk_array_matmul`, `bk_array_outer`, `bk_array_trace` and `bk_array_matrix_power`; `bk_linalg_solve`, `_inv`,
`_det`, `_ln_det`, `_lstsq`, `_pinv`, `_rank`, `_cond`, `_norm` (`BK_NORM_*`), and the decompositions `_lu`, `_cholesky`, `_qr`, `_svd`,
`_svdvals`, `_eigh`, `_eigvalsh`, `_eig` and `_eigvals`. A result that is not wanted gets a null pointer. Types other than `f32`,
`f64` and complex numbers become `f64`. A matrix too nearly singular is `BK_ERR_INVALID`.

**Transforms.** `bk_fft_axis` (one axis) and `bk_fft_axes` (several) with `BK_FFT_FORWARD`, `_BACK`, `_REAL` and `_REAL_BACK`;
`bk_fft_freq`, `bk_fft_shift` and `bk_fft_fast_length`. `bk_array_convolve` and `bk_array_correlate` take `BK_CONVOLVE_FULL`, `_SAME` or
`_VALID`.

**Random numbers.** A `BkGenerator` from `bk_random_new`, `bk_random_stream` or `bk_random_from_state` gives single draws (`bk_random_bits`,
`_fraction`, `_below`, `_draw`) or arrays (`_array`, `_integers`, `_sample`, `_weighted`); free it with `bk_random_free`. `bk_random_state` has all that `bk_random_from_state` needs to go on from there. Give each thread
its own, by `bk_random_stream` with another `index`. A `BkDistribution` is a struct: a `BK_DIST_*` and its two numbers;
`bk_dist_at`, `bk_dist_array` and `bk_dist_info` tell its density, chances, quantiles, mean and variance. `bk_noise_at` and `bk_noise_grid` make
noise from a `BkNoise`.

**Statistics.** `bk_stats_quantile`, `_describe`, `_histogram`, `_covariance`, `_correlations`, `_pearson`, `_spearman`, `_linear_fit`,
`_regression` (free the five arrays in its `BkRegression`), and the tests, each of which fills a `BkTest`: `_t_test`, `_t_test_two`,
`_t_test_pairs`, `_mean_interval`, `_chi_squared_test`, `_chi_squared_table`, `_anova`, `_mann_whitney`, `_wilcoxon`, `_ks_test` and
`_ks_test_two`, one-sided with `BK_SIDE_LESS` or `BK_SIDE_GREATER`. For numbers that come one at a time there are `BkRunning`
(`bk_running_new`, `_push`, `_merge`, `_info`, `_free`) and `BkRunningQuantiles` (`bk_running_quantiles_new`, `_push`, `_merge`, `_at`,
`_part_under`, `_free`).

**Your functions.** Searches and integrals call a function of yours with `user`, a pointer that you pass along with it:

```c
#include <math.h>
#include <stdio.h>
#include "brightkiln.h"

/* x^2 less the number that user points to */
static double less(double x, void *user) { return x * x - *(const double *)user; }

int main(void) {
  double two = 2;
  BkFound found;
  int32_t ok = bk_root(less, &two, 0, 2, &found);
  if (ok < 0) return 1;
  printf("%.15f after %zu calls\n", found.x, found.calls); /* the root of 2 */
  return fabs(found.x - sqrt(2)) < 1e-15 ? 0 : 1;
}
```

- `bk_root` (between two places with different signs), `bk_root_near`, `bk_root_newton`, `bk_root_system` and
  `bk_root_polynomial`; `bk_minimize_between`, `bk_minimize_near` and `bk_minimize` (several unknowns, with a `BkSearch` or null);
  `bk_quad` and `bk_quad_2`. The place `x` of `bk_root_system`, `bk_minimize` and the like is the start before, and the result after.
- The function runs on the thread that made the call, which holds no lock: it may call the library. To end early, return
  NaN: the call fails with `BK_ERR_INVALID`. It must not jump out of the call (`longjmp`, a C++ exception).
- Measured values: `bk_integrate_trapezoid`, `_simpson`, `_running`, and `bk_interp`.

**Curves.** A `BkSpline` from `bk_spline_cubic` (`BK_SPLINE_SMOOTH`, `_NATURAL`, `_SLOPES`, `_PERIODIC`) or `bk_spline_monotone`
answers `bk_spline_at`, `_array` (0 the value, 1 the slope, 2 the bend) and `_area`. One Bézier curve is eight or twelve numbers:
`bk_bezier_curve` and `bk_bezier_part`. A `BkBezierPath` from `bk_bezier_new` or `bk_bezier_through` answers `_at`, `_length`, `_t_at`, `_bounds`,
`_nearest`, `_even`, `_flat` and `_curves`. `bk_random_live_handles` counts generators and running statistics,
`bk_spline_live_handles` splines and paths; they are freed with `bk_spline_free` and `bk_bezier_free`.

**Sparse matrices.** A `BkSparse` holds a matrix that is nearly all 0, of `BK_DTYPE_F32`, `_F64`, `_C64` or `_C128`. It never changes, so
threads can share it. This one is a hundred springs in a row:

```c
#include <math.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  const double side = -1, middle = 2, pull = 1;
  const size_t n = 100;
  BkArray *s = NULL, *m = NULL, *b = NULL, *x = NULL;
  bk_array_full(BK_DTYPE_F64, NULL, 0, &side, &s);
  bk_array_full(BK_DTYPE_F64, NULL, 0, &middle, &m);
  bk_array_full(BK_DTYPE_F64, &n, 1, &pull, &b);
  const int64_t which[] = {-1, 0, 1}; /* beside the diagonal, on it, and beside it */
  const BkArray *lines[] = {s, m, s};
  BkSparse *a = NULL;
  int32_t code = bk_sparse_from_diagonals(n, n, which, lines, 3, &a);
  double far[100] = {0};
  if (!code) code = bk_sparse_solve(a, b, &x);
  if (!code) code = bk_array_read(x, far, sizeof far);
  printf("the middle one goes %g\n", far[50]);
  bk_sparse_free(a);
  bk_array_free(x), bk_array_free(b), bk_array_free(m), bk_array_free(s);
  return !code && fabs(far[50] - 1275) < 1e-6 ? 0 : 1;
}
```

- Made by `bk_sparse_from_triplets`, `_from_parts`, `_from_diagonals`, `_from_blocks` and `_from_array`, and by others from those: `_add`, `_sub`, `_mul`,
  `_scale` (by one number, or one for each row or column), `_matmul_sparse`, `_kronecker`, `_select` (rows and columns), `_transpose`, `_prune` and `_cast`.
- Read by `bk_sparse_info` (`BkSparseInfo`), `_get`, `_diagonal`, `_parts` and `_to_array`. `bk_sparse_matmul` takes a list or a full matrix.
- Equations at once: `bk_sparse_solve`. For one right side after another, `bk_sparse_cholesky` or `bk_sparse_lu` gives a `BkSparseFactors` for
  `bk_sparse_factors_solve`, `_ln_det`, `_parts` and `_free`.
- Equations step by step, for very large ones: `bk_sparse_conjugate_gradients`, `bk_sparse_gmres`, `bk_sparse_bicgstab` and `bk_sparse_least_squares`, with a `BkSteps` (or null)
  that has a `BK_HELP_DIAGONAL`, `_NOTHING` or `_INCOMPLETE`. A `BkSolved` says how it went; not getting there is `BK_ERR_LIMIT`.
- SciPy's files: `bk_sparse_read`, `_load`, `_save` and `_write` (free its bytes with `bk_buffer_free`).
- `bk_sparse_free` frees a matrix, and `bk_sparse_live_handles` counts matrices and factors.

**Curves through measured values, and exact slopes.** `bk_fit` finds the parameters of a curve, and says how sure each of them is. A `BkTape` works out the curve's slopes: each call writes down one step.

```c
#include <math.h>
#include <stdio.h>
#include "brightkiln.h"

/* how hot a part is that cools down: p[0] * exp(-p[1] * t) */
static double cooling(double t, const double *p, size_t n, double *slope, void *user) {
  BkTape *tape = user;
  BkVar a, k, y;
  bk_tape_clear(tape);
  bk_tape_variable(tape, p[0], &a);
  bk_tape_variable(tape, p[1], &k);
  bk_tape_binary(tape, BK_ARRAY_MUL, k, (BkVar){-t, BK_VAR_CONSTANT}, &y);
  bk_tape_unary(tape, BK_ARRAY_EXP, y, &y);
  bk_tape_binary(tape, BK_ARRAY_MUL, a, y, &y);
  const BkVar unknowns[] = {a, k};
  return bk_tape_slopes(tape, y, unknowns, n, slope) ? NAN : y.value;
}

int main(void) {
  const double times[] = {0, 5, 10, 15, 20, 25, 30}, heat[] = {902, 548, 331, 200, 123, 73, 46};
  double p[] = {500, 0.05}, sure[2]; /* a rough guess, and then the result */
  BkTape *tape = NULL;
  BkFit fit = {0};
  bk_tape_new(&tape);
  int32_t code = bk_fit(cooling, tape, 1, times, heat, 7, p, 2, NULL, &fit);
  if (!code) code = bk_array_read(fit.errors, sure, sizeof sure);
  printf("%.1f +- %.1f, %.4f +- %.4f\n", p[0], sure[0], p[1], sure[1]);
  bk_fit_free(&fit);
  bk_tape_free(tape);
  return !code && fabs(p[0] - 902.3) < 0.1 ? 0 : 1;
}
```

- `bk_tape_variable` makes an unknown, `bk_tape_binary` and `bk_tape_unary` a step with one of the `BK_ARRAY_*` that have a slope, and `bk_tape_known` one whose slope you know. `bk_tape_slopes` reads them backwards.
  A step that fails gives NaN, and the tape keeps the error for `bk_tape_slopes`, so that is the only code to look at. `bk_tape_clear` keeps the memory; `bk_tape_live_handles` counts tapes.
- Without slopes of your own, pass 0 for `with_slopes`: they come from small differences then. A `BkFitting` has limits, the noise of the values and what to do with outliers (`BK_OUTLIERS_COUNT`, `_SOFTEN`, `_IGNORE`).
- `bk_least_squares` does the same for any numbers that are to be small, and `bk_root_system_slopes` is `bk_root_system` with slopes.
- `bk_minimize_within` is `bk_minimize` with a `BkLimits`: the least and the most of each unknown, `BkLinearCondition`s and `BkCondition`s.

**Differential equations.** `bk_ode_solve` follows values given how quickly each changes. Here a ball is thrown up, against the drag of the air:

```c
#include <math.h>
#include <stdio.h>
#include "brightkiln.h"

static void fly(double t, const double *y, size_t n, double *change, void *user) {
  (void)t, (void)n, (void)user;
  change[0] = y[1];                                /* the height changes by the speed */
  change[1] = -9.81 - 0.01 * y[1] * fabs(y[1]);
}

static double height(double t, const double *y, size_t n, void *user) {
  (void)t, (void)n, (void)user;
  return y[0];
}

int main(void) {
  const double start[] = {0, 20};
  const BkEvent lands = {height, NULL, BK_EVENT_FALLING, 1}; /* and it ends there */
  const BkSolving how = {.events = &lands, .n_events = 1};
  BkSolution *s = NULL;
  BkSolutionInfo info;
  if (bk_ode_solve(fly, NULL, 0, 60, start, 2, &how, &s)) return 1;
  bk_solution_info(s, &info);
  printf("it lands after %.3f s\n", info.end);
  bk_solution_free(s);
  return fabs(info.end - 3.735) < 1e-3 ? 0 : 1;
}
```

- A `BkSolving` (or null) has the method (`BK_ODE_CHOOSE`, `_STEPS`, `_STIFF`), how exact the steps are, and the events (`BK_EVENT_ANY`, `_RISING`, `_FALLING`). `slopes` in it is for stiff equations.
- Read by `bk_solution_info`, `_steps` (the times and the values there), `_at` and `_at_all` (any times between) and `_event`. `bk_solution_free` frees one, and `bk_solution_live_handles` counts them.
- `bk_motion` is for planets, springs and whatever else moves without friction: it keeps the energy.

**Points and shapes.** An outline is the corners around a shape. Calls that take shapes take the corners of all outlines one after the other, and how many each has; an outline within another is a hole.

```c
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  const double corners[] = {0, 0, 6, 0, 6, 3, 0, 3, /* a wall */ 1, 1, 2, 1, 2, 2, 1, 2 /* and a window */};
  const int64_t four = 4;
  const size_t shape[] = {4, 2}, one = 1;
  BkArray *wall = NULL, *window = NULL, *n = NULL, *left = NULL, *counts = NULL;
  bk_array_new(BK_DTYPE_F64, shape, 2, corners, &wall);
  bk_array_new(BK_DTYPE_F64, shape, 2, corners + 8, &window);
  bk_array_new(BK_DTYPE_I64, &one, 1, &four, &n);
  double area = 0;
  int32_t code = bk_geometry_combine(wall, n, window, n, BK_COMBINE_SUBTRACT, &left, &counts);
  if (!code) code = bk_geometry_area(left, counts, &area);
  printf("%g square units of wall\n", area);
  bk_array_free(wall), bk_array_free(window), bk_array_free(n), bk_array_free(left), bk_array_free(counts);
  return !code && area == 17 ? 0 : 1;
}
```

- Shapes: `bk_geometry_combine` (`BK_COMBINE_JOIN`, `_OVERLAP`, `_SUBTRACT`, `_DIFFER`), `bk_geometry_untangle` (`BK_OUTLINE_EVEN_ODD`, `_NON_ZERO`), `bk_geometry_grow` (`BK_CORNERS_ROUND`, `_SHARP`, `_CUT`),
  `bk_geometry_inside`, `bk_geometry_area` and `bk_geometry_triangulate_outlines`, for drawing them.
- Points: `bk_geometry_hull` and `bk_geometry_hull_3`, `bk_geometry_scatter`, `bk_geometry_voronoi`, and without a mistake by rounding `bk_geometry_turn`, `bk_geometry_side` and `bk_geometry_in_circle`.
- The nearest: `bk_neighbours_new` sorts points of any number of dimensions into a `BkNeighbours` for `bk_neighbours_nearest`, `_within` and `_pairs`; `bk_neighbours_free`.
- Triangles: a `BkTriangulation` by `bk_triangulation_new`, read by `bk_triangulation_arrays` and `_find`; `bk_triangulation_free`.
- Values at scattered places: a `BkScattered` by `bk_scattered_new`, for `bk_scattered_at` and `_grid`; `bk_scattered_free`. `bk_geometry_contours` finds the lines of one height of a table.
- `bk_geometry_live_handles` counts all three kinds.

**Signals.** A `BkFilter` lets some frequencies through and holds back others:

```c
#include <math.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkFilter *f = NULL;
  BkRunningFilter *live = NULL;
  /* what is slower than 10 Hz, of 250 numbers a second */
  int32_t code = bk_filter_new(BK_DESIGN_BUTTERWORTH, 4, 0, BK_BAND_LOW, 10, 0, 250, &f);
  if (!code) code = bk_running_filter_new(f, &live);
  double worst = 0;
  for (int i = 0; !code && i < 1000; i++) {
    double x = 3 + sin(i * 1.2566); /* 50 Hz, around 3 */
    if (i == 0) bk_running_filter_settle(live, x);
    code = bk_running_filter_push(live, &x, 1, &x);
    if (i > 100) worst = fmax(worst, fabs(x - 3));
  }
  printf("off by %.4f\n", worst);
  bk_running_filter_free(live);
  bk_filter_free(f);
  return !code && worst < 0.01 ? 0 : 1;
}
```

- Made by `bk_filter_new` (`BK_DESIGN_BUTTERWORTH`, `_CHEBYSHEV`, `_CHEBYSHEV_STOP`, with a `BK_BAND_LOW`, `_HIGH`, `_PASS` or `_STOP`), `bk_filter_weights`, `bk_filter_notch`, `bk_filter_ratio` and `bk_filter_from_sections`; used by
  `bk_filter_apply`, also both ways so that nothing is late; looked at by `bk_filter_response` and `bk_filter_parts`. Live, `bk_running_filter_new`, `_push`, `_settle` and `_free`.
- `bk_signal_power_spectrum` and `bk_signal_spectrogram`; `bk_signal_stft` and, back again, `bk_signal_istft`. They take a `BkPieces`, with a `BkTaper` for the ends of the pieces (`BK_TAPER_HANN` and others, whose numbers `bk_signal_taper` gives).
- `bk_signal_peaks` and `bk_signal_smooth`, which also gives slopes.
- A `BkKalman` follows something by noisy measurements: `bk_kalman_motion` or `bk_kalman_new`, `_start`, `_predict`, `_update` and `_state`, or `bk_kalman_follow` for all at once; `bk_kalman_clone` and `bk_kalman_free`.
- `bk_signal_live_handles` counts filters of all kinds.

**Charts.** A `BkChart` holds numbers and how they are to look:

```c
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  double runs[] = {1, 2, 3, 4}, speed[] = {3.1, 4.0, 3.6, 4.4}, error[] = {0.2, 0.3, 0.1, 0.2};
  BkChart *chart = NULL;
  if (bk_chart_new(&chart)) return 1;
  bk_chart_set_title(chart, "Speed by run", 12);
  bk_chart_set_label(chart, BK_CHART_AXIS_Y, "m/s", 3);
  BkChartSeries s;
  bk_chart_series_defaults(&s);
  s.kind = BK_CHART_LINE;
  s.x = runs, s.y = speed, s.n = 4;
  s.y_error = error;
  s.marker = BK_CHART_MARKER_CIRCLE;
  int32_t code = bk_chart_add(chart, &s); /* the numbers are copied */
  uint8_t *svg = NULL;
  size_t len = 0;
  if (!code) code = bk_chart_to_svg(chart, &svg, &len); /* bk_chart_save(chart, "speed.svg", 9) writes a file */
  if (!code) printf("%zu bytes of SVG\n", len);
  bk_buffer_free(svg, len);
  bk_chart_free(chart);
  return code ? 1 : 0;
}
```

- `bk_chart_add` takes a `BkChartSeries` (filled first by `bk_chart_series_defaults`) of a kind: `BK_CHART_LINE`, `_SCATTER`, `_BARS`, `_HISTOGRAM`
  (`n + 1` edges in `x`), `_HEAT_MAP` (`rows` by `cols` cells in `y`) or `_CONTOURS` (cells too, and `n` levels in `x`, or none). `bk_chart_clear` takes all of them out and `bk_chart_count` counts them.
- Axes: `bk_chart_set_label`, `bk_chart_set_scale` (`BK_CHART_SCALE_LOG`), `bk_chart_set_range` (NaN for an end that follows the numbers),
  `bk_chart_set_names` (names instead of numbers) and `bk_chart_set_grid`.
- Looks: `bk_chart_set_title`, `bk_chart_set_theme`, `bk_chart_set_background` (null for the theme's), `bk_chart_set_legend`, `bk_chart_set_sideways`,
  `bk_chart_set_middle` (two colours in heat maps), `bk_chart_set_fonts` (a `BkFontSet`, as it is then) and `bk_chart_set_size`, which `bk_chart_size` reads.
- Out: `bk_chart_save` (`.svg` or `.png`), `bk_chart_to_svg` and `bk_chart_to_png` (bytes for `bk_buffer_free`), `bk_chart_to_surface`, `bk_chart_draw` (into a
  rectangle of a surface) and `bk_gpu_chart_draw` (of a GPU canvas).
- `bk_chart_layout` says where the data lies at a size, `bk_chart_position` where a point is, and `bk_chart_numbers` what is at a pixel.
- In a UI: `bk_ui_add_chart`, `bk_ui_set_chart`, and `bk_ui_chart_at` for the numbers under the pointer (1, or 0 outside the data).
- `bk_chart_clone` makes a chart of its own; `bk_chart_free` frees one, and `bk_chart_live_handles` counts them.

**NumPy's files.** `bk_npy_read` (bytes) and `bk_npy_load` (a path) read an `.npy` file of any of the 13 types, in either
byte order and either order of axes; `bk_npy_write` gives the same bytes as NumPy 2 (free them with `bk_buffer_free`), and
`bk_npy_save` writes them to a path. Files with Python objects or records are `BK_ERR_UNSUPPORTED`: nothing in a file is
ever run. An `.npz` file, arrays by name in a zip archive, opens with `bk_npz_open` or `bk_npz_from_bytes` (`max_bytes`
limits what is unpacked) as a `BkNpz`: `bk_npz_count`, `bk_npz_name`, `bk_npz_read`, freed with `bk_npz_free` and counted
by `bk_npz_live_handles`. `bk_npz_write` and `bk_npz_save` make one, stored or compressed.

`tests/c/num_smoke.c` shows most of it.

## Compression and zip archives

The compress calls reach `brightkiln::compress`: DEFLATE in the raw, zlib and gzip wrappers, CRC-32 and Adler-32,
and zip archives, with the same bytes as the Rust calls. The [compression guide](compress.md) shows them from C,
Rust and Python side by side.

- Whole buffers (formats `BK_COMPRESS_RAW`, `_ZLIB`, `_GZIP`, and `_AUTO` for inflating; bytes freed with
  `bk_buffer_free`): `bk_deflate` (level 0 to 9), `bk_inflate` (a size limit, 0 for 1 GiB), `bk_crc32` (from 0),
  `bk_adler32` (from 1). `bk_deflate_ctl` and `bk_inflate_ctl` take a `BkControl` before the outputs (the same
  bytes; a cancel is `BK_ERR_CANCELLED`).
- Errors: codes `BK_ERR_DECODE` (malformed, a checksum, cut short), `BK_ERR_LIMIT`, `BK_ERR_UNSUPPORTED` (a zip
  method, encryption, a split archive), `BK_ERR_INVALID`, `BK_ERR_IO`, with `bk_last_error_message`;
  `bk_compress_error` gives the kind (`BK_COMPRESS_E_FORMAT`, `_CHECKSUM`, `_TRUNCATED`, `_LIMIT`, `_DICTIONARY`,
  `_INVALID`, `_IO`, `_UNSUPPORTED`, `_TEXT` for option text, placed by `bk_data_error_position`,
  `_CANCELLED` for a `_ctl` call cancelled through its control) and the byte.
- Reading an archive (limits as JSON text: `max_entries`, `max_entry_size`, `max_total`): `bk_zip_reader_from_bytes`
  (the bytes are copied), `bk_zip_reader_open` (a path; data read from the file when asked for), `_info`
  (`BkZipArchive`: count, ZIP64, bytes before the archive, comment), `_entry` (`BkZipEntry`: names decoded and
  raw, method `BK_ZIP_STORED` / `BK_ZIP_DEFLATED` or another, flags, versions, DOS time, extended timestamp, CRC,
  sizes, offset, attributes, raw extra fields, comment; pointers valid while the reader lives), `_find` (1 and the
  index, or 0), `_read` (checked data), `_raw` (as stored), `_free`, `_live_handles`; `bk_zip_reader_open_ctl` and
  `bk_zip_reader_read_ctl` take a `BkControl` (a cancelled read leaves the reader usable).
- Writing an archive in memory (entry options as JSON text: `method` `"stored"` or `"deflated"`, `level`, `zip64`
  `"auto"` or `"always"`, `time` `[y, m, d, h, min, s]`, `modified`, `attributes`, `comment`):
  `bk_zip_writer_new`, `_add`, `_add_dir`, `_add_raw` (an entry of a reader copied as stored, optionally renamed),
  `_set_comment`, `_finish` (the bytes) or `_save` (a file), `_free`, `_live_handles`; `bk_zip_writer_add_ctl` and
  `bk_zip_writer_save_ctl` take a `BkControl` last (a cancelled add adds nothing; a save cancelled before it starts
  leaves the writer as it was, one cancelled while the archive is ended writes nothing); `bk_zip_safe_path` makes an
  entry's name a relative path that stays inside the folder it is extracted to.

## Imaging

The imaging calls (`bk_img_*`) reach `brightkiln::imaging`: rasters in any pixel format, metadata, every codec and
probing, operations, pipelines and batch runs, with the same results byte for byte as the Rust calls. How the parts
fit together, with examples from C, Rust and Python side by side, is in the [imaging guide](imaging.md); this
section is what is particular to C, then the reference list.

**Handles and bytes.** Rasters, metadata, animations, controls, sources, histograms, pipelines, batches and reports
are handles (`BkImgRaster *`, ...): checked entries in a table, so a freed or made-up handle is `BK_ERR_INVALID`,
never a crash. Every call that makes one gives a new handle the caller frees with its `*_free` (null is fine);
calls never take over the handles they are given, so free those too (`bk_img_batch_add_input_raster` and the
sources keep their own copies). Copies are cheap: a raster's tiles are shared until one is written. Handles may be
used from any thread; each call takes the handle's lock only for a moment. Each kind has a `*_live_handles` count,
handy in tests for leaks. Bytes a call makes (`bk_img_encode`, `bk_img_pipeline_to_text`, ...) are freed with
`bk_buffer_free(data, len)`. Text a call gives into your buffer (`bk_img_format_name`, `bk_img_report_summary`,
error messages) is written up to `cap` bytes, not zero-terminated, with the full length in `*len`: call with `cap`
0 to learn it.

**Options are text.** Every options argument is JSON text (pointer and length; null or empty means the defaults)
in the schema of pipeline and batch documents: `{"jpeg": {"quality": 90}}` to encode, `{"limits": {"max_width":
4096}}` to open, `{"gaussian_blur": {"sigma_x": 2}}` as a step. `bk_img_options_default` gives an option kind's
defaults and `bk_img_options_normalize` a text's normal form; the Rust documentation of `brightkiln::imaging::batch`
lists every key. Threads are never in the text: they come from the control.

**Errors.** A call returns `BK_OK` (0) or a negative code: `BK_ERR_DECODE` (a malformed file), `BK_ERR_LIMIT`,
`BK_ERR_IO`, `BK_ERR_INVALID`, `BK_ERR_CANCELLED`. `bk_last_error_message` says why, and `bk_img_error` gives the
kind (`BK_IMG_E_*`) and, for a damaged file, the byte. An error in option text is `BK_ERR_INVALID` of kind
`BK_IMG_E_TEXT`, placed by `bk_data_error_position`, `_path` and `_text`. A decode's warnings are
`bk_img_warning_count` and `bk_img_warning`. The record is the thread's own and lasts until its next imaging call;
freeing a handle (any `*_free`, the data API's too) leaves it alone, so a free between a failing call and the
reading of its error (a garbage collector's, say) keeps the error.

**Controls.** A `BkControl` holds the threads to use (0, the default: one per core), a cancel flag and a batch
run's progress counts; it may be shared by any number of threads and calls, and any thread may set the flag
(`bk_control_cancel`) or read the counts (`bk_control_progress`) at any time. A call given a control whose
flag is set fails with `BK_ERR_CANCELLED` without starting, and the flag stays set until `bk_control_reset`.
Pass null for the defaults and no cancelling. Results never depend on the thread count. The same control serves the
`_ctl` calls of the other areas (see [Conventions](#conventions)): one control can cancel a whole job.

**Callbacks.** Two kinds of your code run inside the library:

- A custom step (`BkImgCustomStep`: `run`, `release`, `user`; `bk_img_pipeline_insert_custom`) is called with the
  image as a raster and metadata handle that live only during the call (do not free them, nor keep them), and
  gives its result as new handles in `*result` (a null raster or meta keeps the input's), which the library takes
  over. It returns `BK_OK` or a negative code; `bk_img_set_error`, called during `run` on its thread, gives the
  failure its kind and message. In a batch run, `run` is called on worker threads, several at once for different
  images, so it and `user` must be safe to use that way. `release` is called once, with `user`, when the last
  pipeline, batch or copy holding the step is freed. A pipeline with a custom step has no text form.
- `on_item` (`BkImgOnItem`, given to `bk_img_batch_run`) is called with each item's final result, in item order,
  on the thread that called `bk_img_batch_run`; a non-zero return cancels the run (through the control's flag,
  which then stays set). The `BkImgItem` and its text live only during the call.

Both may call any `bk_` function, including other imaging calls (the library holds no lock while they run).

**Reports.** `bk_img_batch_run` returns `BK_OK` whenever a report is made: the run's own problems are in it
(`BkImgTotals.has_error`, `bk_img_report_error`). The text pointers in `BkImgItem` and `BkImgOutput` read from a
report live as long as the report handle. A memory output's bytes are copied out with
`bk_img_report_item_output_bytes`, or moved out without a copy with `bk_img_report_take_output_bytes` (then freed
with `bk_buffer_free`).

A custom step in a batch run, with a progress line per item:

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

typedef struct {
    int calls; /* run may be called on several threads at once */
    int released;
} Counter;

/* inverts the image through bk_img_apply, and refuses images narrower than 8 pixels */
static int32_t invert(void *user, const BkImgRaster *raster, const BkImgMeta *meta, BkImgImage *result) {
    Counter *c = user;
    __atomic_fetch_add(&c->calls, 1, __ATOMIC_SEQ_CST);
    uint32_t w, h;
    BkImgPixelFormat f;
    if (bk_img_raster_info(raster, &w, &h, &f) != BK_OK) return BK_ERR_INVALID;
    if (w < 8) {
        const char *why = "too narrow to invert";
        bk_img_set_error(BK_IMG_E_INVALID, why, strlen(why));
        return BK_ERR_INVALID;
    }
    const char *step = "{\"invert\": {}}";
    return bk_img_apply(raster, meta, step, strlen(step), NULL, NULL, result);
}

static void release(void *user) {
    ((Counter *)user)->released++;
}

static int32_t on_item(void *user, const BkImgItem *item) {
    BkImgProgress p;
    bk_control_progress((const BkControl *)user, &p);
    printf("item %zu of %zu, %.*s: %s\n", item->index + 1, p.total, (int)item->name_len, item->name,
           item->status == BK_IMG_ITEM_DONE ? "done" : item->status == BK_IMG_ITEM_FAILED ? "failed" : "other");
    if (item->status == BK_IMG_ITEM_FAILED) printf("  %.*s\n", (int)item->error_len, item->error);
    return 0; /* non-zero would cancel the run */
}

int main(void) {
    const char *doc = "{\"format\": \"brightkiln_pipeline\", \"version\": 1, \"steps\": [{\"resize\": {\"long_edge\": 16}}]}";
    BkImgPipeline *p = NULL;
    if (bk_img_pipeline_from_text(doc, strlen(doc), NULL, 0, NULL, &p) != BK_OK) return 1;
    Counter counter = {0, 0};
    BkImgCustomStep step = {invert, release, &counter};
    if (bk_img_pipeline_insert_custom(p, 1, "invert_c", 8, &step) != BK_OK) return 1;

    BkImgBatch *b = NULL;
    if (bk_img_batch_new(p, &b) != BK_OK) return 1; /* "memory" output by default */
    bk_img_pipeline_free(p);                         /* the batch holds the step now */
    BkImgPixelFormat rgb = {BK_IMG_MODE_RGB, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    uint32_t widths[3] = {64, 160, 4};
    for (int i = 0; i < 3; i++) {
        BkImgRaster *r = NULL;
        char name[8];
        int n = snprintf(name, sizeof name, "p%d.png", i);
        if (bk_img_raster_new(widths[i], 32, &rgb, &r) != BK_OK) return 1;
        if (bk_img_batch_add_input_raster(b, name, (size_t)n, r, NULL) != BK_OK) return 1;
        bk_img_raster_free(r);
    }

    BkControl *ctl = NULL;
    bk_control_new(&ctl);
    bk_control_set_threads(ctl, 2);
    BkImgReport *rep = NULL;
    if (bk_img_batch_run(b, NULL, 0, ctl, on_item, ctl, &rep) != BK_OK) return 1;
    char summary[64];
    size_t len = 0;
    bk_img_report_summary(rep, (uint8_t *)summary, sizeof summary, &len);
    printf("%.*s\n", (int)len, summary); /* 3 items: 2 done, 1 failed */
    BkImgTotals t;
    bk_img_report_totals(rep, &t);
    uint8_t *png = NULL;
    size_t png_len = 0;
    if (bk_img_report_take_output_bytes(rep, 1, 0, &png, &png_len) != BK_OK) return 1;
    BkImgProbe probe;
    bk_img_probe(png, png_len, &probe);
    bk_buffer_free(png, png_len);
    int ok = t.done == 2 && t.failed == 1 && counter.calls == 3 && probe.width == 16 && probe.height == 3;

    bk_img_report_free(rep);
    bk_control_free(ctl);
    bk_img_batch_free(b);
    ok = ok && counter.released == 1;
    return ok ? 0 : 1;
}
```

The other C examples are in the [guide](imaging.md): the first example, rasters, options, controls, sources,
pipelines and batch runs.

The reference list (every `bk_img_` function, grouped):

- Option text: `bk_img_options_default` (`BK_IMG_OPTIONS_OPEN`, `_ENCODE`, `_CONVERT`), `bk_img_options_normalize`.
- Formats (`BK_IMG_FORMAT_*`, `BK_IMG_FORMAT_PSD` read only): `bk_img_format_detect`, `_from_extension`, `_name`, `_key` (the option text key),
  `_extension`, `_can_decode`, `_can_encode`, `_can_animate`.
- Controls (threads and a cancel flag shared between threads): `bk_control_new`, `_free`, `_live_handles`,
  `_set_threads`, `_threads`, `_cancel`, `_reset`, `_cancelled`.
- Rasters (`BkImgPixelFormat`: a `BK_IMG_MODE_*`, `BK_IMG_DEPTH_*` and `BK_IMG_SPACE_*`; `BkImgRect`):
  `bk_img_raster_new`, `_from_bytes`, `_clone`, `_free`, `_live_handles`, `_info`, `_byte_size`, `_read`,
  `_write`, `_get_pixel`, `_set_pixel`, `_fill`, `_palette`, `_set_palette`, `_convert`, `_equal`,
  `_from_surface`, `_to_surface`.
- Metadata (`BkImgMetaFields`, `BkImgTimestamp`, `BK_IMG_INTENT_*`, `BK_IMG_DENSITY_*`, `BK_IMG_BACKGROUND_*`):
  `bk_img_meta_new`, `_clone`, `_free`, `_live_handles`, `_equal`, `_fields`, `_set_fields`, `_icc`, `_set_icc`,
  `_exif`, `_set_exif`.
- Files (`BkImgDecoded`, `BkImgProbe`): `bk_img_decode`, `bk_img_open`, `bk_img_encode` (free the bytes with
  `bk_buffer_free`), `bk_img_save`, `bk_img_probe`.
- Animations (`BkImgAnimInfo`, `BkImgFrame`, `BK_IMG_DISPOSE_*`, `BK_IMG_BLEND_*`, `BkImgDecodedAnim`;
  canvas options are `BK_IMG_OPTIONS_COMPOSE`): `bk_img_anim_new`, `_from_raster`, `_from_canvases`, `_clone`,
  `_free`, `_live_handles`, `_equal`, `_info`, `_set_info`, `_frame`, `_set_frame`, `_insert_frame`,
  `_remove_frame`, `_still`, `_set_still`, `_meta`, `_set_meta`, `_validate`, `_compose`, `_canvases`;
  `bk_img_decode_animated`, `bk_img_open_animated`, `bk_img_encode_animated`, `bk_img_save_animated`.
- TIFF pages (`BkImgTiffPage`, `BkImgPage`; decode page `i` with `{"page": i}`): `bk_img_tiff_pages`,
  `bk_img_tiff_encode_pages`.
- Metadata entries: text (`BkImgText`, `BK_IMG_TEXT_LATIN1` / `_UTF8`, parts `BK_IMG_TEXT_KEY` ...)
  `bk_img_meta_text_count`, `_text`, `_text_info`, `_insert_text`, `_remove_text`, `_find_text`; raw PNG chunks
  (`BK_IMG_CHUNK_*`) `bk_img_meta_chunk_count`, `_chunk`, `_insert_chunk`, `_remove_chunk`; raw JPEG segments
  `bk_img_meta_segment_count`, `_segment`, `_insert_segment`, `_remove_segment`.
- Operations: one step as text (`{"gaussian_blur": {"sigma_x": 2}}`, a pipeline document's step) through
  `bk_img_apply` (results in `BkImgImage`: a new raster and metadata), with the step's pictures and data by name from a
  sources handle (`bk_img_sources_new`, `_free`, `_live_handles`, `_add_image`, `_add_bytes`, `_count`, `_clear`;
  never from files); `bk_img_step_count`, `bk_img_step_name`, `bk_img_step_normalize`; `bk_img_orient` (EXIF 1 to
  8), `bk_img_auto_orient`. A control's cancel flag stops a step, and `bk_img_raster_convert`, while it runs.
- Two images and data out (option kinds `BK_IMG_OPTIONS_BLEND`, `_COMPOSITE`, `_HISTOGRAM`, `_EDGES`,
  `_AUTO_LEVELS`, `_QUANTIZE`): `bk_img_blend`, `bk_img_composite` (a mask by name from a sources handle);
  histograms (`BkImgHistogramInfo`, `BkImgChannelCounts`, `BK_IMG_HIST_LUMA`) `bk_img_histogram`,
  `bk_img_histogram_free`, `_live_handles`, `_info`, `_bins`, `_channel`; `bk_img_auto_levels_settings` and `bk_img_auto_contrast_settings`
  (levels step text for `bk_img_apply`, freed with `bk_buffer_free`); `bk_img_edges` (magnitude and direction);
  palettes into 1 024 bytes: `bk_img_quantize` (one palette for several rasters), `bk_img_uniform_palette`,
  `bk_img_grey_palette`.
- Pipelines (apply options as text: `limits`, `compose`): `bk_img_pipeline_new`, `_from_text`, `_load`,
  `_to_text`, `_save`, `_clone`, `_free`, `_live_handles`, `_step_count`, `_step_name`, `_step_text`,
  `_insert_step`, `_remove_step`, `_apply`, `_apply_animated`, `_insert_custom` (code of your own:
  `BkImgCustomStep` with `run`, `release` and `user`; its errors through `bk_img_set_error`).
- Batch runs (`BkImgOnItem`, called in item order on the calling thread; run options as text: `in_flight`,
  `max_in_flight_bytes`, `stop_on_error`, `dry_run`; the control's threads, cancel flag and progress, read with
  `bk_control_progress` and `BkImgProgress`): `bk_img_batch_new`, `_from_text`, `_load`, `_to_text`, `_save`,
  `_clone`, `_free`, `_live_handles`, `_pipeline`, `_set_pipeline`, `_input_count`, `_add_input` (a document
  input as text), `_add_input_bytes`, `_add_input_raster`, `_add_input_anim`, `_clear_inputs`, `_set_output`,
  `_run`, `bk_img_batch_set_settings` and `bk_img_batch_settings` (0.36: `output_format`, `existing`,
  `animation_in`, `animation_out` and `open` as one text object, as the batch document writes them).
- Reports (`BkImgTotals`, `BkImgItem` with `BK_IMG_ITEM_*` and `BK_IMG_SKIP_*`, `BkImgOutput`; a written
  `brightkiln_report` document): `bk_img_report_free`, `_live_handles`, `_totals`, `_error`, `_warning`,
  `_summary`, `_item_count`, `_item`, `_item_path`, `_item_warning`, `_item_output`, `_item_output_bytes`,
  `_take_output_bytes`, `_to_text`, `_save`.
- Layered documents (0.34; the [editor guide](editor.md) shows them from C, Rust and Python): a `BkImgDoc *` holds
  layers named by `uint64_t` ids (parent 0 is the document's own stack); depths `BK_IMG_DEPTH_U8` and `_U16`;
  `BkImgNewLayer` (where a new layer goes, and its name), `BkImgLayerInfo` (kinds `BK_IMG_LAYER_PIXELS`, `_GROUP`,
  `_ADJUSTMENT`; blend modes `BK_IMG_LAYER_BLEND_NORMAL` to `BK_IMG_LAYER_BLEND_LUMINOSITY`), `BkImgLayerMask`:
  `bk_img_doc_new`, `_clone`, `_free`, `_live_handles`, `_equal`, `_info`, `_set_depth`, `_meta`, `_set_meta`,
  `_layer_count`, `_layer_at`, `_layer_location`, `_ids`, `_add_pixels`, `_add_group`, `_add_adjustment` (a colour
  adjustment step as text), `_remove`, `_move`, `_duplicate`, `_layer_info`, `_layer_set_info`, `_layer_name`,
  `_layer_set_name`, `_layer_pixels`, `_layer_set_pixels`, `_layer_write`, `_layer_step` (text),
  `_layer_set_step`, `_layer_mask`, `_layer_set_mask`, `_layer_remove_mask`, `_layer_write_mask`,
  `_render`, `_flatten`, `_stamp`, `_changed_since`; a renderer keeping the canvas tiles it drew:
  `bk_img_renderer_new`, `_free`, `_live_handles`, `_render`, `_clear`, `_stats`. A step's text is freed with
  `bk_buffer_free`.
- A document's history (0.34; off until turned on, then every change above is a command in a step that can be
  undone and redone; `BkImgHistoryLimits`, `BkImgHistoryInfo`): `bk_img_doc_history_on`, `_history_off`,
  `_history_info`, `_history_step` (a step's name and bytes), `_history_clear`, `bk_img_doc_undo`, `_redo` (1
  when done, 0 when there was nothing), `bk_img_doc_step_begin` (a name and an optional merge key),
  `_step_end`, `_step_cancel`.
- Session scripts (0.34; a `BkImgScript *`, a document's changes recorded and played back; text as
  `brightkiln_session` JSON, errors with their position through `bk_data_error_position`):
  `bk_img_doc_record_start`, `bk_img_doc_recording`, `bk_img_doc_record_take`, `bk_img_script_from_text`,
  `_load`, `_to_text`, `_save` (pictures inline, or as files beside it), `_play` (the control's cancel flag
  between entries), `_info` (canvas and entries), `_new_document`, `_free`, `_live_handles`; the text of
  `bk_img_script_to_text` is freed with `bk_buffer_free`. Recording with a hash of the document's tiles after
  each step, checked when playing (0.34): `bk_img_doc_record_start_hashed`, `bk_img_script_has_hashes`,
  `bk_img_script_drop_hashes`.
- Selections (0.34; a grey mask at the document's depth, a step of the history each; combines
  `BK_IMG_SELECT_REPLACE`, `_ADD`, `_SUBTRACT`, `_INTERSECT`; the wand's and colour range's settings as JSON text):
  `bk_img_doc_selection` (a null raster when nothing is selected), `bk_img_doc_selection_stamp`,
  `bk_img_doc_set_selection`, `bk_img_doc_select_rect`, `_ellipse`, `_polygon`, `_lasso` (points as `x, y` float
  pairs), `_wand`, `_color_range`, `_from_layer` (`BK_IMG_SELECT_FROM_ALPHA` or `_MASK`), `_all`, `_none`,
  `_invert`, `_grow`, `_shrink`, `_feather`, `_border`, `bk_img_doc_selection_to_mask`, `_to_alpha`, and
  `bk_img_doc_set_threads` (the tools' threads; results never depend on it).
- Painting (0.34; inside the selection, on pixel layers and masks, a step of the history each; a stroke's
  settings as JSON text, its points as `x, y, pressure` float triples, an image tip as an optional raster):
  `bk_img_doc_stroke` (brush, eraser or clone stamp, whole), a live stroke: `bk_img_doc_stroke_begin`,
  `_stroke_add`, `_stroke_end`, `_stroke_cancel`, `_stroke_active`; and `bk_img_doc_pick` (a pixel or a square's
  mean, from a layer or the merged image). Fills, gradients and shapes (0.34; settings as JSON text):
  `bk_img_doc_fill` (from a pixel, by tolerance), `bk_img_doc_gradient` (linear or radial, stops, spread) and
  `bk_img_doc_shape` (a rectangle, an ellipse, a polygon or a line, filled and stroked with joins and caps; a
  polygon's or line's points as `x, y` float pairs).
- Geometry (0.34; the canvas with every layer, mask and the selection, a step of the history each; settings
  as JSON text): `bk_img_doc_selection_bounds`, `bk_img_doc_crop`, `_crop_to_selection` (pixels outside the new
  canvas kept or dropped), `bk_img_doc_canvas_size` (`anchor`, `delete`), `bk_img_doc_image_size` (`sampler`),
  `bk_img_doc_orient` (EXIF orientation 1 to 8, exact) and `bk_img_doc_rotate` (any angle, the canvas growing
  to fit).
- Layer transforms (0.34; a step of the history each; settings as JSON text: `sampler`, and `parts` (`both`,
  `content`, `mask`)). Projective maps are nine doubles, row by row (`x' = (a·x + b·y + c) / w`,
  `y' = (d·x + e·y + f) / w`, `w = g·x + h·y + i`): `bk_img_projective_from_affine` (six doubles), `bk_img_projective_quad` (a
  rectangle onto four corners), `bk_img_projective_then`, `bk_img_projective_inverse`, `bk_img_projective_apply`;
  images go through one with the `project` step of `bk_img_apply`. `bk_img_doc_content_bounds` (the box of what a
  layer shows, which flips and turns pivot on), `bk_img_doc_translate` (whole pixels), `bk_img_doc_transform`
  (resampled), `bk_img_doc_orient_layer` (EXIF orientation 1 to 8, exact), `bk_img_doc_move_selected` and
  `bk_img_doc_transform_selected` (the selection's contents, the selection with them), `bk_img_doc_select_translate`
  and `bk_img_doc_select_transform` (the selection itself).
- Text layers (0.34, rich text since 0.35; a step of the history each; text and settings as JSON text: `text`,
  `style` (the root style as CSS declarations), `spans` (`[{"start", "end", "style"}]`, byte ranges that nest),
  `frame` (`"point"` or `{"area": {"width", "height"}}`), 0.34's `size`, `color` and `line_spacing` (for the root
  style), `align` (`left`, `centre`, `right`, `justify`), `placement` (six doubles `a, b, c, d, e, f`:
  `x' = a·x + b·y + c`, `y' = d·x + e·y + f`, text space to canvas) and `antialias`; a font as `BkImgTextFont`, a TrueType or
  OpenType file's bytes and face, null for the built-in bk_sans; bytes out freed with `bk_buffer_free`):
  `bk_img_doc_add_text`, `bk_img_doc_set_text` (the keys given change), `bk_img_doc_set_text_font`,
  `bk_img_doc_text` (text and settings), `bk_img_doc_text_font` (the file's bytes, face and whether it is built in),
  `bk_img_doc_text_layout` (lines, their boxes, baselines and carets at grapheme boundaries in text space) and
  `bk_img_doc_rasterize` (a pixel layer of the pixels it draws). More fonts for a layer's styles (0.35):
  `bk_img_doc_add_text_font` (a font under a family name its styles' `font-family` can name),
  `bk_img_doc_text_font_count` and `bk_img_doc_text_font_at` (each one's family, a copy of its bytes, its face and
  whether bk_sans stands in, as `BkImgTextFontInfo`). `bk_img_doc_text_layout_handle` gives the layer laid out as a
  `BkLayout` (above, "Laid-out text") with `BkImgTextLayoutInfo`: the layout's origin in text space, the lines shown
  and the placement, to hit test a click on the canvas. A text layer's `BkImgLayerInfo.kind` is
  `BK_IMG_LAYER_TEXT`, with the place and size of the pixels it draws, and `bk_img_doc_layer_pixels` gives a copy
  of them.
- Merges and groups (0.34; a step of the history each; ids as `n` `uint64_t`s, names as UTF-8 with their
  length, the new layer's id to `*made` when it is not null): `bk_img_doc_merge` (what the layers draw by themselves
  over transparency, trimmed, as one pixel layer at the topmost's place: "merge layers"), `bk_img_doc_merge_down`
  (with the layer below, named after it), `bk_img_doc_merge_visible` (the visible layers of the document's own
  stack), `bk_img_doc_flatten_layers` (hidden layers removed, the rest merged into "Background": "flatten"),
  `bk_img_doc_group_layers` (a new group passing through at the topmost's place) and `bk_img_doc_ungroup`.
  `bk_img_doc_state` (0.34) gives a number that changes with every change (undo and redo too) and comes back with
  the document: keep the one saved at to know whether there are unsaved changes.
- Filters and previews (0.34; a filter is a step of the history; steps as a `BkImgPipeline`): `bk_img_doc_filter`
  (0.33's steps on a layer's pixels, or its mask with `mask` not 0, inside the selection; the steps run on the
  layer's whole image and the result is mixed by the selection; steps that change the size or format or read
  pictures refused), `bk_img_doc_preview` (computed on a thread of its own, only the canvas tiles meeting an optional
  region; a newer preview of the document cancels the older; a `BkImgPreview` handle), `bk_img_preview_progress`
  (canvas tiles done of the tiles to do), `bk_img_preview_state` (`BK_IMG_PREVIEW_RUNNING`, `_DONE`, `_FAILED`,
  `_CANCELLED`), `bk_img_preview_cancel`, `bk_img_preview_wait` (a timeout in milliseconds, negative for none),
  `bk_img_preview_is_current` (whether the layer's pixels or mask, the selection and the canvas are still those it
  started from), `bk_img_preview_render` (a rectangle of the document showing the preview),
  `bk_img_doc_apply_preview` (the preview as the filter's step, computing only the tiles it lacks; refused for a
  changed document), `bk_img_preview_free` (cancels and waits for its thread) and `bk_img_preview_live_handles`.
- Canvas views (0.34; a `BkImgView *` showing a document zoomed and panned on a screen of physical pixels at a
  device scale; it holds no document: the calls that take one copy it as it is, so the handle may change or be
  freed while the view draws; settings as JSON text, bytes out freed with `bk_buffer_free`; an anchor is
  two doubles in logical pixels, null for the view's centre): `bk_img_view_new`, `_free` (stops the drawing and
  waits for its thread), `_live_handles`, `_live_threads` (views' drawing threads running, for leak checks),
  `_size`, `_set_size`, `_set_threads`, `_zoom`, `_set_zoom`, `_zoom_step`, `_actual_size`, `_actual_pixels`,
  `_zoom_steps`, `_fit`, `_fit_rect`, `_fit_selection`, `_origin`, `_set_origin`, `_pan_by`, `_to_canvas`,
  `_to_screen`, `_to_canvas_px`, `_to_screen_px`, `_pixel_at`, `_settings`, `_set_settings`, `_ants_phase`,
  `_set_ants_phase`, `_cache`, `_set_cache`, `_update` (starts drawing on a thread of its own and returns at once),
  `_state` (`BK_IMG_VIEW_CURRENT`, `_WORKING`, `_FAILED`), `_progress` (chunks drawn of the chunks to draw),
  `_wait` (a timeout in milliseconds, negative for none; the view is not held meanwhile, so a cancel from another
  thread works), `_cancel`, `_error` (the failed drawing's error as the call's own), `_render` (the exact view as an
  RGBA8 raster; cancelled when another call cancelled or replaced the drawing meanwhile), `_pixels` (what is in
  now), `_draw` (into a `BkSurface`), `_show` (into a registered UI image) and, with the `gpu` feature,
  `_draw_gpu` (onto a `BkGpuCanvas`). Turned views and overlays (0.34): `bk_img_view_rotation`,
  `_set_rotation` (degrees clockwise, about the view's centre), `_flipped`, `_set_flip` (mirrored left to right),
  `_overlay` and `_set_overlay` (the shapes drawn over the canvas as a JSON array: `{"path": {"points", "closed",
  "line"}}`, `{"ellipse": {"rect", "line"}}`, `{"handle": {"at", "kind", "hot"}}`, `{"shade": {"points"}}` in canvas
  coordinates, a line `"ants"`, `"contrast"` or `{"solid": [r, g, b, a]}`).
- Guides and rulers (0.34): `bk_img_doc_guides` and `bk_img_doc_set_guides` (the document's guides as JSON
  text, `[{"vertical": x}, {"horizontal": y}]`; a step named `"guides"` when the history is on; crops, canvas and
  image sizes and quarter turns move them; the views draw them), `bk_img_view_ruler_marks` (a ruler's marks for the
  view and a document's density into `BkImgRulerMark`s: `at`, `value`, `major`, a NUL-terminated `label`; units
  `BK_IMG_RULER_PIXELS`, `BK_IMG_RULER_INCHES`, `BK_IMG_RULER_CENTIMETERS`, `BK_IMG_RULER_MILLIMETERS`).
- The tool controller (0.34; a `BkImgTools *` turning pointer, pen, wheel and key events in a view's logical
  pixels into commands on a document's history, which must be on, and changes of the view; it holds neither, so the
  calls that need them take the document and view handles; `BK_IMG_TOOL_*` names the tools in Rust's `Tool::ALL`
  order): `bk_img_tools_new`, `_free`, `_live_handles`, `_set_platform` (`BK_UI_PLATFORM_*`), `_event` (a
  `BkImgToolInput`: `kind` `BK_IMG_INPUT_DOWN`, `_MOVE`, `_UP`, `_WHEEL`, `_KEY`, `_MODS`, `_LEAVE`, `_FOCUS_LOST`,
  `_DEACTIVATED` or `_MODAL_OPENED`, `device` `BK_IMG_DEVICE_MOUSE`, `_PEN`, `_ERASER` or `_TOUCH`, `button`
  `BK_IMG_BUTTON_PRIMARY`, `_SECONDARY` or `_MIDDLE`, `mods` as `BK_MOD_*` bits, `BkImgToolSample`s for downs,
  moves and ups, a key's time), `_poll` (a `BkImgToolEvent`: `kind` `BK_IMG_TOOL_EVENT_STATUS`, `_STEP_MADE`,
  `_TOOL_CHANGED`, `_CURSOR_CHANGED`, `_LAYER_CHOSEN`, `_GUIDES_CHANGED`, `_VIEW_CHANGED`, `_OPTIONS_CHANGED`,
  `_REFUSED`, `_COLOR_PICKED`, `_COLORS_CHANGED`, `_TEXT_WANTED` or `_SAMPLED`; its text lives until the next
  poll), `_tool`
  (chosen and in use), `_set_tool` (finishing a gesture first), `_finish`, `_cancel`, `_busy`, `_run_command` (by
  name; 1 or 0 in `ran`), `_install` (the commands and default shortcuts on a `BkUi`, in a widget's scope or
  global), `_options` and `_set_options` (the `brightkiln tools 1` text), `_apply_preset`, `_layer`, `_set_layer`,
  `_mask`, `_set_mask`, `_colors`, `_set_colors` (straight RGBA floats), `_set_text` (answers a text wanted),
  `_set_rich_text` and `_wanted_rich_text` (0.36: styled text as a `BkRichText`, and the text wanted to start from:
  the layer's, or for a new one no text under the options' root style; null when none is wanted), `_cursor`
  (`BK_IMG_TOOL_CURSOR_*` and the nearest `BK_CURSOR_*`), `_update_view` (draws what the view should show: a free
  transform's preview while one is open), `_last_stroke` (`x, y, pressure` floats), `_gradient_ends`, `_transform_quad`
  and `_crop_box` (1 when there is one). For an app's rulers and options bar (0.34): `bk_img_tools_guide_from_ruler` (a
  new guide dragged out of a ruler; its moves and release come as events), `_transform_numbers` and
  `_set_transform_numbers` (a `BkImgTransformNumbers`: an open free transform's box as its centre, width, height, angle
  and whether it is a rectangle), `_set_crop_box` (five doubles, as `_crop_box` gives them; the crop tool in use or a
  box open), `_sample_once` (the next press samples a colour for the app, a `BK_IMG_TOOL_EVENT_SAMPLED`) and
  `_sampling`. Snapping and a crop box's ratio are options (`general.snap`, `general.snap_to_guides`,
  `general.snap_to_canvas`, `general.snap_distance`, `crop.ratio`).
- Render caches (0.34; a `BkImgCache *` naming a cache of drawn tiles that documents, renderers and views
  share; `BkImgCacheStats`; `BK_IMG_CACHE_DEFAULT_BUDGET`, 512 MiB): `bk_img_cache_new`, `_free` (the cache lives
  on while anything draws through it), `_live_handles`, `_stats`, `_budget`, `_set_budget`, `_clear`, `_same`;
  `bk_img_doc_cache` (the cache the document's tools read the merged image through), `bk_img_doc_set_cache`,
  `bk_img_doc_level_count`, `bk_img_doc_level_size` (the tile pyramid's levels), `bk_img_renderer_new_cached`
  and `bk_img_renderer_render_level` (a rectangle of a level of the pyramid).
- A document's files (0.34; options as JSON text, threads and the cancel flag from the control; bytes freed with
  `bk_buffer_free`; `BkImgLoaded` with `BK_IMG_DOC_BKIMAGE`, `BK_IMG_DOC_OPENRASTER`, `BK_IMG_DOC_PSD` or
  `BK_IMG_DOC_IMAGE` and the image's `BK_IMG_FORMAT_*`; warnings through `bk_img_warning`): `bk_img_doc_load`,
  `_open`, `_from_image`,
  `_to_bkimage`, `_save`, `_to_ora`, `_save_ora` (OpenRaster, what it cannot hold baked into pixels with a
  warning each), `_to_psd`, `_save_psd` (PSD, options as `PsdOptions` text: `compression`, `grey`; what it cannot
  hold baked or left out with a warning each), `_save_as` (0.36.1: in a format given as `SaveFormat` text, as the save
  dialog gives it, or, given none, the one of the path's extension), `_read_preview` (a null raster when the file has none), `_export`, `_export_to`,
  `_export_layers`, `_export_layers_to`, `bk_img_doc_export_layers_to_files` (0.36: the files written, with
  their paths and no bytes); the files of `bk_img_doc_export_layers` (`BkImgLayerFile`: id, name, bytes, valid
  while the handle lives): `bk_img_layer_files_count`, `_get`, `_free`, `_live_handles`, `bk_img_layer_files_path`
  (the system's bytes; files from `_export_layers_to_files` only).
- Colour management (0.34; `BkImgProfile *` and `BkImgTransform *` handles, immutable once made; `BkImgCurve`
  with `BK_IMG_CURVE_IDENTITY`, `BK_IMG_CURVE_GAMMA`, `BK_IMG_CURVE_SAMPLED`, `BK_IMG_CURVE_PARAMETRIC`;
  `BkImgPrimaries`, `BkImgProfileInfo`, `BkImgIccHeader`): `bk_img_profile_parse`, `_builtin` (`"srgb"`,
  `"linear_srgb"`, `"display_p3"`), `_rgb`, `_grey`, `_from_meta` (1 with a profile, 0 when the metadata gives
  none), `_free`, `_icc`, `_name`, `_info`, `_curve` (a sampled curve's samples copied into a buffer of yours),
  `_equal`; `bk_img_icc_header` (any profile's header, kinds not applied included); `bk_img_transform_new`, `_free`,
  `_is_identity`, `_apply` (a new raster), `_apply_pixels` (packed pixels in place). Documents:
  `bk_img_doc_profile` (the working profile), `bk_img_doc_assign_profile` (null: none),
  `bk_img_doc_convert_profile`, `bk_img_doc_linear_light`, `bk_img_doc_set_linear_light` (history steps when the
  history is on). Views and pickers: `bk_img_view_set_display_profile` (null: none),
  `bk_img_view_display_profile`, `bk_img_view_display_color`, `bk_ui_set_color_picker_display` and
  `bk_ui_set_thumbnail_display` (a transform, null for none). The `convert_profile` step, `LoadOptions`' and `ExportOptions`' `profile` take a profile as text:
  a built-in name or `{"icc": "<base64>"}` (`bk_img_profile_icc` gives the bytes).
- The image browser (0.34; paths as bytes, UTF-8 or on Unix whatever bytes the system takes, given out up to
  `cap` with the full length in `*len`; answers from worker threads polled one at a time, a failed one's code in
  `*status` and its message from `*_error`; `BK_IMG_PRIORITY_VISIBLE`, `_SOON`, `_LATER`). Folders (`BkImgFolder *`,
  listed in order and read again by a thread of its own when the
  system says something changed there, and every `watch_ms` where it cannot be relied on, 0 for never; `BkImgEntry` with
  `BK_IMG_ENTRY_FILE`, `_FOLDER`, `_OTHER`; listing options as text: `filter` (`"openable"`, `"images"`,
  `"documents"`, `"all"` or extensions as `"png,jpg"`), `hidden`, `max_entries`, `sort` (`"name"`, `"size"`,
  `"date"`, `"kind"`, `"dimensions"`), `descending`, `folders_first`): `bk_img_folder_open`, `_free`, `_count`,
  `_entry`, `_index_of`, `_name`, `_path_of`, `_path`, `_sort` (key 0 to 4), `_set_dims`, `_poll` and `_refresh`
  (`BkImgFolderChanges`), `_changed_keys` (0 added, 1 removed, 2 changed), `_error`, `_truncated`. Details
  (`BkImgFileInfo` with `BK_IMG_FILE_BKIMAGE`, `_OPENRASTER`, `_PSD`, `_IMAGE` and the image's `BK_IMG_FORMAT_*`):
  `bk_img_file_info`; `bk_img_infos_new`, `_free`, `_request`, `_cancel`, `_poll`, `_error`, `_pending`, `_wait`.
  Thumbnails (new 8-bit sRGB RGBA rasters; `BkImgThumbInfo` with `BK_IMG_THUMB_MEMORY`, `_DISK`, `_EMBEDDED`,
  `_DECODED` and `BK_IMG_THUMB_CONVERTED`, `_ASSUMED`, `_UNSUPPORTED`; thumbnailer options as text: `threads`,
  `memory_bytes`, `disk` (a folder, `""` for none, left out for the system's usual place), `disk_bytes`,
  `disk_min_file`, `embedded`, `max_file_bytes`, `max_pixels`, `flatten_documents`): `bk_img_thumbnail`,
  `bk_img_folder_thumbnail`; `bk_img_thumbnailer_new`, `_free`, `_request` (a folder's with `folder` 1), `_cancel`,
  `_poll`, `_error`, `_wait`, `_usage`, `_forget`. A thumbnailer handle given to dialogs and panels is shared: each
  polls only the keys it asked for, and freeing the handle leaves theirs. The disk cache (`BkImgDiskCache *`, files
  named by the MD5 of the path, a 0 byte and the bucket, 128 to 1024): `bk_img_disk_cache_new`, `_free`,
  `_default_dir`, `_file_for`, `_get`, `_put`, `_remove` (null: all), `_usage`, `_prune` (`BkImgPruned`). Places
  and dates: `bk_img_places` (JSON text: `name`, `path`, `kind`), `bk_img_format_time`. The open and save dialogs
  (`BkImgFileDialog *` on a `BkUi`, every call taking that `BkUi`; options as `FileDialogOptions` text: `mode`,
  `title`, `browser` (as the panel's), `filters`, `formats`, `name`, `size`): `bk_img_file_dialog_new` (a
  thumbnailer to share and a display transform, either null), `_free`, `_open`, `_close`, `_is_open`, `_update`
  (each frame), `_busy`, `_handle` (each `BkUiEvent` the UI polls: 1 when the user is done), `bk_img_file_dialog_result`
  (`BK_IMG_DIALOG_OPENED`, `_SAVED`, `_CANCELLED` and the number of paths), `_result_path`, `_result_format` (the
  save format as text: `{"bkimage": {}}`, `{"image": {"format": {"png": {}}}}`, ..., which `bk_img_doc_save_as` takes),
  `bk_img_file_dialog_take_drag` and `_drag_path` (0.36: what the user has begun to drag out of the dialog, mostly
  nothing: ask after `_handle`, and give the paths to the window's drag call while the button is held), `_parts`
  (`BkImgFileDialogParts` holding `BkImgBrowserParts`), `_overlay` (0 the options, 1 the replace question, 2 the
  name dialog, 3 the completions), `_folder`, `_go`, `_refresh`, `_state` and `_set_state` (`BrowserState` text),
  `_user_places`, `_choice` and `_set_choice` (the format when saving, the filter when opening). The panel
  (`BkImgBrowser *` filling a widget; options as `BrowserOptions` text: `folder`, `view`, `sort`, `descending`,
  `folders_first`, `hidden`, `filter`, `multiple`, `places`, `system_places`, `utc_offset` (left out: the system's
  time zone), `thumbnail_size`,
  `watch_ms`): `bk_img_browser_new`, `_free`, `_update`, `_busy`, `_handle` (`BK_IMG_BROWSER_ACTIVATED`,
  `_SELECTED`, `_FOLDER_CHANGED`, `_DRAG_OUT` (0.36: files dragged out, their paths for the window's drag call) or 0), `_event_path`, `_parts`, `_folder`, `_go`, `_state`, `_set_state`,
  `_ask_name` (0 a new folder, 1 renaming), `_user_places`.

## Complete examples

These are compiled and run by the test suite on every change:

- `tests/c/abi_smoke.c`: surfaces, drawing, PNG encode/decode.
- `tests/c/gpu_smoke.c`: the GPU context, canvas and read-back.
- `tests/c/run_smoke.c`: callback main loops for both windows, including a resize while running.
- `tests/c/display_smoke.c`: the software window's size options: a surface that follows the window, switching
  modes, size limits, several windows at once with their own ids and events, and one run loop drawing several.
- `tests/c/gpu_display_smoke.c`: the GPU window's size, mode and vsync options: a canvas that follows the window,
  switching modes, size limits and vsync.
- `tests/c/audio_smoke.c`: synthesis checked against libm, a WAV file read by hand (and streamed: every sample
  checked), a stream voice against the same file loaded, a mixer with a bus and an effect, a soundboard, a silent
  output, and misuse (double frees, wrong-kind handles, one mixer from four threads).
- `tests/c/gamepad_smoke.c`: gamepads with virtual pads: events and polling agreeing, deadzones, raw controls, rumble,
  removal, slots, a full queue, misuse, and one handle from four threads.
- `tests/c/actions_smoke.c`: input actions: names and ids, bindings as text, edges and values from window events, raw
  input and virtual-pad events, save and load (a wrong text changing nothing), conflicts, listening, labels, and misuse.
- `tests/c/collide_smoke.c`: collision: every shape builder and check, contacts, raycasts and casts, a grid with
  queries, pairs, contacts and move-and-slide, lists longer than their arrays, and misuse.
- `tests/c/physics_smoke.c`: the physics world: every body kind and accessor, settings, stepping, contacts and events,
  sensors, layers, queries and move-and-slide on bodies, and misuse.
- `tests/c/camera_smoke.c`: the camera: viewport, centre, zoom and zoom about a point, bounds and pixel snap,
  conversions, placing sprites, following with a dead zone and speed, shake, and misuse.
- `tests/c/tiles_smoke.c`: tile layers: ids and frames, settings, cells, geometry, the text format with its errors,
  save and load, drawing through a camera on a surface and (with `-DBK_GPU`) a GPU canvas, and misuse.
- `tests/c/tilecollide_smoke.c`: tile colliders: every way of saying which cells are solid, the merge, edits and
  syncs into a grid and a world, ids kept by unchanged chunks, one target at a time, parallax cameras, and misuse.
- `tests/c/particles_smoke.c`: particles: the seeded generator, configs, emitters (bursts, rate, duration, position
  and angle, local space, replay from a saved generator state, dropping), particle sets with one-shots and views,
  tint and additive blending, drawing on a surface and (with `-DBK_GPU`) a GPU canvas, preset text, collision with a
  grid, a tile collider and a physics world, and misuse.
- `tests/c/ecs_smoke.c`: the ECS: components, a C system with commands and events, the hierarchy, transforms and world
  text.
- `tests/c/ecs_sync_smoke.c`: the ECS built-ins: typed components, every sync as a system in one schedule, sprite
  drawing compared with blitting by hand, and the inspector and outliner in a Ui.
- `tests/c/imaging_smoke.c`: imaging: a raster from pixels encoded to PNG, QOI and JPEG with the Rust encoders'
  bytes, decoded and probed back, read as linear floats and converted, metadata fields, option text and its errors,
  a damaged file, a control's threads and cancel flag, an animation built frame by frame, encoded as GIF and APNG
  with the Rust bytes, decoded and composed, and a text entry through PNG.
- `tests/c/compress_smoke.c`: compression and zip archives: DEFLATE in three wrappers and the checksums, an archive
  with a stored mimetype first, options, a directory and a comment, read back, a raw copy renamed, a damaged CRC
  with its kind, a safe path.
- `tests/c/num_smoke.c`: numerics: a few functions, arrays made, reduced, sliced, assigned to and wrapped, and `.npy` and
  `.npz` files written and read back.
- `tests/c/data_smoke.c`: data formats: parsing and navigating, building and writing, an error's position, a
  streaming reader fed a byte at a time, one document per CSV row, a streaming writer, and a component to data and
  back.
- `tests/c/ui_smoke.c`: the UI: every kind of widget, layout and rectangles, styles and themes, fonts and images, the
  controls, focus and keys, the pointer, actions navigation, events, the draw list, drawing on a surface, window events
  (with `-DBK_WINDOW`) and a GPU canvas (with `-DBK_GPU`), misuse, then splits, tabs, scrolling, docking and its
  layout text, a tree and a table from C callbacks (with the reentrancy guard), a text area with a C clipboard, an
  inspector over C callbacks, animations and theme transitions.

The Python package (`python/brightkiln/`) is itself a small, complete example of wrapping this interface with
`ctypes`.

## Not in the C API yet

Rust ECS component types (`bk_component!` and hand-written `Component` impls) and Rust systems are Rust-only: from C,
components are reached by id and field, and systems are `BkEcsSystem` callbacks.

The data mapping traits (`ToData` / `FromData`, `bk_data_struct!`, `bk_data_enum!`) and the owned `Value` tree are
Rust-only: from C, data is read and built through node ids. So is `Events` over a Rust reader: C feeds bytes to a
`BkDataReader`.

## The image editor app

The editor app itself runs from C ([the editor guide](editor.md#the-app) describes the app). `BkEditorOptions` (filled
by `bk_editor_options_defaults`) holds the settings folder (`settings`, `settings_len`; none: nothing is kept),
`threads`, the platform whose shortcuts it follows (`BK_EDITOR_PLATFORM_NATIVE`, `BK_EDITOR_PLATFORM_MAC`,
`BK_EDITOR_PLATFORM_OTHER`), and for scripts the window's `width`, `height` and `scale`, the output folder (`out`,
`out_len`) and the folder `open` paths are relative to (`base`, `base_len`). For the file dialogs (0.36): a folder
they keep to (`files_root`, `files_root_len`), the thumbnails' disk cache folder (`thumbnail_cache`,
`thumbnail_cache_len`), the UTC offset of their dates in seconds (`utc_offset`; `BK_UTC_LOCAL`, the default, is the system's time zone, and UTC
in a script) and the places they show (`places`,
`places_len`: the JSON `bk_img_places` gives; none: the system's). Its first field, `struct_size`, is the struct's
size as your header has it: `bk_editor_options_defaults` sets it, so always start from that call, and a later
version that adds fields still reads options made with this header.

- `bk_editor_run(opts, paths, lens, n)` opens the editor in a window (the `window` feature; `BK_ERR_UNSUPPORTED`
  without it) and runs it until it quits, then writes its settings; the `n` paths are opened at start. Call it on the
  main thread.
- `bk_editor_run_script(script, len, opts, report)` runs an app script (`brightkiln editor script 1`, then lines naming
  commands, keys, pointer events on named widgets or canvas points, typed text, dialog answers and screenshots; [the
  editor guide](editor.md#the-app-script) lists them) with no window. Screenshots, files answered to file dialogs and
  the settings folder go into `opts->out`. `BkEditorReport` gives the `lines` run, the `screenshots` written and whether
  it `quit`; an error names the line (`bk_last_error_message`).

```c
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkEditorOptions o;
    bk_editor_options_defaults(&o);
    o.platform = BK_EDITOR_PLATFORM_OTHER;
    o.width = 640;
    o.height = 400;
    o.out = "out";
    o.out_len = 3;
    const char *s = "brightkiln editor script 1\n"
                    "command file.new\n"
                    "answer 1\n"
                    "command layer.new\n"
                    "screenshot \"new.png\"\n";
    BkEditorReport r;
    if (bk_editor_run_script(s, strlen(s), &o, &r) != BK_OK) return 1;
    printf("%zu lines, %zu screenshots\n", r.lines, r.screenshots);
    return r.screenshots == 1 ? 0 : 1;
}
```

Closable tabs (0.34): `bk_ui_set_tab_closable(ui, page, 1)` shows a close mark on a page's header, a click on it
(or a middle click on the header) queuing `BK_UI_EVENT_CLOSE_REQUESTED`; `bk_ui_tab_closable` reads it.

# brightkiln tutorial (C)

This walks you from your first picture to a small game, then shows how to open windows (several of them,
fullscreen, sharp on high-DPI screens), how to draw on the GPU, how to animate, turn and scale sprites, and how to
read input through actions. The same tutorial exists for [Python](tutorial.md) and for [Rust](tutorial-rust.md), with
the same chapters. Chapters 13 to 22 are written for Python only so far; until they are here, the
[C guide](c-api.md) shows each area with examples.

Every example is a complete program: copy it into a file, build it and run it. They are all built and run by the test
suite (`python/tests/test_docs.py`), so they work as written.

## Before you start

1. Build the library: `cargo build --release` in the repository. For the GPU parts of the tutorial add
   `--features gpu`: `cargo build --release --features gpu`.
2. Build a program against it and run it, from the repository root:

   ```
   cc -DBK_WINDOW -DBK_GPU -Iinclude my_program.c -Ltarget/release -lbrightkiln -lm -o my_program
   LD_LIBRARY_PATH=target/release ./my_program      # DYLD_LIBRARY_PATH on macOS
   ```

   `BK_WINDOW` and `BK_GPU` show the header's window and GPU functions; leave out the one your library is built
   without.
3. The text examples use the built-in font, `bk_font_builtin`: bk_sans, which covers ASCII, Latin-1,
   Latin Extended-A, Greek, Cyrillic and common punctuation and symbols. For other characters or another look, read any
   TrueType or OpenType file into memory and give it to `bk_font_load`.

Pixels are numbered from the **top-left** corner: `x` grows to the right and `y` grows **downwards**.
A colour is one number, `0xRRGGBBAA`: red, green, blue and alpha as two hexadecimal digits each. Alpha `ff` is solid
and `00` is invisible.

Four habits cover nearly every call:

- A call that can fail returns `BK_OK` (0) or a negative `BK_ERR_*`, so `if (call(...))` reads "if it failed".
  `bk_last_error_message` then says why, in words.
- What a call makes comes back through its last argument, an `out_*` pointer, and is yours to free with the matching
  `_free` (or `_close` for a window).
- Text goes in as UTF-8 with its length in bytes. The examples write `S("text")` for the pair, with
  `#define S(t) (t), strlen(t)`.
- A wrong handle, null or already freed, is an error and never a crash. That is why the examples do not check every
  call: if a font could not be made, drawing with it draws nothing.

## 1. Your first picture

A `BkSurface` is a grid of pixels in memory. You draw on it with the `bk_draw_*` calls, and you can save it as a PNG.
No window is needed.

```c
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

/* Saves a surface as the picture file its name asks for (.png here). Returns 0 when it worked. */
static int save(const BkSurface *s, const char *path) {
  BkImgRaster *image = NULL;
  int failed = bk_img_raster_from_surface(s, &image) ||
               bk_img_save(path, strlen(path), image, NULL, NULL, 0, NULL);   /* no metadata, default options */
  bk_img_raster_free(image);
  if (failed) {
    uint8_t why[256];
    size_t n = bk_last_error_message(why, sizeof why);
    fprintf(stderr, "%s: %.*s\n", path, (int)(n < sizeof why ? n : sizeof why), (const char *)why);
  }
  return failed;
}

int main(void) {
  BkSurface *picture = NULL;
  if (bk_surface_new(320, 200, &picture)) return 1;         /* 320 pixels wide, 200 tall, fully transparent */
  bk_surface_fill(picture, 0x141828ff);                     /* a dark blue background */
  bk_draw_circle(picture, 160, 100, 50, 0xf0aa3cff);        /* centre (160, 100), radius 50 */
  bk_draw_rect(picture, 20, 20, 80, 40, 0xc83c3cff);        /* x, y, width, height */

  uint32_t pixel = 0;
  bk_surface_get_pixel(picture, 160, 100, &pixel);
  assert(pixel == 0xf0aa3cff);                              /* the pixel at the circle's centre */
  if (save(picture, "first.png")) return 1;
  printf("saved first.png, %u x %u\n", bk_surface_width(picture), bk_surface_height(picture));
  bk_surface_free(picture);
  return 0;
}
```

Open `first.png` to see the result. Drawing happens in the order you write it: later shapes cover earlier ones.

`save` goes through the imaging calls, which know every picture format; the examples below carry a shorter one. To get
the PNG in memory instead, `bk_surface_encode_png` gives its bytes, to free with `bk_buffer_free`.

## 2. Colours, alpha and shapes

Each shape has a filled call (`bk_draw_rect`, `bk_draw_circle`, `bk_draw_polygon`) and, where it makes sense, an
outline (`bk_draw_rect_outline`, `bk_draw_circle_outline`); `bk_draw_line` is one pixel wide and `bk_draw_line_thick`
as wide as you say. A colour with alpha below `ff` blends over what is already there.

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

static int save(const BkSurface *s, const char *path) {
  BkImgRaster *image = NULL;
  int failed = bk_img_raster_from_surface(s, &image) || bk_img_save(path, strlen(path), image, NULL, NULL, 0, NULL);
  bk_img_raster_free(image);
  return failed;
}

int main(void) {
  BkSurface *canvas = NULL;
  if (bk_surface_new(360, 240, &canvas)) return 1;
  bk_surface_fill(canvas, 0x10121cff);

  bk_draw_rect(canvas, 10, 10, 100, 60, 0xc83c3cff);               /* filled */
  bk_draw_rect_outline(canvas, 120, 10, 100, 60, 3, 0xf0c850ff);   /* outline, 3 pixels thick */
  bk_draw_circle(canvas, 60, 140, 40, 0x50c88cff);                 /* filled circle */
  bk_draw_circle_outline(canvas, 160, 140, 40, 0x78a0ffff);        /* a ring, one pixel thick */
  bk_draw_line(canvas, 10, 200, 350, 230, 0xffffffff);             /* one-pixel line */
  bk_draw_line_thick(canvas, 10, 230, 350, 200, 6.0f, 0xc878ffff); /* thick line */
  const int32_t star[] = {260, 20, 290, 90, 235, 50, 285, 50, 230, 90};
  bk_draw_polygon(canvas, star, 5, 0xffa028ff);                    /* five points: x, y, x, y, ... */

  bk_draw_circle(canvas, 100, 100, 50, 0xffffff5a);                /* translucent: alpha 0x5a, 90 of 255 */
  bk_draw_rect(canvas, -50, -50, 100, 100, 0xff0000ff);            /* partly off the canvas: clipped, no error */

  uint32_t green = 0, under = 0;
  bk_surface_get_pixel(canvas, 60, 160, &green);
  assert(green == 0x50c88cff);                                     /* inside the green circle */
  bk_surface_get_pixel(canvas, 100, 100, &under);                  /* under the translucent circle */
  assert((under & 0xff) == 255 && under >> 24 > 16);               /* background, lightened by the white */
  int failed = save(canvas, "shapes.png");
  bk_surface_free(canvas);
  return failed;
}
```

Nothing outside the surface is an error: shapes are simply clipped. A polygon fills with the *even-odd rule*,
so concave and self-crossing shapes (like the star's overlap) work. For a thicker ring draw a filled circle, then a
smaller one in the background's colour, or several outlines of growing radius.

## 3. Images

`bk_surface_load` makes a surface of a PNG's or JPEG's bytes, wherever they come from: a file you read, an array in
your program, the network. `bk_blit` copies one surface onto another, keeping transparent parts transparent.

```c
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

static int save(const BkSurface *s, const char *path) {
  BkImgRaster *image = NULL;
  int failed = bk_img_raster_from_surface(s, &image) || bk_img_save(path, strlen(path), image, NULL, NULL, 0, NULL);
  bk_img_raster_free(image);
  return failed;
}

static BkSurface *load(const char *path) {                  /* NULL if it cannot be read */
  static uint8_t bytes[1 << 20];                            /* room for a picture file of up to 1 MiB */
  FILE *f = fopen(path, "rb");
  if (!f) return NULL;
  size_t len = fread(bytes, 1, sizeof bytes, f);
  fclose(f);
  BkSurface *s = NULL;
  bk_surface_load(bytes, len, &s);                          /* leaves s alone if it fails */
  return s;
}

int main(void) {
  /* Build a small sprite and save it. */
  BkSurface *sprite = NULL;
  if (bk_surface_new(32, 32, &sprite)) return 1;
  bk_draw_circle(sprite, 16, 16, 14, 0xf0aa3cff);
  bk_draw_circle(sprite, 11, 12, 4, 0xffffffff);
  if (save(sprite, "sprite.png")) return 1;

  BkSurface *same = load("sprite.png");                     /* and read it back */
  if (!same) return 1;
  assert(!memcmp(bk_surface_pixels(same), bk_surface_pixels(sprite), 32 * 32 * 4));   /* PNG is lossless */

  BkSurface *scene = NULL;
  if (bk_surface_new(200, 120, &scene)) return 1;
  bk_surface_fill(scene, 0x10121cff);
  for (int x = 10; x < 170; x += 40) bk_blit(scene, sprite, x, 40);   /* the sprite's top-left goes at (x, 40) */
  bk_blit(scene, sprite, -16, -16);                         /* partly off the edge: clipped */

  const uint8_t *raw = bk_surface_pixels(scene);            /* width * height * 4 bytes of RGBA: the surface's own */
  BkSurface *backup = NULL;
  if (bk_surface_from_rgba(200, 120, raw, 200 * 120 * 4, &backup)) return 1;   /* an independent copy */
  bk_surface_fill(scene, 0x000000ff);
  assert(bk_surface_pixels(backup)[0] != 0);                /* the copy keeps its picture */

  bk_surface_free(backup);
  bk_surface_free(scene);
  bk_surface_free(same);
  bk_surface_free(sprite);
  return 0;
}
```

`bk_surface_pixels` is the quick way to read many pixels: the memory belongs to the surface, and the pointer is good
until the surface is resized or freed. Other formats, photos' metadata and every way of changing a picture are in the
[imaging guide](imaging.md).

## 4. Text

`bk_font_measure` says how large a text will be and `bk_font_draw` paints it onto a surface. Sizes are in pixels (1 to
512). A font keeps the glyphs it has drawn, so make it once and keep it.

```c
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

static int save(const BkSurface *s, const char *path) {
  BkImgRaster *image = NULL;
  int failed = bk_img_raster_from_surface(s, &image) || bk_img_save(path, strlen(path), image, NULL, NULL, 0, NULL);
  bk_img_raster_free(image);
  return failed;
}

int main(void) {
  BkFont *font = NULL;
  if (bk_font_builtin(&font)) return 1;

  int32_t width = 0, height = 0, w = 0, h = 0;
  bk_font_measure(font, S("Hello, brightkiln!"), 32.0f, &width, &height);        /* measure before drawing */
  BkSurface *card = NULL, *label = NULL;
  if (bk_surface_new((uint32_t)width + 40, (uint32_t)height + 80, &card)) return 1;
  bk_surface_fill(card, 0x10121cff);
  bk_font_draw(font, card, S("Hello, brightkiln!"), 20, 20, 32.0f, 0xffffffff);  /* top-left at (20, 20) */

  bk_font_measure(font, S("score: 42"), 20.0f, &w, &h);
  if (bk_surface_new((uint32_t)w, (uint32_t)h, &label)) return 1;      /* sized to fit, transparent round the letters */
  bk_font_draw(font, label, S("score: 42"), 0, 0, 20.0f, 0xf0aa3cff);
  bk_blit(card, label, 20, height + 30);
  bk_font_draw(font, card, S("two\nlines"), width - 20, height + 26, 16.0f, 0xffffffff);   /* "\n": a new line */

  int failed = save(card, "text.png");
  bk_surface_free(label);
  bk_surface_free(card);
  bk_font_free(font);
  return failed;
}
```

`BkFont` draws one font, in one size and colour, with no kerning: the quick way to put a score or a label on screen.
Characters the font does not have show the font's placeholder glyph.

For more, there is the text engine: rich text styled with CSS (several fonts, weights, colours and decorations in one
paragraph), fallback to other fonts for missing characters, kerning, wrapping at a width, alignment, and finding the
character under the mouse:

```c
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

static int save(const BkSurface *s, const char *path) {
  BkImgRaster *image = NULL;
  int failed = bk_img_raster_from_surface(s, &image) || bk_img_save(path, strlen(path), image, NULL, NULL, 0, NULL);
  bk_img_raster_free(image);
  return failed;
}

int main(void) {
  const char *text = "Score: 42. The kiln is hot, keep going!";
  BkFontSet *fonts = NULL;
  BkRichText *story = NULL;
  BkLayout *layout = NULL;
  if (bk_font_set_new(&fonts) || bk_rich_text_new(S(text), S("font-size: 18px; color: #f0aa3c"), &story)) return 1;
  bk_rich_text_push_span(story, 7, 9, S("font-weight: bold; text-decoration: underline"));     /* bytes 7 to 9: "42" */

  /* wrapped at 150 pixels, lines centred */
  if (bk_font_set_layout(fonts, story, S("{\"width\": 150, \"align\": \"center\"}"), &layout)) return 1;
  BkSurface *card = NULL;
  if (bk_surface_new(170, 80, &card)) return 1;
  bk_surface_fill(card, 0x10121cff);
  bk_layout_draw(layout, card, 10, 10);

  size_t lines = 0, offset = 0;
  bk_layout_lines(layout, NULL, 0, &lines);                             /* no array: just how many */
  bk_layout_offset_at(layout, 40.0f, 5.0f, &offset, NULL);              /* the character boundary nearest a point */
  printf("%zu lines; under (40, 5): \"%.5s\"\n", lines, text + offset);
  assert(lines > 1);

  int failed = save(card, "story.png");
  bk_surface_free(card);
  bk_layout_free(layout);
  bk_rich_text_free(story);
  bk_font_set_free(fonts);
  return failed;
}
```

Ranges and offsets count bytes of the UTF-8 text and always fall on character boundaries. The [text guide](text.md) has
the rest: font sets and matching, styles, hit testing and carets, Unicode's rules, and the UI's and the image editor's
text.

## 5. Opening a window

`bk_display_open` opens a window, and `bk_display_surface` gives the surface you draw on, which belongs to the window.
The classic game loop is: handle events, update, draw, `bk_display_flip` to show the frame, and wait for the next one.

```c window
#include <stdio.h>
#include <time.h>
#include "brightkiln.h"

static void wait_ms(long ms) {                              /* on Windows: Sleep(ms), from windows.h */
  struct timespec t = {ms / 1000, ms % 1000 * 1000000};
  nanosleep(&t, NULL);
}

int main(void) {
  BkDisplay *window = NULL;
  if (bk_display_open(640, 360, "My first window", &window)) {
    fprintf(stderr, "could not open a window\n");
    return 1;
  }
  BkSurface *screen = NULL;
  bk_display_surface(window, &screen);                      /* the window's own: never free it */

  int x = 0, running = 1;
  while (running) {
    BkInputEvent e;
    while (bk_display_poll(window, &e) == 1) {              /* always drain them, or the window stops responding */
      if (e.kind == BK_EV_QUIT) running = 0;                /* the window's close button */
    }

    x = (x + 4) % 640;
    bk_surface_fill(screen, 0x10121cff);
    bk_draw_circle(screen, x, 180, 30, 0xf0aa3cff);
    bk_display_flip(window);                                /* show what we drew */
    wait_ms(16);                                            /* so we run at about 60 frames per second */
  }
  bk_display_close(window);
  return 0;
}
```

Open windows on the **main thread**. You can have more than one: see [More than one window](#more-than-one-window)
below. If a window cannot be opened (for example on a machine with no display) `bk_display_open` returns
`BK_ERR_DISPLAY`.

A `BkInputEvent` has the same fields whatever happened, and its `kind` (a `BK_EV_*` number) says which of them mean
something: the example of chapter 6 uses the common ones, and the struct's comment in the header lists them all.

### Windows that follow their size

A window's surface keeps the size you opened it at and is scaled to fill the window, so a game drawn for 640 x 360
looks the same however the window is resized. For tools and UIs that should use the space instead, open the window with
`BkWindowOptions` whose `surface` is `BK_SURFACE_FOLLOW`: the surface then takes the window's size, and a
`BK_EV_RESIZED` event tells you when it changed. On a high-DPI screen (a Retina display, say) the surface has one pixel
per screen pixel, so it is sharp; scale what you draw by the window's scale factor, which is 2.0 there.

```c window
#include <stdio.h>
#include <string.h>
#include <time.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

static void wait_ms(long ms) {
  struct timespec t = {ms / 1000, ms % 1000 * 1000000};
  nanosleep(&t, NULL);
}

int main(void) {
  BkWindowOptions options = bk_window_options(640, 360);    /* the defaults for a window of this size */
  options.surface = BK_SURFACE_FOLLOW;
  options.min_width = 320;
  options.min_height = 180;
  BkDisplay *window = NULL;
  BkSurface *screen = NULL;
  if (bk_display_open_ex(&options, S("Resize me"), &window)) {
    fprintf(stderr, "could not open a window\n");
    return 1;
  }
  bk_display_surface(window, &screen);                      /* stays the same surface when the size changes */

  double scale = 1.0;
  bk_display_scale_factor(window, &scale);
  printf("scale %g, surface %u x %u\n", scale, bk_surface_width(screen), bk_surface_height(screen));
  int running = 1;
  while (running) {
    BkInputEvent e;
    while (bk_display_poll(window, &e) == 1) {
      if (e.kind == BK_EV_QUIT) running = 0;
      if (e.kind == BK_EV_RESIZED) {
        scale = e.fx;
        printf("the surface is now %d x %d\n", e.a, e.b);   /* it already has that size */
      }
    }
    int w = (int)bk_surface_width(screen), h = (int)bk_surface_height(screen);
    int panel = (int)(120 * scale);
    bk_surface_fill(screen, 0x10121cff);
    bk_draw_rect(screen, w - panel, 0, panel, h, 0x3c4050ff);   /* a side panel that stays on the right edge */
    bk_display_flip(window);
    wait_ms(16);
  }
  bk_display_close(window);
  return 0;
}
```

`bk_display_set_surface_mode` switches at any time, `bk_display_set_resizable`, `_set_min_size` and `_set_max_size`
change the window's limits, and `bk_display_window_size` gives its size in screen pixels. A GPU window takes the same
options (`bk_gpu_window_open_ex`), and its canvas follows the window the same way.

### Fullscreen and monitors

A window is `BK_WINDOW_WINDOWED`, `BK_WINDOW_BORDERLESS` (covering its monitor at the monitor's own video mode: quick
to switch and kind to other windows), `BK_WINDOW_MAXIMIZED`, or `BK_WINDOW_EXCLUSIVE` (the monitor switched to a video
mode you pick from `bk_display_video_modes`). Open it in a mode with the options' `window_mode`, or change it at any
time; the window answers with a `BK_EV_RESIZED` event, so a following surface takes the new size like after any resize.
On macOS borderless is instant, on the current desktop, with no animation (the title bar's fullscreen button still
gives the system's animated kind). F11 is the usual toggle:

```c window
#include <stdio.h>
#include <string.h>
#include <time.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

static void wait_ms(long ms) {
  struct timespec t = {ms / 1000, ms % 1000 * 1000000};
  nanosleep(&t, NULL);
}

int main(void) {
  BkWindowOptions options = bk_window_options(640, 360);
  options.surface = BK_SURFACE_FOLLOW;
  BkDisplay *window = NULL;
  BkSurface *screen = NULL;
  if (bk_display_open_ex(&options, S("Press F11"), &window)) {
    fprintf(stderr, "could not open a window\n");
    return 1;
  }
  bk_display_surface(window, &screen);

  int monitors = bk_display_monitor_count(window);
  for (int i = 0; i < monitors; i++) {
    BkMonitorInfo m;
    uint8_t name[64];
    size_t n = 0;
    if (bk_display_monitor_info(window, (uint32_t)i, &m)) continue;
    bk_display_monitor_name(window, (uint32_t)i, name, sizeof name, &n);
    if (n > sizeof name) n = sizeof name;                   /* the full length, which may be more than fits */
    printf("%d %.*s: %u x %u, %g Hz\n", i, (int)n, (const char *)name, m.width, m.height,
           m.refresh_millihertz / 1000.0);
  }
  uint32_t monitor = 0;
  BkVideoMode largest;
  size_t modes = 0;
  if (!bk_display_current_monitor(window, &monitor) &&
      !bk_display_video_modes(window, monitor, &largest, 1, &modes) && modes > 0)   /* largest first */
    printf("%zu modes, the largest %u x %u\n", modes, largest.width, largest.height);

  int running = 1;
  while (running) {
    BkInputEvent e;
    while (bk_display_poll(window, &e) == 1) {
      if (e.kind == BK_EV_QUIT) running = 0;
      if (e.kind == BK_EV_KEYDOWN && e.a == BK_K_F11) {
        int full = bk_display_window_mode(window) != BK_WINDOW_WINDOWED;
        bk_display_set_window_mode(window, full ? BK_WINDOW_WINDOWED : BK_WINDOW_BORDERLESS, -1, NULL);
      }                                                     /* -1: on the window's own monitor */
    }
    bk_surface_fill(screen, 0x10121cff);
    bk_display_flip(window);
    wait_ms(16);
  }
  bk_display_close(window);
  return 0;
}
```

For exclusive fullscreen pass one of the listed modes:
`bk_display_set_window_mode(window, BK_WINDOW_EXCLUSIVE, -1, &largest)`. Pressing F11 twice quickly is fine: a change
asked for while another is still under way (a fullscreen animation) waits for the window to settle, and the window ends
in the mode asked for last; `bk_display_window_mode_changing` is 1 until then.

A GPU window has the same calls, and also chooses how frames reach the screen: `BK_VSYNC_FIFO` (the default) waits for
the display's refresh, `BK_VSYNC_MAILBOX` waits too but always shows the newest frame, and `BK_VSYNC_IMMEDIATE` shows
frames at once (the least delay, but it can tear). Set it in the options' `vsync`, or switch at any time with
`bk_gpu_window_set_vsync`, which returns the mode it got: a system without the one you asked for gives `BK_VSYNC_FIFO`.

`python3 python/window_demo.py` shows all of this live: a panel that reflows as the window changes, with the mode,
sizes, scale, vsync and monitors, and the monitor's video modes to pick from.

### More than one window

A tool window or a second view is another `BkDisplay` (or `BkGpuWindow`). Each window has its own events, so poll each
one; the `window` field of an event is the `bk_display_window_id` of the window it came from, and polling any window
fetches everything that is waiting, so nothing is lost while you handle the others:

```c window
#include <stdio.h>
#include <time.h>
#include "brightkiln.h"

static void wait_ms(long ms) {
  struct timespec t = {ms / 1000, ms % 1000 * 1000000};
  nanosleep(&t, NULL);
}

int main(void) {
  BkDisplay *game = NULL, *palette = NULL;
  BkSurface *screen = NULL, *colours = NULL;
  if (bk_display_open(320, 180, "game", &game) || bk_display_open(160, 120, "palette", &palette)) {
    fprintf(stderr, "could not open the windows\n");
    return 1;
  }
  bk_display_surface(game, &screen);
  bk_display_surface(palette, &colours);

  uint32_t picked = 0xc85028ff;
  int running = 1;
  while (running) {
    BkInputEvent e;
    while (bk_display_poll(game, &e) == 1) {
      if (e.kind == BK_EV_QUIT) running = 0;                /* the game window's close button */
    }
    while (palette && bk_display_poll(palette, &e) == 1) {
      if (e.kind == BK_EV_MOUSEDOWN) bk_surface_get_pixel(colours, e.b, e.c, &picked);   /* b and c: where */
      if (e.kind == BK_EV_QUIT) {
        bk_display_close(palette);                          /* closes the palette only, and its surface with it */
        palette = NULL;
      }
    }
    bk_surface_fill(screen, picked);
    bk_display_flip(game);
    if (palette) {
      bk_surface_fill(colours, 0x5a5a6eff);
      bk_draw_rect(colours, 0, 60, 160, 60, 0x3c8c6eff);
      bk_display_flip(palette);
    }
    wait_ms(16);
  }
  bk_display_close(palette);                                /* NULL is fine */
  bk_display_close(game);
  return 0;
}
```

Two GPU windows share one GPU device, so an image uploaded for one draws in the other.

The callback loop, `bk_display_run` ([chapter 7](#7-the-callback-loop-run)), can drive all of them. Give each extra
window a frame callback with `bk_display_set_on_frame`: the loop calls it whenever a frame is due and shows the result,
and the window's events come to the loop's one event callback, tagged with their `window`. Windows opened from a
callback can join the same way, and closing one takes it out of the loop:

```c window
#include <stdio.h>
#include "brightkiln.h"

typedef struct {
  BkDisplay *palette;
  uint32_t palette_id, picked;
} App;

static int32_t draw_palette(void *user, BkDisplay *window) {
  (void)user;
  BkSurface *s = NULL;
  bk_display_surface(window, &s);
  bk_surface_fill(s, 0x5a5a6eff);
  bk_draw_rect(s, 0, 60, 160, 60, 0x3c8c6eff);
  return 1;
}

static int32_t draw_game(void *user, BkDisplay *window) {
  const App *app = user;
  BkSurface *s = NULL;
  bk_display_surface(window, &s);
  bk_surface_fill(s, app->picked);
  return 1;
}

static int32_t on_event(void *user, const BkInputEvent *e) {
  App *app = user;
  if (e->window != app->palette_id) return e->kind != BK_EV_QUIT;   /* the game window: 0 stops the loop */
  if (e->kind == BK_EV_MOUSEDOWN) {
    BkSurface *s = NULL;
    bk_display_surface(app->palette, &s);
    bk_surface_get_pixel(s, e->b, e->c, &app->picked);
  }
  if (e->kind == BK_EV_QUIT) {
    bk_display_close(app->palette);                                 /* the palette only; the loop goes on */
    app->palette = NULL;
  }
  return 1;
}

int main(void) {
  App app = {NULL, 0, 0xc85028ff};
  BkDisplay *game = NULL;
  if (bk_display_open(320, 180, "game", &game) || bk_display_open(160, 120, "palette", &app.palette)) {
    fprintf(stderr, "could not open the windows\n");
    return 1;
  }
  app.palette_id = bk_display_window_id(app.palette);
  BkDisplayFrameFn frame = {NULL, draw_palette, NULL};              /* its user pointer, itself, nothing to release */
  bk_display_set_on_frame(app.palette, &frame);

  bk_display_run(game, on_event, draw_game, &app, 60);
  bk_display_close(app.palette);
  bk_display_close(game);
  return 0;
}
```

Every window is drawn at the loop's pace, but a hidden, minimised or covered window is skipped, so keep the game's
logic in the main window's frame callback and only draw in the others.

## 6. Keyboard, mouse and focus

There are two ways to learn what the player is doing, and they answer different questions:

- **Events** tell you *what happened*, once: a key went down, a button was clicked, the wheel turned.
  `bk_display_poll` gives them one by one. Use them for things that happen once (a click, a jump, a menu choice).
- **State** tells you *what is true right now*: is this key held (`bk_display_key_down`), where is the pointer
  (`bk_display_pointer_state`). Use it for things that last (walking while an arrow is held).

State follows the events you have been given, so take every event every frame (or use a run loop).
Here both are used together:

```c window
#include <stdio.h>
#include <string.h>
#include <time.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

static void wait_ms(long ms) {
  struct timespec t = {ms / 1000, ms % 1000 * 1000000};
  nanosleep(&t, NULL);
}

int main(void) {
  BkDisplay *window = NULL;
  BkSurface *screen = NULL;
  BkFont *font = NULL;
  if (bk_display_open(640, 360, "Input", &window)) {
    fprintf(stderr, "could not open a window\n");
    return 1;
  }
  bk_display_surface(window, &screen);
  bk_font_builtin(&font);

  int x = 320, y = 180, clicked = 0, click_x = 0, click_y = 0, running = 1;
  while (running) {
    BkInputEvent e;
    while (bk_display_poll(window, &e) == 1) {              /* events: things that happened */
      if (e.kind == BK_EV_QUIT) running = 0;
      if (e.kind == BK_EV_KEYDOWN && e.a == BK_K_ESCAPE) running = 0;             /* a: the key */
      if (e.kind == BK_EV_MOUSEDOWN && e.a == 1) clicked = 1, click_x = e.b, click_y = e.c;   /* a: 1 is left */
      if (e.kind == BK_EV_RESIZED) printf("the window is now %d x %d\n", e.a, e.b);
    }

    /* state: what is held right now, as 1 or 0 */
    x += 5 * (bk_display_key_down(window, BK_K_RIGHT) - bk_display_key_down(window, BK_K_LEFT));
    y += 5 * (bk_display_key_down(window, BK_K_DOWN) - bk_display_key_down(window, BK_K_UP));

    bk_surface_fill(screen, 0x10121cff);
    bk_draw_circle(screen, x, y, 20, 0xf0aa3cff);
    if (clicked) bk_draw_circle_outline(screen, click_x, click_y, 8, 0xffffffff);
    bk_font_draw(font, screen, S("arrows move, click marks, Esc quits"), 12, 10, 20.0f, 0xffffffff);
    bk_display_flip(window);
    wait_ms(16);
  }
  bk_font_free(font);
  bk_display_close(window);
  return 0;
}
```

### Keys are positions

A key code such as `BK_K_A` names a *position* on the keyboard, not the character it types: it is the key in the
"A" place on a US keyboard, so WASD controls work on every layout. Every key has a constant (all 194 are listed in
[keys.md](keys.md) by their Python names; C's are the same in capitals after `BK_`): letters `BK_K_A`...`BK_K_Z`,
digits `BK_K_0`...`BK_K_9`, `BK_K_SPACE`, `BK_K_RETURN`, `BK_K_ESCAPE`, the arrows, `BK_K_F1`...`BK_K_F35`, the keypad
(`BK_K_KP0`...), the modifiers (`BK_K_LSHIFT`, `BK_K_RCTRL`, `BK_K_LALT`, `BK_K_LSUPER`...), the media keys and more.
`bk_key_info` gives key number `i` of `bk_key_count()`: its code and its readable name ("left shift"), which is handy
for settings files. A key the library does not know has code 0; its scancode is still there, in the event's `b`.

One platform note: on a Mac the top row of the keyboard normally controls the system (brightness, Mission Control,
playback, volume), and a program sees F1 to F12 only while **Fn is held**; F11 may stay with the system even then (it
shows the desktop). A program that must run on a Mac should not depend on the top row alone. The
[Python tutorial](tutorial.md#keys-are-positions) tells which keys were tried.

### Modifiers

Every event carries `mods`, a bit mask of `BK_MOD_SHIFT`, `BK_MOD_CTRL`, `BK_MOD_ALT` and `BK_MOD_SUPER` (the Command
key on macOS, the Windows key elsewhere): test one with `e.mods & BK_MOD_CTRL`. A `BkPointerState`'s `mods` is the
current mask.

### Typed text is not the same as keys

To read what someone *types* (a name box, a chat line) use `BK_EV_TEXTINPUT` events, whose `text` is the characters
produced with the person's layout, shift state and key repeat, as zero-terminated UTF-8; there are none for keys like
Enter or for Ctrl and Command shortcuts. Use `BK_EV_KEYDOWN` for the keys themselves (Backspace, Enter, shortcuts):

```c window
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

typedef struct {
  BkFont *font;
  char text[256];
} Typing;

static int32_t on_event(void *user, const BkInputEvent *e) {
  Typing *t = user;
  size_t len = strlen(t->text);
  if (e->kind == BK_EV_QUIT) return 0;
  if (e->kind == BK_EV_TEXTINPUT) {                         /* the characters typed */
    const char *typed = (const char *)e->text;
    if (len + strlen(typed) < sizeof t->text) strcat(t->text, typed);
  } else if (e->kind == BK_EV_KEYDOWN && e->a == BK_K_BACKSPACE) {
    size_t cut = 0;                                         /* a whole character, however many bytes it takes */
    if (len > 0 && !bk_unicode_prev_grapheme(t->text, len, len, &cut)) t->text[cut] = 0;
  } else if (e->kind == BK_EV_KEYDOWN && e->a == BK_K_RETURN) {
    printf("you typed: %s\n", t->text);
    t->text[0] = 0;
  } else if (e->kind == BK_EV_KEYDOWN && e->a == BK_K_S && (e->mods & BK_MOD_CTRL)) {   /* Ctrl+S */
    printf("save!\n");
  }
  return 1;
}

static int32_t on_frame(void *user, BkDisplay *window) {
  Typing *t = user;
  BkSurface *s = NULL;
  char shown[260];
  bk_display_surface(window, &s);
  bk_surface_fill(s, 0x10121cff);
  bk_font_draw(t->font, s, S("type something, Enter to finish:"), 16, 16, 20.0f, 0xaab4d2ff);
  snprintf(shown, sizeof shown, "%s_", t->text);
  bk_font_draw(t->font, s, S(shown), 16, 60, 32.0f, 0xffffffff);
  return 1;
}

int main(void) {
  Typing t = {NULL, ""};
  BkDisplay *window = NULL;
  if (bk_display_open(640, 200, "Typing", &window)) {
    fprintf(stderr, "could not open a window\n");
    return 1;
  }
  bk_font_builtin(&t.font);
  bk_display_set_key_repeat(window, 1);      /* also deliver held-key repeats as key events (so Backspace can repeat) */
  bk_display_run(window, on_event, on_frame, &t, 60);
  bk_font_free(t.font);
  bk_display_close(window);
  return 0;
}
```

By default a held key gives one `BK_EV_KEYDOWN`; `bk_display_set_key_repeat` delivers the operating system's
auto-repeat as more of them, with 1 in the event's `c`. Typed text always repeats.

### The mouse

Mouse events carry the pointer position in your surface's coordinates (even if the window has been resized), and
`BK_EV_MOUSEMOTION` also carries the movement since the previous one, in `c` and `d`. `BK_EV_MOUSEWHEEL` carries `fx`
and `fy`, in lines (positive is right and up), and `BK_EV_MOUSEENTER` and `BK_EV_MOUSELEAVE` tell you when the pointer
crosses the window's edge. Touchpads scroll smoothly, so the wheel can be fractional there (`c` is 1):

```c window
#include <math.h>
#include <stdio.h>
#include "brightkiln.h"

typedef struct {
  BkDisplay *window;
  int x, y;
  float zoom;
} View;

static int32_t on_event(void *user, const BkInputEvent *e) {
  View *v = user;
  if (e->kind == BK_EV_QUIT) return 0;
  if (e->kind == BK_EV_MOUSEWHEEL)                          /* scroll to zoom */
    v->zoom = fminf(5.0f, fmaxf(0.2f, v->zoom * powf(1.1f, e->fy)));
  if (e->kind == BK_EV_MOUSEMOTION) {
    BkPointerState pointer;                                 /* state: what is held now */
    if (!bk_display_pointer_state(v->window, &pointer) && (pointer.buttons & 1)) {
      v->x += e->c;                                         /* drag with the left button */
      v->y += e->d;
    }
  }
  return 1;
}

static int32_t on_frame(void *user, BkDisplay *window) {
  View *v = user;
  BkSurface *s = NULL;
  BkPointerState pointer;                                   /* and where the pointer is */
  if (bk_display_surface(window, &s) || bk_display_pointer_state(window, &pointer)) return 0;
  bk_surface_fill(s, pointer.focused ? 0x10121cff : 0x0a0a0eff);   /* darker while the window is not the active one */
  bk_draw_circle(s, v->x, v->y, (int)(30 * v->zoom), 0xf0aa3cff);
  bk_draw_line(s, pointer.x, 0, pointer.x, 360, 0xffffff5a);
  bk_draw_line(s, 0, pointer.y, 640, pointer.y, 0xffffff5a);
  return 1;
}

int main(void) {
  View v = {NULL, 320, 180, 1.0f};
  if (bk_display_open(640, 360, "Mouse", &v.window)) {
    fprintf(stderr, "could not open a window\n");
    return 1;
  }
  bk_display_run(v.window, on_event, on_frame, &v, 60);
  bk_display_close(v.window);
  return 0;
}
```

`buttons` has one bit for each button: 1 for the left, 2 for the middle, 4 for the right, 8 and 16 for back and
forward. `inside` says whether the pointer is over the window. `bk_display_set_cursor_visible(window, 0)` hides the
cursor, and `bk_display_set_cursor_grab(window, 1)` keeps it inside the window (2 holds it still so you can steer with
the movement, as a first-person camera does; 0 frees it). Not every platform supports every grab mode; an unsupported
one is an error.

### Cursor shapes and dropped files

`bk_display_set_cursor` changes the cursor's shape while it is over the window: `BK_CURSOR_TEXT` over text,
`BK_CURSOR_HAND` over something to click, `BK_CURSOR_CROSSHAIR` for aiming, the `BK_CURSOR_RESIZE_` arrows over edges,
`BK_CURSOR_GRAB` and `BK_CURSOR_GRABBING` for panning, and more. Each window has its own. It is cheap to call every
frame, which is the easy way to keep it right.

Files dragged from the desktop onto a window arrive as events. `BK_EV_DROPHOVER` comes for each file as a drag enters
the window (to show that a drop is welcome), `BK_EV_DROPFILE` for each file dropped, and `BK_EV_DROPCANCEL` if the drag
leaves without a drop. The event's `text` is the path, cut if it is longer than fits there (`bk_display_drop_path` gives
the whole of any path by the event's `c`), and `a` numbers the files of one drop from 0:

```c window
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)
#define SHOWN 15

typedef struct {
  BkDisplay *window;
  BkFont *font;
  char paths[SHOWN][1024];
  int count, hovering;
} Drops;

static int32_t on_event(void *user, const BkInputEvent *e) {
  Drops *d = user;
  if (e->kind == BK_EV_DROPHOVER) d->hovering = 1;
  if (e->kind == BK_EV_DROPCANCEL) d->hovering = 0;
  if (e->kind == BK_EV_DROPFILE) {
    d->hovering = 0;
    if (e->a == 0) d->count = 0;                            /* a new drop: forget the last one */
    size_t len = 0;
    char *path = d->paths[d->count % SHOWN];
    if (d->count < SHOWN &&
        !bk_display_drop_path(d->window, (uint32_t)e->c, (uint8_t *)path, sizeof d->paths[0] - 1, &len) &&
        len < sizeof d->paths[0]) {                         /* len is the full length, whatever was copied */
      path[len] = 0;
      d->count++;
    }
  }
  return e->kind != BK_EV_QUIT;
}

static int32_t on_frame(void *user, BkDisplay *window) {
  Drops *d = user;
  BkSurface *s = NULL;
  bk_display_surface(window, &s);
  bk_surface_fill(s, d->hovering ? 0x283c28ff : 0x10121cff);
  bk_display_set_cursor(window, d->hovering ? BK_CURSOR_GRABBING : BK_CURSOR_ARROW);
  for (int i = 0; i < d->count; i++) bk_font_draw(d->font, s, S(d->paths[i]), 10, 10 + 22 * i, 16.0f, 0xffffffff);
  return 1;
}

int main(void) {
  static Drops d;                                           /* static: all zero, and not on the stack */
  if (bk_display_open(640, 360, "Drop files here", &d.window)) {
    fprintf(stderr, "could not open a window\n");
    return 1;
  }
  bk_font_builtin(&d.font);
  bk_display_run(d.window, on_event, on_frame, &d, 60);
  bk_font_free(d.font);
  bk_display_close(d.window);
  return 0;
}
```

A drop carries no pointer position (no system reports it during a drag). Drops work on macOS, Windows and X11, not
yet on Wayland. The other way, `bk_display_drag_files` drags files out of the window to another program.

### Focus

`BK_EV_FOCUSLOST` and `BK_EV_FOCUSGAINED` events (and `focused` in a `BkPointerState`) tell you when the player clicks
away. While the window is not focused, key-up events never arrive, so the library treats every key and mouse button as
released when focus is lost, and your "held" state can never get stuck. A good game pauses on `BK_EV_FOCUSLOST`.

### Try it

`python3 python/input_demo.py` shows everything above live: every key you press (by name, code and scancode), the
modifiers, the pointer, the wheel, the typed text and a log of events. It is the quickest way to see what a particular
keyboard or mouse reports. Add `--gpu` for the GPU window.

## 7. The callback loop: `run()`

The loop of chapter 5 is *polling*: your code asks the window for events. On macOS the operating system takes over
while you hold a window by its edge or title bar, so a polling loop **freezes** until you let go. The callback loop
avoids this: you hand two functions to `bk_display_run` and the window system calls them, one for each event and one
whenever a frame is due. Both get the pointer you pass along, which is where your game's state goes.

```c window
#include <stdio.h>
#include "brightkiln.h"

typedef struct {
  int x;
} State;

static int32_t on_frame(void *user, BkDisplay *window) {    /* called whenever a frame is due */
  State *state = user;
  BkSurface *screen = NULL;
  bk_display_surface(window, &screen);
  state->x = (state->x + 4) % 640;
  bk_surface_fill(screen, 0x10121cff);
  bk_draw_circle(screen, state->x, 180, 30, 0xf0aa3cff);
  return 1;                                                 /* no flip here: the loop shows the frame for you */
}

static int32_t on_event(void *user, const BkInputEvent *e) {
  (void)user;
  if (e->kind == BK_EV_KEYDOWN && e->a == BK_K_ESCAPE) return 0;   /* 0 stops the loop */
  return e->kind != BK_EV_QUIT;
}

int main(void) {
  State state = {0};
  BkDisplay *window = NULL;
  if (bk_display_open(640, 360, "Callbacks", &window)) {
    fprintf(stderr, "could not open a window\n");
    return 1;
  }
  int32_t code = bk_display_run(window, on_event, on_frame, &state, 60);   /* returns when the loop stops */
  printf("stopped at %d\n", state.x);
  bk_display_close(window);
  return code == BK_OK ? 0 : 1;
}
```

The rules: return 0 from either callback to stop, and do so for `BK_EV_QUIT`, or the close button does nothing (with
`NULL` for the event callback, the close button stops the loop by itself); do not call `bk_display_flip` yourself. The
last argument is the frames per second; 0 means "as fast as possible". Use whichever style you like: both do the same
job.

## 8. A small game

Here is everything together: catch the falling stars with the paddle. Move with the left and right arrows.
Miss five and the game ends.

```c window
#include <math.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)
#define W 640
#define H 400
#define PADDLE_W 90
#define PADDLE_H 14
#define PADDLE_Y (H - 30)
#define MAX_STARS 64

typedef struct {
  float x, y, speed;
} Star;

typedef struct {
  BkFont *font;
  BkRng rng;
  int paddle_x, score, misses, star_count;
  Star stars[MAX_STARS];
} Game;

static void step(Game *g, int direction) {
  g->paddle_x += 8 * direction;
  if (g->paddle_x < PADDLE_W / 2) g->paddle_x = PADDLE_W / 2;
  if (g->paddle_x > W - PADDLE_W / 2) g->paddle_x = W - PADDLE_W / 2;

  if (bk_rng_chance(&g->rng, 0.04f) == 1 && g->star_count < MAX_STARS) {   /* now and then, drop a new star */
    Star *star = &g->stars[g->star_count++];
    bk_rng_range(&g->rng, 20, W - 20, &star->x);
    bk_rng_range(&g->rng, 2, 5, &star->speed);
    star->y = -10;
  }
  int kept = 0;                                             /* the stars that go on, moved to the front */
  for (int i = 0; i < g->star_count; i++) {
    Star star = g->stars[i];
    star.y += star.speed;
    int on_paddle = fabsf(star.x - (float)g->paddle_x) < PADDLE_W / 2 + 8;
    if (star.y > PADDLE_Y - 12 && star.y < PADDLE_Y + PADDLE_H && on_paddle) g->score++;
    else if (star.y > H + 10) g->misses++;
    else g->stars[kept++] = star;
  }
  g->star_count = kept;
}

static void draw(const Game *g, BkSurface *screen) {
  static const int32_t shape[20] = {0, -9, 3, -3, 9, -3, 4, 2, 6, 9, 0, 5, -6, 9, -4, 2, -9, -3, -3, -3};
  bk_surface_fill(screen, 0x10121cff);
  for (int i = 0; i < g->star_count; i++) {
    int32_t points[20];
    for (int k = 0; k < 20; k++) points[k] = shape[k] + (int32_t)(k % 2 ? g->stars[i].y : g->stars[i].x);
    bk_draw_polygon(screen, points, 10, 0xffdc5aff);
  }
  bk_draw_rect(screen, g->paddle_x - PADDLE_W / 2, PADDLE_Y, PADDLE_W, PADDLE_H, 0x50c88cff);
  char line[64];
  snprintf(line, sizeof line, "score %d   misses %d/5", g->score, g->misses);
  bk_font_draw(g->font, screen, S(line), 12, 10, 22.0f, 0xffffffff);
}

static int32_t on_event(void *user, const BkInputEvent *e) {
  (void)user;
  return e->kind != BK_EV_QUIT && !(e->kind == BK_EV_KEYDOWN && e->a == BK_K_ESCAPE);
}

static int32_t on_frame(void *user, BkDisplay *window) {
  Game *g = user;
  BkSurface *screen = NULL;
  bk_display_surface(window, &screen);
  step(g, bk_display_key_down(window, BK_K_RIGHT) - bk_display_key_down(window, BK_K_LEFT));
  draw(g, screen);
  return g->misses < 5;                                     /* 0 ends the game */
}

int main(void) {
  Game game = {.paddle_x = W / 2};                          /* everything else 0 */
  BkDisplay *window = NULL;
  if (bk_display_open(W, H, "Catch the stars", &window)) {
    fprintf(stderr, "could not open a window\n");
    return 1;
  }
  bk_font_builtin(&game.font);
  bk_rng_init(&game.rng, 1);
  bk_display_run(window, on_event, on_frame, &game, 60);
  printf("final score: %d\n", game.score);
  bk_font_free(game.font);
  bk_display_close(window);
  return 0;
}
```

`BkRng` is brightkiln's own random number generator: the same seed gives the same numbers on every machine (and in Rust
and Python), so a game that uses it can be replayed. It is a plain struct of yours, with nothing to free.

## 9. Timers

Things that should happen "in two seconds" or "every half second" (a respawn, a blinking cursor, a cooldown) are
timers. A `BkTimers` holds them: `bk_timers_add` starts one that is due in `delay_ms` milliseconds and then, if
`repeat_ms` is not 0, every `repeat_ms`, and gives its id. Ask `bk_timers_poll` each frame which ids are due, and do
what they stand for.

```c window
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

typedef struct {
  BkFont *font;
  BkTimers *timers;
  uint32_t blink, clock, hello;                             /* the timers' ids */
  int lit, seconds;
  const char *message;
} State;

static int32_t on_frame(void *user, BkDisplay *window) {
  State *s = user;
  uint32_t due[16];
  size_t n = bk_timers_poll(s->timers, due, 16);            /* the ids due now, earliest first */
  for (size_t i = 0; i < n; i++) {
    if (due[i] == s->blink) s->lit = !s->lit;
    if (due[i] == s->clock) s->seconds++;
    if (due[i] == s->hello) s->message = "two seconds have passed";
  }

  BkSurface *screen = NULL;
  char line[32];
  bk_display_surface(window, &screen);
  bk_surface_fill(screen, 0x10121cff);
  if (s->lit) bk_draw_circle(screen, 320, 150, 40, 0xf0aa3cff);
  snprintf(line, sizeof line, "seconds: %d", s->seconds);
  bk_font_draw(s->font, screen, S(line), 20, 20, 24.0f, 0xffffffff);
  bk_font_draw(s->font, screen, S(s->message), 20, 300, 24.0f, 0x8cdca0ff);
  return 1;
}

int main(void) {
  State s = {.lit = 1, .message = ""};
  BkDisplay *window = NULL;
  if (bk_display_open(640, 360, "Timers", &window)) {
    fprintf(stderr, "could not open a window\n");
    return 1;
  }
  bk_font_builtin(&s.font);
  bk_timers_new(0, &s.timers);                              /* 0: on the real clock */
  bk_timers_add(s.timers, 500, 500, &s.blink);              /* twice a second */
  bk_timers_add(s.timers, 1000, 1000, &s.clock);
  bk_timers_add(s.timers, 2000, 0, &s.hello);               /* once */

  bk_display_run(window, NULL, on_frame, &s, 60);
  bk_timers_free(s.timers);
  bk_font_free(s.font);
  bk_display_close(window);
  return 0;
}
```

Timers do not run in the background. They are only looked at when you call `bk_timers_poll`, **on your own thread,
between your own frames**, so what they do can use your game's data freely, with no locks, and their precision is that
of your loop: a 60 fps loop checks about every 16 milliseconds.

A few rules worth knowing:

- If the program falls behind, a repeating timer is reported **once** for the ticks it missed and then carries on at
  its original rhythm, so there is never a burst of catch-up work.
- `bk_timers_poll` gives each timer at most once, so a timer added while handling the list waits for the next poll, and
  nothing can trap the program in a loop. When more are due than fit the array, the rest come with the next call.
- Timers come out in the order they were due, and those due together in the order they were made.
- `bk_timers_cancel` stops one and `bk_timers_clear` all of them; an id is never used again, so keeping an old one is
  harmless.
- A program with no frames can sleep until the next one: `bk_timers_next_due` says how many milliseconds away it is.

When there are many timers, or they are made while the game runs, keep what each one means beside its id. A small table
of ids and functions gives timers that call functions:

```c window
#include <stdio.h>
#include "brightkiln.h"

typedef struct Game Game;

typedef struct {
  uint32_t id;
  void (*call)(Game *game);
} Task;

struct Game {
  BkTimers *timers;
  Task tasks[16];
  int task_count;
  int stars[8], star_count;
};

static uint32_t every(Game *g, uint64_t ms, void (*call)(Game *)) {
  uint32_t id = 0;                                          /* 0 is never a timer's id */
  if (g->task_count < 16 && !bk_timers_add(g->timers, ms, ms, &id)) g->tasks[g->task_count++] = (Task){id, call};
  return id;
}

static void run_timers(Game *g) {
  uint32_t due[16];
  size_t n = bk_timers_poll(g->timers, due, 16);
  for (size_t i = 0; i < n; i++)
    for (int k = 0; k < g->task_count; k++)
      if (g->tasks[k].id == due[i]) g->tasks[k].call(g);
}

static void spawn(Game *g) {
  g->stars[g->star_count] = g->star_count * 40 + 20;
  if (++g->star_count == 8) bk_timers_clear(g->timers);     /* enough */
}

static int32_t on_frame(void *user, BkDisplay *window) {
  Game *g = user;
  run_timers(g);
  BkSurface *screen = NULL;
  bk_display_surface(window, &screen);
  bk_surface_fill(screen, 0x10121cff);
  for (int i = 0; i < g->star_count; i++) bk_draw_circle(screen, g->stars[i], 100, 12, 0xffdc5aff);
  return 1;
}

int main(void) {
  Game game = {0};
  BkDisplay *window = NULL;
  if (bk_display_open(400, 200, "Timed tasks", &window)) {
    fprintf(stderr, "could not open a window\n");
    return 1;
  }
  bk_timers_new(0, &game.timers);
  every(&game, 300, spawn);
  bk_display_run(window, NULL, on_frame, &game, 60);
  bk_timers_free(game.timers);
  bk_display_close(window);
  return 0;
}
```

For tests, and for simulations that should run at any speed, make a scheduler with a **manual clock**. It moves only
when you say so, so timing becomes exact and instant:

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
  BkTimers *clock = NULL;
  if (bk_timers_new(1, &clock)) return 1;                   /* 1: time stands still until we advance it */
  uint32_t half = 0, ticker = 0, due[16];
  bk_timers_add(clock, 500, 0, &half);
  bk_timers_add(clock, 200, 200, &ticker);

  char log[16] = "";
  for (int i = 0; i < 10; i++) {
    bk_timers_advance(clock, 100);                          /* pretend 100 ms went by... */
    size_t n = bk_timers_poll(clock, due, 16);              /* ...and see what came due */
    for (size_t k = 0; k < n; k++) strcat(log, due[k] == half ? "H" : "t");
  }
  assert(bk_timers_cancel(clock, ticker) == 1);             /* it was running */

  assert(!strcmp(log, "ttHttt"));                           /* ticks at 200, 400, 600, 800, 1000, the half at 500 */
  assert(bk_timers_now(clock) == 1000 && bk_timers_count(clock) == 0);
  bk_timers_free(clock);
  return 0;
}
```

## 10. Using the GPU

If the library was built with `--features gpu`, you can draw on the GPU instead. A `BkGpuCanvas` has the same drawing
calls as a surface and produces the same pixels (translucent blending can differ by a rounding step), under names of
their own: `bk_gpu_fill_rect`, `bk_gpu_fill_circle`, `bk_gpu_fill_polygon`, `bk_gpu_line`, the outlines, and
`bk_gpu_font_draw` for text. The arguments are the same.

A canvas needs no window, only a `BkGpuContext`, which is the GPU itself. `bk_gpu_canvas_read` copies the canvas into
an ordinary surface:

```c gpu
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

static int save(const BkSurface *s, const char *path) {
  BkImgRaster *image = NULL;
  int failed = bk_img_raster_from_surface(s, &image) || bk_img_save(path, strlen(path), image, NULL, NULL, 0, NULL);
  bk_img_raster_free(image);
  return failed;
}

int main(void) {
  BkGpuContext *gpu = NULL;
  if (bk_gpu_context_new(&gpu)) {                           /* a program that should work without one uses a surface */
    printf("no GPU here\n");
    return 0;
  }
  BkGpuCanvas *canvas = NULL;
  if (bk_gpu_canvas_new(gpu, 320, 200, &canvas)) return 1;  /* a GPU drawing surface */
  bk_gpu_canvas_clear(canvas, 0x141828ff);
  bk_gpu_fill_circle(canvas, 160, 100, 50, 0xf0aa3cff);
  bk_gpu_fill_rect(canvas, 20, 20, 80, 40, 0xc83c3cff);

  BkSurface *picture = NULL;
  if (bk_gpu_canvas_read(canvas, &picture)) return 1;       /* back to a normal surface, which is yours */
  uint32_t pixel = 0;
  bk_surface_get_pixel(picture, 160, 100, &pixel);
  assert(pixel == 0xf0aa3cff);
  int failed = save(picture, "gpu.png");

  uint8_t name[128];
  size_t n = 0;
  bk_gpu_context_adapter_name(gpu, name, sizeof name, &n);
  printf("rendered on %.*s\n", (int)(n < sizeof name ? n : sizeof name), (const char *)name);
  bk_surface_free(picture);
  bk_gpu_canvas_free(canvas);
  bk_gpu_context_free(gpu);
  return failed;
}
```

A `BkGpuWindow` is a window whose canvas is drawn by the GPU. Pictures to draw are uploaded once as `BkGpuImage`s, then
drawn as often as you like:

```c gpu window
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

typedef struct {
  BkFont *font;
  BkGpuImage *sprite;
  int x;
} State;

static int32_t on_frame(void *user, BkGpuWindow *window) {
  State *s = user;
  BkGpuCanvas *canvas = NULL;
  char line[32];
  bk_gpu_window_canvas(window, &canvas);                    /* the window's own: never free it */
  s->x = (s->x + 4) % 640;
  bk_gpu_canvas_clear(canvas, 0x10121cff);
  bk_gpu_blit(canvas, s->sprite, s->x, 160);                /* draw it as often as you like */
  snprintf(line, sizeof line, "x = %d", s->x);
  bk_gpu_font_draw(canvas, s->font, S(line), 12, 10, 24.0f, 0xffffffff);
  return 1;
}

int main(void) {
  State s = {0};
  BkGpuWindow *window = NULL;
  BkSurface *picture = NULL;
  if (bk_gpu_window_open(640, 360, "GPU window", &window)) {
    fprintf(stderr, "could not open a window\n");
    return 1;
  }
  bk_font_builtin(&s.font);
  bk_surface_new(32, 32, &picture);
  bk_draw_circle(picture, 16, 16, 14, 0xf0aa3cff);
  bk_gpu_window_image_new(window, picture, &s.sprite);      /* upload once */
  bk_surface_free(picture);                                 /* the image has its own copy */

  int32_t code = bk_gpu_window_run(window, NULL, on_frame, &s, 0);   /* 0: paced by the display's refresh rate */
  bk_gpu_image_free(s.sprite);
  bk_font_free(s.font);
  bk_gpu_window_close(window);
  return code == BK_OK ? 0 : 1;
}
```

Two things to remember. Images and canvases belong to one GPU context: an image made by `bk_gpu_window_image_new` only
draws on canvases of that window's context, and mixing them is `BK_ERR_INVALID`. And the canvas keeps the size you
asked for even if the window is resized: it is scaled to fit.

## 11. Sprites and transforms

`bk_surface_blit_ex` can do more than copy a picture. Its `BkBlitOptions` pick part of the picture, and scale, turn,
mirror and fade it; `bk_gpu_canvas_blit_ex` takes the same ones for a GPU canvas. Fill the struct with
`bk_blit_options_init`, which gives a plain copy, then set the fields you need:

| Field | What it does |
|---|---|
| `area_x`, `area_y`, `area_w`, `area_h` with `BK_BLIT_AREA` in `flags` | draw only that part of the picture, e.g. one frame of a sprite sheet |
| `pivot_x`, `pivot_y` | the point of the drawn part that lands on the position; scaling and turning happen about it (default: the top-left corner) |
| `scale_x`, `scale_y` | make it bigger or smaller, across and down |
| `angle` | turn it, in degrees clockwise |
| `BK_BLIT_FLIP_X`, `BK_BLIT_FLIP_Y` in `flags` | mirror it left-right, or upside down, in place |
| `alpha` | fade it (0 invisible, 255 as it is) |
| `tint` with `BK_BLIT_TINT` in `flags` | multiply its colours (and alpha) by this one: white leaves it as it is, red makes it redder |
| `blend` | `BK_BLEND_ADD` adds it to what is there instead of covering it, so it glows (`BK_BLEND_ALPHA`, the usual see-through mix, is the default) |

The position is a pair of `float`s, so a sprite can move smoothly by less than a pixel a frame. Pixels are not
smoothed: each one shows the nearest pixel of the picture, which keeps pixel art crisp.

### A sprite sheet

A **sprite sheet** keeps the frames of an animation side by side in one picture. Draw frame `n` by giving its
rectangle as the area; to make a character face the other way, flip it instead of drawing a second set of frames:

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define FRAME 16

static int save(const BkSurface *s, const char *path) {
  BkImgRaster *image = NULL;
  int failed = bk_img_raster_from_surface(s, &image) || bk_img_save(path, strlen(path), image, NULL, NULL, 0, NULL);
  bk_img_raster_free(image);
  return failed;
}

static BkSurface *walker(void) {                            /* four frames of a little walker */
  static const int steps[4] = {-3, 0, 3, 0};
  BkSurface *sheet = NULL;
  bk_surface_new(FRAME * 4, FRAME, &sheet);
  for (int i = 0; i < 4; i++) {
    int x = i * FRAME;
    bk_draw_rect(sheet, x + 5, 3, 6, 7, 0xe6783cff);                          /* body */
    bk_draw_line(sheet, x + 8, 10, x + 8 + steps[i], 15, 0x3c4678ff);         /* legs */
    bk_draw_line(sheet, x + 8, 10, x + 8 - steps[i], 15, 0x3c4678ff);
    bk_draw_rect(sheet, x + 9, 4, 2, 2, 0xffffffff);                          /* an eye: it faces right */
  }
  return sheet;
}

static BkBlitOptions frame(int n) {                         /* options that draw frame n of the sheet */
  BkBlitOptions o;
  bk_blit_options_init(&o);
  o.flags = BK_BLIT_AREA;
  o.area_x = n % 4 * FRAME;
  o.area_w = o.area_h = FRAME;
  return o;
}

int main(void) {
  BkSurface *sheet = walker(), *screen = NULL;
  if (bk_surface_new(160, 40, &screen)) return 1;
  bk_surface_fill(screen, 0x161a28ff);
  for (int n = 0; n < 4; n++) {
    BkBlitOptions o = frame(n);
    bk_surface_blit_ex(screen, sheet, n * 20.0f, 4, &o);          /* the walk cycle, facing right */
    o.flags |= BK_BLIT_FLIP_X;
    bk_surface_blit_ex(screen, sheet, 80 + n * 20.0f, 4, &o);     /* and facing left */
  }
  int failed = save(screen, "walk.png");

  /* Flipping mirrors the frame in place: the eye moves from the right side to the left. */
  uint32_t right = 0, left = 0;
  bk_surface_get_pixel(screen, 9, 8, &right);
  bk_surface_get_pixel(screen, 80 + 15 - 9, 8, &left);
  assert(right == 0xffffffff && left == 0xffffffff);
  bk_surface_free(screen);
  bk_surface_free(sheet);
  return failed;
}
```

### Turning, scaling and the pivot

The pivot decides what stays put. Turn about the centre and a sprite spins on the spot; scale with the pivot at
the bottom middle and its feet stay on the ground while it grows. Quarter turns and whole-number scales are
exact:

```c
#include <assert.h>
#include "brightkiln.h"

static uint32_t pixel(const BkSurface *s, int x, int y) {
  uint32_t rgba = 0;
  bk_surface_get_pixel(s, x, y, &rgba);
  return rgba;
}

int main(void) {
  BkSurface *arrow = NULL, *down = NULL, *big = NULL;
  if (bk_surface_new(8, 4, &arrow) || bk_surface_new(100, 100, &down) || bk_surface_new(100, 100, &big)) return 1;
  bk_surface_fill(arrow, 0x50c88cff);
  bk_draw_rect(arrow, 6, 0, 2, 4, 0xffffffff);              /* a white tip at the right end */

  BkBlitOptions o;
  bk_blit_options_init(&o);
  o.pivot_y = 2;
  o.angle = 90;
  bk_surface_blit_ex(down, arrow, 50, 50, &o);              /* turned clockwise about its left middle: points down */
  assert(pixel(down, 50, 57) == 0xffffffff);                /* the tip is now at the bottom */

  bk_blit_options_init(&o);
  o.pivot_x = o.pivot_y = 4;
  o.scale_x = o.scale_y = 4;
  bk_surface_blit_ex(big, arrow, 50, 90, &o);               /* bottom middle on (50, 90), four times the size */
  assert(pixel(big, 50 - 16, 90 - 1) == 0x50c88cff);        /* the left edge, standing on the line y = 90 */
  assert(pixel(big, 50, 90) == 0);                          /* and nothing below it */

  bk_blit_options_init(&o);                                 /* any mix works */
  o.pivot_x = bk_surface_width(arrow) / 2.0f;               /* the centre of a picture is half its size */
  o.pivot_y = bk_surface_height(arrow) / 2.0f;
  o.angle = 33.5f;
  o.scale_x = 3;
  o.scale_y = 1.5f;
  o.alpha = 200;
  bk_surface_blit_ex(big, arrow, 20, 20, &o);
  assert((pixel(big, 20, 20) & 0xff) == 200);
  bk_surface_free(big);
  bk_surface_free(down);
  bk_surface_free(arrow);
  return 0;
}
```

### Clipping

A **clip rectangle** limits every drawing call (fills, shapes, blits, text) to part of the target, which is
handy for panels, mini-maps and scrolling strips. `bk_surface_reset_clip` lifts it (`bk_gpu_canvas_set_clip` and
`bk_gpu_canvas_reset_clip` on a canvas):

```c
#include <assert.h>
#include "brightkiln.h"

int main(void) {
  BkSurface *screen = NULL;
  if (bk_surface_new(200, 100, &screen)) return 1;
  bk_surface_set_clip(screen, 50, 20, 100, 60);             /* the panel */
  bk_surface_fill(screen, 0x1e2238ff);                      /* fills only the panel */
  for (int x = 0; x < 200; x += 30) bk_draw_circle(screen, x, 50, 14, 0xf0aa3cff);   /* cut off near the edges */
  bk_surface_reset_clip(screen);
  bk_draw_rect_outline(screen, 48, 18, 104, 64, 2, 0x7882b4ff);   /* a frame round the panel, outside the clip */

  uint32_t outside = 1;
  bk_surface_get_pixel(screen, 10, 50, &outside);
  assert(outside == 0);                                     /* nothing was drawn outside the panel */
  bk_surface_free(screen);
  return 0;
}
```

### Animating it

Put it together in a window: pick the frame from the time, and the direction from where the walker is going.
On the GPU the calls are the same with their `bk_gpu_` names; upload the sheet once with `bk_gpu_window_image_new` and
draw that.

```c window
#include <stdio.h>
#include "brightkiln.h"

#define W 480
#define H 200
#define FRAME 16

typedef struct {
  BkSurface *sheet;
  float x, direction, time;
} Walker;

static int32_t on_frame(void *user, BkDisplay *window) {
  Walker *w = user;
  const float dt = 1.0f / 60;
  w->time += dt;
  w->x += w->direction * 90 * dt;                           /* 1.5 pixels a frame: fractional is fine */
  if (w->x < 30 || w->x > W - 30) w->direction = -w->direction;   /* turn round at the edges */

  BkSurface *screen = NULL;
  bk_display_surface(window, &screen);
  bk_surface_fill(screen, 0x161a28ff);
  bk_draw_rect(screen, 0, 150, W, H - 150, 0x283c32ff);

  BkBlitOptions o;
  bk_blit_options_init(&o);
  o.flags = BK_BLIT_AREA | (w->direction < 0 ? BK_BLIT_FLIP_X : 0);
  o.area_x = (int)(w->time * 8) % 4 * FRAME;                /* eight frames a second */
  o.area_w = o.area_h = FRAME;
  o.pivot_x = FRAME / 2;
  o.pivot_y = FRAME;
  o.scale_x = o.scale_y = 4;
  bk_surface_blit_ex(screen, w->sheet, w->x, 150, &o);

  o.flags = BK_BLIT_AREA;
  o.pivot_y = FRAME / 2;
  o.scale_x = o.scale_y = 3;
  o.angle = w->time * 120;
  bk_surface_blit_ex(screen, w->sheet, W - 60, 50, &o);     /* one spinning on the spot */
  return 1;
}

int main(void) {
  static const int steps[4] = {-3, 0, 3, 0};
  Walker walker = {NULL, 40, 1, 0};
  BkDisplay *window = NULL;
  if (bk_display_open(W, H, "Walker", &window)) {
    fprintf(stderr, "could not open a window\n");
    return 1;
  }
  bk_surface_new(FRAME * 4, FRAME, &walker.sheet);
  for (int i = 0; i < 4; i++) {
    int x = i * FRAME;
    bk_draw_rect(walker.sheet, x + 5, 3, 6, 7, 0xe6783cff);
    bk_draw_line(walker.sheet, x + 8, 10, x + 8 + steps[i], 15, 0x3c4678ff);
    bk_draw_line(walker.sheet, x + 8, 10, x + 8 - steps[i], 15, 0x3c4678ff);
    bk_draw_rect(walker.sheet, x + 9, 4, 2, 2, 0xffffffff);
  }
  bk_display_run(window, NULL, on_frame, &walker, 60);
  bk_surface_free(walker.sheet);
  bk_display_close(window);
  return 0;
}
```

### Sheets and animations, without the arithmetic

Working out frame rectangles and frame numbers by hand gets old quickly. A `BkSpriteSheet` cuts a picture into
equal frames (with an optional margin and spacing), and a `BkAnimation` keeps track of which frame to show: give it
the frame numbers and how long each lasts, call `bk_animation_update` every frame, and draw the sheet's frame that
`bk_animation_frame` names. It can loop (`BK_ANIM_LOOP`), play once and stop (`BK_ANIM_ONCE`, with
`bk_animation_finished` to tell you), or go back and forth (`BK_ANIM_PINGPONG`), and each frame has its own time:

```c
#include <assert.h>
#include "brightkiln.h"

int main(void) {
  BkSurface *picture = NULL, *screen = NULL;
  if (bk_surface_new(64, 16, &picture) || bk_surface_new(100, 40, &screen)) return 1;   /* the walker from above, say */
  BkSpriteSheet sheet;                                      /* a plain struct: nothing to free */
  if (bk_sprite_sheet_init(&sheet, 64, 16, 16, 16, 0, 0)) return 1;   /* 16 x 16 frames, no margin, no spacing */

  const uint32_t all[] = {0, 1, 2, 3}, blink[] = {0, 3};
  const double eighths[] = {0.125, 0.125, 0.125, 0.125}, still[] = {1.5, 0.1};
  BkAnimation *walk = NULL, *idle = NULL;
  if (bk_animation_new(all, eighths, 4, BK_ANIM_LOOP, &walk)) return 1;    /* every frame, eight a second */
  if (bk_animation_new(blink, still, 2, BK_ANIM_LOOP, &idle)) return 1;    /* stand still, with a quick blink */

  uint32_t frame = 0;
  BkBlitOptions o;
  bk_blit_options_init(&o);
  o.flags = BK_BLIT_AREA;
  o.pivot_x = 8;
  o.pivot_y = 16;
  o.scale_x = o.scale_y = 2;
  for (int i = 0; i < 25; i++) {                            /* 25 frames: about 0.42 seconds */
    bk_animation_update(walk, 1.0 / 60);
    bk_animation_frame(walk, &frame);
    bk_sprite_sheet_frame(&sheet, frame, &o.area_x, &o.area_y, &o.area_w, &o.area_h);
    bk_surface_fill(screen, 0x161a28ff);
    bk_surface_blit_ex(screen, picture, 50, 36, &o);
  }
  assert(frame == 3 && o.area_x == 48);                     /* 0.42 s at eight frames a second: the fourth frame */

  bk_animation_free(idle);
  bk_animation_free(walk);
  bk_surface_free(screen);
  bk_surface_free(picture);
  return 0;
}
```

The time is counted in whole microseconds, so a game that feeds the same steps always shows the same frames.

### Drawing into an image (GPU)

On the GPU, `bk_gpu_canvas_to_image` turns what a canvas shows into a `BkGpuImage` without leaving the GPU: draw a
mini-map, a fancy background or a whole scene once, then blit it scaled, turned or faded like any other image. In a
window, make the offscreen canvas on the window's context so its images can be drawn on the window:

```c gpu window
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkGpuWindow *window = NULL;
  if (bk_gpu_window_open(320, 200, "Render to texture", &window)) {
    fprintf(stderr, "could not open a window\n");
    return 1;
  }
  BkGpuContext *gpu = NULL;
  BkGpuCanvas *canvas = NULL, *radar = NULL;
  bk_gpu_window_canvas(window, &canvas);
  bk_gpu_window_context(window, &gpu);                      /* a handle of ours on the window's context: free it */
  if (bk_gpu_canvas_new(gpu, 64, 64, &radar)) return 1;     /* an offscreen canvas the window can use */

  BkBlitOptions turned, faded;
  bk_blit_options_init(&turned);
  turned.pivot_x = turned.pivot_y = 32;                     /* the centre */
  faded = turned;
  turned.scale_x = turned.scale_y = 2;
  faded.scale_x = 1.5f;
  faded.scale_y = 0.75f;
  faded.alpha = 160;

  int running = 1;
  while (running) {
    BkInputEvent e;
    while (bk_gpu_window_poll(window, &e) == 1) {
      if (e.kind == BK_EV_QUIT) running = 0;
    }
    turned.angle += 3;
    bk_gpu_canvas_clear(radar, 0x0a2814ff);                 /* draw the radar... */
    bk_gpu_circle_outline(radar, 32, 32, 30, 0x3cc85aff);
    bk_gpu_fill_circle(radar, 44, 24, 3, 0xf0dc50ff);
    BkGpuImage *image = NULL;
    if (bk_gpu_canvas_to_image(radar, &image)) break;       /* ...turn it into an image... */
    bk_gpu_canvas_clear(canvas, 0x161a28ff);
    bk_gpu_canvas_blit_ex(canvas, image, 90, 100, &turned); /* ...and use it twice */
    bk_gpu_canvas_blit_ex(canvas, image, 240, 100, &faded);
    bk_gpu_window_flip(window);                             /* waits for the display, so the loop needs no pause */
    bk_gpu_image_free(image);
  }
  bk_gpu_canvas_free(radar);
  bk_gpu_context_free(gpu);
  bk_gpu_window_close(window);
  return 0;
}
```

`python/sprite_demo.py` is a larger version of all this, in a software or GPU window (`--gpu`).

## 12. Input actions

So far the games have asked about keys: "is the right arrow held?". That works until a player wants to use WASD, a
gamepad, or a key of their own choosing. **Actions** put a name between the game and the input: the game asks "how
far is `move` pushed?" and "was `jump` pressed?", and which keys, mouse buttons and pad controls count is a list of
bindings that can change while the game runs.

There are two kinds. A **button** action is down, pressed or released, like a key. An **axis** action has a value from
-1 to 1: from a stick, from a trigger, or from two keys (the first gives -1, the second +1). `bk_actions_load` reads
actions and their bindings from text, and `bk_actions_id` finds one by its name; look the ids up once, and the reads
each frame are quick. Here is the star catcher from chapter 8 again, steered by an axis that listens to the arrows, A
and D, the left stick and the d-pad:

```c window
#include <math.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)
#define W 640
#define H 400
#define PADDLE_W 90
#define MAX_STARS 64

typedef struct {
  BkActions *controls;
  BkGamepads *pads;
  uint32_t move, quit;                                      /* the actions' ids */
  BkFont *font;
  BkRng rng;
  float paddle_x;
  struct { float x, y, speed; } stars[MAX_STARS];
  int star_count, score;
} Game;

static int32_t on_event(void *user, const BkInputEvent *e) {
  Game *g = user;
  bk_actions_handle_event(g->controls, e);                  /* every event: the actions keep what they use */
  return e->kind != BK_EV_QUIT;
}

static int32_t on_frame(void *user, BkDisplay *window) {
  Game *g = user;
  BkGamepadEvent pad_event;
  bk_gamepads_update(g->pads);
  while (bk_gamepads_poll_event(g->pads, &pad_event) == 1)  /* and every gamepad event */
    bk_actions_handle_pad(g->controls, &pad_event);
  bk_actions_update(g->controls);                           /* once a frame, after the events; then read */
  if (bk_actions_pressed(g->controls, g->quit) == 1) return 0;

  float move = 0;
  bk_actions_value(g->controls, g->move, &move);            /* keys give -1 or 1; a stick half-way about 0.5 */
  g->paddle_x = fminf(W - PADDLE_W / 2, fmaxf(PADDLE_W / 2, g->paddle_x + 9 * move));
  if (bk_rng_chance(&g->rng, 0.04f) == 1 && g->star_count < MAX_STARS) {
    int i = g->star_count++;
    bk_rng_range(&g->rng, 20, W - 20, &g->stars[i].x);
    bk_rng_range(&g->rng, 2, 5, &g->stars[i].speed);
    g->stars[i].y = -10;
  }

  BkSurface *screen = NULL;
  bk_display_surface(window, &screen);
  bk_surface_fill(screen, 0x10121cff);
  int kept = 0;
  for (int i = 0; i < g->star_count; i++) {
    float x = g->stars[i].x, y = g->stars[i].y += g->stars[i].speed;
    if (y > H - 42 && y < H - 16 && fabsf(x - g->paddle_x) < PADDLE_W / 2 + 8) {
      g->score++;
    } else if (y <= H + 10) {
      bk_draw_circle(screen, (int)x, (int)y, 7, 0xffdc5aff);
      g->stars[kept++] = g->stars[i];
    }
  }
  g->star_count = kept;
  bk_draw_rect(screen, (int)g->paddle_x - PADDLE_W / 2, H - 30, PADDLE_W, 14, 0x50c88cff);
  char line[32];
  snprintf(line, sizeof line, "score %d", g->score);
  bk_font_draw(g->font, screen, S(line), 12, 10, 22.0f, 0xffffffff);
  return 1;
}

int main(void) {
  Game g = {.paddle_x = W / 2};
  const char *bindings = "axis move (deadzone 0.1) = keys left right, keys a d, pad left_x, pads dpad_left dpad_right\n"
                         "button quit = key escape, pad back\n";
  if (bk_actions_new(&g.controls) || bk_actions_load(g.controls, S(bindings))) return 1;
  bk_actions_id(g.controls, S("move"), &g.move);
  bk_actions_id(g.controls, S("quit"), &g.quit);

  BkDisplay *window = NULL;
  if (bk_display_open(W, H, "Catch the stars (with actions)", &window)) {
    fprintf(stderr, "could not open a window\n");
    return 1;
  }
  bk_gamepads_new(&g.pads);
  bk_font_builtin(&g.font);
  bk_rng_init(&g.rng, 1);
  bk_display_run(window, on_event, on_frame, &g, 60);

  bk_font_free(g.font);
  bk_gamepads_free(g.pads);
  bk_actions_free(g.controls);
  bk_display_close(window);
  return 0;
}
```

The pattern is the same in every loop and both kinds of window: give the actions every event, call
`bk_actions_update` once a frame, then read. With the polling loop it looks like this (with a GPU window, the events
come from `bk_gpu_window_poll` and you draw on its canvas; nothing else changes):

```c window
#include <stdio.h>
#include <string.h>
#include <time.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

static void wait_ms(long ms) {
  struct timespec t = {ms / 1000, ms % 1000 * 1000000};
  nanosleep(&t, NULL);
}

int main(void) {
  BkActions *controls = NULL;
  BkGamepads *pads = NULL;
  BkDisplay *window = NULL;
  BkSurface *screen = NULL;
  uint32_t move_x = 0, move_y = 0, grow = 0;
  const char *bindings = "axis move_x = keys left right, keys a d, pad left_x\n"
                         "axis move_y = keys up down, keys w s, pad left_y\n"
                         "button grow = key space, mouse left, pad south\n";
  if (bk_actions_new(&controls) || bk_actions_load(controls, S(bindings))) return 1;
  bk_actions_id(controls, S("move_x"), &move_x);
  bk_actions_id(controls, S("move_y"), &move_y);
  bk_actions_id(controls, S("grow"), &grow);
  if (bk_display_open(480, 320, "Actions in a polling loop", &window)) {
    fprintf(stderr, "could not open a window\n");
    return 1;
  }
  bk_display_surface(window, &screen);
  bk_gamepads_new(&pads);

  float x = 240, y = 160;
  int running = 1;
  while (running) {
    BkInputEvent e;
    BkGamepadEvent pad_event;
    while (bk_display_poll(window, &e) == 1) {
      if (e.kind == BK_EV_QUIT) running = 0;
      bk_actions_handle_event(controls, &e);
    }
    bk_gamepads_update(pads);
    while (bk_gamepads_poll_event(pads, &pad_event) == 1) bk_actions_handle_pad(controls, &pad_event);
    bk_actions_update(controls);

    float dx = 0, dy = 0;
    bk_actions_vector(controls, move_x, move_y, &dx, &dy);  /* never longer than 1: diagonals are not faster */
    x += 4 * dx;
    y += 4 * dy;
    if (bk_actions_pressed(controls, grow) == 1) printf("grow pressed\n");   /* once per press, however long */
    int radius = bk_actions_down(controls, grow) == 1 ? 30 : 18;

    bk_surface_fill(screen, 0x10121cff);
    bk_draw_circle(screen, (int)x, (int)y, radius, 0xf0aa3cff);
    bk_display_flip(window);
    wait_ms(16);
  }
  bk_gamepads_free(pads);
  bk_actions_free(controls);
  bk_display_close(window);
  return 0;
}
```

`bk_actions_pressed` and `bk_actions_released` are 1 for exactly one frame per press and release, even for a tap
shorter than a frame. Losing the window focus releases every key, and a pad that is unplugged releases its controls, so
nothing gets stuck.

### A controls screen

Players like to choose their own controls. The pieces a controls screen needs, with bindings as text ("key space"):

- `bk_actions_label` shows a binding the way the player's pad prints it: "A" on an Xbox pad, "Cross" on a PlayStation
  pad. The kind is the connected pad's `kind` in its `BkGamepadInfo`.
- `bk_actions_listen_for` waits for the player to press something, on any device; `bk_actions_take_listened` gives it
  as a binding. Whatever was used to pick the row is already held, so it is not heard; and the input heard fires
  nothing in the game, so binding Space to "jump" does not make the player jump.
- `bk_actions_conflicts` says which actions already use an input, so the screen can warn and move it.
- `bk_actions_save` and `bk_actions_load` keep the bindings in a file, as text a player could even edit.

This example plays the player's part with made-up input and a virtual pad, so it runs without a window; in a game
the events come from the loop as above.

```c
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

static const char *DEFAULTS = "axis move_x = keys left right, pad left_x\n"
                              "button jump = key space, pad south\n"
                              "button fire = key f, mouse left, pad right_shoulder\n";

static void frame(BkActions *a, BkGamepads *pads) {
  BkGamepadEvent e;
  bk_gamepads_update(pads);
  while (bk_gamepads_poll_event(pads, &e) == 1) bk_actions_handle_pad(a, &e);
  bk_actions_update(a);
}

/* An action's bindings as the player reads them: "Space, A". The library's texts have no ending zero, so it adds it. */
static const char *labels(const BkActions *a, uint32_t id, uint32_t pad_kind) {
  static char all[256];
  uint32_t count = 0;
  size_t at = 0;
  bk_actions_binding_count(a, id, &count);
  for (uint32_t i = 0; i < count; i++) {
    char binding[64], label[64];
    size_t n = 0, m = 0;
    bk_actions_binding(a, id, i, (uint8_t *)binding, sizeof binding, &n);
    bk_actions_label(binding, n, pad_kind, (uint8_t *)label, sizeof label, &m);
    at += (size_t)snprintf(all + at, sizeof all - at, "%s%.*s", i ? ", " : "", (int)m, label);
    if (at >= sizeof all) break;
  }
  if (count == 0) all[0] = 0;
  return all;
}

int main(void) {
  BkActions *controls = NULL;
  BkGamepads *pads = NULL;
  uint64_t player_pad = 0;
  if (bk_actions_new(&controls) || bk_actions_load(controls, S(DEFAULTS))) return 1;
  if (bk_gamepads_new_virtual_only(&pads)) return 1;
  bk_gamepads_add_virtual(pads, S("the player's pad"), BK_PAD_KIND_XBOX, &player_pad);
  frame(controls, pads);

  uint32_t pad = 0, count = 0, move_x = 0, jump = 0, fire = 0;
  size_t pad_count = 0;
  BkGamepadInfo info;
  bk_gamepads_pads(pads, &pad, 1, &pad_count);
  uint32_t kind = bk_gamepads_info(pads, pad, &info) == 1 ? info.kind : BK_PAD_KIND_UNKNOWN;
  bk_actions_count(controls, &count);
  for (uint32_t id = 0; id < count; id++) {                 /* the ids go from 0 in the order they were added */
    char name[64];
    size_t n = 0;
    bk_actions_name(controls, id, (uint8_t *)name, sizeof name, &n);
    printf("%-7.*s %s\n", (int)n, name, labels(controls, id, kind));
  }
  bk_actions_id(controls, S("move_x"), &move_x);
  bk_actions_id(controls, S("jump"), &jump);
  bk_actions_id(controls, S("fire"), &fire);

  /* The player picks "jump" and presses F. */
  bk_actions_listen_for(controls, jump);
  bk_actions_handle_input(controls, BK_ACTION_INPUT_KEY, 0, BK_K_F, 1);    /* down */
  bk_actions_handle_input(controls, BK_ACTION_INPUT_KEY, 0, BK_K_F, 0);    /* and up */
  frame(controls, pads);
  char heard[64];                                           /* 64 bytes hold any binding */
  size_t len = 0;
  if (bk_actions_take_listened(controls, (uint8_t *)heard, sizeof heard, &len) != 1) return 1;
  assert(len == 5 && !memcmp(heard, "key f", 5));
  assert(bk_actions_pressed(controls, fire) == 0);          /* heard, and it fired nothing */

  uint32_t users[8];
  size_t clashes = 0;
  bk_actions_conflicts(controls, heard, len, users, 8, &clashes);
  for (size_t i = 0; i < clashes && i < 8; i++) {           /* a real screen would ask; this one moves it */
    if (users[i] == jump) continue;
    printf("%.*s is used by action %u\n", (int)len, heard, users[i]);      /* fire */
    bk_actions_unbind(controls, users[i], heard, len);
  }
  bk_actions_bind(controls, jump, heard, len);
  assert(!strcmp(labels(controls, jump, kind), "Space, A, F"));

  /* Listening for an axis action hears a stick as the whole axis. */
  bk_actions_listen_for(controls, move_x);
  bk_gamepads_virtual_axis(pads, player_pad, BK_PAD_AXIS_RIGHTX, 0.8f);
  frame(controls, pads);
  if (bk_actions_take_listened(controls, (uint8_t *)heard, sizeof heard, &len) != 1) return 1;   /* "pad right_x" */
  bk_actions_clear_bindings(controls, move_x);
  bk_actions_bind(controls, move_x, heard, len);
  assert(!strcmp(labels(controls, move_x, kind), "Right Stick X"));

  /* Keep the player's choice, and load it next time. */
  char text[1024];
  bk_actions_save(controls, (uint8_t *)text, sizeof text, &len);
  assert(len <= sizeof text);                               /* the full length: more than this would be cut */
  FILE *f = fopen("controls.txt", "wb");
  if (!f || fwrite(text, 1, len, f) != len || fclose(f)) return 1;

  BkActions *next_time = NULL;
  f = fopen("controls.txt", "rb");
  if (!f || bk_actions_new(&next_time) || bk_actions_load(next_time, S(DEFAULTS))) return 1;
  len = fread(text, 1, sizeof text, f);
  fclose(f);
  if (bk_actions_load(next_time, text, len)) return 1;
  assert(!strcmp(labels(next_time, jump, kind), "Space, A, F"));

  if (bk_actions_load(next_time, S("button jump = key spcae"))) {          /* a typo in a hand-edited file */
    uint8_t why[256];
    size_t n = bk_last_error_message(why, sizeof why);
    printf("%.*s\n", (int)(n < sizeof why ? n : sizeof why), (const char *)why);   /* names the line */
  }
  assert(!strcmp(labels(next_time, jump, kind), "Space, A, F"));           /* nothing changed */
  bk_actions_free(next_time);
  bk_gamepads_free(pads);
  bk_actions_free(controls);
  return 0;
}
```

`bk_actions_unbind` removes one binding exactly as written. When the clash is part of a binding (one key of a pair such
as `keys a d`, or half of a stick), find the overlapping one with `bk_actions_binding` and remove that.
`python/actions_demo.py` is a complete controls screen: it rebinds with the keyboard, the mouse or a pad, takes an axis
as a stick or as two keys or buttons, asks what to do about a clash, saves, loads and resets to the defaults. The
[reference](reference.md#bindings-text) has the bindings text in full.

### Two players, and shortcuts

For two players on one screen, give each their own set of actions and limit it to their pad. Feed both sets every
event: each reads only its own pad (and the keyboard and mouse, so you can also give one player the keyboard and not
the other).

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

static void frame(BkActions *players[2], BkGamepads *pads) {
  BkGamepadEvent e;
  bk_gamepads_update(pads);
  while (bk_gamepads_poll_event(pads, &e) == 1) {
    /* "Press a button to join" is friendlier; here each new pad goes to the first player without one. */
    for (int i = 0; e.kind == BK_PAD_EV_ADDED && i < 2; i++) {
      uint32_t pad = 0;
      bk_actions_pad(players[i], &pad);
      if (pad == 0 || bk_actions_pad_lost(players[i]) == 1) {
        bk_actions_set_pad(players[i], e.pad);
        break;
      }
    }
    for (int i = 0; i < 2; i++) bk_actions_handle_pad(players[i], &e);
  }
  for (int i = 0; i < 2; i++) bk_actions_update(players[i]);
}

int main(void) {
  const char *text = "button jump = pad south; axis move_x = pad left_x, pads dpad_left dpad_right";
  BkActions *players[2] = {NULL, NULL};
  BkGamepads *pads = NULL;
  uint64_t first = 0, second = 0;
  uint32_t jump = 0;
  for (int i = 0; i < 2; i++)
    if (bk_actions_new(&players[i]) || bk_actions_load(players[i], S(text))) return 1;
  bk_actions_id(players[0], S("jump"), &jump);              /* the same id in both: they loaded the same text */
  if (bk_gamepads_new_virtual_only(&pads)) return 1;        /* a real game: bk_gamepads_new */
  bk_gamepads_add_virtual(pads, S("one"), BK_PAD_KIND_XBOX, &first);       /* stand-ins for two real pads */
  bk_gamepads_add_virtual(pads, S("two"), BK_PAD_KIND_XBOX, &second);

  frame(players, pads);
  bk_gamepads_virtual_button(pads, second, BK_PAD_BUTTON_SOUTH, 1);
  frame(players, pads);
  assert(bk_actions_pressed(players[0], jump) == 0 && bk_actions_pressed(players[1], jump) == 1);

  bk_gamepads_remove_virtual(pads, second);                 /* player 2's pad goes away */
  frame(players, pads);
  assert(bk_actions_pad_lost(players[1]) == 1);             /* show "reconnect", and assign the next pad that joins */
  bk_gamepads_free(pads);
  bk_actions_free(players[0]);
  bk_actions_free(players[1]);
  return 0;
}
```

A set with no pad (0, the default) reads every pad, as before. A pad that comes back has a new id, which is why the
code above hands it out again.

**Shortcuts** such as Ctrl+S are chords: `key ctrl+s`. When the player presses Ctrl+S, the chord wins over a plain
`key s` bound in the same set, so "save" does not also walk backwards; a plain key with no chord on it still fires with
modifiers held, so Shift to run and W to walk work together. Listening hears chords too, and `bk_actions_label` shows
them as "Ctrl+S".

```c
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkActions *editor = NULL;
  uint32_t back = 0, save = 0;
  if (bk_actions_new(&editor)) return 1;
  if (bk_actions_load(editor, S("button back = key s; button save = key ctrl+s; button run = key lshift"))) return 1;
  bk_actions_id(editor, S("back"), &back);
  bk_actions_id(editor, S("save"), &save);
  bk_actions_handle_input(editor, BK_ACTION_INPUT_KEY, 0, BK_K_LCTRL, 1);
  bk_actions_handle_input(editor, BK_ACTION_INPUT_KEY, 0, BK_K_S, 1);
  bk_actions_update(editor);
  assert(bk_actions_pressed(editor, save) == 1 && bk_actions_down(editor, back) == 0);

  char label[64];
  size_t n = 0;
  bk_actions_label(S("key ctrl+s"), BK_PAD_KIND_UNKNOWN, (uint8_t *)label, sizeof label, &n);
  printf("%.*s\n", (int)n, label);                          /* Ctrl+S */
  bk_actions_free(editor);
  return 0;
}
```

That is as far as the C tutorial goes for now. The rest is written for Python: [collision](tutorial.md#13-collision) is
next. From C, the [C guide](c-api.md) has every area with examples ([collision](c-api.md#collision),
[cameras](c-api.md#camera), [tiles](c-api.md#tile-layers), [particles](c-api.md#particles), [the UI](c-api.md#ui), the
entity world and data files), and the other guides show C beside Rust and Python: [audio](audio.md),
[imaging](imaging.md), [the image editor](editor.md), [text](text.md) and [compression](compress.md).

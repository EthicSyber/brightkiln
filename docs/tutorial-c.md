# brightkiln tutorial (C)

This walks you from your first picture to a small game, then shows how to open windows (several of them,
fullscreen, sharp on high-DPI screens), how to draw on the GPU, how to animate, turn and scale sprites, how to read
input through actions, how to make things collide, how to scroll a camera over a tile map, and how to make particle
effects. The same tutorial exists for [Python](tutorial.md) and for [Rust](tutorial-rust.md), with the same chapters.
Chapters 16 to 22 are written for Python only so far; until they are here, the [C guide](c-api.md) shows each area
with examples.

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

## 13. Collision

The games so far have kept things apart with a few comparisons: "is the star below the paddle and within its width?".
That stops working once there are slopes, round things and walls everywhere. The `bk_collide_` calls answer the
questions a game asks of its shapes: do these two overlap, and how; what does this ray meet first; where does this
moving shape first touch something; and, for a character, how far can it move, and does it end up on the floor?

### Shapes and contacts

A `BkCollideShape` is a plain struct, filled by one of the calls that check it: `bk_collide_rect` (x, y, width and
height), `bk_collide_circle` (centre and radius), `bk_collide_polygon` (convex, 3 to 8 points) and
`bk_collide_segment` (a line with no thickness). Coordinates are the screen's, with y down, and points are `BkVec2`s,
two `float`s. `bk_collide_translate` gives a moved copy (or moves the shape itself, given the same pointer twice).

`bk_collide_contact(&a, &b, &contact)` answers 0 when the shapes are apart, or 1 with a `BkCollideContact`: the
`normal`, a unit vector pointing from `a` toward `b`; the `depth`, how far to move `b` along the normal (or `a` against
it) to separate them; and the `points` where they meet. Every shape includes its edge, so shapes that only touch
overlap with depth 0. Like all the yes or no questions here, it returns a negative `BK_ERR_*` if a shape is wrong, so
compare with 1 rather than only testing for "not 0".

```c
#include <assert.h>
#include <math.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkCollideShape wall, ball, away, roof, gem, bounds;
  BkCollideContact hit;
  bk_collide_rect(100, 100, 50, 50, &wall);
  bk_collide_circle((BkVec2){160, 125}, 15, &ball);         /* its left edge at x = 145, inside the wall's at 150 */
  if (bk_collide_contact(&wall, &ball, &hit) != 1) return 1;
  printf("(%g, %g) %g\n", hit.normal.x, hit.normal.y, hit.depth);     /* (1, 0) 5: push the ball 5 pixels right */
  assert(hit.normal.x == 1 && hit.normal.y == 0 && fabsf(hit.depth - 5) < 1e-4f);

  bk_collide_translate(&ball, (BkVec2){5, 0}, &ball);       /* now they only touch */
  assert(bk_collide_contact(&wall, &ball, &hit) == 1 && hit.depth == 0);
  bk_collide_translate(&ball, (BkVec2){0.5f, 0}, &away);
  assert(bk_collide_overlaps(&wall, &away) == 0);

  /* turned 30 degrees clockwise, and a hexagon */
  bk_collide_rotated_rect((BkVec2){300, 100}, (BkVec2){120, 20}, 30, &roof);
  bk_collide_regular((BkVec2){300, 300}, 20, 6, 0, &gem);
  bk_collide_aabb(&gem, &bounds);                           /* the upright rectangle round it, as a shape */
  printf("the roof's first corner: (%g, %g)\n", roof.points[0].x, roof.points[0].y);
  return bk_collide_overlaps(&bounds, &gem) == 1 ? 0 : 1;
}
```

### Rays

`bk_collide_raycast(&shape, from, to, &hit)` follows the segment from `from` to `to` and gives the first
`BkCollideRayHit`: `t` (0 at `from`, 1 at `to`), the `point` and the surface's `normal`, facing back toward the start.
Line of sight, a laser, or "what is under the mouse" are rays.

```c
#include <assert.h>
#include "brightkiln.h"

int main(void) {
  BkCollideShape wall;
  BkCollideRayHit hit;
  BkVec2 start = {0, 100};
  bk_collide_rect(200, 0, 20, 400, &wall);
  if (bk_collide_raycast(&wall, start, (BkVec2){400, 100}, &hit) != 1) return 1;
  assert(hit.point.x == 200 && hit.point.y == 100 && hit.normal.x == -1 && hit.t == 0.5f);
  assert(bk_collide_raycast(&wall, start, (BkVec2){150, 100}, &hit) == 0);    /* stops short */
  return 0;
}
```

### A world of shapes: the grid

A game has many shapes, and testing every one against every other gets slow. A `BkCollideGrid` files each shape
under the square cells it covers, so a question only looks at the shapes nearby. `bk_collide_grid_insert` gives an id
(a number from 1 up, never reused) and keeps a `uint64_t` of yours with the shape, here what kind of thing it is.

Lists come into an array of yours: the call writes at most as many ids as you say fit, and tells you how many there
are, which may be more. They are sorted by id, so the same world always gives the same answers. The queries take the
id of a shape to ignore (0 for none) and a mask of layers to look at (`BK_COLLIDE_ALL_LAYERS`, until the section on
layers below).

```c
#include <assert.h>
#include "brightkiln.h"

enum { WALL = 1, COIN = 2 };
#define ALL BK_COLLIDE_ALL_LAYERS

int main(void) {
  BkCollideGrid *world = NULL;
  BkCollideShape s;
  uint32_t ground = 0, coins[3], ids[8];
  size_t n = 0;
  if (bk_collide_grid_new(64, &world)) return 1;            /* cells about the size of a typical shape work well */
  bk_collide_rect(0, 400, 640, 40, &s);
  bk_collide_grid_insert(world, &s, WALL, &ground);
  for (int i = 0; i < 3; i++) {
    bk_collide_circle((BkVec2){100.0f + 100 * i, 380}, 8, &s);
    bk_collide_grid_insert(world, &s, COIN, &coins[i]);
  }

  bk_collide_grid_query_point(world, (BkVec2){200, 380}, 0, ALL, ids, 8, &n);
  assert(n == 1 && ids[0] == coins[1]);                     /* the shapes holding a point */
  bk_collide_grid_query_aabb(world, 90, 370, 120, 20, ids, 8, &n);
  assert(n == 2 && ids[0] == coins[0]);                     /* those whose boxes overlap a rectangle */
  bk_collide_grid_pairs(world, NULL, 0, &n);
  assert(n == 0);                                           /* no two shapes overlap */

  BkCollideShape hand;
  bk_collide_circle((BkVec2){205, 385}, 10, &hand);
  bk_collide_grid_query_shape(world, &hand, 0, ALL, ids, 8, &n);
  for (size_t i = 0; i < n && i < 8; i++) {
    uint64_t kind = 0;
    bk_collide_grid_user_data(world, ids[i], &kind);
    if (kind == COIN) bk_collide_grid_remove(world, ids[i], NULL);     /* picked up */
  }
  bk_collide_grid_ids(world, ids, 8, &n);
  assert(n == 3 && ids[0] == ground && ids[1] == coins[0] && ids[2] == coins[2]);

  uint32_t first = 0;                                       /* the first shape along a ray; NULL: not how it was hit */
  bk_collide_grid_raycast(world, (BkVec2){0, 380}, (BkVec2){640, 380}, 0, ALL, &first, NULL);
  assert(first == coins[0]);
  bk_collide_grid_free(world);
  return 0;
}
```

### Moving a character: move-and-slide

To move a player, don't just add the velocity to its position and then fix overlaps: a fast player would go through
a thin wall. `bk_collide_grid_move_and_slide` sweeps a shape along a motion, stops it a hair (the `skin`, 0.01 pixel)
short of whatever it meets, and slides it along that surface for the rest of the way, the way a player slides along a
wall or walks up a gentle slope. It fills a `BkSlideResult`: `delta`, how far the shape went (move your shape by it),
and whether it hit floor, wall or ceiling; the hits themselves come as a list. A hit is floor when its normal is within
45 degrees of up, ceiling when it is within that of down, and wall otherwise (`BkSlideOptions` changes that; `NULL`
means the defaults).

The grid is not changed: the player's own shape is in the grid too (so bullets and rays can hit it), so move it
yourself, and pass its id as the one to ignore so the player does not collide with itself. Last, `bk_collide_clip` takes
out the part of the velocity pushing into what was hit: standing builds up no falling speed, and a ceiling stops a
jump.

```c window
#include <math.h>
#include <stdio.h>
#include "brightkiln.h"

#define W 640
#define H 400
#define DT (1 / 60.0f)

typedef struct {
  BkCollideGrid *world;
  uint32_t player;
  BkVec2 v;                                                 /* the player's velocity */
  int on_floor;
} Game;

static int held(const BkDisplay *window, int32_t a, int32_t b) {
  return bk_display_key_down(window, a) == 1 || bk_display_key_down(window, b) == 1;
}

static int32_t on_frame(void *user, BkDisplay *window) {
  Game *g = user;
  g->v.x = 220.0f * (held(window, BK_K_RIGHT, BK_K_D) - held(window, BK_K_LEFT, BK_K_A));
  if (g->on_floor && bk_display_key_down(window, BK_K_SPACE) == 1) g->v.y = -520;   /* jump */
  g->v.y = fminf(g->v.y + 1400 * DT, 800);                  /* gravity, with a top speed */

  BkCollideShape shape;
  BkSlideResult r;
  BkSlideHit hits[8];
  size_t hit_count = 0;
  bk_collide_grid_get(g->world, g->player, &shape);
  if (bk_collide_grid_move_and_slide(g->world, &shape, (BkVec2){g->v.x * DT, g->v.y * DT}, NULL, g->player,
                                     BK_COLLIDE_ALL_LAYERS, &r, hits, 8, &hit_count))
    return 0;
  if (hit_count > 8) hit_count = 8;
  bk_collide_grid_translate(g->world, g->player, r.delta);
  bk_collide_clip(hits, hit_count, g->v, &g->v);
  g->on_floor = r.on_floor == 1;

  BkSurface *screen = NULL;
  uint32_t ids[16];
  size_t n = 0;
  bk_display_surface(window, &screen);
  bk_surface_fill(screen, 0x10121cff);
  bk_collide_grid_ids(g->world, ids, 16, &n);
  for (size_t i = 0; i < n && i < 16; i++) {
    bk_collide_grid_get(g->world, ids[i], &shape);
    BkVec2 *p = shape.points;                               /* a rectangle's are its top-left and bottom-right */
    if (shape.kind == BK_COLLIDE_POLYGON) {
      int32_t xy[2 * BK_COLLIDE_MAX_POLYGON_POINTS];
      for (uint32_t k = 0; k < shape.count; k++) xy[2 * k] = (int32_t)p[k].x, xy[2 * k + 1] = (int32_t)p[k].y;
      bk_draw_polygon(screen, xy, shape.count, 0x3c4664ff);
    } else {
      bk_draw_rect(screen, (int)p[0].x, (int)p[0].y, (int)(p[1].x - p[0].x), (int)(p[1].y - p[0].y),
                   ids[i] == g->player ? 0xf0aa3cff : 0x3c4664ff);
    }
  }
  for (size_t i = 0; i < hit_count; i++) {                  /* where the player touched, and the normal there */
    BkVec2 at = hits[i].point, out = hits[i].normal;
    bk_draw_line(screen, (int)at.x, (int)at.y, (int)(at.x + out.x * 20), (int)(at.y + out.y * 20), 0x78e68cff);
  }
  return 1;
}

int main(void) {
  Game g = {0};
  BkDisplay *window = NULL;
  if (bk_display_open(W, H, "Move and slide", &window)) {
    fprintf(stderr, "could not open a window\n");
    return 1;
  }
  const BkVec2 slope[] = {{150, 360}, {290, 280}, {330, 280}, {330, 360}};        /* 30 degrees */
  BkCollideShape level[5], player;
  uint32_t id = 0;
  bk_collide_rect(0, 360, W, 40, &level[0]);
  bk_collide_rect(0, 0, 20, 360, &level[1]);
  bk_collide_rect(W - 20, 0, 20, 360, &level[2]);
  bk_collide_rect(380, 300, 120, 20, &level[3]);            /* a ledge */
  bk_collide_polygon(slope, 4, &level[4]);
  if (bk_collide_grid_new(64, &g.world)) return 1;
  for (int i = 0; i < 5; i++) bk_collide_grid_insert(g.world, &level[i], 0, &id);
  bk_collide_rect(60, 200, 24, 36, &player);
  bk_collide_grid_insert(g.world, &player, 0, &g.player);

  bk_display_run(window, NULL, on_frame, &g, 60);
  bk_collide_grid_free(g.world);
  bk_display_close(window);
  return 0;
}
```

Two things this small version leaves out, which `python/collide_demo.py` shows. Standing on a slope, gravity pulls
the player a little into it each frame and the slide turns that into creeping down the slope; the demo keeps a
standing player on the ground with a short cast straight down instead of gravity. And a slide turns walking into a
too-steep slope into climbing it slowly; the demo walks with a plain cast there, which just stops.

Seen from above, there is no gravity, no floor and no ceiling: move in any direction and slide along whatever is in
the way, and treat every hit as a wall (the floor flags then mean nothing). This is all a top-down game needs:

```c
#include <assert.h>
#include "brightkiln.h"

int main(void) {
  BkCollideGrid *room = NULL;
  BkCollideShape s, player;
  uint32_t id = 0;
  if (bk_collide_grid_new(64, &room)) return 1;
  bk_collide_rect(100, 0, 20, 300, &s);                     /* a wall */
  bk_collide_grid_insert(room, &s, 0, &id);
  bk_collide_circle((BkVec2){60, 200}, 20, &s);             /* a pillar */
  bk_collide_grid_insert(room, &s, 0, &id);

  bk_collide_circle((BkVec2){80, 50}, 10, &player);
  BkVec2 step = {200 / 60.0f, 200 / 60.0f};                 /* right and down at 200 pixels a second */
  for (int i = 0; i < 60; i++) {                            /* for one second */
    BkSlideResult r;
    size_t hits = 0;                                        /* no array for the hits: just how many */
    if (bk_collide_grid_move_and_slide(room, &player, step, NULL, 0, BK_COLLIDE_ALL_LAYERS, &r, NULL, 0, &hits))
      return 1;
    bk_collide_translate(&player, r.delta, &player);
  }
  BkVec2 at;
  size_t inside = 0;
  bk_collide_center(&player, &at);
  assert(at.x > 89.9f && at.x < 90 && at.y > 100);          /* stopped by the wall, slid down along it */
  bk_collide_grid_query_shape(room, &player, 0, BK_COLLIDE_ALL_LAYERS, NULL, 0, &inside);
  assert(inside == 0);                                      /* and never ends up inside anything */
  bk_collide_grid_free(room);
  return 0;
}
```

### Fast things: swept casts

A bullet that moves 15 pixels a frame jumps over a 10 pixel wall if you only test where it is each frame. Ask where
it first touches something along the way instead: `bk_collide_grid_cast` answers 1 with the id and `BkCollideCastHit`
of the first shape met, with `t` the fraction of the motion it got through, or 0.

```c
#include <assert.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkCollideGrid *world = NULL;
  BkCollideShape wall, bullet;
  uint32_t thin = 0, id = 0;
  if (bk_collide_grid_new(64, &world)) return 1;
  bk_collide_rect(100, 0, 4, 200, &wall);
  bk_collide_grid_insert(world, &wall, 0, &thin);

  bk_collide_circle((BkVec2){50, 100}, 3, &bullet);
  BkVec2 step = {900 / 60.0f, 0};                           /* 15 pixels a frame */
  BkCollideCastHit hit;
  int found = 0;
  for (int frame = 0; frame < 10; frame++) {
    found = bk_collide_grid_cast(world, &bullet, step, 0, BK_COLLIDE_ALL_LAYERS, &id, &hit) == 1;
    if (found) {
      printf("frame %d: hit %u at (%g, %g)\n", frame, id, hit.point.x, hit.point.y);   /* frame 3: 1, (100, 100) */
      break;
    }
    bk_collide_translate(&bullet, step, &bullet);
  }
  assert(found && id == thin && hit.normal.x == -1);
  bk_collide_grid_free(world);
  return 0;
}
```

### Layers and masks: who meets whom

Bullets should fly through coins, and ghosts through walls. Every shape is on one or more layers (a bit set, at first
`BK_COLLIDE_DEFAULT_LAYER`, which is 1) and has a mask of the layers it meets (at first `BK_COLLIDE_ALL_LAYERS`). Two
shapes meet only if each one's mask holds a layer of the other: `a.mask & b.layer` and `b.mask & a.layer` are both
nonzero. That decides `bk_collide_grid_pairs` and `bk_collide_grid_contacts`. The mask that queries, casts and slides
take works alike: only shapes on a layer in it are looked at, and the ignored shape's own mask applies as well, so a
moving shape that ignores itself sees only what it meets.

```c
#include <assert.h>
#include "brightkiln.h"

enum { WALLS = 1, PLAYER = 2, COINS = 4 };                  /* one bit each */

int main(void) {
  BkCollideGrid *world = NULL;
  BkCollideShape s, bullet;
  uint32_t wall = 0, coin = 0, id = 0;
  if (bk_collide_grid_new(64, &world)) return 1;
  bk_collide_rect(300, 0, 20, 400, &s);
  bk_collide_grid_insert(world, &s, 0, &wall);
  bk_collide_circle((BkVec2){200, 100}, 8, &s);
  bk_collide_grid_insert(world, &s, 0, &coin);
  bk_collide_grid_set_layers(world, wall, WALLS, BK_COLLIDE_ALL_LAYERS);
  bk_collide_grid_set_layers(world, coin, COINS, PLAYER);   /* coins only notice the player */

  bk_collide_circle((BkVec2){50, 100}, 3, &bullet);
  BkVec2 motion = {400, 0};
  bk_collide_grid_cast(world, &bullet, motion, 0, WALLS, &id, NULL);     /* bullets see walls, not coins */
  assert(id == wall);
  bk_collide_grid_cast(world, &bullet, motion, 0, BK_COLLIDE_ALL_LAYERS, &id, NULL);
  assert(id == coin);                                       /* with every layer, the coin is first */
  bk_collide_grid_free(world);
  return 0;
}
```

### Rigid bodies: the World

So far, nothing moved unless you moved it. A `BkPhysicsWorld` adds bodies that move themselves: crates that fall and
stack, balls that bounce, things that get knocked about. It is a grid with physics on top (it has the grid's queries,
casts and slide, as `bk_physics_world_...`), stepped at a fixed rate, and each body is one of three kinds:

- `BK_BODY_STATIC`: level geometry. It never moves.
- `BK_BODY_KINEMATIC`: moves only by the velocity you give it, pushes dynamic bodies and is never pushed back. Moving
  platforms and characters are kinematic.
- `BK_BODY_DYNAMIC`: falls with gravity, bounces, rubs, and is pushed by everything else.

Describe a body in a `BkBodyDef`: `bk_body_def_defaults` fills it for a kind and a shape, then you change its
`restitution` (bounciness, 0 to 1), `friction` (0 for ice), `gravity_scale`, `sensor`, layers or `user_data` (a number
of yours). `bk_physics_world_add` gives the body's id, which every other call takes: `bk_physics_world_position` (the
shape's centre), `_velocity`, `_shape`, `_mass`, `_material` and their setters. They answer 1, or 0 for a body that is
gone. Bodies do not rotate: a crate stays upright.

```c
#include <assert.h>
#include <math.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkPhysicsWorld *world = NULL;
  BkCollideShape s;
  BkBodyDef def;
  uint32_t ground = 0, box = 0, ball = 0;
  if (bk_physics_world_new(64, &world)) return 1;           /* gravity (0, 980) by default: down the screen */
  bk_collide_rect(0, 400, 640, 40, &s);                     /* the floor, its top at y = 400 */
  bk_body_def_defaults(&def, BK_BODY_STATIC, &s);
  bk_physics_world_add(world, &def, &ground);
  bk_collide_rect(100, 300, 40, 40, &s);                    /* a crate */
  bk_body_def_defaults(&def, BK_BODY_DYNAMIC, &s);
  def.friction = 0.6f;
  bk_physics_world_add(world, &def, &box);
  bk_collide_circle((BkVec2){300, 100}, 15, &s);
  bk_body_def_defaults(&def, BK_BODY_DYNAMIC, &s);
  def.restitution = 0.7f;
  bk_physics_world_add(world, &def, &ball);
  float mass = 0, ball_mass = 0;
  bk_physics_world_mass(world, box, &mass);
  bk_physics_world_mass(world, ball, &ball_mass);
  printf("%g %g\n", mass, ball_mass);                       /* 1600 706.858: area times density (1) */

  int bounced = 0;
  BkVec2 at, v;
  for (int frame = 0; frame < 300; frame++) {               /* five seconds at 60 frames a second */
    bk_physics_world_step(world, 1 / 60.0f, NULL);
    bk_physics_world_velocity(world, ball, &v);
    if (v.y < 0) bounced = 1;
  }
  assert(bounced);
  bk_physics_world_position(world, box, &at);
  assert(fabsf(at.y - 380) < 0.5f);                         /* resting on the floor */
  bk_physics_world_position(world, ball, &at);
  assert(fabsf(at.y - 385) < 0.5f);                         /* bounced, then settled */
  bk_physics_world_apply_impulse(world, box, (BkVec2){mass * 300, 0});    /* a kick: 300 pixels a second, right */
  bk_physics_world_step(world, 1 / 60.0f, NULL);
  bk_physics_world_velocity(world, box, &v);
  assert(v.x > 250);                                        /* friction already slowing it */
  bk_physics_world_free(world);
  return 0;
}
```

#### Stepping

`bk_physics_world_step` takes the frame's time and runs as many fixed steps (1/60 s by default) as that adds up to,
saving the rest for the next frame, so the physics behaves the same at any frame rate. It runs at most `max_substeps`
(8) in one call and drops the time beyond that, so a long stall does not freeze the game while it catches up.
`bk_physics_world_alpha` says how far the saved-up time is into the next step; to draw smoothly when the frame rate and
step rate differ, draw each body at `previous + (current - previous) * alpha`. A game that already runs its own fixed
step, as the collision demo does, calls `bk_physics_world_step_once` once per tick instead.

`bk_physics_world_apply_impulse` changes a dynamic body's velocity at once (a hit, a jump);
`bk_physics_world_apply_force` pushes through the fixed steps of the next `bk_physics_world_step` (wind, a thruster:
call it every frame). The same calls in the same order give the same world, bit for bit, on the same machine.

#### Contacts, sensors and events

`bk_physics_world_contacts` lists what touched in the last fixed step: `BkBodyContact`s with the two bodies, the
`contact` (its normal points from `a` to `b`, so a floor `a` under a crate `b` gives `(0, -1)`), and the impulses the
solver used, large for a landing. `bk_physics_world_events` lists what started and stopped touching: a
`BkContactEvent` has `a`, `b` and `begin`. A sensor body is reported like any other and pushes nothing, which makes
pickups, triggers and damage zones.

```c
#include <assert.h>
#include "brightkiln.h"

enum { PLAYER = 2, COINS = 4 };

int main(void) {
  BkPhysicsWorld *world = NULL;
  BkCollideShape s;
  BkBodyDef def;
  uint32_t coin = 0, hero = 0;
  if (bk_physics_world_new(64, &world)) return 1;
  bk_physics_world_set_gravity(world, (BkVec2){0, 0});      /* seen from above: nothing falls */
  bk_collide_circle((BkVec2){200, 100}, 8, &s);
  bk_body_def_defaults(&def, BK_BODY_STATIC, &s);
  def.sensor = 1;
  def.layer = COINS;
  def.mask = PLAYER;
  bk_physics_world_add(world, &def, &coin);
  bk_collide_circle((BkVec2){100, 100}, 12, &s);
  bk_body_def_defaults(&def, BK_BODY_KINEMATIC, &s);
  def.velocity.x = 240;
  def.layer = PLAYER;
  bk_physics_world_add(world, &def, &hero);

  int coins = 0;
  for (int frame = 0; frame < 60; frame++) {
    BkContactEvent events[8];
    size_t n = 0;
    bk_physics_world_step(world, 1 / 60.0f, NULL);
    bk_physics_world_events(world, events, 8, &n);
    for (size_t i = 0; i < n && i < 8; i++) {
      if (events[i].begin && (events[i].a == coin || events[i].b == coin)) {
        coins++;
        bk_physics_world_remove(world, coin, NULL);         /* collected */
      }
    }
  }
  BkVec2 at;
  bk_physics_world_position(world, hero, &at);
  assert(coins == 1 && bk_physics_world_contains(world, coin) == 0);
  assert(at.x > 330);                                       /* the sensor never slowed the hero down */
  bk_physics_world_free(world);
  return 0;
}
```

`bk_physics_world_remove` reports no end event for the contacts the body had: you removed it, so you already know.

#### A character in a world

A character should not be a dynamic body: it would be shoved by every crate and bounce off slopes. Make it kinematic
and move it with `bk_physics_world_move_and_slide`, exactly like the grid's slide in the section above: the body passes
through itself and only bodies on a layer in the mask stop it. The slide does not move the body. Set its position
yourself and, for the step, give it the velocity of that move so the solver sees it coming and pushes the crates it
walks into. Leave the crates out of the slide's mask and the character walks through them, shoving them along.

```c
#include <assert.h>
#include "brightkiln.h"

enum { LEVEL = 1, HERO = 2, CRATES = 4 };

static uint32_t add(BkPhysicsWorld *world, uint32_t kind, float x, float y, float w, float h, uint32_t layer) {
  BkCollideShape s;
  BkBodyDef def;
  uint32_t id = 0;
  bk_collide_rect(x, y, w, h, &s);
  bk_body_def_defaults(&def, kind, &s);
  def.layer = layer;
  bk_physics_world_add(world, &def, &id);
  return id;
}

int main(void) {
  const float step = 1 / 60.0f;                             /* the world's own fixed step */
  BkPhysicsWorld *world = NULL;
  if (bk_physics_world_new(64, &world)) return 1;
  add(world, BK_BODY_STATIC, 0, 400, 640, 40, LEVEL);
  uint32_t hero = add(world, BK_BODY_KINEMATIC, 100, 364, 24, 36, HERO);
  uint32_t box = add(world, BK_BODY_DYNAMIC, 160, 370, 30, 30, CRATES);

  BkVec2 at, box_at;
  for (int frame = 0; frame < 60; frame++) {                /* walk right for a second */
    BkSlideResult r;
    size_t hits = 0;                                        /* the floor and walls stop it; crates do not */
    if (bk_physics_world_move_and_slide(world, hero, (BkVec2){200 * step, 0}, NULL, LEVEL, &r, NULL, 0, &hits) != 1)
      return 1;
    bk_physics_world_position(world, hero, &at);
    BkVec2 v = {r.delta.x / step, r.delta.y / step};        /* the step moves it by exactly that much */
    bk_physics_world_set_velocity(world, hero, v);
    bk_physics_world_step_once(world);
    at.x += r.delta.x;                                      /* and put it exactly where the slide said */
    at.y += r.delta.y;
    bk_physics_world_set_position(world, hero, at);
  }
  bk_physics_world_position(world, box, &box_at);
  assert(at.x > 300);                                       /* walked on through */
  assert(box_at.x > at.x + 20);                             /* with the crate shoved along in front */
  bk_physics_world_free(world);
  return 0;
}
```

The collision demo does this for its platformer and its top-down room, and adds a moving platform (kinematic too),
coins (sensors) and bullets whose cast mask leaves out the coins and the player.

### Pitfalls

- y grows downwards, so up is `(0, -1)` and a floor's normal points up the screen: `(0, -1)`.
- A contact's normal points from the first shape to the second: it is the way to push the second one out.
- Pass the moving shape's own id as the one to ignore, or it hits itself and goes nowhere.
- `bk_collide_grid_move_and_slide` does not move anything in the grid: translate the shape by `delta` yourself.
- A list's count is how many there are, not how many were written: stop a loop at the size of your array too.
- Ids are never reused, even after `bk_collide_grid_clear`: an old id never names a new shape, so calls with a stale
  id just answer 0.
- Shapes that only touch overlap with depth 0; the slide keeps a 0.01 pixel skin, so a player standing on the floor
  does not overlap it.
- Layers are bits: give each kind of thing its own (1, 2, 4, 8, ...) and combine them with `|`. Both masks must agree
  for two shapes to meet.
- A physics world's bodies do not rotate, and a dynamic body needs an area (or a mass): a dynamic segment without a
  mass is refused.
- `bk_physics_world_step` drops the time beyond `max_substeps` steps, so after a stall things do not jump far ahead.
- A static body never moves by itself: `bk_physics_world_set_velocity` on one answers 0. Use a kinematic body for
  anything that moves on a path.
- Teleporting a body with `bk_physics_world_set_position` keeps its velocity; set that to zero too if it should arrive
  still.
- Pairs of static bodies are never reported by `bk_physics_world_contacts`: level pieces that overlap are fine.

`python3 python/collide_demo.py` puts all of this together: a platformer and a top-down room (Tab switches; F1 shows
the grid cells, outlines, contacts and normals). B drops crates and balls into the world, coins are sensors, and the
player is a kinematic body moved with move-and-slide that pushes the crates it walks into.

## 14. Camera and tilemaps

So far the screen has been the world: a point at (100, 50) was drawn at pixel (100, 50). A level bigger than the
window needs a camera to decide which part of the world shows, and a grid of tiles to build the level from.

### The camera

A `BkCamera` draws into a screen rectangle, its viewport. It shows the world point that is its centre at the
viewport's middle, its zoom being screen pixels per world unit. `bk_camera_world_to_screen` and
`bk_camera_screen_to_world` convert, and `bk_camera_visible_world` is the part of the world on screen now. A new camera
shows world point (width / 2, height / 2) at the middle, so the world and the viewport agree until it moves.

```c
#include <assert.h>
#include "brightkiln.h"

int main(void) {
  BkCamera *cam = NULL;
  BkVec2 p;
  BkAabb seen;
  if (bk_camera_new((BkRect){0, 40, 320, 180}, &cam)) return 1;   /* a 320 x 180 view, 40 pixels down the screen */
  bk_camera_set_center(cam, (BkVec2){1000, 300});           /* look at this world point */
  bk_camera_world_to_screen(cam, (BkVec2){1000, 300}, &p);
  assert(p.x == 160 && p.y == 130);                         /* the viewport's middle */
  bk_camera_set_zoom(cam, 2);                               /* twice as big: the view shows half as much */
  bk_camera_visible_world(cam, &seen);
  assert(seen.max.x - seen.min.x == 160 && seen.max.y - seen.min.y == 90);
  bk_camera_scroll(cam, (BkVec2){10, 0});                   /* ten world units to the right */
  bk_camera_screen_to_world(cam, (BkVec2){160, 130}, &p);
  assert(p.x == 1010 && p.y == 300);
  bk_camera_free(cam);
  return 0;
}
```

Set the target's clip to the viewport before drawing through the camera, so nothing spills outside it.

### Bounds and pixel snapping

`bk_camera_set_bounds` keeps the view inside a world rectangle, usually the level's. On an axis where the level is
smaller than the view, the view is centred on it instead. Pixel snapping (on by default) rounds the drawing origin, the
screen point that world (0, 0) lands on, to whole pixels, so scrolling pixel art moves by whole pixels and does not
shimmer. Snapping never shows anything outside the bounds.

```c
#include <assert.h>
#include <math.h>
#include "brightkiln.h"

int main(void) {
  BkCamera *cam = NULL;
  BkVec2 p;
  BkAabb level = {{0, 0}, {2000, 120}};                     /* a long, low level: its corners */
  if (bk_camera_new((BkRect){0, 0, 320, 180}, &cam)) return 1;
  bk_camera_set_bounds(cam, &level);
  bk_camera_set_center(cam, (BkVec2){-500, 0});             /* asks for too far left and up */
  bk_camera_center(cam, &p);
  assert(p.x == 160 && p.y == 60);                          /* left edge on the level; centred up and down */
  bk_camera_set_center(cam, (BkVec2){400.3f, 60});
  bk_camera_origin(cam, &p);
  assert(p.x == -240 && p.y == 30);                         /* snapped: 160 - 400.3 is -240.3, rounded */
  bk_camera_set_pixel_snap(cam, 0);
  bk_camera_origin(cam, &p);
  assert(fabsf(p.x + 240.3f) < 1e-3f);
  bk_camera_free(cam);
  return 0;
}
```

### Following

`bk_camera_follow` tells the camera where the player is, and `bk_camera_update` moves it. Call both every step. With a
dead zone, the player can move around the middle of the view without the camera moving at all; the camera moves only
when the player pushes past the zone's edge. With a follow speed, it catches up smoothly instead of at once: each
update moves it speed times `dt` of the way, never past the target. A dead zone a little narrower than the jump height
keeps the view still while the player hops on the spot.

```c
#include <assert.h>
#include <math.h>
#include "brightkiln.h"

int main(void) {
  BkCamera *cam = NULL;
  BkVec2 player = {0, 0}, centre;
  if (bk_camera_new((BkRect){0, 0, 320, 180}, &cam)) return 1;
  bk_camera_set_center(cam, player);
  bk_camera_set_dead_zone(cam, (BkVec2){64, 32});           /* 32 either side, 16 above and below */
  bk_camera_set_follow_speed(cam, 10);
  for (int i = 0; i < 60; i++) {                            /* run right at 2 units a step for a second */
    player.x += 2;
    bk_camera_follow(cam, player);
    bk_camera_update(cam, 1 / 60.0f);
  }
  bk_camera_center(cam, &centre);
  assert(player.x - centre.x > 32 && player.x - centre.x < 45);   /* past the dead zone's edge, catching up */
  for (int i = 0; i < 120; i++) {                           /* stand still: it settles on the edge */
    bk_camera_follow(cam, player);
    bk_camera_update(cam, 1 / 60.0f);
  }
  bk_camera_center(cam, &centre);
  assert(fabsf(player.x - centre.x - 32) < 0.01f);
  bk_camera_free(cam);
  return 0;
}
```

### Zoom

`bk_camera_zoom_about` changes the zoom while keeping the world point under a screen point where it is: pass the mouse
position for wheel zoom, the way maps do. Plain `bk_camera_set_zoom` keeps the centre instead. Zooms are held between
1/1024 and 1024. With bounds, the view can't zoom out past the level, so the bounds win over the point when they
disagree.

```c
#include <assert.h>
#include "brightkiln.h"

int main(void) {
  BkCamera *cam = NULL;
  BkVec2 mouse = {50, 40}, before, after;
  float zoom = 0;
  if (bk_camera_new((BkRect){0, 0, 400, 300}, &cam)) return 1;
  bk_camera_screen_to_world(cam, mouse, &before);
  bk_camera_zoom_about(cam, mouse, 3);
  bk_camera_screen_to_world(cam, mouse, &after);
  bk_camera_zoom(cam, &zoom);
  assert(after.x == before.x && after.y == before.y && zoom == 3);
  bk_camera_free(cam);
  return 0;
}
```

### Shake

`bk_camera_shake(cam, amplitude, duration, frequency)` wobbles the view by up to `amplitude` pixels for `duration`
seconds, `frequency` times a second (20 suits a thump). It fades with the square of the time left, so it starts with a
jolt and dies away. It comes from seeded noise, not the clock: call `bk_camera_set_shake_seed`, and the same calls give
the same shake every run, which keeps replays and tests honest. A weaker shake than the one running is ignored, so a
small bump can't cut short a big one. `bk_camera_shake_offset` is the wobble now; the origin and everything drawn
through the camera include it.

```c
#include <assert.h>
#include <math.h>
#include "brightkiln.h"

static BkVec2 shaken(uint32_t seed) {
  BkCamera *cam = NULL;
  BkVec2 offset = {0, 0};
  if (bk_camera_new((BkRect){0, 0, 320, 180}, &cam)) return offset;
  bk_camera_set_shake_seed(cam, seed);
  bk_camera_shake(cam, 8, 0.4f, 20);                        /* a hard landing */
  bk_camera_update(cam, 0.1f);
  assert(bk_camera_is_shaking(cam) == 1);
  bk_camera_shake_offset(cam, &offset);
  bk_camera_free(cam);
  return offset;
}

int main(void) {
  BkVec2 a = shaken(42), b = shaken(42);
  assert(fabsf(a.x) <= 8 && fabsf(a.y) <= 8);
  assert(a.x == b.x && a.y == b.y);                         /* the same seed, the same shake */
  return 0;
}
```

### Sprites through the camera

`bk_camera_place` works out how to draw an image at a world point: it gives the position and options for
`bk_surface_blit_ex`, with the pivot on the point and the zoom multiplied into the scale. It answers 0 when no part of
the image can show, so off-screen sprites cost nothing.

```c
#include <assert.h>
#include "brightkiln.h"

int main(void) {
  BkSurface *coin = NULL, *screen = NULL;
  BkCamera *cam = NULL;
  BkRect view = {0, 0, 320, 180};
  if (bk_surface_new(12, 12, &coin) || bk_surface_new(320, 180, &screen) || bk_camera_new(view, &cam)) return 1;
  bk_draw_circle(coin, 6, 6, 6, 0xffd23cff);
  bk_camera_set_zoom(cam, 2);
  bk_surface_set_clip(screen, view.x, view.y, view.w, view.h);

  BkBlitOptions centred, placed;
  bk_blit_options_init(&centred);
  centred.pivot_x = centred.pivot_y = 6;
  const BkVec2 coins[] = {{150, 80}, {170, 95}, {5000, 80}};
  int drawn = 0;
  for (int i = 0; i < 3; i++) {
    float x = 0, y = 0;
    if (bk_camera_place(cam, 12, 12, coins[i], &centred, &x, &y, &placed) == 1) {
      bk_surface_blit_ex(screen, coin, x, y, &placed);
      drawn++;
    }
  }
  assert(drawn == 2);                                       /* the far coin was skipped */
  bk_camera_free(cam);
  bk_surface_free(screen);
  bk_surface_free(coin);
  return 0;
}
```

### Tiles and tile ids

A `BkTileLayer` is a grid of tile ids: `bk_tile_layer_new` makes an empty one, and `bk_tile_layer_get`, `_set`,
`_fill_rect` and `_clear` work on the cells. Id 0 is an empty cell, and id n shows frame n - 1 of the tile set. Three
high bits turn the tile without needing more frames: `BK_TILE_FLIP_X` mirrors it left to right, `BK_TILE_FLIP_Y` top to
bottom, and `BK_TILE_DIAG` mirrors it across its main diagonal (before the flips). `bk_tile_id` builds an id from a
frame number and flags, and `bk_tile_frame` reads the frame back. The quarter turns combine `BK_TILE_DIAG` with a flip:

| Tile | Flags |
|---|---|
| a quarter turn clockwise | `BK_TILE_DIAG \| BK_TILE_FLIP_X` |
| a half turn | `BK_TILE_FLIP_X \| BK_TILE_FLIP_Y` |
| a quarter turn anticlockwise | `BK_TILE_DIAG \| BK_TILE_FLIP_Y` |

So one grass tile with grass on top makes floors (as it is), ceilings (`BK_TILE_FLIP_Y`) and walls facing either way
(the quarter turns).

```c
#include <assert.h>
#include "brightkiln.h"

int main(void) {
  uint32_t grass = 0, wall_facing_right = 0, frame = 9, id = 0;
  bk_tile_id(0, 0, 0, 0, &grass);                           /* frame 0, no flags: id 1 */
  uint32_t ceiling = grass | BK_TILE_FLIP_Y;
  bk_tile_id(0, 1, 0, 1, &wall_facing_right);               /* frame 0, flipped in x, diagonal */
  assert(grass == 1 && wall_facing_right == (grass | BK_TILE_FLIP_X | BK_TILE_DIAG));
  assert(bk_tile_frame(wall_facing_right, &frame) == 1 && frame == 0);

  BkTileLayer *layer = NULL;
  if (bk_tile_layer_new(10, 4, 16, 16, &layer)) return 1;   /* 10 x 4 cells of 16 x 16 world units */
  bk_tile_layer_fill_rect(layer, 0, 3, 10, 1, grass);       /* a floor */
  bk_tile_layer_set(layer, 4, 0, ceiling);
  assert(bk_tile_layer_get(layer, 4, 0, &id) == 1 && id == ceiling);
  assert(bk_tile_layer_get(layer, 10, 0, &id) == 0);        /* outside the layer */

  BkAabb bounds;
  uint32_t x = 0, y = 0;
  bk_tile_layer_world_bounds(layer, &bounds);               /* good bounds for a camera */
  assert(bounds.max.x - bounds.min.x == 160);
  assert(bk_tile_layer_cell_at(layer, (BkVec2){70, 50}, &x, &y) == 1 && x == 4 && y == 3);   /* the cell there */
  bk_tile_layer_free(layer);
  return 0;
}
```

### Tile text

A layer saves to a small text format and loads back from it, so levels can be written by hand or by an editor of
your own. The first line is `brightkiln tiles 1`, then `size W H` and `tile TW TH`, then optional `offset X Y`,
`opacity A` and `visible 0|1` lines, then `rows` and one line per row. A cell is `.` (empty) or an id followed by the
flag letters `x`, `y` and `d`, in that order, and `#` starts a comment. `bk_tile_layer_from_text` and `_to_text`, and
`bk_tile_layer_load` and `_save` with files, use it. A mistake is `BK_ERR_INVALID`, with the line in the `line` you
pass and what is wrong in `bk_last_error_message`.

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  const char *level = "brightkiln tiles 1\n"
                      "size 5 3\n"
                      "tile 32 32\n"
                      "rows\n"
                      ".  .   .  .   .\n"
                      "1  1   .  .   1xd    # grass; grass on a wall facing right (a quarter turn)\n"
                      "2  2   1  1   2      # 2 is dirt\n";
  BkTileLayer *layer = NULL, *again = NULL, *none = NULL;
  uint32_t line = 0, id = 0;
  if (bk_tile_layer_from_text(S(level), &line, &layer)) return 1;
  bk_tile_layer_get(layer, 4, 1, &id);
  assert(id == (1 | BK_TILE_FLIP_X | BK_TILE_DIAG));

  uint8_t text[512];
  size_t len = 0;
  bk_tile_layer_to_text(layer, text, sizeof text, &len);    /* len is the whole length, even if it did not fit */
  if (len > sizeof text || bk_tile_layer_from_text((const char *)text, len, &line, &again)) return 1;
  bk_tile_layer_get(again, 4, 1, &id);
  assert(id == (1 | BK_TILE_FLIP_X | BK_TILE_DIAG));

  int32_t code = bk_tile_layer_from_text(S("brightkiln tiles 1\nsize 2 1\ntile 8 8\nrows\n1 2q\n"), &line, &none);
  assert(code == BK_ERR_INVALID && line == 5);
  bk_tile_layer_free(again);
  bk_tile_layer_free(layer);
  return 0;
}
```

### Drawing tiles

A tile set is an image and the `BkSpriteSheet` that cuts it into frames. `bk_surface_draw_tiles` draws the cells the
camera can see, and nothing else, inside the viewport and the target's clip. Each frame is stretched to fill its cell,
and neighbouring cells share their edges exactly, so there are no seams at any zoom. `bk_tile_layer_set_opacity` fades
every tile, and `bk_tile_layer_set_visible(layer, 0)` skips the layer. Draw several layers in order for a background,
the level and things in front.

On the GPU, `bk_gpu_canvas_draw_tiles` takes a `BkGpuImage` of the canvas's context; it draws the same pixels, each
layer in one batch.

```c
#include <assert.h>
#include "brightkiln.h"

enum { GRASS = 1, DIRT = 2 };                               /* the ids of frames 0 and 1 */

int main(void) {
  BkSurface *picture = NULL, *screen = NULL;
  if (bk_surface_new(32, 16, &picture) || bk_surface_new(320, 180, &screen)) return 1;
  bk_surface_fill(picture, 0x825432ff);                     /* two 16 x 16 frames: grass and dirt */
  bk_draw_rect(picture, 0, 0, 16, 5, 0x46aa46ff);
  BkSpriteSheet sheet;
  bk_sprite_sheet_init(&sheet, 32, 16, 16, 16, 0, 0);

  BkTileLayer *level = NULL, *fog = NULL;
  if (bk_tile_layer_new(40, 12, 16, 16, &level) || bk_tile_layer_new(40, 12, 16, 16, &fog)) return 1;
  bk_tile_layer_fill_rect(level, 0, 10, 40, 1, GRASS);
  bk_tile_layer_fill_rect(level, 0, 11, 40, 1, DIRT);
  bk_tile_layer_fill_rect(fog, 10, 8, 5, 2, DIRT);
  bk_tile_layer_set_opacity(fog, 100);                      /* a faded layer in front */

  BkCamera *cam = NULL;
  BkAabb bounds;
  if (bk_camera_new((BkRect){0, 0, 320, 180}, &cam)) return 1;
  bk_tile_layer_world_bounds(level, &bounds);
  bk_camera_set_bounds(cam, &bounds);
  bk_camera_follow(cam, (BkVec2){300, 160});
  bk_camera_update(cam, 1 / 60.0f);
  bk_surface_fill(screen, 0x6eaae6ff);
  bk_surface_draw_tiles(screen, level, picture, &sheet, cam);
  bk_surface_draw_tiles(screen, fog, picture, &sheet, cam);

  BkVec2 at;
  uint32_t pixel = 0;
  bk_camera_world_to_screen(cam, (BkVec2){300, 162}, &at);  /* in the grass at the top of a floor cell */
  bk_surface_get_pixel(screen, (int)at.x, (int)at.y, &pixel);
  assert(pixel == 0x46aa46ff);
  bk_camera_free(cam);
  bk_tile_layer_free(fog);
  bk_tile_layer_free(level);
  bk_surface_free(screen);
  bk_surface_free(picture);
  return 0;
}
```

```c gpu
#include <assert.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkGpuContext *gpu = NULL;
  if (bk_gpu_context_new(&gpu)) {
    printf("no GPU here\n");
    return 0;
  }
  BkSurface *picture = NULL, *seen = NULL;
  BkTileLayer *layer = NULL;
  BkCamera *cam = NULL;
  BkGpuCanvas *canvas = NULL;
  BkGpuImage *image = NULL;
  BkSpriteSheet sheet;
  if (bk_surface_new(16, 16, &picture) || bk_tile_layer_new(8, 8, 16, 16, &layer)) return 1;
  if (bk_camera_new((BkRect){0, 0, 64, 64}, &cam) || bk_gpu_canvas_new(gpu, 64, 64, &canvas)) return 1;
  bk_surface_fill(picture, 0x46aa46ff);
  bk_sprite_sheet_init(&sheet, 16, 16, 16, 16, 0, 0);
  bk_tile_layer_fill_rect(layer, 0, 0, 8, 8, 1);
  if (bk_gpu_image_new(gpu, picture, &image)) return 1;     /* the image lives on the canvas's GPU context */

  bk_gpu_canvas_draw_tiles(canvas, layer, image, &sheet, cam);
  if (bk_gpu_canvas_read(canvas, &seen)) return 1;
  uint32_t pixel = 0;
  bk_surface_get_pixel(seen, 10, 10, &pixel);
  assert(pixel == 0x46aa46ff);
  bk_surface_free(seen);
  bk_gpu_image_free(image);
  bk_gpu_canvas_free(canvas);
  bk_camera_free(cam);
  bk_tile_layer_free(layer);
  bk_surface_free(picture);
  bk_gpu_context_free(gpu);
  return 0;
}
```

### Tile collision

A `BkTileCollider` turns a layer's solid cells into rectangles for the collision calls and keeps them in a
`BkCollideGrid` (as shapes) or a `BkPhysicsWorld` (as static bodies), so a character can move and slide over the level.
`bk_tile_collider_new` says which cells are solid: `BK_TILE_SOLID_FRAMES` with a list of frame numbers (each in any flip
or turn), `BK_TILE_SOLID_IDS` with exact ids, or `BK_TILE_SOLID_ANY` for every non-empty cell;
`bk_tile_collider_new_fn` asks a function of yours. `bk_tile_collider_sync_grid` and `bk_tile_collider_sync_world` add
the rectangles, with the same `BkTileBodyOptions` (layers, friction, restitution, user data) for all of them, or `NULL`
for the defaults.

The rectangles are merged, so a long floor is one shape rather than a hundred. The layer is cut into **chunks** of
so many cells a side (16 suits most levels) and each chunk is merged on its own: no rectangle crosses a chunk's edge,
and a character slides over those seams without catching. Within a chunk each free solid cell, row by row, takes the
longest run of free solid cells to its right and then grows down while the whole span below is free and solid. The
same cells always give the same rectangles, whatever order they were edited in.

When cells change, say which with `bk_tile_collider_invalidate` and sync again: only the chunks the change touched are
merged again, and only their shapes are replaced. A chunk that comes out the same keeps its shapes and their ids.
This is how a block crumbles away or a door opens.

The level's shapes are mixed in with everything else in the grid or world, so `bk_tile_collider_owns` tells them
apart: whether a slide hit, a contact or a query found the level or something else.

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)
enum { GRASS, CRUMBLE };                                    /* frame numbers; a cell's id is one more */

/* Presses a body down a little: is it standing on something, and is that the level? */
static int stands_on_level(const BkPhysicsWorld *world, uint32_t body, const BkTileCollider *walls) {
  BkSlideResult r;
  BkSlideHit hits[4];
  size_t n = 0;
  if (bk_physics_world_move_and_slide(world, body, (BkVec2){0, 2}, NULL, BK_COLLIDE_ALL_LAYERS, &r, hits, 4, &n) != 1)
    return 0;
  return r.on_floor == 1 && n > 0 && bk_tile_collider_owns(walls, hits[0].id) == 1;
}

int main(void) {
  const char *text = "brightkiln tiles 1\n"
                     "size 10 4\n"
                     "tile 16 16\n"
                     "rows\n"
                     "1 . . . . . . . . 1\n"
                     "1 . . . . . . . . 1\n"
                     "1 . . . . . . . . 1\n"
                     "1 1 1 1 2 2 1 1 1 1     # 2 is a crumbling block\n";
  const uint32_t solid[] = {GRASS, CRUMBLE};
  BkTileLayer *level = NULL;
  BkTileCollider *walls = NULL;
  BkPhysicsWorld *world = NULL;
  if (bk_tile_layer_from_text(S(text), NULL, &level) || bk_physics_world_new(32, &world)) return 1;
  if (bk_tile_collider_new(level, BK_TILE_SOLID_FRAMES, solid, 2, 16, &walls)) return 1;     /* chunks of 16 */
  size_t n = 0, bodies = 0;
  bk_tile_collider_sync_world(walls, level, world, NULL);
  bk_tile_collider_rects(walls, NULL, 0, &n);
  assert(n == 3);                                           /* two walls, and one floor across the crumbling blocks */

  BkCollideShape feet;
  BkBodyDef def;
  uint32_t player = 0;
  bk_collide_rect(70, 34, 10, 12, &feet);                   /* standing on the crumbling blocks */
  bk_body_def_defaults(&def, BK_BODY_KINEMATIC, &feet);
  bk_physics_world_add(world, &def, &player);
  assert(stands_on_level(world, player, walls));

  bk_tile_layer_fill_rect(level, 4, 3, 2, 1, 0);            /* they crumble... */
  bk_tile_collider_invalidate(walls, 4, 3, 2, 1);
  bk_tile_collider_sync_world(walls, level, world, NULL);   /* ...and only that chunk is redone */
  bk_tile_collider_rects(walls, NULL, 0, &n);
  bk_physics_world_len(world, &bodies);
  assert(n == 4 && bodies == 5);
  assert(!stands_on_level(world, player, walls));           /* nothing under the player now */

  bk_tile_layer_fill_rect(level, 4, 3, 2, 1, CRUMBLE + 1);  /* they grow back */
  bk_tile_collider_invalidate(walls, 4, 3, 2, 1);
  bk_tile_collider_sync_world(walls, level, world, NULL);
  bk_tile_collider_rects(walls, NULL, 0, &n);
  assert(n == 3);
  bk_tile_collider_free(walls);
  bk_physics_world_free(world);
  bk_tile_layer_free(level);
  return 0;
}
```

A function is asked at most once per distinct id each time the collider rebuilds, so it can be as clever as you
like, but it must not call brightkiln (`bk_tile_frame` and `bk_tile_id` are fine: they only work on numbers). With a
grid the shapes are plain shapes: give the options a `layer` of your own, so other things can ignore the level by their
mask. A collider feeds one grid or world, so always sync it with the same one; `bk_tile_collider_detach_grid` or
`_detach_world` takes its shapes out again before you move it to another.

### Parallax

Distant things move less than near ones as the view scrolls. `bk_camera_parallax(far, cam, fx, fy)` makes `far` the
camera for a layer that scrolls `fx` times as fast as `cam` across and `fy` times as fast down: 0 stays put (a sky), 0.5
is far behind (hills), 1 is `cam` itself, and above 1 is in front of the level (foliage close to the screen). It looks
at `cam`'s centre times the factors, so every layer lines up at world (0, 0); move a layer with its offset to line it up
elsewhere. It keeps `cam`'s viewport, zoom, pixel snapping and shake, and leaves out its bounds and target.

Draw a parallax layer, and place its sprites, through that camera, and make it again each frame after
`bk_camera_update`, since it is a snapshot. The camera it fills in is one you already have, so one spare camera serves
every backdrop. A parallax view covers less of its layer than the main view covers of the level, so a far layer can be
smaller, but make it wide enough to fill the view at the smallest zoom you allow.

```c
#include <assert.h>
#include "brightkiln.h"

int main(void) {
  BkSurface *slate = NULL, *cloud = NULL, *screen = NULL;
  if (bk_surface_new(16, 16, &slate) || bk_surface_new(24, 8, &cloud) || bk_surface_new(320, 180, &screen)) return 1;
  bk_surface_fill(slate, 0x5a82aaff);
  bk_surface_fill(cloud, 0xf0f5ffff);
  BkSpriteSheet sheet;
  bk_sprite_sheet_init(&sheet, 16, 16, 16, 16, 0, 0);
  BkTileLayer *hills = NULL;
  if (bk_tile_layer_new(40, 3, 16, 16, &hills)) return 1;
  bk_tile_layer_set_offset(hills, (BkVec2){-160, 120});     /* starts left of world x 0, as the view can look there */
  bk_tile_layer_fill_rect(hills, 0, 1, 40, 2, 1);

  BkRect view = {0, 0, 320, 180};
  BkCamera *cam = NULL, *back = NULL;                       /* back is the spare one */
  if (bk_camera_new(view, &cam) || bk_camera_new(view, &back)) return 1;
  bk_camera_set_center(cam, (BkVec2){600, 90});
  bk_camera_update(cam, 1 / 60.0f);
  bk_surface_set_clip(screen, view.x, view.y, view.w, view.h);
  bk_surface_fill(screen, 0x6eaae6ff);

  bk_camera_parallax(back, cam, 0.25f, 0.25f);              /* the clouds: barely moving */
  BkBlitOptions o;
  float x = 0, y = 0;
  bk_blit_options_init(&o);
  o.pivot_x = 12;
  o.pivot_y = 4;
  if (bk_camera_place(back, 24, 8, (BkVec2){160, 20}, &o, &x, &y, &o) == 1)
    bk_surface_blit_ex(screen, cloud, x, y, &o);
  bk_camera_parallax(back, cam, 0.5f, 0.5f);                /* the same camera, again */
  bk_surface_draw_tiles(screen, hills, slate, &sheet, back);
  /* ...then the level, through cam */

  BkVec2 before, after;
  bk_camera_origin(back, &before);
  bk_camera_scroll(cam, (BkVec2){40, 0});
  bk_camera_parallax(back, cam, 0.5f, 0.5f);
  bk_camera_origin(back, &after);
  assert(after.x == before.x - 20);                         /* half as far */
  bk_camera_free(back);
  bk_camera_free(cam);
  bk_tile_layer_free(hills);
  bk_surface_free(screen);
  bk_surface_free(cloud);
  bk_surface_free(slate);
  return 0;
}
```

### Pitfalls

- World and screen both have y down. The camera has no rotation in this version.
- Set the clip to the viewport before drawing sprites or shapes through the camera. `bk_surface_draw_tiles` keeps inside
  the viewport by itself, but `bk_surface_blit_ex` does not.
- Call `bk_camera_follow` and `bk_camera_update` once per fixed step, not once per frame, so a fast or slow machine
  follows the same way.
- The bounds win: with bounds set, `bk_camera_set_center` and `bk_camera_zoom_about` may not land exactly where you
  asked.
- A `BkAabb` is two corners, `min` and `max`; a `BkRect` is a corner and a size.
- A canvas draws images of its own GPU context only; one of another context is `BK_ERR_INVALID`.
- Id 0 is empty, so frame 0 is id 1: use `bk_tile_id`, or name your ids, rather than writing frame numbers into cells.
- `bk_tile_layer_cells_in` may give one more cell on each side than you expect; treat it as "these might touch", not
  "these do".
- After changing cells, invalidate them before the next sync, or the collision keeps the old shapes. Changing a tile to
  another solid tile (a flip, say) changes nothing the collider sees, so it needs no invalidating.
- `bk_physics_world_clear` removes the collider's bodies too; make a new collider afterwards rather than syncing the old
  one.
- A parallax camera is a copy: make it again after every update, or the backdrop lags a frame behind.

`python3 python/tilemap_demo.py` puts it all together: a scrolling platformer whose level is tile text with flipped
and turned tiles, a faded background layer and covers over a secret room and a hidden attic that fade and hide. The
camera follows with a dead zone and a follow speed inside the level's bounds, zooms about the mouse and shakes on hard
landings. A tile collider keeps the level in a physics world; crumbling blocks (a bridge over a chasm, stepping stones
over spikes, and a roof that drops you into the attic) fall when stood on and grow back. Hills and distant clouds
scroll behind it through parallax cameras.

## 15. Particles

Sparks, smoke, dust, rain, snow: effects made of many small things that live for a moment. An **emitter**
(`BkEmitter`) makes particles from a `BkEmitterConfig` (where they appear, how many a second, which way and how fast
they go, how long they live, and how their size and colour change); you update it once per step and draw it. A
**particle set** (`BkParticleSet`) holds many emitters, updates and draws them together, and plays fire-and-forget
effects that remove themselves when they are done.

Positions are world coordinates with y down, and angles are degrees clockwise on screen, as everywhere else: 0 points
right, 90 down and 270 up.

### One-shot effects

Most effects happen once: a puff of dust, a burst of sparks. Fill a config with `bk_emitter_config_init`, then give it a
`burst` (made at once), a `rate` of 0 (no stream after it) and a short `duration` (so the emitter knows it has
stopped), and `bk_particle_set_spawn` it into a set. The set starts it and takes it out by itself once its last
particle has died.

```c
#include <assert.h>
#include "brightkiln.h"

int main(void) {
  BkEmitterConfig sparks;
  bk_emitter_config_init(&sparks);
  sparks.rate = 0;
  sparks.burst = 40;                                        /* 40 at once, then nothing more */
  sparks.duration = 0.05f;
  sparks.spread = 360;
  sparks.speed = (BkParticleRange){40, 120};                /* every direction, each its own speed */
  sparks.gravity.y = 200;
  sparks.drag = 1;                                          /* falling, and slowing down */
  sparks.life = (BkParticleRange){0.3f, 0.7f};
  sparks.size_start = (BkParticleRange){4, 5};
  sparks.size_end = (BkParticleRange){1, 1};
  sparks.colors[0] = 0xfff0a0ff;                            /* hot, then orange, then gone */
  sparks.colors[1] = 0xff7814ff;
  sparks.colors[2] = 0xc81e0000;
  sparks.color_count = 3;

  BkParticleSet *effects = NULL;
  BkSurface *screen = NULL;
  BkParticleStyle discs;
  uint32_t id = 0;
  size_t n = 0;
  if (bk_particle_set_new(1, &effects) || bk_surface_new(160, 120, &screen)) return 1;     /* 1 is the seed */
  bk_particle_style_init(&discs);
  discs.shape = BK_PARTICLE_DISC;
  bk_particle_set_spawn(effects, &sparks, (BkVec2){80, 60}, &id);
  bk_particle_set_particle_count(effects, &n);
  assert(n == 40);
  for (int step = 0; step < 60; step++) {                   /* one second at 60 steps a second */
    bk_particle_set_update(effects, 1 / 60.0f);
    bk_surface_fill(screen, 0x0a0a1eff);
    bk_surface_draw_particle_set(screen, effects, &discs, NULL, NULL);   /* no image, no camera */
  }
  bk_particle_set_len(effects, &n);
  assert(n == 0);                                           /* it removed itself */
  bk_surface_free(screen);
  bk_particle_set_free(effects);
  return 0;
}
```

A `BkParticleRange` is a `min` and a `max`: each particle picks its own value in it, which is what makes an effect look
natural. The same number twice means the same for every particle. The first `color_count` of the four `colors` are
spread over a life, first at birth and last at death, and blended in between, alpha included, so fading out is just a
last colour with alpha 0.

### A looping emitter that moves

A torch, an engine, a fountain: an emitter that keeps going. Leave `duration` at 0 so it emits until you
`bk_emitter_stop` it, `bk_particle_set_add` it to a set (the set keeps its own copy), and ask the set for a handle on
that copy with `bk_particle_set_emitter`: moving it moves the emitter inside the set. Move it every step, before the
update.

```c
#include <assert.h>
#include "brightkiln.h"

int main(void) {
  BkEmitterConfig config;
  bk_emitter_config_init(&config);
  config.rate = 60;
  config.direction = 270;
  config.spread = 30;
  config.speed = (BkParticleRange){20, 50};
  config.life = (BkParticleRange){0.3f, 0.6f};
  config.colors[0] = 0xffdc78ff;
  config.colors[1] = 0xff500000;
  config.color_count = 2;

  BkEmitter *flame = NULL, *torch = NULL;
  BkParticleSet *effects = NULL;
  uint32_t id = 0;
  if (bk_emitter_new(&config, 7, &flame) || bk_particle_set_new(1, &effects)) return 1;
  bk_emitter_start(flame);
  bk_particle_set_add(effects, flame, &id);                 /* the set keeps a copy and gives it an id */
  bk_emitter_free(flame);                                   /* so ours can go */
  if (bk_particle_set_emitter(effects, id, &torch) != 1) return 1;     /* a handle on the emitter inside the set */

  BkVec2 player = {40, 100}, at;
  size_t n = 0;
  for (int step = 0; step < 60; step++) {
    player.x += 2;                                          /* the player walks right... */
    bk_emitter_set_position(torch, (BkVec2){player.x, player.y - 16});   /* ...carrying the torch */
    bk_particle_set_update(effects, 1 / 60.0f);
  }
  bk_emitter_position(torch, &at);
  bk_emitter_count(torch, &n);
  assert(at.x == 160 && at.y == 84);
  assert(n >= 15 && n <= 40);                               /* about half a second's worth of flame is alive */
  bk_emitter_stop(torch);                                   /* the flame dies down */
  for (int step = 0; step < 60; step++) bk_particle_set_update(effects, 1 / 60.0f);
  assert(bk_emitter_is_done(torch) == 1);
  assert(bk_particle_set_contains(effects, id) == 1);       /* an added emitter stays until you remove it */
  bk_particle_set_remove(effects, id, NULL);
  assert(bk_particle_set_contains(effects, id) == 0);
  bk_emitter_free(torch);                                   /* the handle is still ours to free */
  bk_particle_set_free(effects);
  return 0;
}
```

An emitter can also be used on its own, without a set: `bk_emitter_update` it and draw it with
`bk_surface_draw_emitter`.

### Local and world space

When an emitter moves, what happens to the particles it has already made? With `BK_SPACE_WORLD` (the default) they stay
where they are in the world, so a moving emitter leaves a trail: smoke behind a rocket. With `BK_SPACE_LOCAL` they move
along with the emitter: a flame on a torch that a player is carrying.

```c
#include <assert.h>
#include "brightkiln.h"

int main(void) {
  BkEmitterConfig config;
  bk_emitter_config_init(&config);
  config.rate = 0;
  config.burst = 1;
  config.speed = (BkParticleRange){0, 0};
  BkEmitter *e[2] = {NULL, NULL};                           /* one that leaves a trail, one that carries */
  if (bk_emitter_new(&config, 0, &e[0])) return 1;
  config.space = BK_SPACE_LOCAL;
  if (bk_emitter_new(&config, 0, &e[1])) return 1;

  float x[2];
  for (int i = 0; i < 2; i++) {
    BkParticle p;
    size_t n = 0;
    bk_emitter_start(e[i]);                                 /* one particle, at (0, 0) */
    bk_emitter_set_position(e[i], (BkVec2){50, 0});         /* then the emitter moves */
    bk_emitter_particles(e[i], &p, 1, &n);
    x[i] = p.pos.x;
    bk_emitter_free(e[i]);
  }
  assert(x[0] == 0);                                        /* left behind */
  assert(x[1] == 50);                                       /* came along */
  return 0;
}
```

Changing an emitter's config with `bk_emitter_set_config` (to switch space, say) keeps its live particles; new ones
follow the new settings.

### Sprites and sheet frames

Solid squares and discs are cheap and look fine small. For anything else, pass the drawing call an image: each particle
is drawn as the image scaled to the particle's `size` (its width in pixels), turned by its `angle` and tinted by its
colour. Draw the image in white and let the colours tint it. With a `BkSpriteSheet` in the style, frames `first` up to
`first + frames` play once over each particle's life: a raindrop that splashes, a spark that fades through four
pictures.

```c
#include <assert.h>
#include "brightkiln.h"

int main(void) {
  static const int sizes[4][2] = {{4, 6}, {6, 5}, {7, 3}, {8, 2}};
  BkSurface *drops = NULL, *screen = NULL;                  /* four 8 x 8 frames, from a drop to a splash */
  if (bk_surface_new(32, 8, &drops) || bk_surface_new(160, 120, &screen)) return 1;
  for (int i = 0; i < 4; i++) {
    int w = sizes[i][0], h = sizes[i][1];
    bk_draw_rect(drops, i * 8 + (8 - w) / 2, (8 - h) / 2, w, h, 0xffffffff);
  }
  BkSpriteSheet sheet;
  bk_sprite_sheet_init(&sheet, 32, 8, 8, 8, 0, 0);

  BkEmitterConfig config;
  bk_emitter_config_init(&config);
  config.rate = 80;
  config.spread = 20;
  config.speed = (BkParticleRange){150, 190};
  config.gravity.y = 400;
  config.life = (BkParticleRange){1, 1};
  config.size_start = (BkParticleRange){8, 8};              /* the frame's own size... */
  config.size_end = (BkParticleRange){12, 12};              /* ...growing to half as big again */
  config.rotation = (BkParticleRange){-20, 20};             /* each turned a little */
  config.colors[1] = 0x78b4ff00;                            /* the first is white already */
  config.color_count = 2;
  BkEmitter *fountain = NULL;
  if (bk_emitter_new(&config, 3, &fountain)) return 1;
  bk_emitter_set_position(fountain, (BkVec2){80, 110});
  bk_emitter_start(fountain);

  BkParticleStyle style;
  bk_particle_style_init(&style);
  style.sheet = &sheet;                                     /* frames 0 to 3 */
  style.first = 0;
  style.frames = 4;
  for (int step = 0; step < 45; step++) {
    bk_emitter_update(fountain, 1 / 60.0f);
    bk_surface_fill(screen, 0x141428ff);
    bk_surface_draw_emitter(screen, fountain, &style, drops, NULL);
  }
  size_t n = 0;
  bk_emitter_count(fountain, &n);
  assert(n > 40);
  bk_emitter_free(fountain);
  bk_surface_free(screen);
  bk_surface_free(drops);
  return 0;
}
```

On a GPU canvas (`bk_gpu_canvas_draw_emitter`, `bk_gpu_canvas_draw_particle_set`) the image must be a `BkGpuImage` of
that canvas's context; the sheet can be the same one.

### Glow: additive blending

A style's `blend` of `BK_BLEND_ADD` adds each particle's colour (times its alpha) to what is already there instead of
covering it. Where particles overlap they get brighter, up to white, so fire, sparks, magic and light look like they
glow. It looks best on a dark background; on white it shows nothing. Smoke and dust, which should darken and hide what
is behind them, keep the usual `BK_BLEND_ALPHA`.

```c
#include <assert.h>
#include "brightkiln.h"

int main(void) {
  BkSurface *screen = NULL;
  if (bk_surface_new(40, 40, &screen)) return 1;
  bk_surface_fill(screen, 0x00003cff);
  BkParticleStyle glow;
  bk_particle_style_init(&glow);                            /* solid squares */
  glow.blend = BK_BLEND_ADD;
  BkParticle dot = {.pos = {20, 20}, .life = 1, .size = 10, .color = 0xc85000ff};     /* a particle of our own */

  uint32_t pixel = 0;
  bk_surface_draw_particles(screen, &dot, 1, &glow, NULL, NULL);
  bk_surface_get_pixel(screen, 20, 20, &pixel);
  assert(pixel == 0xc8503cff);                              /* added to the blue */
  bk_surface_draw_particles(screen, &dot, 1, &glow, NULL, NULL);
  bk_surface_get_pixel(screen, 20, 20, &pixel);
  assert(pixel == 0xffa03cff);                              /* twice as bright, and red stops at 255 */
  bk_surface_free(screen);
  return 0;
}
```

`bk_surface_draw_particles` takes a plain array of `BkParticle`s, as here, if you make particles yourself.

The same tint and blend work on any sprite: they are fields of `BkBlitOptions` (chapter 11).

### Through the camera

Pass a camera, and particles are drawn as the camera sees them: world positions go to the screen, sizes grow with the
zoom, nothing is drawn outside the camera's viewport, and particles outside it are skipped quickly. Keep the
particles in world coordinates, like everything else in the level.

```c
#include <assert.h>
#include "brightkiln.h"

int main(void) {
  BkEmitterConfig dust;
  bk_emitter_config_init(&dust);
  dust.rate = 0;
  dust.burst = 10;
  dust.duration = 0.02f;
  dust.spread = 180;
  dust.speed = (BkParticleRange){20, 40};
  dust.life = (BkParticleRange){0.5f, 0.5f};
  dust.colors[0] = 0xc8beaac8;
  dust.colors[1] = 0xa0968200;
  dust.color_count = 2;

  BkVec2 puff = {1000, 300}, at;                            /* world coordinates: far right of the level's start */
  BkParticleSet *effects = NULL;
  BkSurface *screen = NULL;
  BkCamera *cam = NULL;
  uint32_t id = 0;
  if (bk_particle_set_new(2, &effects) || bk_surface_new(320, 180, &screen)) return 1;
  if (bk_camera_new((BkRect){0, 0, 320, 180}, &cam)) return 1;
  bk_particle_set_spawn(effects, &dust, puff, &id);
  bk_camera_set_center(cam, (BkVec2){1000, 280});
  bk_camera_set_zoom(cam, 2);                               /* each particle is drawn twice as big */
  bk_camera_update(cam, 1 / 60.0f);
  bk_particle_set_update(effects, 1 / 60.0f);
  bk_surface_fill(screen, 0x000000ff);
  bk_surface_draw_particle_set(screen, effects, NULL, NULL, cam);      /* a NULL style: solid squares */
  bk_camera_world_to_screen(cam, puff, &at);
  assert(at.x == 160 && at.y == 130);                       /* where the puff is on screen */
  bk_camera_free(cam);
  bk_surface_free(screen);
  bk_particle_set_free(effects);
  return 0;
}
```

### Replays: the same seed, the same particles

Every random choice an emitter makes comes from its own seeded generator: give the same seed and the same steps, and
you get the same particles, bit for bit, every run on the same machine. That makes replays, recorded demos, tests
and networked games that only send inputs possible. A set seeds the emitters it spawns from its own seed, in order,
so a set too replays exactly. Keep to whole fixed steps (1/60 s) rather than the frame time, which varies.

For your own random choices (which colour this explosion is, where the next spark flies) use a `BkRng`, which gives the
same numbers as the emitters do in Rust, C and Python. An emitter's `bk_emitter_rng_state` can be saved and put back
with `bk_emitter_set_rng_state` to replay its randomness from a point.

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define MOST 80

static size_t play(uint32_t seed, BkParticle *out) {        /* fills out with what is alive at the end */
  BkEmitterConfig burst;
  bk_emitter_config_init(&burst);
  burst.rate = 0;
  burst.burst = 20;
  burst.duration = 0.02f;
  burst.spread = 360;
  burst.speed = (BkParticleRange){10, 60};
  burst.life = (BkParticleRange){0.2f, 0.8f};
  BkParticleSet *effects = NULL;
  BkRng rng;
  size_t n = 0;
  if (bk_particle_set_new(seed, &effects)) return 0;
  bk_rng_init(&rng, seed);
  for (int step = 0; step < 120; step++) {
    if (step % 30 == 0) {                                   /* every half a second, a burst somewhere */
      BkVec2 at;
      uint32_t id = 0;
      bk_rng_range(&rng, 0, 320, &at.x);
      bk_rng_range(&rng, 0, 180, &at.y);
      bk_particle_set_spawn(effects, &burst, at, &id);
    }
    bk_particle_set_update(effects, 1 / 60.0f);
  }
  bk_particle_set_particles(effects, out, MOST, &n);
  bk_particle_set_free(effects);
  return n < MOST ? n : MOST;
}

int main(void) {
  static BkParticle a[MOST], b[MOST];
  size_t n = play(5, a);
  assert(n > 0 && play(5, b) == n && !memcmp(a, b, n * sizeof *a));    /* the same seed: the very same particles */
  play(6, b);
  assert(memcmp(a, b, n * sizeof *a));

  BkEmitterConfig config;
  BkEmitter *fountain = NULL;
  uint32_t saved = 0;
  bk_emitter_config_init(&config);
  config.spread = 90;
  if (bk_emitter_new(&config, 1, &fountain)) return 1;
  bk_emitter_rng_state(fountain, &saved);
  bk_emitter_burst(fountain, 5);
  bk_emitter_particles(fountain, a, MOST, &n);
  bk_emitter_clear(fountain);
  bk_emitter_set_rng_state(fountain, saved);                /* back to where it was... */
  bk_emitter_burst(fountain, 5);
  bk_emitter_particles(fountain, b, MOST, &n);
  assert(n == 5 && !memcmp(a, b, n * sizeof *a));           /* ...the same five again */
  bk_emitter_free(fountain);
  return 0;
}
```

### Presets: effects in files

Tuning an effect is easier in a text file than in code. A config saves to a **particle preset**, one setting per line,
named as the `BkEmitterConfig` fields are, and loads back exactly:

```text
brightkiln particles 1
# Dust kicked up on landing.
shape rect 24 2          # point, rect W H, circle R, ring R, line LEN
rate 0
burst 12
duration 0.02
life 0.3 0.6             # MIN MAX, or one number for both
speed 20 60
direction 270
spread 120
gravity 0 120            # X Y
colors c8b496c8 a0826400 # 1 to 4 colour stops, RRGGBBAA
```

The first line says what the file is. Settings come in any order, and any you leave out keep their defaults; `#`
starts a comment. `bk_emitter_config_load` and `bk_emitter_config_from_text` read one; `bk_emitter_config_save` and
`bk_emitter_config_to_text` write every setting, with numbers that read back to the very same value. A mistake is
`BK_ERR_INVALID`, with the line in the `line` you pass and what is wrong in `bk_last_error_message`, and the config is
left as it was.

```c
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  const char *preset = "brightkiln particles 1\n"
                       "shape rect 24 2\n"
                       "rate 0\n"
                       "burst 12\n"
                       "duration 0.02\n"
                       "life 0.3 0.6\n"
                       "speed 20 60\n"
                       "spread 120\n"
                       "gravity 0 120\n"
                       "colors c8b496c8 a0826400\n";
  BkEmitterConfig dust, heavy, again;
  uint32_t line = 0;
  if (bk_emitter_config_from_text(S(preset), &line, &dust)) return 1;
  assert(dust.burst == 12 && dust.color_count == 2 && dust.colors[1] == 0xa0826400);

  heavy = dust;                                             /* a variant: tweak a preset in code */
  heavy.burst = 30;
  uint8_t text[1024];
  size_t len = 0;
  bk_emitter_config_to_text(&heavy, text, sizeof text, &len);
  if (len > sizeof text || bk_emitter_config_from_text((const char *)text, len, &line, &again)) return 1;
  assert(again.burst == 30 && again.life.max == dust.life.max);

  int32_t code = bk_emitter_config_from_text(S("brightkiln particles 1\nburst 12\nspread 400\n"), &line, &again);
  assert(code == BK_ERR_INVALID && line == 3 && again.burst == 30);        /* again was left alone */
  uint8_t why[256];
  size_t n = bk_last_error_message(why, sizeof why);
  printf("line %u: %.*s\n", line, (int)(n < sizeof why ? n : sizeof why), (const char *)why);
  return 0;
}
```

The particles demo keeps all its effects this way, in `python/presets/`, and P reads the files again, so you can tune
an effect while it runs. The files are the same in Rust, C and Python.

### Collision: sparks that bounce

Particles can hit things. Set `collision` to `BK_COLLISION_DIE` (removed where they hit) or `BK_COLLISION_BOUNCE`, and
update with the level's collision shapes: `bk_particle_set_update_grid` for a `BkCollideGrid` (a tile collider keeps
one in step with a tile layer) or `bk_particle_set_update_world` for a physics world (`bk_emitter_update_grid` and
`_update_world` for one emitter). Bouncing keeps `restitution` of the speed into the surface (0 to 1) and takes
`friction` of the speed along it (0 to 1) each bounce.

```c
#include <assert.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkTileLayer *level = NULL;
  BkTileCollider *solid = NULL;
  BkCollideGrid *ground = NULL;
  if (bk_tile_layer_new(20, 6, 16, 16, &level) || bk_collide_grid_new(32, &ground)) return 1;
  bk_tile_layer_fill_rect(level, 0, 5, 20, 1, 1);           /* the ground: y 80 to 96 */
  bk_tile_layer_fill_rect(level, 12, 3, 3, 2, 1);           /* a block on it */
  bk_tile_layer_fill_rect(level, 0, 0, 1, 5, 1);            /* walls at both ends */
  bk_tile_layer_fill_rect(level, 19, 0, 1, 5, 1);
  if (bk_tile_collider_new(level, BK_TILE_SOLID_ANY, NULL, 0, 16, &solid)) return 1;
  bk_tile_collider_sync_grid(solid, level, ground, NULL);

  BkEmitterConfig sparks;
  bk_emitter_config_init(&sparks);
  sparks.rate = 0;
  sparks.burst = 40;
  sparks.duration = 0.01f;
  sparks.spread = 140;
  sparks.speed = (BkParticleRange){80, 260};
  sparks.gravity.y = 600;
  sparks.life = (BkParticleRange){1.5f, 2.5f};
  sparks.collision = BK_COLLISION_BOUNCE;
  sparks.restitution = 0.45f;
  sparks.friction = 0.25f;

  BkParticleSet *effects = NULL;
  uint32_t id = 0;
  if (bk_particle_set_new(3, &effects)) return 1;
  bk_particle_set_spawn(effects, &sparks, (BkVec2){120, 60}, &id);
  for (int step = 0; step < 60; step++) bk_particle_set_update_grid(effects, 1 / 60.0f, ground);   /* a second */

  BkParticle p[40];
  size_t n = 0;
  bk_particle_set_particles(effects, p, 40, &n);
  for (size_t i = 0; i < n; i++) assert(p[i].pos.y < 80);   /* none fell through the ground */
  printf("%zu sparks still bouncing\n", n);
  bk_particle_set_free(effects);
  bk_tile_collider_free(solid);
  bk_collide_grid_free(ground);
  bk_tile_layer_free(level);
  return 0;
}
```

Each particle is a point, and every step its move is cast as a line through the grid, so even a spark crossing several
tiles in one step stops at the first wall, and a zero-thickness segment stops it too. That costs one grid ray per
particle per step (plus one per bounce, at most four a step), so collision is cheap for hundreds of particles, less so
for tens of thousands. `collision_mask` picks which layers count, so particles can ignore, say, one-way platforms or
the player's body. A particle born inside a wall dies with `BK_COLLISION_DIE` and moves freely with
`BK_COLLISION_BOUNCE`, so it can fly out; a `BK_SPACE_LOCAL` emitter carrying its particles into a wall is not swept, so
its particles may end up inside. `bk_emitter_hits` counts every bounce and death, handy for a sound on impact.
Everything stays deterministic: the same seed, steps and shapes give the same particles, bit for bit.

The settings live in presets too (`collision bounce`, `restitution 0.45`, `friction 0.25`, `collision_mask ffffffff`).

### Pitfalls

- A spawned effect is removed only when it has stopped and its particles have died. With `duration` 0 it never stops
  by itself: give one-shots a short `duration`, or `bk_emitter_stop` them.
- Start a config with `bk_emitter_config_init`: a zeroed struct is refused (its particles would live no time at all).
- `color_count` says how many of the `colors` are used. Forget it and only the first one shows.
- `size` is the size in pixels at zoom 1: a square's side, a disc's diameter, or a sprite's width.
- `max_particles` caps each emitter (256 by default); beyond it new particles are dropped, and `bk_emitter_dropped`
  counts them. Raise it for long-lived or fast streams: rate times the longest life is how many are alive at once.
- Particles are drawn oldest first, so new ones land on top. To draw smoke under a flame, use two sets (or emitters)
  and draw the smoke first, as each set is drawn with one style.
- `bk_particle_set_emitter` gives a handle on an emitter in the set; `bk_particle_set_add` copies the emitter you pass,
  so changing your original afterwards changes nothing in the set.
- Update particles in your fixed step, not once per frame, or a fast machine plays effects at a different pace and
  replays drift.
- `BK_BLEND_ADD` brightens, so it vanishes on a white background. Use `BK_BLEND_ALPHA` for dark things like smoke.

`python3 python/particles_demo.py` puts it together: a fountain of sprite-sheet droplets, a torch you carry whose
flame you can switch between local and world space, explosions on demand (sparks that glow and bounce off the hills,
smoke that drifts up), and snow drifting over a parallax backdrop, all through a following, zooming camera, with live
particle counts. Every effect is a preset file in `python/presets/`; edit one and press P to see it. Press T to replay
everything since the last reset from the same seed and see the same frame come out. The tilemap demo uses particles
too: dust when you land, debris from crumbling blocks that bounces on the tiles, and sparkles from coins.

That is as far as the C tutorial goes for now. The rest is written for Python: [the user
interface](tutorial.md#16-user-interface) is next. From C, the [C guide](c-api.md) has every area with examples ([the
UI](c-api.md#ui), the entity world and data files), and the other guides show C beside Rust and Python:
[audio](audio.md), [imaging](imaging.md), [the image editor](editor.md), [text](text.md) and
[compression](compress.md).

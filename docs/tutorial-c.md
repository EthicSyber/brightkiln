# brightkiln tutorial (C)

This walks you from your first picture to a small game, then shows how to open windows (several of them, fullscreen,
sharp on high-DPI screens), how to draw on the GPU, how to animate, turn and scale sprites, how to read input through
actions, how to make things collide, how to scroll a camera over a tile map, how to make particle effects, how to
build a user interface, how to keep a game's things as entities, how to read and write data files, how to play sound
and music, how to work with images and photos, and how to use the image editor. The same tutorial exists for
[Python](tutorial.md) and for [Rust](tutorial-rust.md), with the same chapters.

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

`demos/windows/window_demo.c` shows all of this live: a panel that reflows as the window changes, with the
mode, sizes, scale, vsync and monitors, and the monitor's video modes to pick from.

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
current mask, and the UI's calls take the same bits.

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
cursor, and `bk_display_set_cursor_grab(window, BK_GRAB_CONFINED)` keeps it inside the window (`BK_GRAB_LOCKED` holds it
still so you can steer with the movement, as a first-person camera does; `BK_GRAB_NONE` frees it). Not every platform supports every grab mode; an unsupported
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

`demos/input/input_demo.c` shows everything above live: every key you press (by name, code and scancode), the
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

`demos/windows/sprite_demo.c` is a larger version of all this, in a software or GPU window (`--gpu`).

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
`demos/input/actions_demo.c` is a complete controls screen: it rebinds with the keyboard, the mouse or a pad, takes an
axis as a stick or as two keys or buttons, asks what to do about a clash, saves, loads and resets to the defaults. The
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

Two things this small version leaves out, which `demos/collision/collide_demo.c` shows. Standing on a slope, gravity
pulls the player a little into it each frame and the slide turns that into creeping down the slope; the demo keeps a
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

`demos/collision/collide_demo.c` puts all of this together: a platformer and a top-down room (Tab switches; F1
shows the grid cells, outlines, contacts and normals). B drops crates and balls into the world, coins are sensors, and
the player is a kinematic body moved with move-and-slide that pushes the crates it walks into.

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

`demos/tiles/tilemap_demo.c` puts it all together: a scrolling platformer whose level is tile text with flipped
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

The particles demo keeps all its effects this way, in `demos/particles/presets/`, and P reads the files again, so you
can tune an effect while it runs. The files are the same in Rust, C and Python.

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

`demos/particles/particles_demo.c` puts it together: a fountain of sprite-sheet droplets, a torch you carry
whose flame you can switch between local and world space, explosions on demand (sparks that glow and bounce off the
hills, smoke that drifts up), and snow drifting over a parallax backdrop, all through a following, zooming camera, with
live particle counts. Every effect is a preset file in `demos/particles/presets/`; edit one and press P to see it. Press
T to replay everything since the last reset from the same seed and see the same frame come out. The tilemap demo uses
particles too: dust when you land, debris from crumbling blocks that bounces on the tiles, and sparkles from coins.

## 16. User interface

Games need menus, settings screens and a HUD; tools need panels full of controls. The `bk_ui_*` calls are brightkiln's
own GUI toolkit: you build a tree of **widgets** once (a retained UI), change it when your game's state changes, and it
lays itself out and draws itself, on a surface, on a GPU canvas, or through your own renderer. Text comes from the
built-in font, bk_sans, so nothing has to be loaded first.

A `BkUi` owns every widget. Widgets are named by `uint32_t` ids that are never reused; the root (`BK_UI_ROOT`) fills the
window. Every `bk_ui_add_*` call takes the parent and gives the new widget's id through its last argument. Input goes in
with `bk_ui_handle_event`, which says whether the UI used the event (so the game should skip it), and what happened
comes back from `bk_ui_poll` as `BkUiEvent`s: which widget, and a `kind` such as `BK_UI_EVENT_CLICKED`, `_CHANGED`,
`_SUBMITTED` or `_BACK`.

Calls that answer a question (`bk_ui_clicked`, `bk_ui_checked`, `bk_ui_rect`, `bk_ui_poll`) return 1 for yes, 0 for no
and a negative `BK_ERR_*` when they fail, so compare them with 1. This chapter shows each part once; the
[C guide](c-api.md#ui) has every call.

### A menu over a game

The game keeps running underneath; Escape pauses it and shows the menu on top. While the menu is up, every event goes
to it first, and only what it does not use reaches the game.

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
  BkUi *ui = NULL;
  uint32_t menu = 0, title = 0, resume = 0, quit = 0;
  if (bk_display_open(640, 400, "A menu over a game", &window)) {
    fprintf(stderr, "could not open a window\n");
    return 1;
  }
  bk_display_surface(window, &screen);
  if (bk_ui_new(640, 400, &ui) || bk_ui_add_column(ui, BK_UI_ROOT, &menu)) return 1;
  bk_ui_set_anchor(ui, menu, BK_UI_ANCHOR_CENTER, 0, 0);    /* pinned to the middle of the root */
  bk_ui_set_gap(ui, menu, 8);
  bk_ui_add_label(ui, menu, S("Paused"), &title);
  bk_ui_add_button(ui, menu, S("Resume"), &resume);
  bk_ui_add_button(ui, menu, S("Quit"), &quit);

  int x = 0, running = 1, paused = 1;
  while (running) {
    BkInputEvent e;
    BkUiEvent what;
    while (bk_display_poll(window, &e) == 1) {
      if (e.kind == BK_EV_QUIT) {
        running = 0;
      } else if (paused && bk_ui_handle_event(ui, &e) == 1) {
        continue;                                           /* the menu used it: the game does not see it */
      } else if (e.kind == BK_EV_KEYDOWN && e.a == BK_K_ESCAPE) {
        paused = !paused;
      }
    }
    while (bk_ui_poll(ui, &what) == 1) {
      if (what.kind == BK_UI_EVENT_CLICKED && what.widget == resume) paused = 0;
      if (what.kind == BK_UI_EVENT_CLICKED && what.widget == quit) running = 0;
      if (what.kind == BK_UI_EVENT_BACK) paused = 0;        /* Escape while a button has the focus */
    }
    if (!paused) x = (x + 3) % 640;
    bk_surface_fill(screen, 0x141828ff);
    bk_draw_circle(screen, x, 300, 20, 0xf0aa3cff);
    if (paused) bk_ui_draw(ui, screen);                     /* on top of the game */
    bk_display_flip(window);
    wait_ms(16);
  }
  bk_ui_free(ui);
  bk_display_close(window);
  return 0;
}
```

`bk_ui_draw` also ends the UI's frame: `bk_ui_clicked(ui, widget)` answers "was it clicked since the last draw?", for
code that would rather ask than poll. With nothing focused, the UI takes only Tab from the keyboard, so Escape and the
arrows still reach the game; once Tab (or a click) gives a button the focus, the arrows move between the buttons and
Enter or Space presses one.

### Layout

Containers place their children:

- a **row** puts them side by side, a **column** one under another, with a gap between them and an alignment across
  (`BK_UI_ALIGN_START`, `_CENTER`, `_END` or `_STRETCH`, the default);
- a **grid** has column tracks and fills them row by row, which is what a form needs: labels in one column, controls
  in the next;
- an **anchor box** pins each child to one of nine points (`BK_UI_ANCHOR_TOP_LEFT`, `_TOP`, ... `_BOTTOM_RIGHT`) plus
  an offset, overlapping, later children on top. The root is one, which is how HUD pieces stay in the corners.

Each axis of each widget has a `BkUiSize`, a kind and a value: `BK_UI_SIZE_FIT` (just big enough for its content, the
default), `BK_UI_SIZE_FIXED` with pixels, or `BK_UI_SIZE_FILL` with a weight (a share of what is left in the container).
Padding is space inside a widget, margin space outside it (both are `BkUiEdges`: left, top, right, bottom), and
`bk_ui_set_min_max` limits a size. Lengths are logical pixels; `bk_ui_rect` gives a widget's place in physical pixels
after `bk_ui_layout` (drawing and input lay out by themselves).

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  const BkUiSize fit = {BK_UI_SIZE_FIT, 0}, fill = {BK_UI_SIZE_FILL, 1};
  BkUi *ui = NULL;
  uint32_t panel = 0, form = 0, name = 0, volume = 0, buttons = 0, ok = 0, cancel = 0, label = 0;
  if (bk_ui_new(400, 300, &ui) || bk_ui_add_column(ui, BK_UI_ROOT, &panel)) return 1;
  bk_ui_set_size(ui, panel, (BkUiSize){BK_UI_SIZE_FIXED, 280}, fill);      /* 280 wide, the full height */
  bk_ui_set_anchor(ui, panel, BK_UI_ANCHOR_TOP_RIGHT, 0, 0);
  bk_ui_set_padding(ui, panel, &(BkUiEdges){10, 10, 10, 10});
  bk_ui_set_gap(ui, panel, 6);

  const BkUiSize columns[2] = {fit, fill};                  /* labels as wide as the widest, controls take the rest */
  bk_ui_add_grid(ui, panel, columns, 2, &form);
  bk_ui_set_gap(ui, form, 6);
  bk_ui_add_label(ui, form, S("Name"), &label);
  bk_ui_add_text_input(ui, form, S("Ada"), &name);
  bk_ui_set_size(ui, name, fill, fit);
  bk_ui_add_label(ui, form, S("Volume"), &label);
  bk_ui_add_slider(ui, form, 0, 100, 50, &volume);
  bk_ui_set_size(ui, volume, fill, fit);

  bk_ui_add_row(ui, panel, &buttons);
  bk_ui_set_gap(ui, buttons, 6);
  bk_ui_add_button(ui, buttons, S("OK"), &ok);
  bk_ui_add_button(ui, buttons, S("Cancel"), &cancel);
  bk_ui_set_margin(ui, cancel, (BkUiEdges){4, 0, 4, 0});    /* 4 on the left and right */

  BkUiRect p = {0}, n = {0}, v = {0}, o = {0}, c = {0};
  bk_ui_layout(ui);
  bk_ui_rect(ui, panel, &p);
  bk_ui_rect(ui, name, &n);
  bk_ui_rect(ui, volume, &v);
  bk_ui_rect(ui, ok, &o);
  bk_ui_rect(ui, cancel, &c);
  assert(p.x == 120 && p.y == 0 && p.w == 280 && p.h == 300);
  assert(n.x == v.x && n.x + n.w == 390 && v.x + v.w == 390);              /* the FILL column ends at the padding */
  assert(c.x == o.x + o.w + 6 + 4);                         /* the gap, then the margin */

  uint32_t children[2] = {0}, parent = 0;
  size_t count = 0;
  bk_ui_children(ui, buttons, children, 2, &count);
  bk_ui_parent(ui, ok, &parent);
  assert(count == 2 && children[0] == ok && children[1] == cancel && parent == buttons);
  bk_ui_free(ui);
  return 0;
}
```

`bk_ui_set_visible(ui, widget, 0)` hides a widget and everything under it (it takes no space and no input);
`bk_ui_set_enabled(ui, widget, 0)` greys it out and makes it ignore input. `bk_ui_remove` deletes a whole subtree, and
its ids are never used again: calls with an old id return `BK_ERR_INVALID`.

### Controls and their events

Besides labels, buttons and images there are **checkboxes**, **sliders** (with an optional step) and one-line **text
inputs** (with an optional character limit). What the *user* changes comes back as events; what *your code* sets with
`bk_ui_set_checked`, `bk_ui_set_value` or `bk_ui_set_text` queues nothing, so you never react to your own changes.

This example plays the user's part with the plain input calls, `bk_ui_pointer_button`, `bk_ui_key` and
`bk_ui_type_text`, which is also how you would feed the UI from your own event source:

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

static void click(BkUi *ui, uint32_t widget) {
  BkUiRect r = {0};
  bk_ui_rect(ui, widget, &r);
  bk_ui_pointer_button(ui, 1, 1, r.x + 3, r.y + r.h / 2);   /* a click is a press and a release inside the widget */
  bk_ui_pointer_button(ui, 1, 0, r.x + 3, r.y + r.h / 2);
}

int main(void) {
  BkUi *ui = NULL;
  uint32_t column = 0, music = 0, speed = 0, name = 0;
  float value = 0;
  if (bk_ui_new(320, 200, &ui) || bk_ui_add_column(ui, BK_UI_ROOT, &column)) return 1;
  bk_ui_add_checkbox(ui, column, S("Music"), 1, &music);
  bk_ui_add_slider(ui, column, 0, 10, 5, &speed);
  bk_ui_set_slider_step(ui, speed, &(float){1});            /* whole numbers only */
  bk_ui_add_text_input(ui, column, S(""), &name);
  bk_ui_set_max_chars(ui, name, &(size_t){12});

  bk_ui_layout(ui);
  click(ui, music);
  assert(bk_ui_checked(ui, music) == 0);
  click(ui, speed);                                         /* a press on a slider jumps there (dragging follows) */
  bk_ui_value(ui, speed, &value);
  assert(value == 0);
  bk_ui_key(ui, BK_K_RIGHT, 1, 0);                          /* the click gave it the focus: the arrows step it */
  bk_ui_key(ui, BK_K_RIGHT, 0, 0);
  bk_ui_value(ui, speed, &value);
  assert(value == 1);
  click(ui, name);
  int used = bk_ui_type_text(ui, S("Ada Lovelace!"));
  assert(used == 1);                                        /* a text input took the text: the game should not */
  uint8_t text[64];
  size_t len = 0;
  bk_ui_text(ui, name, text, sizeof text, &len);
  assert(len == 12 && memcmp(text, "Ada Lovelace", 12) == 0);              /* cut at 12 characters */
  bk_ui_key(ui, BK_K_RETURN, 1, 0);

  const uint32_t widgets[5] = {music, speed, speed, name, name};
  const uint32_t kinds[5] = {BK_UI_EVENT_CHANGED, BK_UI_EVENT_CHANGED, BK_UI_EVENT_CHANGED, BK_UI_EVENT_CHANGED,
                             BK_UI_EVENT_SUBMITTED};
  BkUiEvent e;
  int n = 0;
  while (bk_ui_poll(ui, &e) == 1) {
    assert(n < 5 && e.widget == widgets[n] && e.kind == kinds[n]);
    n++;
  }
  assert(n == 5);

  bk_ui_set_value(ui, speed, 7.6f);                         /* your own change: snapped to the step, no event */
  bk_ui_value(ui, speed, &value);
  int event = bk_ui_poll(ui, &e);
  assert(value == 8 && event == 0);
  bk_ui_free(ui);
  return 0;
}
```

`bk_ui_text` copies at most `cap` bytes, not zero-terminated, and gives the full length; a null buffer asks for the
length alone. A text input edits with the usual keys (Left, Right, Home, End, Backspace, Delete); `bk_ui_caret` is where
the caret is, in bytes of the text. `bk_ui_handle_event` does all of this from window events, including the typed text.

### Focus, keyboard and gamepad navigation

Buttons, checkboxes, sliders, text inputs and viewports take the **focus**, which is outlined in the theme's focus
colour. From the keyboard: Tab and Shift+Tab go through them in tree order, the arrows move to the nearest one in that
direction (or step a slider, or move a text input's caret), Enter or Space presses the focused one and Escape queues a
`BK_UI_EVENT_BACK`. `bk_ui_focus` and `bk_ui_clear_focus` move it from code. `bk_ui_set_key_nav(ui, 0)` keeps Tab, the
arrows, Enter and Space for the game.

Gamepads (and any other input) go through **actions** (chapter 12): `bk_ui_handle_actions` reads the actions you name in
a `BkUiNav` (up, down, left, right, accept and back), so the player's own bindings and pads work in menus too. Call it
once a frame, after `bk_actions_update`.

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

typedef struct {
  BkUi *ui;
  BkActions *controls;
  BkUiNav nav;
  BkGamepads *pads;
  uint64_t pad;
} Menu;

static void frame(Menu *m) {
  BkGamepadEvent e;
  bk_gamepads_update(m->pads);
  while (bk_gamepads_poll_event(m->pads, &e) == 1) bk_actions_handle_pad(m->controls, &e);
  bk_actions_update(m->controls);
  bk_ui_handle_actions(m->ui, m->controls, &m->nav);
}

static void tap(Menu *m, int32_t button) {
  for (int down = 1; down >= 0; down--) {
    bk_gamepads_virtual_button(m->pads, m->pad, button, down);
    frame(m);
  }
}

int main(void) {
  const char *bindings = "button ui_up = key up, pad dpad_up, pad left_y-\n"
                         "button ui_down = key down, pad dpad_down, pad left_y+\n"
                         "button ui_left = key left, pad dpad_left, pad left_x-\n"
                         "button ui_right = key right, pad dpad_right, pad left_x+\n"
                         "button ui_accept = key return, pad south\n"
                         "button ui_back = key escape, pad east\n";
  Menu m = {0};
  if (bk_actions_new(&m.controls) || bk_actions_load(m.controls, S(bindings))) return 1;
  bk_actions_id(m.controls, S("ui_up"), &m.nav.up);
  bk_actions_id(m.controls, S("ui_down"), &m.nav.down);
  bk_actions_id(m.controls, S("ui_left"), &m.nav.left);
  bk_actions_id(m.controls, S("ui_right"), &m.nav.right);
  bk_actions_id(m.controls, S("ui_accept"), &m.nav.accept);
  bk_actions_id(m.controls, S("ui_back"), &m.nav.back);
  if (bk_gamepads_new_virtual_only(&m.pads)) return 1;      /* a real game: bk_gamepads_new */
  bk_gamepads_add_virtual(m.pads, S("the player's pad"), BK_PAD_KIND_XBOX, &m.pad);

  uint32_t column = 0, play = 0, volume = 0, quit = 0, focused = 0;
  if (bk_ui_new(320, 240, &m.ui) || bk_ui_add_column(m.ui, BK_UI_ROOT, &column)) return 1;
  bk_ui_add_button(m.ui, column, S("Play"), &play);
  bk_ui_add_slider(m.ui, column, 0, 10, 5, &volume);
  bk_ui_add_button(m.ui, column, S("Quit"), &quit);
  bk_ui_set_key_nav(m.ui, 0);                               /* the keyboard goes through the actions too */

  tap(&m, BK_PAD_BUTTON_DPAD_DOWN);
  bk_ui_focused(m.ui, &focused);
  assert(focused == play);                                  /* from nothing to the first widget */
  tap(&m, BK_PAD_BUTTON_DPAD_DOWN);
  tap(&m, BK_PAD_BUTTON_DPAD_RIGHT);                        /* left and right step a focused slider */
  float value = 0;
  bk_ui_focused(m.ui, &focused);
  bk_ui_value(m.ui, volume, &value);
  assert(focused == volume && value > 5);
  tap(&m, BK_PAD_BUTTON_DPAD_DOWN);
  tap(&m, BK_PAD_BUTTON_SOUTH);
  assert(bk_ui_clicked(m.ui, quit) == 1);
  BkUiEvent e = {0};
  bk_ui_poll(m.ui, &e);
  assert(e.widget == volume && e.kind == BK_UI_EVENT_CHANGED);
  bk_ui_free(m.ui);
  bk_gamepads_free(m.pads);
  bk_actions_free(m.controls);
  return 0;
}
```

### Themes and per-widget styles

How widgets look comes from the **theme**, a `BkUiTheme`: one `BkUiStyle` per kind (`panel` for the containers, then
`label`, `button`, `image`, `checkbox`, `slider`, `text_input`, `viewport` and more for the tool panels), the focus
colour, and the fitted widths of sliders and text inputs. A style has colours for each state (`normal`, `hovered`,
`pressed`, `disabled`: background, border and text), a default padding, a text size and a border width.
`bk_ui_theme_default` fills in the default dark theme. Themes and styles are plain structs: take a copy, change it, set
it back. Set a theme's `struct_size` before the first call that fills it, so that a later version of the library knows
how much room you have.

```c
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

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
  BkUi *ui = NULL;
  uint32_t row = 0, keep = 0, delete_button = 0, panel = 0;
  if (bk_ui_new(300, 160, &ui) || bk_ui_add_row(ui, BK_UI_ROOT, &row)) return 1;
  bk_ui_set_anchor(ui, row, BK_UI_ANCHOR_CENTER, 0, 0);
  bk_ui_set_gap(ui, row, 10);
  bk_ui_add_button(ui, row, S("Save"), &keep);
  bk_ui_add_button(ui, row, S("Delete"), &delete_button);

  BkUiTheme dark = {.struct_size = sizeof(BkUiTheme)};
  bk_ui_theme_default(&dark);
  BkUiTheme light = dark;
  light.button.normal = (BkUiStateColors){.background = 0xe6e8f0ff, .border = 0x969cb4ff, .text = 0x1e2230ff};
  light.button.text_px = 20;
  light.focus = 0xe67814ff;
  bk_ui_set_theme(ui, &light);                              /* every button follows */
  BkUiStyle style = {0};
  bk_ui_style(ui, keep, &style);
  assert(style.normal.background == 0xe6e8f0ff);

  BkUiStyle danger = {0};
  bk_ui_style(ui, delete_button, &danger);                  /* a copy of what it uses now */
  danger.normal = (BkUiStateColors){.background = 0xaa2828ff, .border = 0xdc6464ff, .text = 0xffffffff};
  danger.border_width = 2;
  bk_ui_set_style(ui, delete_button, &danger);              /* its own style, kept when the theme changes */
  bk_ui_set_theme(ui, &dark);
  bk_ui_style(ui, delete_button, &danger);
  bk_ui_style(ui, keep, &style);
  assert(danger.border_width == 2 && style.text_px == 16);
  bk_ui_set_style(ui, delete_button, NULL);                 /* back to the theme's */

  bk_ui_add_column(ui, BK_UI_ROOT, &panel);                 /* containers draw nothing until their style has colours */
  BkUiStyle look = {0};
  bk_ui_style(ui, panel, &look);
  look.normal.background = 0x141824dc;
  bk_ui_set_style(ui, panel, &look);

  BkSurface *screen = NULL;
  if (bk_surface_new(300, 160, &screen)) return 1;
  bk_surface_fill(screen, 0x28283cff);
  bk_ui_draw(ui, screen);
  int failed = save(screen, "themed.png");
  bk_surface_free(screen);
  bk_ui_free(ui);
  return failed;
}
```

#### Themes in files

A theme can live in a text file, so a game's look can be changed without touching its code (and reloaded while it
runs). The format is brightkiln's own: a header line, then one `name = value` per line. Anything left out keeps the
default theme's value, so a file only lists what it changes; `#` starts a comment.

```text
brightkiln theme 1
# A warm look for the menu buttons.
button.normal.background = 120 60 40
button.hovered.background = 150 80 50 255   # R G B is opaque; R G B A
button.padding = 14 8                       # all sides, X Y, or left top right bottom
button.text_px = 18
focus = 255 196 64
slider_length = 140
```

The names are `STYLE.STATE.PART` for colours (styles as the fields of `BkUiTheme`, with `float` for `float_`; states
`normal`, `hovered`, `pressed`, `disabled`; parts `background`, `border`, `text`), `STYLE.padding`, `STYLE.text_px` and
`STYLE.border_width`, and the theme-wide fields such as `focus`, `slider_length` and `text_input_length`, among them
`caret_blink` (seconds per phase of a text field's blinking caret, 0.5; 0 keeps it steady) and `caret_width` (logical
pixels, 1). Each may appear once. Colours are whole numbers from 0 to 255; the other values are decimal numbers within a
style's limits (`text_px` 1 to 512, `border_width` 0 to 64, lengths and padding 0 to 1e6).

`bk_ui_theme_load(path, len, &line, &theme)` and `bk_ui_theme_from_text` read one; `bk_ui_theme_save` and
`bk_ui_theme_to_text` write every setting in a fixed order, with numbers that read back exactly. Reading is all or
nothing: wrong text is `BK_ERR_INVALID`, `line` says where, `bk_last_error_message` what, and your theme is left as it
was.

```c
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  const char *text = "brightkiln theme 1\n"
                     "button.normal.background = 120 60 40   # the rest stays dark\n"
                     "button.text_px = 18\n";
  uint32_t line = 0;
  BkUiTheme warm = {.struct_size = sizeof(BkUiTheme)}, dark = warm, theme = warm;
  if (bk_ui_theme_default(&dark) || bk_ui_theme_from_text(S(text), &line, &warm)) return 1;
  assert(warm.button.normal.background == 0x783c28ff);
  assert(warm.slider.normal.background == dark.slider.normal.background);
  if (bk_ui_theme_save(&warm, S("warm.txt"))) return 1;

  BkUi *ui = NULL;
  if (bk_ui_new(300, 160, &ui)) return 1;
  if (bk_ui_theme_load(S("warm.txt"), &line, &theme) == BK_OK) {
    bk_ui_set_theme(ui, &theme);
  } else {
    uint8_t why[256];                                       /* keep the old look, say what is wrong */
    size_t n = bk_last_error_message(why, sizeof why);
    printf("theme not loaded, line %u: %.*s\n", line, (int)(n < sizeof why ? n : sizeof why), (const char *)why);
  }
  bk_ui_theme(ui, &theme);
  assert(theme.button.text_px == 18);
  bk_ui_free(ui);
  return 0;
}
```

`demos/ui/ui_demo.c` keeps its light theme in `demos/ui/themes/light.txt` and reloads it with F5.

### Fonts and images

The built-in font is there from the start (`BK_UI_BUILTIN_FONT`). `bk_ui_register_font` copies another in and
`bk_ui_set_font` uses it for one widget. Images work the same way: `bk_ui_register_image` copies a surface, an image
widget shows it, `bk_ui_set_tint` colours it, and `bk_ui_update_image` replaces its pixels later (any size). The font
and the surface stay yours, to free when you like.

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkUi *ui = NULL;
  BkSurface *heart = NULL, *screen = NULL;
  BkFont *font = NULL;
  uint32_t hud = 0, picture = 0, image = 0, score = 0, faded = 0, extra = 0;
  if (bk_ui_new(320, 120, &ui) || bk_ui_add_row(ui, BK_UI_ROOT, &hud)) return 1;
  bk_ui_set_anchor(ui, hud, BK_UI_ANCHOR_TOP_LEFT, 8, 8);
  bk_ui_set_gap(ui, hud, 8);
  bk_ui_set_align(ui, hud, BK_UI_ALIGN_CENTER);

  if (bk_surface_new(16, 16, &heart)) return 1;
  bk_draw_circle(heart, 8, 8, 7, 0xe63c50ff);
  bk_ui_register_image(ui, heart, &picture);
  bk_surface_free(heart);                                   /* the UI has its own copy */
  for (int i = 0; i < 3; i++) bk_ui_add_image(ui, hud, picture, &image);
  bk_ui_add_label(ui, hud, S("score 120"), &score);
  if (bk_font_builtin(&font)) return 1;                     /* or bk_font_load, with a TrueType file's bytes */
  bk_ui_register_font(ui, font, &extra);
  bk_font_free(font);
  bk_ui_set_font(ui, score, extra);
  bk_ui_add_image(ui, hud, picture, &faded);
  bk_ui_set_tint(ui, faded, 0xffffff50);                    /* an empty heart */
  BkUiRect r = {0};
  bk_ui_layout(ui);
  bk_ui_rect(ui, faded, &r);
  assert(r.w == 16 && r.h == 16);                           /* an image widget fits its image */

  if (bk_surface_new(320, 120, &screen)) return 1;
  bk_ui_draw(ui, screen);
  BkUiDrawCmd commands[32];
  size_t count = 0;
  int images = 0;
  bk_ui_last_draw_list(ui, commands, 32, &count);
  for (size_t i = 0; i < count && i < 32; i++) images += commands[i].kind == BK_UI_DRAW_IMAGE;
  assert(images == 4);
  bk_surface_free(screen);
  bk_ui_free(ui);
  return 0;
}
```

### A viewport: the game inside the UI

Editors and tools show the scene in a panel. A **viewport** widget shows a registered image as a render target: draw the
scene into a surface, hand it over with `bk_ui_update_image`, and the viewport shows it stretched over its rectangle.
Make the target the size of the viewport's rectangle to draw it pixel for pixel. Pointer input over a viewport passes
through: the UI does not consume a click there (it only gives the viewport the focus), and `bk_ui_viewport_point` turns
a window position into a position in the image (1 inside, 0 outside).

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  const BkUiSize fill = {BK_UI_SIZE_FILL, 1};
  BkUi *ui = NULL;
  BkSurface *dot = NULL, *scene = NULL, *screen = NULL;
  uint32_t main_row = 0, target = 0, view = 0, side = 0, add = 0, focused = 0, pixel = 0;
  if (bk_ui_new(480, 300, &ui) || bk_surface_new(1, 1, &dot)) return 1;
  bk_ui_add_row(ui, BK_UI_ROOT, &main_row);
  bk_ui_set_size(ui, main_row, fill, fill);
  bk_ui_register_image(ui, dot, &target);
  bk_ui_add_viewport(ui, main_row, target, &view);
  bk_ui_set_size(ui, view, fill, fill);
  bk_ui_add_column(ui, main_row, &side);
  bk_ui_set_size(ui, side, (BkUiSize){BK_UI_SIZE_FIXED, 160}, fill);
  bk_ui_add_button(ui, side, S("Add box"), &add);

  BkUiRect v = {0};
  bk_ui_layout(ui);
  bk_ui_rect(ui, view, &v);
  if (bk_surface_new((uint32_t)v.w, (uint32_t)v.h, &scene)) return 1;      /* as big as the viewport */
  bk_surface_fill(scene, 0x1e3c28ff);
  bk_draw_rect(scene, 20, 20, 40, 40, 0xf0c850ff);
  bk_ui_update_image(ui, target, scene);

  float x = 0, y = 0;
  int used = bk_ui_pointer_button(ui, 1, 1, v.x + 30, v.y + 25);
  assert(used == 0);                                        /* not consumed: the game handles the click */
  int inside = bk_ui_viewport_point(ui, view, v.x + 30, v.y + 25, &x, &y);
  assert(inside == 1 && x == 30 && y == 25);
  bk_ui_focused(ui, &focused);
  assert(focused == view);
  inside = bk_ui_viewport_point(ui, view, v.x + v.w + 10, v.y, &x, &y);
  assert(inside == 0);                                      /* outside the viewport */

  if (bk_surface_new(480, 300, &screen)) return 1;
  bk_ui_draw(ui, screen);
  bk_surface_get_pixel(screen, v.x + 30, v.y + 30, &pixel);
  assert(pixel == 0xf0c850ff);
  bk_surface_free(screen);
  bk_surface_free(scene);
  bk_surface_free(dot);
  bk_ui_free(ui);
  return 0;
}
```

With a viewport focused, as with nothing focused, the UI takes only Tab from the keyboard: the arrows and Escape go to
the game.

### A document in a viewport

An image editor shows its canvas in a viewport too. A `BkImgView` ([editor guide](editor.md#the-canvas-view)) as big as
the viewport's rectangle draws a document zoomed and panned into it, one view pixel per screen pixel: `bk_img_view_show`
puts its pixels into the viewport's image, and `bk_img_view_pixel_at` turns the position `bk_ui_viewport_point` gives
into the canvas pixel under the pointer. Each frame, call `bk_img_view_update` after the document changed and show it
again: the view draws in the background and shows what it has (`bk_img_view_state` says when it is all there). When the
viewport is resized, give the view the new rectangle with `bk_img_view_set_size`, with the UI's scale as the view's.

```c
#include <assert.h>
#include <stdlib.h>
#include "brightkiln.h"

static int about(uint32_t a, uint32_t b) { return a > b ? a - b <= 1 : b - a <= 1; }

int main(void) {
  const BkUiSize fill = {BK_UI_SIZE_FILL, 1};
  const BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
  BkImgDoc *doc = NULL;
  BkImgRaster *sky = NULL;
  uint64_t layer = 0;
  if (bk_img_doc_new(640, 400, BK_IMG_DEPTH_U8, &doc) || bk_img_raster_new(640, 400, &rgba, &sky)) return 1;
  bk_img_raster_fill(sky, (float[4]){0.3f, 0.5f, 0.9f, 1.0f});
  if (bk_img_doc_add_pixels(doc, &(BkImgNewLayer){0, 0, "sky", 3}, sky, 0, 0, &layer)) return 1;
  bk_img_raster_free(sky);

  BkUi *ui = NULL;
  BkSurface *dot = NULL, *screen = NULL;
  uint32_t image = 0, port = 0, state = 0, pixel = 0;
  if (bk_ui_new(480, 300, &ui) || bk_surface_new(1, 1, &dot) || bk_surface_new(480, 300, &screen)) return 1;
  bk_ui_register_image(ui, dot, &image);
  bk_ui_add_viewport(ui, BK_UI_ROOT, image, &port);
  bk_ui_set_size(ui, port, fill, fill);
  BkUiRect r = {0};
  bk_ui_layout(ui);
  bk_ui_rect(ui, port, &r);

  BkImgView *view = NULL;
  if (bk_img_view_new((uint32_t)r.w, (uint32_t)r.h, 1.0, &view)) return 1;             /* as big as the viewport */
  bk_img_view_fit(view, doc);
  bk_img_view_update(view, doc);                            /* draws in the background */
  bk_img_view_wait(view, -1, &state);                       /* however long it takes */
  if (state != BK_IMG_VIEW_CURRENT || bk_img_view_show(view, ui, image)) return 1;     /* the document is in it */

  int32_t x = r.x + r.w / 2, y = r.y + r.h / 2;
  int used = bk_ui_pointer_button(ui, 1, 1, x, y);
  assert(used == 0);                                        /* the click goes to the editor's tools */
  float px = 0, py = 0;
  int64_t cx = 0, cy = 0;
  bk_ui_viewport_point(ui, port, x, y, &px, &py);
  bk_img_view_pixel_at(view, (int64_t)px, (int64_t)py, &cx, &cy);          /* the canvas pixel under the pointer */
  assert(llabs(cx - 320) <= 1 && llabs(cy - 200) <= 1);

  bk_ui_draw(ui, screen);
  bk_surface_get_pixel(screen, x, y, &pixel);
  assert(about(pixel >> 24, 77) && about(pixel >> 16 & 255, 128) && about(pixel >> 8 & 255, 230));
  bk_img_view_free(view);
  bk_surface_free(screen);
  bk_surface_free(dot);
  bk_ui_free(ui);
  bk_img_doc_free(doc);
  return 0;
}
```

### The cursor

A UI knows which cursor its widgets want: an I-beam over text fields, resize arrows over split bars, table column
edges and floating windows' edges, a moving cursor while a panel is dragged. `bk_ui_cursor` reports it as a
`BK_CURSOR_*` shape; show it with `bk_display_set_cursor` once a frame, after input. A widget can have its own with
`bk_ui_set_widget_cursor` (it covers its descendants too, apart from those with a cursor of their own or of their kind),
such as `BK_CURSOR_CROSSHAIR` on the game's viewport or `BK_CURSOR_HAND` on a link-like button; `BK_CURSOR_AUTO` takes
it away.

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkUi *ui = NULL;
  uint32_t name = 0, shape = 0;
  if (bk_ui_new(320, 200, &ui) || bk_ui_add_text_input(ui, BK_UI_ROOT, S("Ada"), &name)) return 1;
  bk_ui_set_size(ui, name, (BkUiSize){BK_UI_SIZE_FIXED, 150}, (BkUiSize){BK_UI_SIZE_FIXED, 30});
  bk_ui_layout(ui);
  bk_ui_pointer_moved(ui, 10, 10);
  bk_ui_cursor(ui, &shape);
  assert(shape == BK_CURSOR_TEXT);                          /* in a frame: bk_display_set_cursor(window, shape) */
  bk_ui_free(ui);
  return 0;
}
```

### High-DPI screens: scale

Layout is in logical pixels; the viewport, the draw list and pointer positions are physical. The scale is physical
pixels per logical pixel (0.25 to 16): on a Retina screen with a window twice as many pixels across, set it to 2 and
the UI keeps its size on screen while text and edges get sharper. Edges are rounded to whole pixels, so neighbours
always meet exactly.

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkUi *ui = NULL;
  BkUiRect r = {0};
  uint32_t start = 0, w = 0, h = 0;
  if (bk_ui_new(800, 600, &ui) || bk_ui_add_button(ui, BK_UI_ROOT, S("Start"), &start)) return 1;
  bk_ui_set_size(ui, start, (BkUiSize){BK_UI_SIZE_FIXED, 100}, (BkUiSize){BK_UI_SIZE_FIXED, 30});
  bk_ui_layout(ui);
  bk_ui_rect(ui, start, &r);
  assert(r.w == 100 && r.h == 30);
  bk_ui_set_scale(ui, 2);                                   /* the root is now 400 x 300 logical pixels */
  bk_ui_layout(ui);
  bk_ui_rect(ui, start, &r);
  assert(r.w == 200 && r.h == 60);
  bk_ui_set_viewport(ui, 1600, 1200);                       /* the window grew: tell the UI */
  bk_ui_viewport(ui, &w, &h);
  assert(w == 1600 && h == 1200);
  bk_ui_free(ui);
  return 0;
}
```

In a window whose surface follows its size (`BK_SURFACE_FOLLOW`, see "Windows that follow their size"), give the UI the
surface's size as its viewport and the window's scale factor as its scale, once after opening and again on every
`BK_EV_RESIZED`: the event's `a` and `b` are the new surface size in screen pixels and its `fx` the window's factor. The
UI then reflows when the window is resized and is sharp on a high-DPI screen, instead of being stretched:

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
  BkWindowOptions options = bk_window_options(960, 600);
  options.surface = BK_SURFACE_FOLLOW;
  BkDisplay *window = NULL;
  BkSurface *screen = NULL;
  BkUi *ui = NULL;
  uint32_t notes = 0, shape = 0;
  double scale = 1;
  if (bk_display_open_ex(&options, S("Tool"), &window)) {
    fprintf(stderr, "could not open a window\n");
    return 1;
  }
  bk_display_surface(window, &screen);
  bk_display_scale_factor(window, &scale);
  if (bk_ui_new(bk_surface_width(screen), bk_surface_height(screen), &ui)) return 1;
  bk_ui_set_scale(ui, (float)scale);
  bk_ui_add_text_area(ui, BK_UI_ROOT, S("Resize me"), &notes);
  bk_ui_set_size(ui, notes, (BkUiSize){BK_UI_SIZE_FILL, 1}, (BkUiSize){BK_UI_SIZE_FILL, 1});

  int running = 1;
  while (running) {
    BkInputEvent e;
    while (bk_display_poll(window, &e) == 1) {
      if (e.kind == BK_EV_QUIT) running = 0;
      if (e.kind == BK_EV_RESIZED) {
        bk_ui_set_viewport(ui, (uint32_t)e.a, (uint32_t)e.b);
        bk_ui_set_scale(ui, e.fx);
      }
      bk_ui_handle_event(ui, &e);
    }
    bk_ui_cursor(ui, &shape);
    bk_display_set_cursor(window, shape);
    bk_surface_fill(screen, 0x141824ff);
    bk_ui_draw(ui, screen);
    bk_display_flip(window);
    wait_ms(16);
  }
  bk_ui_free(ui);
  bk_display_close(window);
  return 0;
}
```

A setting of your own (a "bigger text" option, say) goes on top: `bk_ui_set_scale(ui, e.fx * factor)`.

### Drawing on the GPU

`bk_ui_draw_canvas` draws the same UI on a GPU canvas, within 2 per channel of `bk_ui_draw`. A viewport's render target
can stay on the GPU too: draw the scene on an offscreen canvas of the same context, make an image of it with
`bk_gpu_canvas_to_image`, and give it to the viewport with `bk_ui_set_gpu_image` (the registered image must be the same
size). Nothing is read back.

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
  BkGpuCanvas *screen = NULL, *scene = NULL;
  BkSurface *blank = NULL, *seen = NULL;
  BkUi *ui = NULL;
  uint32_t target = 0, view = 0, pixel = 0;
  if (bk_gpu_canvas_new(gpu, 320, 200, &screen) || bk_ui_new(320, 200, &ui)) return 1;
  if (bk_surface_new(200, 120, &blank)) return 1;           /* the size the GPU image will have */
  bk_ui_register_image(ui, blank, &target);
  bk_ui_add_viewport(ui, BK_UI_ROOT, target, &view);
  bk_ui_set_size(ui, view, (BkUiSize){BK_UI_SIZE_FIXED, 200}, (BkUiSize){BK_UI_SIZE_FIXED, 120});
  bk_ui_set_anchor(ui, view, BK_UI_ANCHOR_CENTER, 0, 0);

  if (bk_gpu_canvas_new(gpu, 200, 120, &scene)) return 1;   /* offscreen, on the same context as the screen */
  for (int frame = 0; frame < 3; frame++) {
    BkGpuImage *image = NULL;
    bk_gpu_canvas_clear(scene, 0x142846ff);
    bk_gpu_fill_circle(scene, 40 + frame * 40, 60, 18, 0xf0aa3cff);
    if (bk_gpu_canvas_to_image(scene, &image) || bk_ui_set_gpu_image(ui, target, image)) return 1;
    bk_gpu_image_free(image);                               /* the UI keeps its own hold on it */
    bk_gpu_canvas_clear(screen, 0x0a0a14ff);
    bk_ui_draw_canvas(ui, screen);
  }
  BkUiRect r = {0};
  bk_ui_rect(ui, view, &r);
  if (bk_gpu_canvas_read(screen, &seen)) return 1;
  bk_surface_get_pixel(seen, r.x + 120, r.y + 60, &pixel);
  assert(pixel == 0xf0aa3cff);
  bk_surface_free(seen);
  bk_surface_free(blank);
  bk_ui_free(ui);
  bk_gpu_canvas_free(scene);
  bk_gpu_canvas_free(screen);
  bk_gpu_context_free(gpu);
  return 0;
}
```

In a GPU window, draw on the window's canvas and make the offscreen canvas on its context (`bk_gpu_window_canvas` and
`bk_gpu_window_context`).

### Your own renderer: the draw list

`bk_ui_draw_list` copies out the commands that draw the UI (and ends the frame, like `bk_ui_draw`), in physical pixels
and back to front: filled rectangles, outlines drawn inward, text (top-left corner, size, colour, font id), laid-out
text (labels that wrap or are styled), images (with a source rectangle and a tint) and clip rectangles to push and pop.
Anything that can draw those can draw the UI, so the toolkit is not tied to brightkiln's renderers. It copies at most
`cap` commands and gives the full count; if your array was too small, `bk_ui_last_draw_list` copies the same list again.
A text command's string comes from `bk_ui_draw_text`, by the command's index.

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkUi *ui = NULL;
  BkSurface *screen = NULL;
  uint32_t hi = 0;
  if (bk_ui_new(200, 80, &ui) || bk_ui_add_button(ui, BK_UI_ROOT, S("Hi"), &hi)) return 1;
  if (bk_surface_new(200, 80, &screen)) return 1;

  /* A tiny renderer: rectangles and outlines only, with brightkiln's drawing calls (a full one also honours the
     clips). */
  BkUiDrawCmd list[64];
  size_t count = 0;
  bk_ui_draw_list(ui, list, 64, &count);
  assert(count == 5 && list[0].kind == BK_UI_DRAW_PUSH_CLIP && list[4].kind == BK_UI_DRAW_POP_CLIP);
  for (size_t i = 0; i < count && i < 64; i++) {
    const BkUiRect r = list[i].rect;
    uint8_t text[64];
    size_t len = 0;
    switch (list[i].kind) {
    case BK_UI_DRAW_RECT:
      bk_draw_rect(screen, r.x, r.y, r.w, r.h, list[i].color);
      break;
    case BK_UI_DRAW_RECT_OUTLINE:
      bk_draw_rect_outline(screen, r.x, r.y, r.w, r.h, list[i].thickness, list[i].color);
      break;
    case BK_UI_DRAW_TEXT:
      bk_ui_draw_text(ui, i, text, sizeof text, &len);
      assert(len == 2 && memcmp(text, "Hi", 2) == 0);
      break;
    default:                                                /* the root clips */
      break;
    }
  }
  bk_surface_free(screen);
  bk_ui_free(ui);
  return 0;
}
```

`demos/ui/ui_demo.c` puts all of this together: a settings panel with every kind of widget next to a small game in a
viewport with a HUD over it, theme and scale switching, keyboard, mouse and gamepad navigation, in a window that
follows its size at the screen's pixel density, with the UI's cursor. `demos/input/actions_demo.c`
builds its controls screen from these widgets.

### Immediate style: a panel as code

Some panels mirror your game's state so closely that keeping widgets in step with it is most of the work: a debug
overlay listing live enemies, a quick tuning panel, an editor's list of objects. For those, the `bk_ui_imm_*` calls let
you describe the panel as code that runs every frame, in the order things appear, and keep no widget ids at all:

```c
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

typedef struct {
  float gravity;
  int32_t god_mode;
  int spawned, count;
  char enemies[8][16];
} Game;

static void debug_panel(BkUi *ui, uint32_t panel, Game *game) {
  char text[32];
  bk_ui_imm_begin(ui, panel);
  snprintf(text, sizeof text, "%d enemies", game->count);
  bk_ui_imm_label(ui, S(text), NULL);
  bk_ui_imm_checkbox(ui, S("God mode"), &game->god_mode);
  bk_ui_imm_begin_row(ui, NULL);
  bk_ui_imm_label(ui, S("Gravity"), NULL);
  bk_ui_imm_slider(ui, 0, 20, &game->gravity);
  bk_ui_imm_end_scope(ui);
  int killed = -1;
  for (int i = 0; i < game->count; i++) {
    const char *name = game->enemies[i];
    bk_ui_imm_id(ui, S(name));                              /* one row per enemy, followed by its name */
    bk_ui_imm_begin_row(ui, NULL);
    bk_ui_imm_label(ui, S(name), NULL);
    if (bk_ui_imm_button(ui, S("Kill")) == 1) killed = i;
    bk_ui_imm_end_scope(ui);
  }
  if (killed >= 0) {
    game->count--;
    memmove(game->enemies[killed], game->enemies[killed + 1], (size_t)(game->count - killed) * sizeof game->enemies[0]);
  }
  if (bk_ui_imm_button(ui, S("Spawn")) == 1 && game->count < 8) {
    snprintf(game->enemies[game->count++], sizeof game->enemies[0], "enemy%d", ++game->spawned % 1000);
  }
  bk_ui_imm_end(ui);
}

int main(void) {
  Game game = {.gravity = 9.8f, .count = 2, .enemies = {"bat", "slime"}};
  BkUi *ui = NULL;
  BkSurface *screen = NULL;
  uint32_t panel = 0, first[8] = {0}, again[8] = {0}, bat[2] = {0};
  size_t n = 0;
  if (bk_ui_new(320, 240, &ui) || bk_ui_add_column(ui, BK_UI_ROOT, &panel)) return 1;
  if (bk_surface_new(320, 240, &screen)) return 1;
  bk_ui_set_gap(ui, panel, 4);

  debug_panel(ui, panel, &game);
  bk_ui_children(ui, panel, first, 8, &n);
  debug_panel(ui, panel, &game);
  bk_ui_children(ui, panel, again, 8, &n);
  assert(n == 6 && memcmp(first, again, sizeof first) == 0);               /* the same widgets, frame after frame */

  /* Click the first enemy's Kill button; the next frame's call answers it. */
  BkUiRect r = {0};
  bk_ui_children(ui, first[3], bat, 2, &n);
  bk_ui_layout(ui);
  bk_ui_rect(ui, bat[1], &r);
  bk_ui_pointer_button(ui, 1, 1, r.x + 2, r.y + 2);
  bk_ui_pointer_button(ui, 1, 0, r.x + 2, r.y + 2);
  debug_panel(ui, panel, &game);
  bk_ui_draw(ui, screen);                                   /* ends the frame: the click has been answered */
  debug_panel(ui, panel, &game);                            /* no call makes the "bat" row now: it is removed */
  assert(game.count == 1 && strcmp(game.enemies[0], "slime") == 0 && bk_ui_contains(ui, first[3]) == 0);
  bk_surface_free(screen);
  bk_ui_free(ui);
  return 0;
}
```

How it works: the first frame's calls make ordinary widgets; later frames reuse them, matching each call to last
frame's call of the same kind at the same place among same-kind calls in its scope (a row, column or grid opened with
`bk_ui_imm_begin_row` and the like, closed with `bk_ui_imm_end_scope`), or with the same `bk_ui_imm_id` just before it.
Widgets whose call did not come in a frame are removed when the frame ends, and the panel's children follow the order of
the calls. Give list items an id (above, each enemy's row), so that removing one item keeps the widgets of the others
with them: their focus and hover stay where they were.

Values go both ways. `bk_ui_imm_checkbox` and `bk_ui_imm_slider` take a pointer to your value: if the user changed the
widget since the last frame they write the new value there and return 1, otherwise the widget shows yours.
`bk_ui_imm_text_input` returns 1 the same way but leaves the text with the widget: read it with `bk_ui_text`. A button
returns 1 in the frame after its click, until `bk_ui_draw` ends that frame, so call the panel between handling input and
drawing, once per frame.

The widgets are ordinary ones, so everything else in this chapter applies to them: `bk_ui_imm_last` gives the widget of
the last call, and `bk_ui_imm_created` says whether that call just made it, which is the moment to style it once.
Themes, focus, keyboard and gamepad navigation work as before, and a retained menu and an immediate panel can share one
`BkUi`.

### Tool panels: splits, tabs, docking, views and text editing

The same toolkit builds editor-style tools. **Splits** (`bk_ui_add_split`) share their room between panes with bars the
user drags; **tabs** (`bk_ui_add_tabs`) show one page at a time (`bk_ui_set_tab_title`, `bk_ui_select_tab`; drag a
header to reorder); **scroll boxes** (`bk_ui_add_scroll`) scroll whatever is in them with the wheel
(`bk_ui_pointer_wheel`, or `bk_ui_handle_event`), scrollbars, Page Up/Down and dragging.

A **dock** (`bk_ui_add_dock`) arranges named panels the user can rearrange by dragging their tabs: onto another stack,
to a side of one (the drop targets show while dragging), or out into a floating window. `bk_ui_dock_move` does the same
from code, with a `BkUiDockTarget` (`BK_UI_DOCK_TAB`, `_SPLIT` or `_FLOAT`). Each change queues `BK_UI_EVENT_DOCKED`;
save the arrangement with `bk_ui_dock_layout_text` or `bk_ui_save_dock_layout` and put it back next run with
`bk_ui_set_dock_layout_text` or `bk_ui_load_dock_layout`.

**Views** show your data without copying it: `bk_ui_add_list`, `bk_ui_add_tree` and `bk_ui_add_table` ask a
`BkUiRowSource`, a struct of callbacks, for the rows they show, so a list of a million items costs only the visible
rows. Rows are named by keys you choose, which the selection (`bk_ui_selection`), the cursor (`bk_ui_view_cursor`) and
expanded rows keep across changes; call `bk_ui_view_invalidate` when your data changes. Typing while a view has focus
finds a row by its first cell (`bk_ui_type_text` does it; `BK_UI_SELECT_MULTI` views also select by a rubber band
dragged from empty space), and rows marked with `bk_ui_row_set_movable` can be dragged among their siblings: the view
queues `BK_UI_EVENT_ROW_MOVED` with the row's key in `data` and its new index in `ascending`, and your data moves it. A
**text area** (`bk_ui_add_text_area`) edits many lines with selection, undo (`bk_ui_undo`, Ctrl+Z), the clipboard
(`bk_ui_set_clipboard` connects the system's), wrapping (`bk_ui_set_wrap`) and IME composition (`bk_ui_ime_preedit`,
`bk_ui_ime_commit`). Call `bk_ui_step(ui, dt)` on your fixed step: it times double clicks and undo groups.

The callbacks run inside `bk_ui_*` calls, so they must not call back into the same `BkUi`; the `bk_ui_row_*` calls that
fill a row are what they are for. The UI copies the struct but not what its `user` points to: keep that alive until the
UI is freed, or free it in the source's `release` callback.

```c
#include <assert.h>
#include <inttypes.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

/* An outline of the game's objects: kinds at the top (keys 1, 2), objects under them (key kind * 100 + i). */
typedef struct {
  const char *name;
  const char *objects[4];
  size_t count;
} Kind;

static const Kind scene[2] = {{"Enemies", {"bat", "slime"}, 2}, {"Pickups", {"coin"}, 1}};

static size_t count(void *user, int32_t has_parent, uint64_t parent) {
  const Kind *kinds = user;
  if (!has_parent) return 2;
  return parent <= 2 ? kinds[parent - 1].count : 0;
}

static void row(void *user, int32_t has_parent, uint64_t parent, size_t index, BkUiRow *r) {
  const Kind *kinds = user;
  if (has_parent) {
    bk_ui_row_set_key(r, parent * 100 + index);
    bk_ui_row_add_cell(r, S(kinds[parent - 1].objects[index]));
  } else {
    bk_ui_row_set_key(r, index + 1);
    bk_ui_row_set_has_children(r, 1);
    bk_ui_row_add_cell(r, S(kinds[index].name));
  }
}

static int32_t parent_of(void *user, uint64_t key, uint64_t *parent) {
  (void)user;
  if (key < 100) return 0;                                  /* a kind: at the top level */
  *parent = key / 100;
  return 1;
}

int main(void) {
  const BkUiSize fill = {BK_UI_SIZE_FILL, 1};
  BkUi *editor = NULL;
  uint32_t dock = 0, outline = 0, script = 0, tree = 0, code = 0;
  if (bk_ui_new(960, 600, &editor) || bk_ui_add_dock(editor, BK_UI_ROOT, &dock)) return 1;
  bk_ui_set_size(editor, dock, fill, fill);
  bk_ui_add_dock_panel(editor, dock, S("outline"), S("Outline"), &outline);
  bk_ui_add_dock_panel(editor, dock, S("script"), S("Script"), &script);
  BkUiDockTarget left = {.kind = BK_UI_DOCK_SPLIT, .node = dock, .side = BK_UI_SIDE_LEFT};
  if (bk_ui_dock_move(editor, outline, &left)) return 1;    /* along the dock's left edge */

  BkUiRowSource source = {.user = (void *)scene, .count = count, .row = row, .parent = parent_of};
  bk_ui_add_tree(editor, outline, &tree);
  bk_ui_set_size(editor, tree, fill, fill);
  bk_ui_set_view_source(editor, tree, &source);
  bk_ui_set_expanded(editor, tree, 1, 1);
  bk_ui_add_text_area(editor, script, S("on_hit():\n    lives -= 1\n"), &code);
  bk_ui_set_size(editor, code, fill, fill);

  uint64_t picked[4] = {0};
  size_t n = 0, len = 0;
  BkUiEvent e;
  bk_ui_focus(editor, tree);
  bk_ui_set_view_cursor(editor, tree, 100);
  bk_ui_key(editor, BK_K_DOWN, 1, 0);                       /* the user picks "slime" */
  while (bk_ui_poll(editor, &e) == 1) {
    if (e.widget == tree && e.kind == BK_UI_EVENT_CHANGED) {
      bk_ui_selection(editor, tree, picked, 4, &n);
      printf("selected %" PRIu64 "\n", picked[0]);          /* 101 */
    }
  }
  assert(n == 1 && picked[0] == 101);
  char layout[256];
  const char *starts = "brightkiln dock 1\nsplit horizontal\n";
  bk_ui_dock_layout_text(editor, dock, (uint8_t *)layout, sizeof layout, &len);        /* keep it with the project */
  assert(len <= sizeof layout && strncmp(layout, starts, strlen(starts)) == 0);
  bk_ui_free(editor);
  return 0;
}
```

#### Dock layouts in files

Layout text starts with the line `brightkiln dock 1`. Then comes the main tree, one line per node: `split horizontal`
or `split vertical` for a split, and `tabs` followed by its panels' names in order for a stack, the selected one marked
with `*`. A split's children are indented two spaces under it, each starting with its weight. Each floating window
follows, bottom to top, as `float x y w h` (logical pixels) with its tree indented under it:

```text
brightkiln dock 1
split horizontal
  1 tabs *outline
  3 tabs *scene script
float 480 40 260 300
  tabs *props
```

Panels are stored by name, so the text restores an arrangement in a later run that adds the same panels; wrong text is
`BK_ERR_INVALID` with its line in `line`, and nothing changes.

#### Tool panels as code

The immediate calls build panels too: `bk_ui_imm_begin_split` makes each call inside a pane, `bk_ui_imm_begin_scroll`
opens a scroll box, and `bk_ui_imm_begin_tabs` holds pages opened with `bk_ui_imm_begin_tab`; `bk_ui_imm_end_scope`
closes each of them. What the user changes stays in the widgets: bar drags (give a pane its first share with
`bk_ui_imm_pane_weight`, which only applies in the frame that makes the pane), scrolling, the shown page and the order
of dragged tabs, since a tabs scope keeps its pages where the user put them (a new page goes at the end). Call a hidden
page's content anyway, or its widgets go; `bk_ui_imm_begin_tab` returns 1 when the page shows, to skip expensive work.
For a docked editor, keep the dock retained and give each dock panel its own immediate frame, one after another:

```c
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

static void frame(BkUi *ui, uint32_t outliner, uint32_t props, const char **picked) {
  const char *names[3] = {"camera", "light", "cube"};
  char text[64];
  bk_ui_imm_begin(ui, outliner);
  bk_ui_imm_begin_scroll(ui, NULL);
  for (int i = 0; i < 3; i++) {
    bk_ui_imm_id(ui, S(names[i]));
    if (bk_ui_imm_button(ui, S(names[i])) == 1) *picked = names[i];
  }
  bk_ui_imm_end(ui);                                        /* closes the scopes left open too */

  bk_ui_imm_begin(ui, props);
  bk_ui_imm_begin_tabs(ui, NULL);
  bk_ui_imm_begin_tab(ui, S("Object"));
  snprintf(text, sizeof text, "Selected: %s", *picked);
  bk_ui_imm_label(ui, S(text), NULL);
  bk_ui_imm_end_scope(ui);
  bk_ui_imm_begin_tab(ui, S("World"));
  bk_ui_imm_label(ui, S("Gravity 9.8"), NULL);
  bk_ui_imm_end(ui);
}

int main(void) {
  const BkUiSize fill = {BK_UI_SIZE_FILL, 1};
  BkUi *ui = NULL;
  uint32_t dock = 0, outliner = 0, props = 0, stack = 0, child = 0;
  if (bk_ui_new(640, 360, &ui) || bk_ui_add_dock(ui, BK_UI_ROOT, &dock)) return 1;
  bk_ui_set_size(ui, dock, fill, fill);
  bk_ui_add_dock_panel(ui, dock, S("outliner"), S("Outliner"), &outliner);
  bk_ui_add_dock_panel(ui, dock, S("props"), S("Properties"), &props);
  bk_ui_parent(ui, outliner, &stack);                       /* a panel is in a stack */
  BkUiDockTarget right = {.kind = BK_UI_DOCK_SPLIT, .node = stack, .side = BK_UI_SIDE_RIGHT};
  if (bk_ui_dock_move(ui, props, &right)) return 1;         /* beside its stack */

  const char *picked = "cube";
  frame(ui, outliner, props, &picked);
  frame(ui, outliner, props, &picked);
  uint8_t title[32];
  size_t n = 0, len = 0;
  bk_ui_children(ui, outliner, &child, 1, &n);
  bk_ui_tab_title(ui, props, title, sizeof title, &len);
  assert(n == 1);                                           /* the scroll box */
  assert(len == 10 && memcmp(title, "Properties", 10) == 0);
  bk_ui_free(ui);
  return 0;
}
```

### Menus, context menus and shortcuts

An editor's commands live in **menus** and **shortcuts**. A menu bar (`bk_ui_add_menu_bar`) holds menus
(`bk_ui_add_menu`), which hold items (`bk_ui_add_menu_item`), separators (`bk_ui_add_menu_separator`) and submenus (a
menu added to a menu). A menu added to any other container is a **context menu**: `bk_ui_set_context_menu` gives it to a
widget, and a right click, the Menu key or Shift+F10 opens it there (`bk_ui_open_menu` opens one from code). Open menus
float over everything and stay inside the window: they flip, move, and scroll when they are taller than it.

Every item runs a **command** (`bk_ui_command_add`), and the same command can run from shortcuts
(`bk_ui_shortcut_bind`), so a menu and its keys never disagree: disable the command (`bk_ui_command_set_enabled`) and
its items grey out and its keys do nothing; make it checkable (`bk_ui_command_set_check`, with `BK_UI_CHECK_CHECK`, or
`BK_UI_CHECK_RADIO` and a group) and its items show the mark. Running a command, from a menu or a key, flips a checkable
one and queues `BK_UI_EVENT_COMMAND` with its id in `data`: handle commands, not items.

Shortcuts are written as text: `"primary+s"`, `"ctrl+shift+z"`, `"f5"`. `primary` is Cmd on a Mac and Ctrl elsewhere, so
one table serves both (`bk_ui_set_platform` says which conventions the UI follows). A shortcut works everywhere (scope
0) or inside the widget you give as its scope, where it wins over the global one (a viewport's `b` for the brush, say).
A focused text input keeps the keys typing needs, so a plain `b` types a b there while `primary+s` still saves. Binding
keys already bound in the same scope is `BK_ERR_INVALID`, and the message names the other command.

The keyboard reaches the menus as on the desktop: F10 (or a tap of Alt) highlights the bar, Alt+F opens the menu whose
title has `&F`, the arrow keys move, Enter chooses, letters pick items by their mnemonics, and Escape closes one
level, then gives the focus back.

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkUi *app = NULL;
  BkSurface *picture = NULL;
  uint32_t bar = 0, image = 0, canvas = 0, save = 0, grid = 0, brush = 0;
  uint32_t file = 0, view = 0, context = 0, item = 0;
  if (bk_ui_new(640, 400, &app) || bk_surface_new(64, 64, &picture)) return 1;
  bk_ui_set_platform(app, BK_UI_PLATFORM_OTHER);            /* Ctrl is primary; Alt+letter opens menus */
  bk_ui_add_menu_bar(app, BK_UI_ROOT, &bar);
  bk_ui_set_size(app, bar, (BkUiSize){BK_UI_SIZE_FILL, 1}, (BkUiSize){BK_UI_SIZE_FIT, 0});
  bk_ui_register_image(app, picture, &image);
  bk_ui_add_viewport(app, BK_UI_ROOT, image, &canvas);
  bk_ui_set_anchor(app, canvas, BK_UI_ANCHOR_BOTTOM, 0, 0);

  bk_ui_command_add(app, S("file.save"), &save);
  bk_ui_command_add(app, S("view.grid"), &grid);
  bk_ui_command_add(app, S("tool.brush"), &brush);
  bk_ui_command_set_check(app, grid, BK_UI_CHECK_CHECK, 0);
  if (bk_ui_shortcut_bind(app, save, S("primary+s"), 0)) return 1;
  if (bk_ui_shortcut_bind(app, grid, S("primary+quote"), 0)) return 1;
  if (bk_ui_shortcut_bind(app, brush, S("b"), canvas)) return 1;           /* only while the canvas has focus */

  bk_ui_add_menu(app, bar, S("&File"), &file);
  bk_ui_add_menu_item(app, file, S("&Save"), save, &item);  /* shows "Ctrl+S" */
  bk_ui_add_menu(app, bar, S("&View"), &view);
  bk_ui_add_menu_item(app, view, S("Show &grid"), grid, &item);
  bk_ui_add_menu(app, BK_UI_ROOT, S("Canvas"), &context);
  bk_ui_add_menu_item(app, context, S("&Brush"), brush, &item);
  bk_ui_set_context_menu(app, canvas, context);

  uint32_t open[4] = {0};
  size_t n = 0;
  bk_ui_key(app, BK_K_V, 1, BK_MOD_ALT);                 /* Alt+V opens View */
  bk_ui_key(app, BK_K_RETURN, 1, 0);                        /* Enter chooses Show grid */
  bk_ui_focus(app, canvas);
  bk_ui_key(app, BK_K_B, 1, 0);                             /* the canvas's shortcut */
  bk_ui_key(app, BK_K_MENU, 1, 0);                          /* the canvas's context menu */
  bk_ui_open_menus(app, open, 4, &n);
  assert(n == 1 && open[0] == context);
  bk_ui_key(app, BK_K_ESCAPE, 1, 0);

  uint64_t ran[4] = {0};
  int count = 0;
  BkUiEvent e;
  while (bk_ui_poll(app, &e) == 1)
    if (e.kind == BK_UI_EVENT_COMMAND && count < 4) ran[count++] = e.data;
  assert(count == 2 && ran[0] == grid && ran[1] == brush);
  assert(bk_ui_command_checked(app, grid) == 1);
  bk_surface_free(picture);
  bk_ui_free(app);
  return 0;
}
```

The modifier bits of `bk_ui_key` are `BK_MOD_*`, the ones a window event's `mods` has, so `e.mods` can be passed as it is.

#### Shortcuts in files

`bk_ui_shortcuts_text` writes the shortcuts of every named command, for a settings file the user can edit, and
`bk_ui_set_shortcuts_text` reads them back: each command it lists gets exactly the shortcuts given, the others keep
theirs. Scopes are named with `bk_ui_set_scope_name` and written in brackets. A wrong line is `BK_ERR_INVALID` with its
number in `line`, and nothing changes.

```text
brightkiln shortcuts 1
# One line per command and scope: chords separated by commas, or none.
file.save = primary+s
edit.redo = primary+shift+z, primary+y
[canvas] tool.brush = b
view.grid = none
```

### Dialogs

A **dialog** is a window over everything that keeps the keyboard and the pointer until it closes: for a question, a
message, or settings the user fills in before going on. `bk_ui_add_dialog` makes one, closed; put your widgets in its
body (`bk_ui_dialog_body`, a scroll box) and give it buttons with `bk_ui_add_dialog_button`, each answering a number of
your choosing. `bk_ui_set_dialog_default` picks the button Enter presses and `bk_ui_set_dialog_cancel` the result Escape
answers. `bk_ui_open_dialog` shows it centred over a dim (the theme's `dim`), on top of any dialog already open.

While it is open, presses outside it reach nothing, Tab and the arrow keys stay inside, only shortcuts scoped to it
(or to something in it) run, and the menu bar is out of reach; its context menus still work. The focus moves to its
first focusable widget and comes back where it was when it closes. A button (or Enter, or Escape) closes it and queues
`BK_UI_EVENT_DIALOG_CLOSED` with the button's result in `data`: handle that event, as you handle commands. Enter in a
text input submits the input first and then presses the default, so typing a name and pressing Enter does what it
should.

`bk_ui_message_dialog` and `bk_ui_question_dialog` are ready-made: a few lines of text and buttons
(`BK_UI_BUTTONS_OK_CANCEL`, `_YES_NO`, `_YES_NO_CANCEL`), answering `BK_UI_ANSWER_*`; they go away once closed. To check
what the user typed before letting a dialog close, make it hold (`bk_ui_set_dialog_hold`): its buttons then queue
`BK_UI_EVENT_DIALOG_RESPONSE` and you call `bk_ui_close_dialog` yourself.

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

/* Handles what is queued; returns the rename dialog's result if it closed, else -1. */
static int handle_events(BkUi *app, uint32_t rename_dialog, uint32_t name) {
  BkUiEvent e;
  int closed = -1;
  while (bk_ui_poll(app, &e) == 1) {
    if (e.widget != rename_dialog) continue;
    if (e.kind == BK_UI_EVENT_DIALOG_RESPONSE) {
      size_t len = 0;
      uint32_t message = 0;
      bk_ui_text(app, name, NULL, 0, &len);
      if (e.data == 1 && len == 0) {
        bk_ui_message_dialog(app, S("Rename layer"), S("A layer needs a name."), &message);
      } else {
        bk_ui_close_dialog(app, rename_dialog, (uint32_t)e.data);
      }
    } else if (e.kind == BK_UI_EVENT_DIALOG_CLOSED) {
      closed = (int)e.data;
    }
  }
  return closed;
}

int main(void) {
  BkUi *app = NULL;
  uint32_t button = 0, dialog = 0, body = 0, label = 0, name = 0, ok = 0, cancel = 0, focused = 0, open[4] = {0};
  size_t n = 0;
  if (bk_ui_new(640, 400, &app) || bk_ui_add_button(app, BK_UI_ROOT, S("Rename..."), &button)) return 1;

  bk_ui_add_dialog(app, S("Rename layer"), &dialog);
  bk_ui_dialog_body(app, dialog, &body);
  bk_ui_add_label(app, body, S("New name:"), &label);
  bk_ui_add_text_input(app, body, S("Layer 1"), &name);
  bk_ui_add_dialog_button(app, dialog, S("OK"), 1, &ok);
  bk_ui_add_dialog_button(app, dialog, S("Cancel"), 0, &cancel);
  bk_ui_set_dialog_default(app, dialog, ok);
  bk_ui_set_dialog_cancel(app, dialog, 1, 0);               /* Escape answers 0 */
  bk_ui_set_dialog_hold(app, dialog, 1);                    /* we check the name before closing */

  bk_ui_focus(app, button);
  bk_ui_open_dialog(app, dialog);
  bk_ui_focused(app, &focused);
  assert(focused == name);                                  /* the first focusable widget */
  bk_ui_set_text(app, name, S(""));
  bk_ui_key(app, BK_K_RETURN, 1, 0);                        /* an empty name... */
  int closed = handle_events(app, dialog, name);
  bk_ui_dialogs(app, open, 4, &n);
  assert(closed == -1 && n == 2);                           /* ...opens a message over the dialog */
  bk_ui_key(app, BK_K_RETURN, 1, 0);                        /* OK closes it; the focus is back in the input */
  bk_ui_type_text(app, S("Sky"));
  bk_ui_key(app, BK_K_RETURN, 1, 0);
  closed = handle_events(app, dialog, name);
  uint8_t text[16];
  bk_ui_text(app, name, text, sizeof text, &n);
  assert(closed == 1 && n == 3 && memcmp(text, "Sky", 3) == 0);
  bk_ui_dialogs(app, open, 4, &n);
  bk_ui_focused(app, &focused);
  assert(n == 0 && focused == button);

  uint32_t question = 0;
  uint64_t answer = 0;
  BkUiEvent e;
  bk_ui_question_dialog(app, S("Delete"), S("Delete the layer?\nThis cannot be undone."), BK_UI_BUTTONS_YES_NO,
                        &question);
  bk_ui_key(app, BK_K_ESCAPE, 1, 0);                        /* Escape answers the last button: No */
  while (bk_ui_poll(app, &e) == 1)
    if (e.widget == question && e.kind == BK_UI_EVENT_DIALOG_CLOSED) answer = e.data;
  assert(answer == BK_UI_ANSWER_NO);
  bk_ui_free(app);
  return 0;
}
```

### Colour pickers

A **colour picker** (`bk_ui_add_color_picker`) is what a paint program's colour dialog holds: an HSV square (saturation
left to right, value bottom to top) beside a hue strip and an alpha strip, the old and new colours, preset swatches
(`bk_ui_set_color_picker_swatches`) and the recent colours, and fields for R, G, B and A, for H, S and V, and for hex.
It keeps the colour as **codes** at a depth of 8 or 16 bits, the depths documents have, so a colour set and read back is
exactly the same, and typing back what a field shows changes nothing; `bk_ui_color_picker_float` gives it as floats from
0 to 1 for a document's tools. Drag on the square and strips, step them with the arrow keys once focused, or type into a
field and press Enter (or move the focus away): each change queues `BK_UI_EVENT_CHANGED` on the picker.

`bk_ui_color_dialog` opens one in a dialog with OK and Cancel; read the colour when its `BK_UI_EVENT_DIALOG_CLOSED`
comes with result 1. OK also puts the colour first in the recent colours, which every picker of the `BkUi` shows; save
them with `bk_ui_recent_colors_text` and load them with `bk_ui_set_recent_colors_text`.

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkUi *app = NULL;
  uint32_t picker = 0, hex = 0, depth = 0;
  const uint16_t orange[4] = {65535, 32768, 0, 65535};
  const uint32_t swatches[3] = {0xe63c32ff, 0x3caa5aff, 0x3278dcff};
  if (bk_ui_new(640, 480, &app)) return 1;
  if (bk_ui_add_color_picker(app, BK_UI_ROOT, orange, 16, &picker)) return 1;          /* 16 bits a channel */
  bk_ui_set_color_picker_swatches(app, picker, swatches, 3);

  bk_ui_color_picker_part(app, picker, BK_UI_PICKER_HEX, &hex);
  bk_ui_focus(app, hex);
  bk_ui_set_text(app, hex, S("#2060a0"));                   /* 8-bit digits scale up exactly */
  bk_ui_key(app, BK_K_RETURN, 1, 0);
  uint16_t c[4] = {0};
  float f[4] = {0};
  BkUiEvent e = {0};
  bk_ui_color_picker_value(app, picker, c, &depth);
  assert(depth == 16 && c[0] == 0x2020 && c[1] == 0x6060 && c[2] == 0xa0a0 && c[3] == 65535);
  bk_ui_poll(app, &e);
  assert(e.widget == picker && e.kind == BK_UI_EVENT_CHANGED);
  bk_ui_color_picker_float(app, picker, f);                 /* for a document's tools */
  assert(f[0] < 0.13f && f[3] == 1);

  uint32_t dialog = 0, chosen = 0;
  const uint16_t blue[4] = {40, 120, 200, 255};
  if (bk_ui_color_dialog(app, S("Fill colour"), blue, 8, &dialog)) return 1;
  bk_ui_key(app, BK_K_RETURN, 1, 0);                        /* OK */
  int closed = 0;
  while (bk_ui_poll(app, &e) == 1)
    if (e.widget == dialog && e.kind == BK_UI_EVENT_DIALOG_CLOSED && e.data == 1) closed = 1;
  bk_ui_dialog_color_picker(app, dialog, &chosen);
  bk_ui_color_picker_value(app, chosen, c, NULL);
  assert(closed && memcmp(c, blue, sizeof c) == 0);
  size_t n = 0;
  bk_ui_recent_colors(app, c, 1, &n);
  assert(n == 1 && c[0] == 40 * 257 && c[1] == 120 * 257 && c[2] == 200 * 257);        /* kept as 16-bit codes */
  bk_ui_remove(app, dialog);                                /* a colour dialog stays until removed */
  bk_ui_free(app);
  return 0;
}
```

The picker draws its square, strips and swatches into images the UI makes and owns, numbered from `0x80000000`
and freed with the picker. If you draw the draw list yourself, `bk_ui_image_size` and `bk_ui_image_read` read them like
your own images.

### Thumbnail grids

A **thumbnail grid** (`bk_ui_add_thumbnail_grid`) shows pictures as an image browser does: square thumbnails with a
label under each, in rows that wrap to the grid's width and scroll down. It is a view, so it asks the same
`BkUiRowSource` as a list for its items (the top level only: each row's first cell is the label, and its icon shows
until the thumbnail comes), only for those that show, and it has a list's selection (`BK_UI_SELECT_MULTI` at first),
cursor and events. A click selects an item, Ctrl+click toggles one and Shift+click selects a range; the arrows move the
cursor by an item or a row, Page Up and Page Down by the rows that show, Home and End to the ends, and Enter or a double
click queues `BK_UI_EVENT_SUBMITTED`. A right press on an item moves the cursor there (and selects it, unless it is
selected already) before the grid's context menu opens, so the menu acts on what was clicked.

The grid never loads pictures itself. When an item comes into view without a thumbnail it queues
`BK_UI_EVENT_THUMBNAIL_WANTED` with the item's key in `data`; answer with `bk_ui_set_thumbnail`, at once or later when a
thread has made it. The grid keeps a copy that fits its box (`bk_ui_set_thumbnail_size`, 96 logical pixels at first) at
the screen's pixel size, shrunk by an area average and never enlarged, and drops copies to stay under a byte budget
(`bk_ui_set_thumbnail_budget`, 64 MiB): the least recently shown first, and never one that shows. Dropped items, and all
of them after a change of scale or size, are asked for again when they show; `bk_ui_forget_thumbnail` drops a copy whose
picture changed. The copies are images the UI owns, freed with the grid. Pictures in a colour profile other than the
screen's go through a map of their own, set with `bk_ui_set_thumbnail_display`.

```c
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

/* A folder of 5 000 photos: keys are the photos' numbers (a row's index, unless you set another), labels names. */
static size_t count(void *user, int32_t has_parent, uint64_t parent) {
  (void)user, (void)parent;
  return has_parent ? 0 : 5000;
}

static void row(void *user, int32_t has_parent, uint64_t parent, size_t index, BkUiRow *r) {
  char name[32];
  (void)user, (void)has_parent, (void)parent;
  snprintf(name, sizeof name, "IMG_%04zu.png", index);
  bk_ui_row_add_cell(r, S(name));
}

/* The photo with this key, at its full size (here, a flat colour). */
static BkSurface *load(uint64_t key) {
  BkSurface *s = NULL;
  if (bk_surface_new(640, 480, &s) == BK_OK) bk_surface_fill(s, (uint32_t)(key * 40 % 256) << 24 | 0x78c8ff);
  return s;
}

int main(void) {
  const BkUiSize fill = {BK_UI_SIZE_FILL, 1};
  const BkUiRowSource photos = {.count = count, .row = row};
  BkUi *app = NULL;
  uint32_t grid = 0;
  if (bk_ui_new(480, 320, &app) || bk_ui_add_thumbnail_grid(app, BK_UI_ROOT, &grid)) return 1;
  bk_ui_set_size(app, grid, fill, fill);
  bk_ui_set_view_source(app, grid, &photos);

  BkUiEvent e;
  uint64_t wanted = 0;
  bk_ui_layout(app);
  while (bk_ui_poll(app, &e) == 1) {
    if (e.kind != BK_UI_EVENT_THUMBNAIL_WANTED) continue;
    assert(e.data == wanted);
    wanted++;
    BkSurface *photo = load(e.data);
    bk_ui_set_thumbnail(app, grid, e.data, photo);          /* a copy, shrunk to the box */
    bk_surface_free(photo);
  }
  assert(wanted == 12);                                     /* 4 across, 3 rows: only what shows */
  uint32_t image = 0, w = 0, h = 0;
  size_t kept = 0, bytes = 0;
  bk_ui_thumbnail_image(app, grid, 0, &image);
  bk_ui_image_size(app, image, &w, &h);
  bk_ui_thumbnail_usage(app, grid, &kept, &bytes);
  assert(w == 96 && h == 72 && kept == 12 && bytes == 12 * 96 * 72 * 4);

  bk_ui_focus(app, grid);
  bk_ui_key(app, BK_K_END, 1, 0);                           /* the last photo: its row is asked for now */
  bk_ui_layout(app);
  int last = 0;
  while (bk_ui_poll(app, &e) == 1)
    if (e.kind == BK_UI_EVENT_THUMBNAIL_WANTED && e.data == 4999) last = 1;
  uint64_t cursor = 0, selected = 0;
  size_t n = 0;
  bk_ui_view_cursor(app, grid, &cursor);
  bk_ui_selection(app, grid, &selected, 1, &n);
  assert(last && cursor == 4999 && n == 1 && selected == 4999);
  bk_ui_free(app);
  return 0;
}
```

### Property inspectors

An editor shows the thing you picked as rows of names and editors: a **property inspector**. You do not build its
widgets; you describe your data with a `BkUiPropertySource`, a struct of callbacks, and the inspector builds and updates
them. `count` says how many properties there are and `property` fills one in: a key (a number naming it, unique and
stable), a name, a value, whose call picks the editor (`bk_ui_property_bool` a checkbox, `_number` a slider when both
bounds are finite and a number input otherwise, `_text` a text input, `_choice` with an `_add_option` for each option a
button cycling them, `_color` a swatch and a `#rrggbbaa` input, `_vector` 2 to 4 number inputs, `_group` a header that
folds), a depth (rows deeper than a group just before them belong to it) and whether it is read-only. When the user
edits one, `set` gets the key and the new value as a `BkUiPropValue`: change your data and return 1 (a
`BK_UI_EVENT_EDITED` with the key in `data` follows), or return 0 to refuse it and the editor goes back. Text commits on
Enter or when it loses the focus.

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

typedef struct {
  char name[32];
  float speed;
  size_t team;
  int32_t visible;
} Player;

static size_t count(void *user) {
  (void)user;
  return 6;
}

static void property(void *user, size_t index, BkUiProperty *p) {
  const Player *player = user;
  const char *names[6] = {"Player", "Name", "Speed", "Team", "Visible", "Kind"};
  bk_ui_property_set_key(p, index + 1);
  bk_ui_property_set_name(p, S(names[index]));
  bk_ui_property_set_depth(p, index > 0);                   /* all of them in the group */
  switch (index) {
  case 0:
    bk_ui_property_group(p);
    break;
  case 1:
    bk_ui_property_text(p, S(player->name));
    break;
  case 2:
    bk_ui_property_number(p, player->speed, 0, 10, 0.5f);
    break;
  case 3:
    bk_ui_property_choice(p, player->team);
    bk_ui_property_add_option(p, S("Red"));
    bk_ui_property_add_option(p, S("Blue"));
    break;
  case 4:
    bk_ui_property_bool(p, player->visible);
    break;
  default:
    bk_ui_property_text(p, S("hero"));
    bk_ui_property_set_read_only(p, 1);
  }
}

static int32_t set(void *user, uint64_t key, const BkUiPropValue *v) {
  Player *player = user;
  switch (key) {
  case 2:
    if (v->text_len == 0 || v->text_len >= sizeof player->name) return 0;  /* refused: the input goes back */
    memcpy(player->name, v->text, v->text_len);
    player->name[v->text_len] = 0;
    return 1;
  case 3:
    player->speed = v->number;
    return 1;
  case 4:
    player->team = v->index;
    return 1;
  case 5:
    player->visible = v->index == 1;                        /* a bool's value is 1 or 0 in index */
    return 1;
  default:
    return 0;
  }
}

int main(void) {
  Player player = {"Ada", 4, 0, 1};
  const BkUiPropertySource source = {.user = &player, .count = count, .property = property, .set = set};
  BkUi *ui = NULL;
  uint32_t inspector = 0, name = 0, team = 0, speed = 0;
  if (bk_ui_new(400, 300, &ui) || bk_ui_add_inspector(ui, BK_UI_ROOT, &inspector)) return 1;
  bk_ui_set_size(ui, inspector, (BkUiSize){BK_UI_SIZE_FILL, 1}, (BkUiSize){BK_UI_SIZE_FILL, 1});
  bk_ui_set_inspector_source(ui, inspector, &source);

  /* The user renames the player: select the text, type, press Enter. */
  bk_ui_inspector_widget(ui, inspector, 2, &name);
  bk_ui_focus(ui, name);
  bk_ui_set_text_selection(ui, name, 0, 3);
  bk_ui_type_text(ui, S("Grace"));
  bk_ui_key(ui, BK_K_RETURN, 1, 0);
  bk_ui_key(ui, BK_K_RETURN, 0, 0);
  /* ...and clicks the team button, which picks the next team. */
  BkUiRect r = {0};
  bk_ui_layout(ui);
  bk_ui_inspector_widget(ui, inspector, 4, &team);
  bk_ui_rect(ui, team, &r);
  bk_ui_pointer_button(ui, 1, 1, r.x + 3, r.y + 3);
  bk_ui_pointer_button(ui, 1, 0, r.x + 3, r.y + 3);
  uint64_t edits[4] = {0};
  int n = 0;
  BkUiEvent e;
  while (bk_ui_poll(ui, &e) == 1)
    if (e.kind == BK_UI_EVENT_EDITED && n < 4) edits[n++] = e.data;
  assert(n == 2 && edits[0] == 2 && edits[1] == 4);

  /* The game changed the data: the inspector reads it again, keeping the focus and folding. */
  player.speed = 7.5f;
  bk_ui_inspector_refresh(ui, inspector);
  float shown = 0;
  bk_ui_inspector_widget(ui, inspector, 3, &speed);
  bk_ui_value(ui, speed, &shown);
  assert(strcmp(player.name, "Grace") == 0 && player.team == 1 && shown == 7.5f);
  bk_ui_free(ui);
  return 0;
}
```

The inspector reads its source only when it gets it and on `bk_ui_inspector_refresh`, so call that when your data
changes from elsewhere (the game moved the object, an undo); between those calls, `property` must give the same answers.
The rows are matched by key, so a refresh keeps what the user is doing. `bk_ui_inspector_widget` gives a row's editor to
focus or style (0 when it is folded away), `bk_ui_set_inspector_name_width` sets the name column (120 by default), and
`bk_ui_set_inspector_expanded` folds groups from code (the user's folding queues `BK_UI_EVENT_EXPANDED` and
`_COLLAPSED`). As with a view's rows, the callbacks must not call back into the same `BkUi`.

### Animation

Menus feel alive when things slide and fade. `bk_ui_animate(ui, widget, prop, to, duration, delay, ease, &anim)` moves
one property of a widget from where it is to a target over some seconds. `prop` is `BK_UI_ANIM_OFFSET` (where the widget
and its children are drawn: `to` holds dx and dy), `_OPACITY` (one number, 0 to 1), `_TINT` (a background colour: four
numbers from 0 to 255), `_SIZE` (width and height, which become fixed), `_SCROLL` (a scroll box's x and y) or `_VALUE`
(a slider's); `ease` is `BK_UI_EASE_LINEAR`, `_IN_QUAD`, `_OUT_QUAD`, `_IN_OUT_QUAD`, `_OUT_BACK` with a little
overshoot or `_STEP`. Animations move only with `bk_ui_step`, the clock you already advance on your fixed step, so they
are deterministic and a test can drive them. Each one that ends queues `BK_UI_EVENT_ANIM_DONE` with its id in `data`,
which is how you chain them; a new animation of the same property replaces the running one from where it is, and a zero
duration lands on the next step.

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkUi *ui = NULL;
  uint32_t menu = 0, play = 0, fade = 0;
  float v[4] = {0};
  if (bk_ui_new(320, 200, &ui) || bk_ui_add_column(ui, BK_UI_ROOT, &menu)) return 1;
  bk_ui_add_button(ui, menu, S("Play"), &play);

  /* Fade the button out over half a second, and slide the menu off to the right after a short wait. */
  const float clear[1] = {0}, right[2] = {40, 0}, left[2] = {-200, 0}, home[2] = {0, 0};
  bk_ui_animate(ui, play, BK_UI_ANIM_OPACITY, clear, 0.5f, 0, BK_UI_EASE_LINEAR, &fade);
  bk_ui_animate(ui, menu, BK_UI_ANIM_OFFSET, right, 0.4f, 0.1f, BK_UI_EASE_OUT_QUAD, NULL);
  bk_ui_step(ui, 0.25f);
  bk_ui_anim_value(ui, play, BK_UI_ANIM_OPACITY, v);
  assert(v[0] == 0.5f && bk_ui_animating(ui, menu) == 1);
  bk_ui_step(ui, 0.3f);                                     /* both are over */
  int done = 0, faded = 0;
  BkUiEvent e;
  while (bk_ui_poll(ui, &e) == 1) {
    done += e.kind == BK_UI_EVENT_ANIM_DONE;
    faded += e.kind == BK_UI_EVENT_ANIM_DONE && e.data == fade;
  }
  assert(done == 2 && faded == 1);

  /* A slide in from the left: jump there (zero duration lands on the next step), then slide back. */
  bk_ui_animate(ui, menu, BK_UI_ANIM_OFFSET, left, 0, 0, BK_UI_EASE_LINEAR, NULL);
  bk_ui_step(ui, 1.0f / 60);
  bk_ui_anim_value(ui, menu, BK_UI_ANIM_OFFSET, v);
  assert(v[0] == -200 && v[1] == 0);
  bk_ui_animate(ui, menu, BK_UI_ANIM_OFFSET, home, 0.3f, 0, BK_UI_EASE_OUT_BACK, NULL);
  bk_ui_finish_anims(ui, menu);                             /* skip to the end (a "Skip" button, a test) */
  bk_ui_anim_value(ui, menu, BK_UI_ANIM_OFFSET, v);
  assert(v[0] == 0 && v[1] == 0);
  bk_ui_free(ui);
  return 0;
}
```

Offset and opacity change only how a widget is drawn; it is still clicked where the layout put it. `bk_ui_cancel_anim`
stops one where it is (no event) and `bk_ui_animating` says whether any is running or waiting. In immediate style,
`bk_ui_imm_animate` right after a call animates that call's widget and starts only when the target changes, so it can
run every frame. For whole themes, three transition times (seconds, 0 for off) make the toolkit animate itself:
`hover_fade` blends a widget's colours when it is hovered or pressed, `tab_slide` slides a newly shown tab page in,
`float_fade` fades a new floating window in:

```c
#include <assert.h>
#include "brightkiln.h"

int main(void) {
  BkUi *ui = NULL;
  BkUiTheme theme = {.struct_size = sizeof(BkUiTheme)};
  if (bk_ui_new(320, 200, &ui) || bk_ui_theme(ui, &theme)) return 1;
  theme.hover_fade = 0.12f;
  theme.tab_slide = 0.2f;
  bk_ui_set_theme(ui, &theme);
  bk_ui_theme(ui, &theme);
  assert(theme.tab_slide == 0.2f);
  bk_ui_free(ui);
  return 0;
}
```

### Pitfalls

- **The game reacts to clicks on the menu.** Skip every event `bk_ui_handle_event` returns 1 for.
- **Nothing happens on click.** A click is a press *and* a release inside the widget; events come from `bk_ui_poll` (or
  `bk_ui_clicked`, until the next `bk_ui_draw`).
- **The arrows stop moving the player.** A widget other than a viewport has the focus and takes them:
  `bk_ui_clear_focus` or focus the viewport when the player goes back to the game (`BK_UI_EVENT_BACK` is the moment).
- **My own `bk_ui_set_value` did not fire an event.** On purpose: only the user's changes queue events.
- **An error counts as "yes".** `if (bk_ui_clicked(ui, id))` is true for a negative error too: compare with 1.
- **"No such widget".** The id was removed (with its parent, perhaps); ids are never reused.
- **An immediate panel's widgets swap their focus or values when a list changes.** Give the list items a
  `bk_ui_imm_id`.
- **`bk_ui_imm_button` never returns 1.** Run the panel once per frame between input and `bk_ui_draw`: drawing ends the
  frame.
- **`bk_ui_set_gpu_image` fails.** The registered image and the GPU image must be the same size; the GPU image must also
  come from the context of the canvas you draw on.
- **A theme call returns `BK_ERR_INVALID`.** Set the theme's `struct_size` first.
- **A view shows stale rows.** Call `bk_ui_view_invalidate` after your data changes; until then the view keeps what it
  was told. Keys must stay the same for the same item, or the selection jumps.
- **"inside a row callback".** A source's callback called into the same `BkUi`: only fill in the row there.
- **Double clicks never happen.** They are timed on the UI's clock: call `bk_ui_step` on your fixed step. Animations
  and theme transitions move only with it too.
- **An inspector shows old values.** Call `bk_ui_inspector_refresh` after your data changes outside the inspector.
- **An inspector's text edit did nothing.** Text commits on Enter or when the input loses the focus, and `set` may
  have refused it (return 1 to accept).
- **An animated widget is clicked where it was.** Offsets and opacity change drawing only; animate the size or change
  the layout to move what is hit.

## 17. Entities and systems

For a game with many things in it, the `bk_ecs_*` calls keep them as **entities** (`uint64_t` ids; 0 is none) with
**components** (named records of fields) and run your game logic as **systems** over them, once per fixed step.
Everything comes out in a fixed order, so the same inputs give the same game.

### Components and queries

Register your own components with their fields (`BkEcsFieldDef`: a name and a `BK_ECS_FIELD_*` kind); the built-ins
(`BK_ECS_C_NAME`, `BK_ECS_C_TRANSFORM2D`, ...) are always there. Fields are read and written by their index as a
`BkEcsValue`, whose `kind` says which member holds the value: `i` for a bool or an `i32`, `u` for a `u32` or an enum's
option, `f`, `v`, `color`, `entity`, or `text` with `text_len`. Two small helpers keep the rest short:

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

enum { HP, MAX };                                           /* the fields of Health, by index */

static void set_int(BkEcsWorld *w, uint64_t entity, uint32_t component, uint32_t field, int32_t value) {
  BkEcsValue v = {.kind = BK_ECS_FIELD_I32, .i = value};
  bk_ecs_set_field(w, entity, component, field, &v);
}

static int32_t get_int(const BkEcsWorld *w, uint64_t entity, uint32_t component, uint32_t field) {
  BkEcsValue v = {0};
  bk_ecs_get_field(w, entity, component, field, &v);
  return v.i;
}

int main(void) {
  const BkEcsFieldDef health_fields[2] = {{S("hp"), BK_ECS_FIELD_I32, NULL, 0}, {S("max"), BK_ECS_FIELD_I32, NULL, 0}};
  const BkEcsFieldDef side = {S("side"), BK_ECS_FIELD_ENUM, S("red\nblue")};           /* an enum's options, by line */
  BkEcsWorld *world = NULL;
  uint32_t health = 0, team = 0;
  if (bk_ecs_world_new(&world) || bk_ecs_register(world, S("Health"), health_fields, 2, &health)) return 1;
  if (bk_ecs_register(world, S("Team"), &side, 1, &team)) return 1;

  uint64_t hero = 0, goblin = 0;
  bk_ecs_spawn(world, &hero);
  bk_ecs_set_name(world, hero, S("hero"));                  /* the common built-ins have calls of their own */
  bk_ecs_add_id(world, hero, health);
  set_int(world, hero, health, HP, 7);
  set_int(world, hero, health, MAX, 10);
  bk_ecs_add_id(world, hero, team);
  BkEcsValue blue = {.kind = BK_ECS_FIELD_ENUM, .u = 1};
  bk_ecs_set_field(world, hero, team, 0, &blue);
  bk_ecs_spawn(world, &goblin);
  bk_ecs_add_id(world, goblin, health);
  set_int(world, goblin, health, HP, 3);

  assert(get_int(world, hero, health, HP) == 7 && get_int(world, hero, health, MAX) == 10);
  uint64_t found[8] = {0}, tick = 0;
  size_t n = 0;
  BkEcsQuery healthy = {.with = &health, .with_count = 1};
  bk_ecs_query(world, &healthy, found, 8, &n);
  assert(n == 2 && found[0] == hero && found[1] == goblin);
  BkEcsQuery no_team = {.with = &health, .with_count = 1, .without = &team, .without_count = 1};
  bk_ecs_query(world, &no_team, found, 8, &n);
  assert(n == 1 && found[0] == goblin);

  bk_ecs_advance_tick(world, &tick);
  set_int(world, goblin, health, HP, 2);
  BkEcsSince since = {.component = health, .tick = tick - 1};
  BkEcsQuery changed = {.with = &health, .with_count = 1, .changed = &since, .changed_count = 1};
  bk_ecs_query(world, &changed, found, 8, &n);
  assert(n == 1 && found[0] == goblin);
  bk_ecs_world_free(world);
  return 0;
}
```

`changed` and `added` find components changed or added after a tick: the world's tick advances before each system, so a
system asks for changes since its last run (`bk_ecs_ctx_ticks`). A query copies at most `cap` entities and always gives
the full count: check it when a world can grow past your array.

### Systems, commands and events

A `BkEcsSchedule` runs named systems in order. A system is a callback that gets the world and a `BkEcsSystemCtx`.
Spawning, destroying and adding or removing components while you go through a query is best done with the system's
**commands**, which are applied when it returns. Events are records like components; they are sent to everyone and kept
for two steps, and each system reads each one once.

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

typedef struct {
  uint32_t health, hurt;
} Game;

static void poison(void *user, BkEcsWorld *world, BkEcsSystemCtx *ctx) {
  const Game *game = user;
  BkEcsQuery sick = {.with = &game->health, .with_count = 1};
  uint64_t found[32] = {0}, seq = 0;
  size_t n = 0;
  (void)ctx;
  bk_ecs_query(world, &sick, found, 32, &n);
  for (size_t i = 0; i < n && i < 32; i++) {
    BkEcsValue event[2] = {{.kind = BK_ECS_FIELD_ENTITY, .entity = found[i]}, {.kind = BK_ECS_FIELD_I32, .i = 2}};
    bk_ecs_send_event(world, game->hurt, event, 2, &seq);
  }
}

static void apply_damage(void *user, BkEcsWorld *world, BkEcsSystemCtx *ctx) {
  const Game *game = user;
  BkEcsCommands *commands = NULL;
  uint64_t events[32] = {0};
  size_t n = 0;
  bk_ecs_ctx_commands(ctx, &commands);
  bk_ecs_ctx_read_events(ctx, game->hurt, events, 32, &n);
  for (size_t i = 0; i < n && i < 32; i++) {
    BkEcsValue who = {0}, amount = {0}, hp = {0};
    bk_ecs_event_value(world, game->hurt, events[i], 0, &who);
    bk_ecs_event_value(world, game->hurt, events[i], 1, &amount);
    bk_ecs_get_field(world, who.entity, game->health, 0, &hp);
    hp.i -= amount.i;
    bk_ecs_set_field(world, who.entity, game->health, 0, &hp);
    if (hp.i <= 0) bk_ecs_cmd_destroy(commands, who.entity);
  }
}

int main(void) {
  const BkEcsFieldDef hp_field = {S("hp"), BK_ECS_FIELD_I32, NULL, 0};
  const BkEcsFieldDef hurt_fields[2] = {{S("who"), BK_ECS_FIELD_ENTITY, NULL, 0},
                                        {S("amount"), BK_ECS_FIELD_I32, NULL, 0}};
  Game game = {0};
  BkEcsWorld *world = NULL;
  BkEcsSchedule *schedule = NULL;
  if (bk_ecs_world_new(&world) || bk_ecs_schedule_new(&schedule)) return 1;
  if (bk_ecs_register(world, S("Health"), &hp_field, 1, &game.health)) return 1;
  if (bk_ecs_register_event(world, S("Hurt"), hurt_fields, 2, &game.hurt)) return 1;

  uint64_t a = 0, b = 0;
  bk_ecs_spawn(world, &a);
  bk_ecs_spawn(world, &b);
  bk_ecs_add_id(world, a, game.health);
  bk_ecs_add_id(world, b, game.health);
  bk_ecs_set_field(world, a, game.health, 0, &(BkEcsValue){.kind = BK_ECS_FIELD_I32, .i = 3});
  bk_ecs_set_field(world, b, game.health, 0, &(BkEcsValue){.kind = BK_ECS_FIELD_I32, .i = 10});

  const BkEcsSystem damage = {.user = &game, .run = apply_damage}, sickness = {.user = &game, .run = poison};
  if (bk_ecs_schedule_add(schedule, S("damage"), &damage)) return 1;
  if (bk_ecs_schedule_add_before(schedule, S("damage"), S("poison"), &sickness)) return 1;
  for (int i = 0; i < 2; i++) bk_ecs_schedule_run(schedule, world, 1.0f / 60);
  BkEcsValue left = {0};
  bk_ecs_get_field(world, b, game.health, 0, &left);
  assert(bk_ecs_alive(world, a) == 0 && left.i == 6);

  BkEcsEventCursor gone = {0};                              /* a cursor of your own reads events outside a system */
  BkEcsValue who = {0};
  uint64_t events[4] = {0};
  size_t n = 0;
  bk_ecs_read_events(world, BK_ECS_EV_DESTROYED, &gone, events, 4, &n);
  bk_ecs_event_value(world, BK_ECS_EV_DESTROYED, events[0], 0, &who);
  assert(n == 1 && who.entity == a);
  bk_ecs_schedule_free(schedule);
  bk_ecs_world_free(world);
  return 0;
}
```

A system may call any `bk_ecs_*` function on its world, but not run or free the schedule. A cursor moves only when all
the events fit in your array, so a full count above `cap` means: read again with a larger one.

### The hierarchy and transforms

Entities form a tree. A `Transform2D` is relative to the parent; `bk_ecs_propagate_transforms` works out every entity's
place in the world (angles in degrees, clockwise on screen), which `bk_ecs_get_global_transform` reads.
`bk_ecs_destroy` takes the children with it; `bk_ecs_destroy_keep_children` hands them to the grandparent where they
were. The last argument of `bk_ecs_set_parent` is the place among the siblings: `SIZE_MAX` puts the child last.

```c
#include <assert.h>
#include <math.h>
#include <stdint.h>
#include "brightkiln.h"

int main(void) {
  BkEcsWorld *world = NULL;
  uint64_t ship = 0, turret = 0, child = 0, root = 0, parent = 1;
  size_t children = 0, roots = 0;
  if (bk_ecs_world_new(&world)) return 1;
  bk_ecs_spawn(world, &ship);
  bk_ecs_spawn(world, &turret);
  bk_ecs_set_transform(world, ship, &(BkEcsTransform){.pos = {100, 50}, .angle = 90, .scale = {1, 1}});
  bk_ecs_set_transform(world, turret, &(BkEcsTransform){.pos = {10, 0}, .scale = {1, 1}});
  bk_ecs_set_parent(world, turret, ship, SIZE_MAX);
  bk_ecs_propagate_transforms(world);
  BkEcsTransform at = {0};
  bk_ecs_get_global_transform(world, turret, &at);
  assert(fabsf(at.pos.x - 100) < 1e-3f && fabsf(at.pos.y - 60) < 1e-3f);   /* 10 to its right, turned 90 degrees */
  bk_ecs_children(world, ship, &child, 1, &children);
  bk_ecs_roots(world, &root, 1, &roots);
  assert(children == 1 && child == turret && roots == 1 && root == ship);

  bk_ecs_set_parent_keep_global(world, turret, 0, SIZE_MAX);               /* detach, staying put */
  bk_ecs_propagate_transforms(world);
  bk_ecs_parent(world, turret, &parent);
  bk_ecs_get_global_transform(world, turret, &at);
  assert(parent == 0 && fabsf(at.pos.y - 60) < 1e-3f);
  bk_ecs_world_free(world);
  return 0;
}
```

Set a transform's `scale`: a struct of zeros would shrink the entity to nothing.

### Saving worlds

A world turns into readable text and back; loading adds the entities after the ones already there, and lists the new
roots. The text names components, so register yours in the world that loads.

```c
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

static uint32_t add_coins(BkEcsWorld *world) {
  const BkEcsFieldDef count = {S("count"), BK_ECS_FIELD_U32, NULL, 0};
  uint32_t id = 0;
  bk_ecs_register(world, S("Coins"), &count, 1, &id);
  return id;
}

int main(void) {
  BkEcsWorld *world = NULL, *again = NULL;
  uint64_t hero = 0, roots[4] = {0};
  if (bk_ecs_world_new(&world) || bk_ecs_world_new(&again)) return 1;
  uint32_t coins = add_coins(world);
  bk_ecs_spawn(world, &hero);
  bk_ecs_set_name(world, hero, S("hero"));
  bk_ecs_add_id(world, hero, coins);
  bk_ecs_set_field(world, hero, coins, 0, &(BkEcsValue){.kind = BK_ECS_FIELD_U32, .u = 12});
  if (bk_ecs_world_save(world, S("level.world"))) return 1;

  uint32_t coins_again = add_coins(again), line = 0;        /* loading needs the same components */
  size_t count = 0, len = 0;
  if (bk_ecs_world_load(again, S("level.world"), roots, 4, &count, &line)) return 1;
  BkEcsValue v = {0};
  uint8_t name[16];
  bk_ecs_get_field(again, roots[0], coins_again, 0, &v);
  bk_ecs_get_name(again, roots[0], name, sizeof name, &len);
  assert(count == 1 && v.u == 12 && len == 4 && memcmp(name, "hero", 4) == 0);

  const char *wrong = "brightkiln-world 1\nentity #1\n  Nope x=1\n";
  int refused = bk_ecs_world_load_text(again, S(wrong), roots, 4, &count, &line);
  assert(refused == BK_ERR_INVALID && line == 3);           /* and nothing was added */
  uint8_t why[128];
  size_t n = bk_last_error_message(why, sizeof why);
  printf("%.*s\n", (int)(n < sizeof why ? n : sizeof why), (const char *)why);
  bk_ecs_world_free(again);
  bk_ecs_world_free(world);
  return 0;
}
```

A **prefab** is a template entity (with its children) that the world keeps by name: `bk_ecs_prefab_define` makes one
from an entity (which becomes its first instance), and `bk_ecs_prefab_instantiate` makes another. Prefabs are saved
with the world, and each instance is written as its differences from its prefab. The same world, prefabs included, can
also be written as JSON, XML or the binary form (`bk_ecs_world_write_data`, `_read_data`, `_save_data`,
`_load_data_file`), on its own or inside a bigger file such as a save game (chapter 18):

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkEcsWorld *world = NULL, *again = NULL;
  uint64_t coin = 0, first = 0, roots[4] = {0};
  if (bk_ecs_world_new(&world) || bk_ecs_world_new(&again)) return 1;
  bk_ecs_spawn(world, &coin);
  bk_ecs_set_name(world, coin, S("coin"));
  if (bk_ecs_prefab_define(world, S("Coin"), coin)) return 1;
  bk_ecs_prefab_instantiate(world, S("Coin"), 0, &first);   /* 0: no parent */
  bk_ecs_set_name(world, first, S("lucky coin"));           /* an instance that differs from its prefab */

  char text[1024] = {0};
  uint8_t json[1024];
  size_t text_len = 0, json_len = 0, count = 0, len = 0;
  bk_ecs_world_to_text(world, (uint8_t *)text, sizeof text - 1, &text_len);
  bk_ecs_world_write_data(world, BK_DATA_JSON, 0, NULL, json, sizeof json, &json_len);
  assert(text_len < sizeof text && json_len <= sizeof json);               /* the full lengths: it all fitted */
  assert(strstr(text, "prefab \"Coin\"") && strstr(text, "entity \"lucky coin\" from \"Coin\""));

  if (bk_ecs_world_read_data(again, BK_DATA_JSON, json, json_len, NULL, NULL, roots, 4, &count)) return 1;
  uint8_t name[16], prefab[16];
  bk_ecs_get_name(again, roots[1], name, sizeof name, &len);
  assert(count == 2 && len == 10 && memcmp(name, "lucky coin", 10) == 0);
  int instance = bk_ecs_prefab_of(again, roots[1], prefab, sizeof prefab, &len);
  assert(instance == 1 && len == 4 && memcmp(prefab, "Coin", 4) == 0);
  bk_ecs_world_free(again);
  bk_ecs_world_free(world);
  return 0;
}
```

### Built-in components, syncs and drawing

The built-in components cover the usual game objects: `Velocity`, `Sprite`, `SpriteAnim`, `Collider`, `Emitter`
and `CameraFollow`. The common ones have structs and calls of their own, with an `_init` or a maker for the defaults.
**Syncs** connect them to the physics world, animations, particles and the camera; each fills in a `BkEcsSystem`, so a
whole game step is one schedule, in this order:

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkEcsWorld *world = NULL;
  BkEcsSchedule *step = NULL;
  uint64_t hero = 0;
  if (bk_ecs_world_new(&world) || bk_ecs_schedule_new(&step)) return 1;
  bk_ecs_spawn(world, &hero);
  bk_ecs_set_transform(world, hero, &(BkEcsTransform){.pos = {80, 20}, .scale = {1, 1}});
  BkEcsCollider body;
  bk_ecs_collider_rect(&body, BK_BODY_DYNAMIC, 8, 8);
  bk_ecs_set_collider(world, hero, &body);
  BkEcsSprite sprite;
  bk_ecs_sprite_init(&sprite, 1);                           /* image 1: the number is yours */
  sprite.pivot = (BkVec2){4, 4};
  bk_ecs_set_sprite(world, hero, &sprite);
  uint32_t clip = 0;                                        /* SpriteAnim holds text: set it as a field */
  bk_ecs_add_id(world, hero, BK_ECS_C_SPRITE_ANIM);
  bk_ecs_field_index(world, BK_ECS_C_SPRITE_ANIM, S("clip"), &clip);
  BkEcsValue walk_name = {.kind = BK_ECS_FIELD_TEXT, .text = "walk", .text_len = 4};
  bk_ecs_set_field(world, hero, BK_ECS_C_SPRITE_ANIM, clip, &walk_name);
  BkEcsCameraFollow follow;
  bk_ecs_camera_follow_init(&follow);
  bk_ecs_set_camera_follow(world, hero, &follow);

  BkPhysicsWorld *physics = NULL;
  BkCamera *camera = NULL;
  BkAnimation *walk = NULL;
  BkEcsPhysicsSync *physics_sync = NULL;
  BkEcsAnimSync *anims = NULL;
  BkEcsCameraSync *camera_sync = NULL;
  const uint32_t frames[2] = {0, 1};
  const double seconds[2] = {0.1, 0.1};
  if (bk_physics_world_new(64, &physics) || bk_camera_new((BkRect){0, 0, 160, 120}, &camera)) return 1;
  bk_physics_world_set_gravity(physics, (BkVec2){0, 300});
  if (bk_animation_new(frames, seconds, 2, BK_ANIM_LOOP, &walk)) return 1;
  if (bk_ecs_physics_sync_new(physics, &physics_sync) || bk_ecs_anim_sync_new(&anims)) return 1;
  if (bk_ecs_camera_sync_new(camera, &camera_sync)) return 1;
  bk_ecs_anim_sync_add_clip(anims, S("walk"), walk);

  BkEcsSystem system;
  bk_ecs_velocity_system(&system);
  bk_ecs_schedule_add(step, S("velocity"), &system);
  bk_ecs_physics_sync_system(physics_sync, &system);
  bk_ecs_schedule_add(step, S("physics"), &system);
  bk_ecs_propagate_system(&system);
  bk_ecs_schedule_add(step, S("transforms"), &system);
  bk_ecs_anim_sync_system(anims, &system);
  bk_ecs_schedule_add(step, S("animation"), &system);
  bk_ecs_camera_sync_system(camera_sync, &system);
  bk_ecs_schedule_add(step, S("camera"), &system);
  for (int i = 0; i < 30; i++) bk_ecs_schedule_run(step, world, 1.0f / 60);

  BkSurface *picture = NULL, *screen = NULL;
  BkSpriteSheet sheet;
  if (bk_surface_new(16, 8, &picture) || bk_surface_new(160, 120, &screen)) return 1;
  bk_surface_fill(picture, 0xfac83cff);
  bk_sprite_sheet_init(&sheet, 16, 8, 8, 8, 0, 0);
  const BkEcsSpriteImage images[1] = {{.key = 1, .surface = picture, .sheet = &sheet}};
  BkEcsSpriteDraw draws[16];
  size_t n = 0;
  bk_ecs_sprite_draws(world, draws, 16, &n);
  bk_ecs_draw_sprites(screen, draws, n, camera, images, 1);
  BkEcsTransform at = {0};
  bk_ecs_get_transform(world, hero, &at);
  bk_ecs_get_sprite(world, hero, &sprite);
  assert(n == 1 && at.pos.y > 20);                          /* it fell */
  assert(sprite.frame == 1);                                /* and walked */

  bk_surface_free(screen);
  bk_surface_free(picture);
  bk_ecs_schedule_free(step);
  bk_ecs_camera_sync_free(camera_sync);
  bk_ecs_anim_sync_free(anims);
  bk_ecs_physics_sync_free(physics_sync);
  bk_animation_free(walk);
  bk_camera_free(camera);
  bk_physics_world_free(physics);
  bk_ecs_world_free(world);
  return 0;
}
```

`bk_ecs_draw_sprites_gpu` draws the same list onto a GPU canvas (with GPU images). A `BkEcsEmitterSync` makes particle
emitters from named presets the same way. A schedule keeps its own hold on a sync, so the order you free them in does
not matter.

### Inspecting a world

An editor shows a world with an **outliner** (the hierarchy, in a tree) and an **entity inspector** (one entity's
components, editable). Both fill in a source for the UI of chapter 16:

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkEcsWorld *world = NULL;
  BkUi *ui = NULL;
  BkEcsInspector *inspector = NULL;
  uint64_t hero = 0;
  uint32_t tree = 0, panel = 0;
  if (bk_ecs_world_new(&world) || bk_ui_new(480, 320, &ui)) return 1;
  bk_ecs_spawn(world, &hero);
  bk_ecs_set_name(world, hero, S("hero"));
  bk_ecs_set_transform(world, hero, &(BkEcsTransform){.pos = {10, 20}, .scale = {1, 1}});

  BkUiRowSource outline;
  bk_ui_add_tree(ui, BK_UI_ROOT, &tree);
  bk_ecs_outliner_source(world, &outline);
  if (bk_ui_set_view_source(ui, tree, &outline)) return 1;
  BkUiPropertySource components;
  bk_ui_add_inspector(ui, BK_UI_ROOT, &panel);
  if (bk_ecs_inspector_new(world, hero, &inspector)) return 1;
  bk_ecs_inspector_source(inspector, &components);
  if (bk_ui_set_inspector_source(ui, panel, &components)) return 1;
  size_t rows = 0;
  bk_ui_layout(ui);
  bk_ui_view_row_count(ui, tree, &rows);
  assert(rows == 1);

  bk_ecs_inspector_set_entity(inspector, 0);                /* another entity was picked; 0 shows nothing */
  bk_ui_inspector_refresh(ui, panel);
  bk_ui_free(ui);
  bk_ecs_inspector_free(inspector);
  bk_ecs_world_free(world);
  return 0;
}
```

## 18. Data formats

Games and tools keep a lot outside their code: levels, settings, saves, tables of enemies, data from the web.
The `bk_data_*` calls read and write four formats the same way: **JSON**, **XML**, **CSV**, and brightkiln's own compact
**binary** form (`BK_DATA_JSON`, `_XML`, `_CSV`, `_BINARY`). All four are written here, in brightkiln, and all four read
into the same tree, so what you learn for one works for the others. When a file is wrong, the error says where: line
and column.

### Plain values

A `BkDataDoc` holds a file's tree. Its nodes are `uint32_t` ids; `bk_data_node_get` reads one into a `BkDataValue`,
whose `kind` says which member holds the value: `b`, `i`, `f`, or text, whose length it gives and `bk_data_node_text`
reads. `bk_data_set` takes the same struct the other way, and `bk_data_write` turns any part of the tree into text.

```c
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

static BkDataDoc *parse(uint32_t format, const char *text, const BkDataOptions *options) {
  BkDataDoc *doc = NULL;
  bk_data_parse(format, (const uint8_t *)text, strlen(text), options, &doc);
  return doc;
}

int main(void) {
  const char *cave = "{\"name\": \"cave\", \"size\": [64, 32], \"gravity\": 9.8, \"secret\": null}";
  BkDataDoc *level = parse(BK_DATA_JSON, cave, NULL);
  uint32_t root = 0, name = 0, size = 0, width = 0;
  if (!level) return 1;
  bk_data_root(level, &root);
  bk_data_object_find(level, root, S("name"), &name);
  uint8_t text[256];
  size_t len = 0;
  bk_data_node_text(level, name, text, sizeof text, &len);
  assert(len == 4 && memcmp(text, "cave", 4) == 0);

  bk_data_object_find(level, root, S("size"), &size);
  bk_data_node_child(level, size, 0, &width);
  bk_data_set(level, width, &(BkDataValue){.kind = BK_DATA_K_INT, .i = 80});
  const char *wanted = "{\"name\":\"cave\",\"size\":[80,32],\"gravity\":9.8,\"secret\":null}";
  bk_data_write(level, root, BK_DATA_JSON, NULL, text, sizeof text, &len);
  assert(len == strlen(wanted) && memcmp(text, wanted, len) == 0);
  BkDataOptions pretty;
  bk_data_options_default(&pretty);
  pretty.indent = 2;                                        /* two spaces per level */
  bk_data_write(level, root, BK_DATA_JSON, &pretty, text, sizeof text, &len);
  printf("%.*s\n", (int)(len < sizeof text ? len : sizeof text), (const char *)text);

  BkDataDoc *big = parse(BK_DATA_JSON, "18446744073709551616", NULL), *tenth = parse(BK_DATA_JSON, "0.1", NULL);
  BkDataValue v = {0};
  bk_data_root(big, &root);
  bk_data_node_get(big, root, &v);
  assert(v.kind == BK_DATA_K_BIGNUM);                       /* whole numbers of any size stay exact, as text */
  bk_data_root(tenth, &root);
  bk_data_node_get(tenth, root, &v);
  assert(v.kind == BK_DATA_K_FLOAT && v.f == 0.1);          /* floats come back to the bit */
  bk_data_doc_free(tenth);
  bk_data_doc_free(big);
  bk_data_doc_free(level);
  return 0;
}
```

`bk_data_write` copies at most `cap` bytes and always gives the full length, so a longer `len` means: ask again with a
larger buffer. Keys keep the order they were written in. A key given twice is an error unless you ask otherwise
(`duplicates` in the `BkDataOptions`: `BK_DATA_DUP_LAST` keeps the last one, `BK_DATA_DUP_KEEP` them all). More options
for writing: `sort_keys`, `ascii_only` (escape everything beyond ASCII) and `non_finite` (JSON has no NaN or infinity:
by default writing one is an error).

`bk_data_load` and `bk_data_save` do the same with files.

### XML

XML has more than objects and lists: elements with attributes, text, comments. They come in as nodes of their own kinds
(`BK_DATA_K_ELEMENT`, `_COMMENT`, `_CDATA`, `_INSTRUCTION`, `_DOCTYPE`; text is a string), and the root is the list of
the document's top-level nodes:

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  const char *text = "<settings version=\"1\">\n"
                     "  <title>Cave</title>\n"
                     "  <spawn x=\"3\" y=\"12\"/>\n"
                     "</settings>";
  BkDataOptions options;
  BkDataDoc *doc = NULL;
  uint32_t root = 0, settings = 0, title = 0, spawn = 0;
  bk_data_options_default(&options);
  options.xml_whitespace = 0;                               /* drop the indentation between elements */
  if (bk_data_parse(BK_DATA_XML, (const uint8_t *)text, strlen(text), &options, &doc)) return 1;
  bk_data_root(doc, &root);
  bk_data_node_child(doc, root, 0, &settings);
  bk_data_node_child(doc, settings, 0, &title);
  bk_data_node_child(doc, settings, 1, &spawn);
  uint8_t buf[256];
  size_t len = 0;
  bk_data_node_name(doc, settings, buf, sizeof buf, &len);
  assert(len == 8 && memcmp(buf, "settings", 8) == 0);
  bk_data_element_text(doc, title, buf, sizeof buf, &len);
  assert(len == 4 && memcmp(buf, "Cave", 4) == 0);
  int has = bk_data_element_attr(doc, spawn, S("x"), buf, sizeof buf, &len);
  assert(has == 1 && len == 1 && buf[0] == '3');            /* attributes are always text */

  bk_data_element_set_attr(doc, spawn, S("x"), S("4"));
  const char *wanted = "<settings version=\"1\"><title>Cave</title><spawn x=\"4\" y=\"12\"/></settings>";
  bk_data_write(doc, settings, BK_DATA_XML, NULL, buf, sizeof buf, &len);
  assert(len == strlen(wanted) && memcmp(buf, wanted, len) == 0);
  bk_data_doc_free(doc);
  return 0;
}
```

By default everything is kept as written: comments, processing instructions, CDATA sections and whitespace-only
text. Turn them off with the options `xml_comments`, `xml_instructions`, `xml_cdata` (CDATA becomes plain text) and
`xml_whitespace`. Only the five predefined entities (`&lt;` and friends) and character references are read; a DOCTYPE is
kept as text and never expanded, so a hostile file cannot make the reader fetch or multiply anything.

### CSV

CSV is a table: an array of rows. Without a header each row is an array of strings; `csv.header` makes each row an
object, and `csv.infer` turns numbers, `true`/`false` and empty fields into numbers, bools and nulls:

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  const char *table = "name,hp,boss\nbat,3,false\nogre,40,true\n";
  BkDataDoc *plain = NULL, *typed = NULL;
  uint32_t root = 0, ogre = 0, field = 0;
  size_t rows = 0, len = 0;
  if (bk_data_parse(BK_DATA_CSV, (const uint8_t *)table, strlen(table), NULL, &plain)) return 1;
  bk_data_root(plain, &root);
  bk_data_node_len(plain, root, &rows);
  assert(rows == 3);                                        /* the first line too: it is a row like the others */

  BkDataOptions options;
  bk_data_options_default(&options);
  options.csv.header = 1;
  options.csv.infer = 1;
  if (bk_data_parse(BK_DATA_CSV, (const uint8_t *)table, strlen(table), &options, &typed)) return 1;
  BkDataValue hp = {0}, boss = {0};
  bk_data_root(typed, &root);
  bk_data_node_child(typed, root, 1, &ogre);
  bk_data_object_find(typed, ogre, S("hp"), &field);
  bk_data_node_get(typed, field, &hp);
  bk_data_object_find(typed, ogre, S("boss"), &field);
  bk_data_node_get(typed, field, &boss);
  assert(hp.kind == BK_DATA_K_INT && hp.i == 40 && boss.kind == BK_DATA_K_BOOL && boss.b == 1);

  uint8_t out[128];
  bk_data_write(typed, root, BK_DATA_CSV, NULL, out, sizeof out, &len);    /* objects: the header is their keys */
  assert(len == strlen(table) && memcmp(out, table, len) == 0);
  options.csv.separator = ';';
  bk_data_write(typed, root, BK_DATA_CSV, &options, out, sizeof out, &len);
  assert(memcmp(out, "name;hp;boss\n", 13) == 0);
  bk_data_doc_free(typed);
  bk_data_doc_free(plain);
  return 0;
}
```

Other options in `csv`: `quote`, `line_ending` (`BK_DATA_CRLF`), `ragged` (rows of different lengths), `quote_all`,
`skip_blank` and `comment` (a character that starts a comment line; 0 for none).

### The binary form

`BK_DATA_BINARY` is brightkiln's own format: no text to parse, repeated strings stored once, and exact for everything,
including bytes, NaN and the XML node kinds that JSON cannot hold. A checksum at the end catches damaged files. This
example also builds a document from nothing, with `bk_data_doc_new` and `bk_data_add`:

```c
#include <assert.h>
#include <math.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkDataDoc *save = NULL, *back = NULL;
  uint32_t root = 0, pos = 0, node = 0;
  if (bk_data_doc_new(&save)) return 1;
  bk_data_root(save, &root);
  bk_data_set(save, root, &(BkDataValue){.kind = BK_DATA_K_OBJECT});       /* a new document's root is null */
  bk_data_add(save, root, S("player"), &(BkDataValue){.kind = BK_DATA_K_STRING, .text = "Ann", .text_len = 3}, &node);
  bk_data_add(save, root, S("pos"), &(BkDataValue){.kind = BK_DATA_K_ARRAY}, &pos);
  bk_data_add(save, pos, NULL, 0, &(BkDataValue){.kind = BK_DATA_K_FLOAT, .f = 1.5}, &node);
  bk_data_add(save, pos, NULL, 0, &(BkDataValue){.kind = BK_DATA_K_FLOAT, .f = -2.0}, &node);
  bk_data_add(save, root, S("thumbnail"),
              &(BkDataValue){.kind = BK_DATA_K_BYTES, .text = "\x89PNG...", .text_len = 7}, &node);
  bk_data_add(save, root, S("best"), &(BkDataValue){.kind = BK_DATA_K_FLOAT, .f = INFINITY}, &node);

  uint8_t blob[256];
  size_t len = 0;
  if (bk_data_write(save, root, BK_DATA_BINARY, NULL, blob, sizeof blob, &len) || len > sizeof blob) return 1;
  assert(memcmp(blob, "BKDT", 4) == 0);
  if (bk_data_parse(BK_DATA_BINARY, blob, len, NULL, &back)) return 1;
  uint32_t back_root = 0;
  bk_data_root(back, &back_root);
  assert(bk_data_same(save, root, back, back_root) == 1);

  BkDataDoc *damaged = NULL;
  blob[len - 1] ^= 1;                                       /* one bit flipped */
  int refused = bk_data_parse(BK_DATA_BINARY, blob, len, NULL, &damaged);
  uint8_t why[64];
  bk_data_error_text(why, sizeof why, &len);
  const char *wanted = "the checksum does not match";
  assert(refused == BK_ERR_DECODE && len == strlen(wanted) && memcmp(why, wanted, len) == 0);
  bk_data_doc_free(back);
  bk_data_doc_free(save);
  return 0;
}
```

In the text formats bytes are written as base64 strings, and come back as strings: only the binary form keeps them as
bytes.

### Documents: positions and editing in place

A document keeps every node's place in the file, so you can point at a problem, or change a file without rebuilding it
all:

```c
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  const char *text = "{\n"
                     "  \"name\": \"cave\",\n"
                     "  \"enemies\": [\n"
                     "    {\"kind\": \"bat\", \"hp\": 3},\n"
                     "    {\"kind\": \"ogre\", \"hp\": -40}\n"
                     "  ]\n"
                     "}";
  BkDataDoc *doc = NULL;
  uint32_t root = 0, enemies = 0, slime = 0, node = 0;
  size_t count = 0;
  if (bk_data_parse(BK_DATA_JSON, (const uint8_t *)text, strlen(text), NULL, &doc)) return 1;
  bk_data_root(doc, &root);
  bk_data_object_find(doc, root, S("enemies"), &enemies);
  bk_data_node_len(doc, enemies, &count);
  for (size_t i = 0; i < count; i++) {
    uint32_t enemy = 0, hp = 0;
    BkDataValue v = {0};
    BkDataPos pos = {0};
    bk_data_node_child(doc, enemies, i, &enemy);
    if (bk_data_object_find(doc, enemy, S("hp"), &hp) != 1) continue;
    bk_data_node_get(doc, hp, &v);
    if (v.i >= 0) continue;
    bk_data_node_pos(doc, hp, &pos);
    printf("line %u, column %u: hp cannot be negative\n", pos.line, pos.column);       /* line 5, column 28 */
    assert(pos.line == 5 && pos.column == 28);
    bk_data_set(doc, hp, &(BkDataValue){.kind = BK_DATA_K_INT, .i = 40});
  }
  bk_data_add(doc, enemies, NULL, 0, &(BkDataValue){.kind = BK_DATA_K_OBJECT}, &slime);
  bk_data_add(doc, slime, S("kind"), &(BkDataValue){.kind = BK_DATA_K_STRING, .text = "slime", .text_len = 5}, &node);
  bk_data_add(doc, slime, S("hp"), &(BkDataValue){.kind = BK_DATA_K_INT, .i = 1}, &node);
  bk_data_add(doc, root, S("mood"), &(BkDataValue){.kind = BK_DATA_K_STRING, .text = "dark", .text_len = 4}, &node);

  uint8_t key[16];
  size_t len = 0;
  bk_data_node_len(doc, enemies, &count);
  bk_data_node_key(doc, root, 2, key, sizeof key, &len);
  assert(count == 3 && len == 4 && memcmp(key, "mood", 4) == 0);           /* a new key goes to the end */
  bk_data_doc_free(doc);
  return 0;
}
```

A node is found by key (`bk_data_object_find`, 1 or 0) or by index (`bk_data_node_child`, with `bk_data_node_len` and
`bk_data_node_key`); `bk_data_node_kind` says what it is. A node id is never reused, so a node you removed cannot be
confused with a new one.

### Errors and limits

Input that cannot be read is `BK_ERR_DECODE`. After it, `bk_data_error_position` gives the line and column (for the
binary form, a byte offset), `bk_data_error_text` the bare message, and `bk_last_error_message` the whole sentence.

```c
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
  const char *wrong = "{\"hp\": 10,\n \"mp\": }";
  BkDataDoc *doc = NULL;
  uint32_t line = 0, column = 0;
  uint8_t why[256];
  int refused = bk_data_parse(BK_DATA_JSON, (const uint8_t *)wrong, strlen(wrong), NULL, &doc);
  bk_data_error_position(&line, &column, NULL);
  assert(refused == BK_ERR_DECODE && line == 2 && column == 8);
  size_t n = bk_last_error_message(why, sizeof why);
  printf("%.*s\n", (int)(n < sizeof why ? n : sizeof why), (const char *)why);         /* line 2, column 8: ... */

  static uint8_t deep[2000];
  memset(deep, '[', 1000);
  memset(deep + 1000, ']', 1000);
  refused = bk_data_parse(BK_DATA_JSON, deep, sizeof deep, NULL, &doc);
  assert(refused == BK_ERR_DECODE);                         /* deeper than the limit of 256 */
  BkDataOptions trusting;
  bk_data_options_default(&trusting);
  trusting.max_depth = 0;                                   /* no limit: when you trust the file */
  if (bk_data_parse(BK_DATA_JSON, deep, sizeof deep, &trusting, &doc)) return 1;
  bk_data_doc_free(doc);
  return 0;
}
```

Limits guard against hostile or broken input: `max_depth` (256 levels), `max_string` (64 MiB), `max_nodes` and
`max_input` (0, no limit, unless given). Data from the network should keep them; your own files can lift them.

### Large files: streaming

A file too large to hold, or one that keeps arriving, is read a piece at a time: feed a `BkDataReader` bytes as they
come, and take whole small documents or single events out of it. A `BkDataWriter` writes the same way. JSON Lines (one
value per line) suits logs and datasets:

```c
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

static int write_scores(const char *path) {
  BkDataWriter *lines = NULL;
  if (bk_data_writer_new_lines(S(path), NULL, &lines)) return -1;
  for (int i = 0; i < 1000; i++) {
    char player[16];
    int n = snprintf(player, sizeof player, "p%d", i);
    const BkDataEvent events[6] = {
        {.kind = BK_DATA_EV_START_OBJECT},
        {.kind = BK_DATA_EV_KEY, .text = "player", .text_len = 6},
        {.kind = BK_DATA_EV_STRING, .text = player, .text_len = (size_t)n},
        {.kind = BK_DATA_EV_KEY, .text = "score", .text_len = 5},
        {.kind = BK_DATA_EV_INT, .i = i * 7 % 100},
        {.kind = BK_DATA_EV_END_OBJECT},
    };
    for (int k = 0; k < 6; k++) bk_data_writer_write(lines, &events[k]);
  }
  int failed = bk_data_writer_finish(lines);                /* the first error of any call above stays until here */
  bk_data_writer_free(lines);
  return failed;
}

int main(void) {
  if (write_scores("scores.jsonl")) return 1;
  BkDataOptions options;
  BkDataReader *reader = NULL;
  bk_data_options_default(&options);
  options.multiple = 1;                                     /* several values in one file */
  FILE *file = fopen("scores.jsonl", "rb");
  if (!file || bk_data_reader_new(BK_DATA_JSON, &options, &reader)) return 1;
  int64_t best = 0;
  for (;;) {
    BkDataDoc *doc = NULL;
    int got = bk_data_reader_next_document(reader, &doc);
    if (got == BK_DATA_END) break;
    if (got < 0) return 1;
    if (got == BK_DATA_NEED_MORE) {
      uint8_t piece[4096];
      size_t n = fread(piece, 1, sizeof piece, file);
      if (n > 0) bk_data_reader_feed(reader, piece, n);
      else bk_data_reader_finish(reader);
      continue;
    }
    uint32_t root = 0, score = 0;                           /* one small document per line */
    BkDataValue v = {0};
    bk_data_root(doc, &root);
    bk_data_object_find(doc, root, S("score"), &score);
    bk_data_node_get(doc, score, &v);
    if (v.i > best) best = v.i;
    bk_data_doc_free(doc);
  }
  assert(best == 99);
  bk_data_reader_free(reader);
  fclose(file);
  return 0;
}
```

`bk_data_reader_next` gives events instead of documents: `BK_DATA_EV_START_OBJECT`, `_KEY`, `_INT` and so on. They are
the same for every format (XML adds elements, comments and the like; CSV gives `BK_DATA_EV_FIELD` and
`BK_DATA_EV_END_ROW`), so one loop can read any of them. A writer checks what it is given as it goes (a key outside an
object, a missing value, an element left open) and writes the same text as `bk_data_write` would.

### Mapping to your own types

Most code wants its own structs, not trees. C cannot list a struct's fields for you, so write one small function per
type, over helpers that check each field and say where it is wrong. The positions make that easy:

```c
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

typedef enum { BAT, OGRE } Kind;

typedef struct {
  Kind kind;
  float x, y;
  int hp;
} Enemy;

typedef struct {
  const BkDataDoc *doc;
  uint32_t line, column;                                    /* the first problem's place; line 0: none so far */
  const char *problem;
} Reading;

static void wrong(Reading *r, uint32_t node, const char *problem) {
  BkDataPos pos = {0};
  if (r->line) return;                                      /* the first problem is the one to show */
  bk_data_node_pos(r->doc, node, &pos);
  r->line = pos.line;
  r->column = pos.column;
  r->problem = problem;
}

static double number(Reading *r, uint32_t object, const char *key, double missing) {
  uint32_t node = 0;
  BkDataValue v = {0};
  if (bk_data_object_find(r->doc, object, S(key), &node) != 1) return missing;
  bk_data_node_get(r->doc, node, &v);
  if (v.kind != BK_DATA_K_INT && v.kind != BK_DATA_K_FLOAT) wrong(r, node, "expected a number");
  return v.f;                                               /* set for whole numbers too */
}

static Kind kind(Reading *r, uint32_t object) {
  static const char *const names[2] = {"bat", "ogre"};
  uint32_t node = object;
  uint8_t text[16];
  size_t len = 0;
  if (bk_data_object_find(r->doc, object, S("kind"), &node) == 1 &&
      bk_data_node_text(r->doc, node, text, sizeof text, &len) == BK_OK)
    for (int i = 0; i < 2; i++)
      if (len == strlen(names[i]) && memcmp(text, names[i], len) == 0) return (Kind)i;
  wrong(r, node, "the kind is not one of: bat, ogre");
  return BAT;
}

static Enemy enemy(Reading *r, uint32_t object) {
  return (Enemy){.kind = kind(r, object),
                 .x = (float)number(r, object, "x", 0),
                 .y = (float)number(r, object, "y", 0),
                 .hp = (int)number(r, object, "hp", 10)};
}

static Reading read_enemies(const char *json, Enemy *out, size_t cap, size_t *count) {
  BkDataDoc *doc = NULL;
  uint32_t root = 0, node = 0;
  Reading r = {0};
  *count = 0;
  if (bk_data_parse(BK_DATA_JSON, (const uint8_t *)json, strlen(json), NULL, &doc)) {
    bk_data_error_position(&r.line, &r.column, NULL);
    r.problem = "not valid JSON";
    return r;
  }
  r.doc = doc;
  bk_data_root(doc, &root);
  while (*count < cap && bk_data_node_child(doc, root, *count, &node) == BK_OK) out[(*count)++] = enemy(&r, node);
  bk_data_doc_free(doc);
  return r;
}

int main(void) {
  Enemy enemies[8];
  size_t n = 0;
  const char *two = "[{\"kind\": \"ogre\", \"x\": 3, \"y\": 4.5}, {\"kind\": \"bat\", \"hp\": 2}]";
  Reading r = read_enemies(two, enemies, 8, &n);
  assert(r.line == 0 && n == 2);
  assert(enemies[0].kind == OGRE && enemies[0].y == 4.5f && enemies[0].hp == 10 && enemies[1].hp == 2);

  r = read_enemies("[\n  {\"kind\": \"dragon\"}\n]", enemies, 8, &n);
  printf("line %u, column %u: %s\n", r.line, r.column, r.problem);
  assert(r.line == 2 && r.column == 12);
  return 0;
}
```

Going back is a `bk_data_add` per field, as in "The binary form" above. For records the game itself works on, ECS
components (next) do both directions for you: you list the fields once, when you register them.

### Components and whole worlds

ECS components and whole worlds (chapter 17) are data too. A component becomes an object of its fields; references
to other entities are written as numbers from a `BkEcsEntityMap`, so a file never depends on one run's entity ids.
A world, prefabs included, is written to any format but CSV, and can sit inside a bigger document such as a save
file:

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

static uint32_t add_stats(BkEcsWorld *world) {
  const BkEcsFieldDef fields[2] = {{S("hp"), BK_ECS_FIELD_I32, NULL, 0}, {S("target"), BK_ECS_FIELD_ENTITY, NULL, 0}};
  uint32_t id = 0;
  bk_ecs_register(world, S("Stats"), fields, 2, &id);
  return id;
}

int main(void) {
  BkEcsWorld *world = NULL, *again = NULL;
  uint64_t bat = 0, copy = 0;
  if (bk_ecs_world_new(&world) || bk_ecs_world_new(&again)) return 1;
  uint32_t stats = add_stats(world);
  bk_ecs_spawn(world, &bat);
  bk_ecs_set_name(world, bat, S("Bat"));
  bk_ecs_add_id(world, bat, stats);
  bk_ecs_set_field(world, bat, stats, 0, &(BkEcsValue){.kind = BK_ECS_FIELD_I32, .i = 3});
  bk_ecs_prefab_define(world, S("Bat"), bat);               /* a reusable template, kept in the saved world */
  bk_ecs_prefab_instantiate(world, S("Bat"), 0, &copy);
  bk_ecs_prefab_instantiate(world, S("Bat"), 0, &copy);

  BkEcsEntityMap *map = NULL;
  BkDataDoc *one = NULL, *save = NULL;
  uint32_t number = 0, root = 0, node = 0;
  uint8_t text[64];
  size_t len = 0;
  if (bk_ecs_entity_map_new(&map) || bk_data_doc_new(&one) || bk_data_doc_new(&save)) return 1;
  bk_ecs_entity_map_insert(map, bat, &number);
  bk_ecs_component_to_data(world, bat, stats, map, one, 0, NULL, 0, &node);            /* parent 0: as the root */
  bk_data_write(one, node, BK_DATA_JSON, NULL, text, sizeof text, &len);
  const char *wanted = "{\"hp\":3,\"target\":null}";
  assert(len == strlen(wanted) && memcmp(text, wanted, len) == 0);

  bk_data_root(save, &root);
  bk_data_set(save, root, &(BkDataValue){.kind = BK_DATA_K_OBJECT});
  bk_data_add(save, root, S("slot"), &(BkDataValue){.kind = BK_DATA_K_INT, .i = 1}, &node);
  bk_data_add(save, root, S("time"), &(BkDataValue){.kind = BK_DATA_K_INT, .i = 754}, &node);
  bk_ecs_world_to_data(world, BK_DATA_BINARY, 0, save, root, S("world"), &node);
  if (bk_data_save(save, root, BK_DATA_BINARY, S("slot1.bin"), NULL)) return 1;

  BkDataDoc *loaded = NULL;
  uint64_t roots[8] = {0};
  size_t count = 0, prefabs = 0;
  if (bk_data_load(BK_DATA_BINARY, S("slot1.bin"), NULL, &loaded)) return 1;
  BkDataValue time = {0};
  bk_data_root(loaded, &root);
  bk_data_object_find(loaded, root, S("time"), &node);
  bk_data_node_get(loaded, node, &time);
  add_stats(again);
  bk_data_object_find(loaded, root, S("world"), &node);
  const BkDataMapOptions strict = {.unknown_fields = BK_DATA_UNKNOWN_ERROR};           /* catches typos */
  if (bk_ecs_world_load_data(again, loaded, node, &strict, roots, 8, &count)) return 1;
  bk_ecs_prefab_count(again, &prefabs);
  assert(time.i == 754 && count == 3 && prefabs == 1);
  bk_data_doc_free(loaded);
  bk_data_doc_free(save);
  bk_data_doc_free(one);
  bk_ecs_entity_map_free(map);
  bk_ecs_world_free(again);
  bk_ecs_world_free(world);
  return 0;
}
```

`bk_ecs_world_save_data` and `bk_ecs_world_load_data_file` do the same for a world on its own. Loading one that way has
no depth limit unless you give options, since a deep hierarchy is a normal world, not an attack.

### The other languages

Python has the same formats in `brightkiln.data` (`loads_json` straight into dicts and lists, `Document`, and mapping to
dataclasses): see the [Python tutorial](tutorial.md#18-data-formats). Rust has them in `brightkiln::data`, with macros
that map structs and enums: see [the Rust tutorial](tutorial-rust.md#18-data-formats). The files are the same, so a
level saved from one loads in the others.

### Pitfalls

- XML text includes the indentation between elements unless you read with `xml_whitespace` 0.
- Attributes are text: turn them into numbers yourself.
- Bytes written to JSON, XML or CSV come back as base64 strings, not bytes.
- JSON refuses NaN and infinity unless you write with `BK_DATA_NONFINITE_NULL` (they then come back as nulls).
- The text of a file is not kept: writing it back may change spacing, number spelling and escapes (the values are
  the same).
- A long decimal like `0.10000000000000000001` reads as the nearest double.
- What a call copies out is not zero-terminated: print it with `%.*s` and its length.
- Start options from `bk_data_options_default`, not from zeros: zeros turn the limits off.

`demos/data/data_demo.c` puts it all together: a level read from JSON entities, a CSV tile grid and XML
settings, shown in a tree with an inspector to edit values; F1 writes every document in every format with sizes and
a round-trip check, F2 streams a large file with a progress bar, F3 cycles through broken files showing each
error's line and column, and F4 saves the ECS world inside a save document and loads it back.

## 19. Web pages

Pages from the web are data too, but messier than any other: tags are left open, attributes have no quotes, the text is in
an encoding from 1998. Browsers read them all the same, and so does brightkiln, by the same rules. `bk_html_*` has HTML as one more format of a
`BkDataDoc`, and `bk_css_*`, `bk_url_*` and `bk_encoding_*` have the rest. This
chapter reads a page, finds things in it, follows its links and writes it back. The [web guide](web.md) has all
of it. Compile with `-DBK_HTML`, as the header has these calls only then.

### Reading a page and finding things

A page is read into the tree of the last chapter. Nothing in it is an error: what is missing is put in, as a browser does.
Then ask for what you want with CSS selectors, the way style sheets name things:

```c
#include <assert.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

/* All the text in an element, zero-terminated in buf. */
static const char *text_of(const BkDataDoc *page, uint32_t node, char *buf, size_t cap) {
  size_t len = 0;
  bk_data_node_text_content(page, node, (uint8_t *)buf, cap - 1, &len);
  buf[len < cap ? len : cap - 1] = 0;
  return buf;
}

int main(void) {
  const char *html = "<title>The Kiln Cafe</title>\n"
                     "<h1>Today</h1>\n"
                     "<ul id=menu>\n"
                     "  <li class=new>Scone <b>2.50</b>\n"
                     "  <li>Bun <b>1.75</b>\n"
                     "  <li class=new>Tart <b>3</b>\n"
                     "</ul>\n"
                     "<p>Caf\xe9 au lait? <a href=/drinks>Drinks</a>";
  BkHtmlOptions options;
  bk_html_options_default(&options);
  options.fallback = BK_ENCODING_WINDOWS_1252;
  BkDataDoc *page = NULL;
  if (bk_html_parse((const uint8_t *)html, strlen(html), NULL, &options, NULL, &page, NULL)) return 1;

  char buf[200];
  uint32_t node = 0, items[10], price = 0;
  size_t count = 0;
  if (bk_data_query(page, 0, S("title"), &node) != 1) return 2;
  assert(strcmp(text_of(page, node, buf, sizeof buf), "The Kiln Cafe") == 0);
  bk_data_query_all(page, 0, S("#menu > li"), items, 10, &count);
  assert(count == 3);
  double sum = 0;
  for (size_t i = 0; i < count; i++) {
    if (bk_data_query(page, items[i], S("b"), &price) == 1) sum += atof(text_of(page, price, buf, sizeof buf));
  }
  assert(sum == 7.25);
  bk_data_query_all(page, 0, S("li.new"), items, 10, &count);
  assert(count == 2);
  if (bk_data_query(page, 0, S("p"), &node) != 1) return 3;
  assert(strcmp(text_of(page, node, buf, sizeof buf), "Caf\xc3\xa9 au lait? Drinks") == 0);
  bk_data_doc_free(page);
  return 0;
}
```

`bk_data_query` gives 1 and the first match, or 0; `bk_data_query_all` copies at most as many as fit and gives the full count.
The node 0 stands for the whole page. The byte `\xe9` is an é in the encoding of old western pages, which `fallback` names
for pages that do not say theirs; all text comes out in UTF-8. The last argument of `bk_html_parse` can take a report of what is
wrong with a page, for people who write them.

### Links

An address in a page is often only a part of one: `scone.html`, `../`, `//cdn.example/x`. `bk_url_parse` makes it whole, from the
address of the page it stands in, and `bk_url_get` gives its parts:

```c
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

static int is(const BkUrl *url, uint32_t part, const char *want) {
  char buf[200];
  size_t len = 0;
  bk_url_get(url, part, (uint8_t *)buf, sizeof buf, &len);
  return len == strlen(want) && memcmp(buf, want, len) == 0;
}

int main(void) {
  BkUrl *base = NULL, *url = NULL;
  if (bk_url_parse(S("https://kiln.example/menu/today.html"), NULL, 0, &base)) return 1;
  if (bk_url_parse(S("scone.html"), base, 0, &url)) return 2;
  assert(is(url, BK_URL_HREF, "https://kiln.example/menu/scone.html"));
  bk_url_free(url);

  if (bk_url_parse(S("../drinks?hot=1#tea"), base, 0, &url)) return 3;
  assert(is(url, BK_URL_HREF, "https://kiln.example/drinks?hot=1#tea"));
  assert(is(url, BK_URL_HOSTNAME, "kiln.example") && is(url, BK_URL_PATHNAME, "/drinks"));
  bk_url_set(url, BK_URL_SEARCH, S("?q=salt+%26+pepper"));
  bk_url_set(url, BK_URL_HASH, S(""));
  assert(is(url, BK_URL_HREF, "https://kiln.example/drinks?q=salt+%26+pepper"));
  bk_url_free(url);

  url = NULL;
  if (bk_url_parse(S("https://[oops"), base, 0, &url) == BK_OK) return 4;
  uint8_t why[200];
  size_t len = bk_last_error_message(why, sizeof why);
  printf("%.*s\n", (int)(len < sizeof why ? len : sizeof why), (const char *)why);
  bk_url_free(base);
  return 0;
}
```

A page can name another base with `<base href=...>`: look for it with `bk_data_query` before you join its links.

### Changing a page and writing it

`bk_html_set_inner` reads a piece of HTML into an element, attributes are set by name, and a string node is text, never
tags:

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  const char *html = "<h1>Today</h1><ul><li>Scone</ul><script>track()</script>", *words = "Fish & chips <hot>";
  BkDataDoc *page = NULL;
  uint32_t node = 0, last = 0;
  if (bk_html_parse((const uint8_t *)html, strlen(html), NULL, NULL, NULL, &page, NULL)) return 1;
  while (bk_data_query(page, 0, S("script"), &node) == 1) {
    if (bk_data_remove(page, node)) return 2;
  }
  if (bk_data_query(page, 0, S("ul"), &node) != 1) return 3;
  bk_data_element_set_attr(page, node, S("class"), S("menu"));
  if (bk_html_set_inner(page, node, S("<li>Scone<li>"), NULL, NULL)) return 4;
  if (bk_data_query(page, node, S("li:last-child"), &last) != 1) return 5;
  BkDataValue text = {.kind = BK_DATA_K_STRING, .text = words, .text_len = strlen(words)};
  if (bk_data_add(page, last, NULL, 0, &text, NULL)) return 6;
  if (bk_data_query(page, 0, S("h1"), &node) != 1) return 7;
  if (bk_html_set_inner(page, node, S("Today, <i>and only today</i>"), NULL, NULL)) return 8;

  const char *want = "<html><head></head><body><h1>Today, <i>and only today</i></h1>"
                     "<ul class=\"menu\"><li>Scone</li><li>Fish &amp; chips &lt;hot&gt;</li></ul></body></html>";
  char buf[400];
  size_t len = 0;
  bk_data_root(page, &node);
  if (bk_html_write(page, node, NULL, NULL, (uint8_t *)buf, sizeof buf, &len)) return 9;
  assert(len == strlen(want) && memcmp(buf, want, len) == 0);
  bk_data_doc_free(page);
  return 0;
}
```

Put words that come from other people in as strings, never through `bk_html_set_inner`: they could hold tags of their own.
`bk_html_save` and `bk_html_load` do the same with files.

### Style sheets

`bk_css_parse` reads a style sheet into a document, whose rules and declarations are objects:

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  const char *css = "h1, .new { color: #c40; margin: 0 }\n@media print { nav { display: none } }";
  BkDataDoc *sheet = NULL;
  if (bk_css_parse((const uint8_t *)css, strlen(css), NULL, NULL, &sheet)) return 1;
  uint32_t root = 0, rules = 0, rule = 0, node = 0;
  char buf[100];
  size_t len = 0;
  bk_data_root(sheet, &root);
  bk_data_object_find(sheet, root, S("rules"), &rules);
  bk_data_node_child(sheet, rules, 0, &rule);
  bk_data_object_find(sheet, rule, S("text"), &node);
  bk_data_node_text(sheet, node, (uint8_t *)buf, sizeof buf, &len);
  assert(len == 8 && memcmp(buf, "h1, .new", 8) == 0);
  bk_data_object_find(sheet, rule, S("items"), &node);
  bk_data_node_child(sheet, node, 0, &node);
  bk_data_object_find(sheet, node, S("name"), &node);
  bk_data_node_text(sheet, node, (uint8_t *)buf, sizeof buf, &len);
  assert(len == 5 && memcmp(buf, "color", 5) == 0);
  bk_data_doc_free(sheet);
  return 0;
}
```

### Pitfalls

- `bk_data_query` gives 1, 0 or a negative code: compare with 1, not with `BK_OK`, which is what "nothing found" looks like.
- `bk_data_element_text` is only the text directly in an element. `bk_data_node_text_content` is all of it.
- The tree has a `<html>`, a `<head>` and a `<body>` even if the page did not, and tables get a `<tbody>`: `table > tr` finds
  nothing.
- Taking `<script>` out does not make a stranger's page safe: there are `onclick`, `javascript:` links and more. Keep a list of
  what you allow, and leave out all the rest.

`demos/web/page_lab.c` puts it all together: it reads the page of a small café, lists its links and style rules, takes the
scripts out, gives it a table of contents and writes it as HTML, XML and binary.

## 20. Making a website

The last chapter read pages. This one makes them: texts in Markdown become pages, templates put a menu around each, what
strangers write is cleaned, and the whole is written as a folder that any web server can show. At the end the program looks at its
own pages the way a browser would. The [web guide](web.md) has all of it. Compile with `-DBK_HTML`.

### A site from Markdown

A `BkSite` has an address, a name, and pages. A page's text can be anything from the last chapter; most are written in Markdown:

```c
#include <assert.h>
#include <stdlib.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

/* Adds a page written in Markdown. */
static int add(BkSite *site, const BkMarkdown *markdown, const char *address, const char *text, const char *source) {
  BkDataDoc *doc = NULL;
  BkSitePage page;
  bk_site_page_default(&page);
  page.source = source, page.source_len = strlen(source);
  if (bk_markdown_to_document(markdown, S(text), &doc)) return 0;
  int fine = bk_site_add_page(site, S(address), NULL, 0, doc, &page) == BK_OK;   /* its title is its heading */
  bk_data_doc_free(doc);
  return fine;
}

int main(void) {
  BkMarkdown *markdown = NULL;
  BkSite *site = NULL;
  if (bk_markdown_new(BK_MARKDOWN_DEFAULT | BK_MARKDOWN_HEADING_IDS, &markdown)) return 1;
  if (bk_site_new(S("https://kiln.example/"), S("The Kiln"), &site)) return 2;
  if (!add(site, markdown, "", "# Welcome\n\nWe make pots. See [what they cost](prices.md#pots).", "home.md")) return 3;
  if (!add(site, markdown, "prices/",
           "# Prices\n\n## Pots\n\n| Pot | EUR |\n|---|--:|\n| Small | 12 |\n| Large | 30 |\n\n[Home](home.md)", "prices.md")) return 4;
  bk_markdown_free(markdown);

  BkDataDoc *built = NULL;
  BkDataValue pages;
  uint32_t root = 0, node = 0;
  if (bk_site_build(site, S("kiln-site"), &built)) return 5;       /* the folder is made */
  bk_data_root(built, &root);
  bk_data_object_find(built, root, S("pages"), &node);
  bk_data_node_get(built, node, &pages);
  assert(pages.i == 2);
  bk_data_doc_free(built);

  static char html[20000];
  size_t len = 0;
  if (bk_site_page_html(site, NULL, 0, (uint8_t *)html, sizeof html - 1, &len) || len >= sizeof html) return 6;
  assert(strstr(html, "<a href=\"prices/#pots\">what they cost</a>"));
  bk_site_free(site);
  return 0;
}
```

Links are written as you see them in your files: to `prices.md`, and to the part of it under a heading (`#pots`), which is a heading's
text in small letters with `-` for spaces. The site knows which page was made from which file. Every link is followed first,
and if one leads nowhere, `bk_site_build` gives `BK_ERR_INVALID` and `bk_last_error_message` names it and its page: a site with a broken link is never written.

Build again, and only files that changed are written. Beside the pages there are a `sitemap.xml` for search engines and a `search.json`
for a search of your own.

### Your own look: a template and a style sheet

A template is a page with holes. `{{...}}` is filled with a text, `bk-each` repeats an element, `bk-if` leaves it out, and `bk-html` takes
HTML that was made already, here the page's own text:

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

static const char *FRAME =
  "<!DOCTYPE html>\n"
  "<html lang=\"en\"><head><title>{{page.title}} - {{site.name}}</title></head><body>\n"
  "<nav><a bk-each=\"p in menu\" href=\"{{p.link}}\" class=\"{{p.here and 'here'}}\">{{p.title}}</a></nav>\n"
  "<main bk-html=\"body\"></main></body></html>";
static const char *LOOK =
  "body { font-size: 18px; color: #33261d; background: #fffaf2 }\n"
  "nav .here { font-weight: bold }\n"
  "@media (prefers-color-scheme: dark) { body { color: #f0e2d0; background: #1d1612 } }";

int main(void) {
  BkTemplates *templates = NULL;
  BkSite *site = NULL;
  BkDataDoc *text = NULL;
  uint32_t root = 0;
  if (bk_templates_new(&templates) || bk_templates_add(templates, S("page"), S(FRAME), NULL, 0)) return 1;
  if (bk_site_new(S("https://kiln.example/"), S("The Kiln"), &site)) return 2;
  if (bk_site_set_templates(site, templates, S("page"))) return 3;
  bk_templates_free(templates);                                    /* (the site has a copy) */
  if (bk_site_add_file(site, S("look.css"), (const uint8_t *)LOOK, strlen(LOOK))) return 4;
  bk_site_stylesheet(site, S("look.css"));                         /* every page gets a link to it */

  const char *pages[][2] = {{"", "Welcome"}, {"prices/", "Prices & sizes"}};
  for (int i = 0; i < 2; i++) {
    if (bk_html_parse_fragment(S(""), S("div"), NULL, NULL, &text)) return 5;
    bk_data_root(text, &root);
    if (bk_html_add(text, root, S("h1"), NULL, 0, S(pages[i][1]), NULL)) return 6;
    if (bk_site_add_page(site, S(pages[i][0]), NULL, 0, text, NULL)) return 7;
    bk_data_doc_free(text);
  }

  static char html[20000];
  size_t len = 0;
  if (bk_site_page_html(site, S("prices/"), (uint8_t *)html, sizeof html - 1, &len) || len >= sizeof html) return 8;
  assert(strstr(html, "<title>Prices &amp; sizes - The Kiln</title>"));
  assert(strstr(html, "<a href=\"../\">Welcome</a><a href=\"./\" class=\"here\">Prices &amp; sizes</a>"));
  assert(strstr(html, "<link rel=\"stylesheet\" href=\"../look.css\">"));
  bk_site_free(site);
  return 0;
}
```

A value in a hole is always text: a title with `<` in it is shown, not run. `site`, `page`, `menu` and `body` are what every page of a site
has; the guide lists the rest. The same templates work without a site (`bk_templates_render`), for a table of prices from a JSON file, say.

### What strangers write

A guest book takes text from anyone, and some of them would like your page to run their script. A sanitizer keeps what is on its list,
such as `<b>` and links, and nothing else:

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkMarkdown *guests = NULL;
  BkSanitizer *sanitizer = NULL;
  if (bk_markdown_new(BK_MARKDOWN_DEFAULT, &guests) || bk_sanitizer_new(0, &sanitizer)) return 1;
  if (bk_markdown_set_sanitizer(guests, sanitizer)) return 2;
  bk_sanitizer_free(sanitizer);                                    /* (it has a copy) */

  const char *said = "Lovely **pots**! <script>steal()</script> [Win](javascript:steal()) or [see](https://pots.example/)";
  const char *want = "<p>Lovely <strong>pots</strong>!  <a>Win</a> or <a href=\"https://pots.example/\">see</a></p>\n";
  char html[400];
  size_t len = 0;
  if (bk_markdown_to_html(guests, S(said), (uint8_t *)html, sizeof html, &len)) return 3;
  assert(len == strlen(want) && memcmp(html, want, len) == 0);
  bk_markdown_free(guests);
  return 0;
}
```

What comes out is safe inside an element such as a `<div>` or an `<article>`. Clean it where you show it, and keep what was written: then a
better list helps old entries too.

### What it looks like

Will it be readable on a phone in the dark? A `BkCssCascade` works out what each element's style comes to, with the rules of browsers, for
the screen you describe:

```c
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

static const char *PAGE =
  "<style>"
  "body { font-size: 18px; color: #33261d; background: #fffaf2 }\n"
  "nav .here { font-weight: bold }\n"
  "@media (prefers-color-scheme: dark) { body { color: #f0e2d0; background: #1d1612 } }"
  "</style><nav><a class=here>Home</a></nav><p>Hi, <a href=/x>you</a>";

int main(void) {
  BkDataDoc *page = NULL;
  uint32_t text = 0, here = 0;
  if (bk_html_parse((const uint8_t *)PAGE, strlen(PAGE), NULL, NULL, NULL, &page, NULL)) return 1;
  if (bk_data_query(page, 0, S("p"), &text) != 1 || bk_data_query(page, 0, S(".here"), &here) != 1) return 2;

  const char *colors[] = {"rgb(51, 38, 29)", "rgb(240, 226, 208)"};
  BkDataAttr dark = {S("prefers-color-scheme"), S("dark")};
  for (int phone = 0; phone < 2; phone++) {
    BkCssMedia media;
    bk_css_media_default(&media);
    if (phone) media.width = 390, media.height = 844, media.features = &dark, media.feature_count = 1;
    BkCssCascade *cascade = NULL;
    BkCssStyles *styles = NULL;
    if (bk_css_cascade_new(&media, 1, &cascade) || bk_css_cascade_add_page(cascade, page, NULL, 0, NULL)) return 3;
    if (bk_css_cascade_styles(cascade, page, &styles)) return 4;

    char color[100];
    size_t len = 0;
    double size = 0, weight = 0;
    if (bk_css_styles_get(styles, text, S("color"), (uint8_t *)color, sizeof color, &len) != 1) return 5;
    assert(len == strlen(colors[phone]) && memcmp(color, colors[phone], len) == 0);
    if (bk_css_styles_px(styles, text, S("font-size"), NULL, &size) != 1 || size != 18) return 6;
    if (bk_css_styles_number(styles, here, S("font-weight"), &weight) != 1 || weight != 700) return 7;

    BkRichText *words = NULL;                                      /* for the window of your own program, links and all */
    if (bk_css_styles_rich_text(styles, page, text, &words, NULL)) return 8;
    if (bk_rich_text_text(words, (uint8_t *)color, sizeof color, &len)) return 9;
    assert(len == 7 && memcmp(color, "Hi, you", 7) == 0);
    bk_rich_text_free(words);
    bk_css_styles_free(styles);
    bk_css_cascade_free(cascade);
  }
  bk_data_doc_free(page);
  return 0;
}
```

`bk_css_styles_declarations` says which rule a value comes from, with its line. A page that is a file of the site has its style sheets
beside it: `bk_css_cascade_add_page` takes a `BkCssFiles`, whose callback finds them.

### Pitfalls

- Ready-made HTML goes into a page only through `bk-html` or `bk_html_add_trusted`. Any other text is escaped, so `<b>` shows as `<b>`.
- A folder with other files in it is refused by the build, so that it cannot delete them. Give the site a folder of its own.
- The styles are those of the page as it was when you asked. Ask again after a change.
- `width: 50%` stays `50%`: how wide things are in the end is layout, which brightkiln does not do for pages yet.

`demos/web/site_lab.c` puts it all together: it builds the site of a small café, with pictures, icons
and a guest book, and finds the one text on it that is too pale to read.

## 21. Sound and music

Sound goes through a **mixer**: you load each sound into it once, and every time you play one the mixer starts a
*voice* for it. Many voices play at once, each with its own volume, pan and pitch, and the mixer adds them up. An
**output** runs a mixer against the sound card, on an audio thread of its own, so your program only says what to play
and when. Three steps, then: open the output, load your sounds, play them when things happen.

The header shows these calls when `BK_AUDIO` is defined, as the examples do before including it (a library built with
the default features has them).

### Your first sound

```c sound
#define BK_AUDIO 1
#include <stdio.h>
#include <time.h>
#include "brightkiln.h"

int main(void) {
  BkAudioOutput *speakers = NULL;
  BkMixer *mixer = NULL;
  BkAudioBuffer *tone = NULL;
  uint64_t beep = 0, voice = 0;
  if (bk_audio_output_start_default(&speakers) || bk_audio_output_mixer(speakers, &mixer)) {
    fprintf(stderr, "no sound output here\n");
    return 1;
  }
  if (bk_audio_tone(BK_WAVE_SINE, 0.5f, 880, 0.2, 48000, 0.5f, &tone)) return 1;      /* 0.2 seconds, 880 Hz */
  bk_mixer_load(mixer, tone, &beep);
  bk_mixer_play(mixer, beep, NULL, &voice);                 /* returns at once: it plays in the background */
  struct timespec half = {0, 500000000};
  nanosleep(&half, NULL);                                   /* so keep the program alive until it has played */
  bk_audio_buffer_free(tone);
  bk_mixer_free(mixer);
  bk_audio_output_free(speakers);
  return 0;
}
```

`bk_audio_output_start_default` opens the sound output the system is set to (speakers, headphones), and fails if there
is none. `bk_audio_output_start_silent(rate, channels, &output)` is an output with no sound card: the mixer runs in real
time and the sound is thrown away. It is what the examples below use, so they run anywhere; put the default one in its
place to hear them. A game that should still run without sound can try one, then the other:

```c sound
#define BK_AUDIO 1
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkAudioOutput *speakers = NULL;
  uint32_t rate = 0;
  uint16_t channels = 0;
  if (bk_audio_output_start_default(&speakers) && bk_audio_output_start_silent(48000, 2, &speakers)) return 1;
  bk_audio_output_info(speakers, &rate, &channels);
  printf("%u Hz\n", rate);
  bk_audio_output_free(speakers);
  return 0;
}
```

Keep the output for as long as you want sound: freeing it stops the sound. The mixer handle is another way to reach the
output's mixer; freeing that one stops nothing.

### Playing a sound

Load each sound **once**, at the start, and play it as often as you like. `bk_audio_decode_file` reads WAV, AIFF, CAF,
FLAC, Ogg Vorbis and MP3 files (the contents decide the format, not the name). `bk_mixer_load` gives back a number that
stands for the sound, and `bk_mixer_play` the number of the voice it started; its `BkPlayOptions` come from
`bk_play_options_default` (null means those):

```c
#define BK_AUDIO 1
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkAudioBuffer *tone = NULL, *file = NULL;
  BkAudioOutput *speakers = NULL;
  BkMixer *mixer = NULL;
  uint64_t ping = 0, voice = 0, other = 0;
  uint32_t rate = 0;
  if (bk_audio_tone(BK_WAVE_SINE, 0.5f, 660, 0.3, 48000, 0.5f, &tone)) return 1;
  if (bk_audio_save_wav(tone, S("ping.wav"), BK_WAV_PCM16)) return 1;      /* stands in for a sound of your own */

  if (bk_audio_output_start_silent(48000, 2, &speakers)) return 1;         /* _start_default to hear it */
  if (bk_audio_output_mixer(speakers, &mixer) || bk_audio_decode_file(S("ping.wav"), &file)) return 1;
  bk_audio_output_info(speakers, &rate, NULL);
  bk_mixer_load(mixer, file, &ping);                        /* once, at the start */

  BkPlayOptions options;
  bk_mixer_play(mixer, ping, NULL, &voice);                 /* as it is */
  bk_play_options_default(&options);
  options.volume = 0.5f;
  options.pan = -1;
  bk_mixer_play(mixer, ping, &options, &other);             /* half as loud, from the left speaker only */
  bk_play_options_default(&options);
  options.pitch = 2;
  bk_mixer_play(mixer, ping, &options, &other);             /* an octave higher (and twice as fast) */
  bk_play_options_default(&options);
  options.delay_frames = rate / 4;
  bk_mixer_play(mixer, ping, &options, &other);             /* a quarter of a second from now */
  assert(bk_mixer_is_playing(mixer, voice) == 1);
  bk_mixer_set_pan(mixer, voice, 1);                        /* changed while it plays: now on the right */
  bk_audio_buffer_free(file);
  bk_audio_buffer_free(tone);
  bk_mixer_free(mixer);
  bk_audio_output_free(speakers);
  return 0;
}
```

`volume` is linear (1 is as recorded, 0.5 half as loud), `pan` goes from -1 (left) to 1 (right), and `pitch` is a
speed (2 is an octave up, 0.5 an octave down). A sound plays once; `loops` 3 plays it three times and `loops` 0 until
it is stopped. `bk_mixer_stop(mixer, voice, fade)`, `bk_mixer_pause` and `bk_mixer_resume` do what they say. Times
(`delay_frames`, `start_frame`, `fade_in_frames`, and the fade when stopping) are counted in **frames**: seconds times
the output's rate.

You can also make sounds in code: `bk_audio_tone` (sine, square, triangle, saw and pulse waves), `bk_audio_sweep` (a
tone that slides from one pitch to another), `bk_audio_noise` (white, pink or brown) and `bk_audio_buffer_envelope` to
shape them. The [audio guide](audio.md) has everything a `BkAudioBuffer` can do.

### Music: streaming a long file

A song decoded whole would take tens of megabytes. A `BkAudioStream` reads a file a piece at a time instead, while it
plays; `bk_mixer_play_stream` plays it as a voice like any other:

```c
#define BK_AUDIO 1
#include <assert.h>
#include <string.h>
#include <time.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkAudioBuffer *tone = NULL;
  BkAudioOutput *speakers = NULL;
  BkAudioStream *song = NULL;
  BkMixer *mixer = NULL;
  uint64_t music = 0;
  uint32_t rate = 0;
  if (bk_audio_tone(BK_WAVE_SINE, 0.5f, 220, 2, 48000, 0.3f, &tone)) return 1;
  if (bk_audio_save_wav(tone, S("music.wav"), BK_WAV_PCM16)) return 1;     /* stands in for your song */
  bk_audio_buffer_free(tone);
  if (bk_audio_output_start_silent(48000, 2, &speakers) || bk_audio_output_mixer(speakers, &mixer)) return 1;
  bk_audio_output_info(speakers, &rate, NULL);

  BkPlayOptions options;
  bk_play_options_default(&options);
  options.volume = 0.6f;
  options.loops = 0;                                        /* loop until stopped */
  if (bk_audio_stream_open(S("music.wav"), &song)) return 1;
  if (bk_mixer_play_stream(mixer, song, &options, NULL, &music)) return 1;
  bk_mixer_pause(mixer, music);                             /* the menu opens... */
  bk_mixer_resume(mixer, music);                            /* ...and closes */
  bk_mixer_stop(mixer, music, rate / 2);                    /* fade out over half a second */
  struct timespec second = {1, 0};
  nanosleep(&second, NULL);
  assert(bk_mixer_is_playing(mixer, music) == 0);
  BkMixerEvent events[8];
  size_t n = 0;
  bk_mixer_take_events(mixer, events, 8, &n);               /* what happened to voices since you last asked */
  assert(n == 1 && events[0].kind == BK_MIXER_EVENT_FINISHED && events[0].voice == music);
  bk_audio_stream_free(song);
  bk_mixer_free(mixer);
  bk_audio_output_free(speakers);
  return 0;
}
```

A stream plays **once**: to start the music again, open the file again (`fade_in_frames` makes it come in gently). A
small thread of the library's keeps the stream read ahead, so there is nothing to call while it plays;
`bk_audio_stream_status` says how the reading goes (`underruns` counts any moment the reading fell behind). Short sounds
(shots, steps, coins) are better loaded whole: they start at once and cost nothing to read.

### Buses: music, effects and voices

A **bus** is a group of voices with its own volume, like the sliders of a settings menu. Every voice plays into a bus,
and every bus into the master (`BK_BUS_MASTER`, the default). The master has a limiter, which keeps many loud voices
from clipping:

```c
#define BK_AUDIO 1
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkAudioOutput *speakers = NULL;
  BkMixer *mixer = NULL;
  BkAudioBuffer *tone = NULL;
  uint32_t music = 0, sfx = 0, found = 0;
  uint64_t ping = 0, voice = 0;
  if (bk_audio_output_start_silent(48000, 2, &speakers) || bk_audio_output_mixer(speakers, &mixer)) return 1;
  if (bk_audio_tone(BK_WAVE_SINE, 0.5f, 660, 0.3, 48000, 0.5f, &tone) || bk_mixer_load(mixer, tone, &ping)) return 1;
  bk_mixer_add_bus(mixer, S("music"), BK_BUS_MASTER, &music);
  bk_mixer_add_bus(mixer, S("sfx"), BK_BUS_MASTER, &sfx);

  BkPlayOptions options;
  bk_play_options_default(&options);
  options.bus = sfx;
  bk_mixer_play(mixer, ping, &options, &voice);             /* a sound effect */
  bk_mixer_set_bus_volume(mixer, music, 0.5f);              /* the player turned the music down */
  bk_mixer_set_bus_muted(mixer, sfx, 1);                    /* ...and the effects off */
  bk_mixer_set_master_volume(mixer, 0.8f);
  bk_mixer_set_limiter(mixer, 1, 0.95f, 0.1);               /* the ceiling, and the seconds to come back up */
  int32_t muted = 0;
  bk_mixer_bus_info(mixer, sfx, NULL, 0, NULL, NULL, NULL, &muted);
  bk_mixer_bus_by_name(mixer, S("music"), &found);
  assert(muted == 1 && found == music);
  bk_audio_buffer_free(tone);
  bk_mixer_free(mixer);
  bk_audio_output_free(speakers);
  return 0;
}
```

### Effects

Effects change the sound of one voice or of a whole bus: `BK_EFFECT_FILTER` (low-pass, high-pass and more), `_DELAY` (an
echo), `_REVERB` (a room), `_COMPRESSOR`, `_DISTORTION` and `_CHORUS` (`bk_effect_flanger` too). All of them are a
`BkEffect`, filled with a kind's defaults by `bk_effect_default`. A low-pass filter on the music bus is the classic
"under water" or "behind a door" sound; reverb on the effects bus makes a cave:

```c
#define BK_AUDIO 1
#include <assert.h>
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkAudioOutput *speakers = NULL;
  BkMixer *mixer = NULL;
  BkAudioBuffer *tone = NULL;
  uint32_t music = 0;
  uint64_t ping = 0, voice = 0, muffle = 0, cave = 0;
  if (bk_audio_output_start_silent(48000, 2, &speakers) || bk_audio_output_mixer(speakers, &mixer)) return 1;
  if (bk_audio_tone(BK_WAVE_SINE, 0.5f, 660, 0.3, 48000, 0.5f, &tone) || bk_mixer_load(mixer, tone, &ping)) return 1;
  bk_mixer_add_bus(mixer, S("music"), BK_BUS_MASTER, &music);

  BkEffect filter, reverb;
  bk_effect_default(BK_EFFECT_FILTER, &filter);
  filter.filter_kind = BK_FILTER_LOW_PASS;
  filter.freq_hz = 600;
  if (bk_mixer_add_effect(mixer, BK_TARGET_BUS, music, SIZE_MAX, &filter, &muffle)) return 1;          /* the last */
  bk_mixer_set_effect_bypassed(mixer, muffle, 1);           /* added once, switched off until it is needed */
  bk_mixer_set_effect_bypassed(mixer, muffle, 0);           /* the player dives in */

  bk_mixer_play(mixer, ping, NULL, &voice);
  bk_effect_default(BK_EFFECT_REVERB, &reverb);
  reverb.decay_secs = 2;
  reverb.mix = 0.3f;
  if (bk_mixer_add_effect(mixer, BK_TARGET_VOICE, voice, SIZE_MAX, &reverb, &cave)) return 1;          /* this voice */
  filter.freq_hz = 300;
  bk_mixer_set_effect(mixer, muffle, &filter);              /* settings can be changed as it plays */
  BkEffect now = {0};
  bk_mixer_get_effect(mixer, muffle, &now, NULL, 0);
  assert(now.freq_hz == 300);
  bk_audio_buffer_free(tone);
  bk_mixer_free(mixer);
  bk_audio_output_free(speakers);
  return 0;
}
```

Switching an effect, or changing a volume, glides over a few milliseconds, so it never clicks.

### Hearing it without a sound card: rendering

A plain mixer (`bk_mixer_new`) is not connected to anything: `bk_mixer_render` gives you what it would have played, as a
`BkAudioBuffer` you can measure or save. That is how sound is tested, and a quick way to make sound files:

```c
#define BK_AUDIO 1
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkMixer *mixer = NULL;
  BkAudioBuffer *thump = NULL, *out = NULL;
  uint64_t kick = 0, voice = 0;
  size_t frames = 0;
  float peak = 0;
  if (bk_mixer_new(48000, 2, &mixer)) return 1;             /* sample rate and channels */
  if (bk_audio_sweep(BK_WAVE_SINE, 0.5f, 140, 45, 0.3, 48000, 0.9f, BK_SWEEP_EXPONENTIAL, &thump)) return 1;
  bk_audio_buffer_envelope(thump, 0.001, 0.25, 0, 0.05);
  bk_mixer_load(mixer, thump, &kick);
  for (size_t beat = 0; beat < 4; beat++) {
    BkPlayOptions options;
    bk_play_options_default(&options);
    options.delay_frames = beat * 24000;                    /* one every half second */
    bk_mixer_play(mixer, kick, &options, &voice);
  }
  if (bk_mixer_render(mixer, 48000 * 2, &out)) return 1;    /* two seconds of sound */
  if (bk_audio_save_wav(out, S("beat.wav"), BK_WAV_PCM16)) return 1;
  bk_audio_buffer_info(out, NULL, NULL, &frames);
  bk_audio_buffer_level(out, &peak, NULL);
  assert(frames == 96000 && peak > 0.5f && peak <= 1);
  bk_audio_buffer_free(out);
  bk_audio_buffer_free(thump);
  bk_mixer_free(mixer);
  return 0;
}
```

### The soundboard

A `BkSoundboard` is a set of **pads** on a mixer, each with a sound and settings, for drum kits, jingles and voice lines
that should be played by name or by key. A pad's `mode` is `BK_PAD_ONE_SHOT` (plays through), `BK_PAD_LOOP` (until
pressed again) or `BK_PAD_HOLD` (while its key is down); pads in the same `choke_group` cut each other off (an open
hi-hat silenced by a closed one):

```c
#define BK_AUDIO 1
#include <assert.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  BkMixer *mixer = NULL;
  BkSoundboard *board = NULL;
  BkAudioBuffer *thump = NULL, *hum = NULL, *out = NULL;
  uint32_t bus = 0;
  size_t kick = 0, drone = 0, pressed[4] = {0}, count = 0;
  if (bk_mixer_new(48000, 2, &mixer) || bk_mixer_add_bus(mixer, S("pads"), BK_BUS_MASTER, &bus)) return 1;
  if (bk_audio_tone(BK_WAVE_SINE, 0.5f, 60, 0.2, 48000, 0.8f, &thump)) return 1;
  if (bk_audio_tone(BK_WAVE_SINE, 0.5f, 147, 2, 48000, 0.5f, &hum)) return 1;
  if (bk_sound_board_new(mixer, S("drums"), &board)) return 1;
  BkPad pad;
  bk_pad_default(S("kick"), &pad);
  pad.has_key = 1;
  pad.key = BK_K_1;
  memcpy(pad.bus, "pads", 5);                               /* the text fields are zero-terminated */
  if (bk_sound_board_add_pad(board, &pad, thump, &kick)) return 1;
  bk_pad_default(S("drone"), &pad);
  pad.has_key = 1;
  pad.key = BK_K_2;
  pad.mode = BK_PAD_HOLD;
  pad.fade_out_ms = 200;
  if (bk_sound_board_add_pad(board, &pad, hum, &drone)) return 1;

  uint64_t voice = 0;
  bk_sound_board_press_key(board, BK_K_1, pressed, 4, &count);             /* from a key event: every pad on it */
  assert(count == 1 && pressed[0] == kick);
  bk_sound_board_press(board, drone, &voice);               /* or by number */
  assert(bk_sound_board_is_active(board, drone) == 1);
  bk_sound_board_release(board, drone);                     /* a hold pad fades out when let go */
  if (bk_mixer_render(mixer, 48000, &out)) return 1;
  assert(bk_sound_board_is_active(board, drone) == 0);

  bk_sound_board_get_pad(board, kick, &pad);                /* a pad's settings... */
  pad.volume = 0.7f;
  bk_sound_board_set_pad(board, kick, &pad);                /* ...and changing one of them */
  if (bk_sound_board_save(board, S("drums.json"))) return 1;               /* the layout, with the pads' files */
  bk_audio_buffer_free(out);
  bk_audio_buffer_free(hum);
  bk_audio_buffer_free(thump);
  bk_sound_board_free(board);
  bk_mixer_free(mixer);
  return 0;
}
```

A pad given a sound in code (as here) is saved without one; give pads a `file` to make a layout that
`bk_sound_board_load` brings back whole, sounds and all. The [audio guide](audio.md#the-soundboard) has the details.

### In a game

Put it together like this: open the output and load everything before the loop, play sounds from the step that
decides they happen, and change voices (a pan that follows the player, a music volume from the settings) as the game
goes on. The audio thread never waits for your program: if it needs the next block of sound while a call of yours
holds the mixer, that block is silent. So keep calls to the output's mixer short (play, stop, set a volume);
`bk_mixer_load` does its slow part before taking the mixer.

```c window sound
#define BK_AUDIO 1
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
  BkAudioOutput *speakers = NULL;
  BkMixer *mixer = NULL;
  BkAudioBuffer *jump_sound = NULL;
  BkAudioStream *song = NULL;
  uint32_t sfx = 0, music_bus = 0;
  uint64_t jump = 0, voice = 0, music = 0;
  if (bk_display_open(640, 360, "sound", &window)) {
    fprintf(stderr, "could not open a window\n");
    return 1;
  }
  bk_display_surface(window, &screen);
  if (bk_audio_output_start_default(&speakers) && bk_audio_output_start_silent(48000, 2, &speakers)) return 1;
  bk_audio_output_mixer(speakers, &mixer);
  bk_mixer_add_bus(mixer, S("sfx"), BK_BUS_MASTER, &sfx);
  bk_mixer_add_bus(mixer, S("music"), BK_BUS_MASTER, &music_bus);
  if (bk_audio_decode_file(S("jump.wav"), &jump_sound) || bk_mixer_load(mixer, jump_sound, &jump)) return 1;
  bk_audio_buffer_free(jump_sound);                         /* the mixer has its own copy */
  BkPlayOptions options;
  bk_play_options_default(&options);
  options.volume = 0.6f;
  options.loops = 0;
  options.bus = music_bus;
  if (bk_audio_stream_open(S("song.ogg"), &song) || bk_mixer_play_stream(mixer, song, &options, NULL, &music)) return 1;

  int x = 320, running = 1;
  while (running) {
    BkInputEvent e;
    while (bk_display_poll(window, &e) == 1) {
      if (e.kind == BK_EV_QUIT) running = 0;
      if (e.kind != BK_EV_KEYDOWN) continue;
      if (e.a == BK_K_LEFT && x > 0) x -= 40;
      if (e.a == BK_K_RIGHT && x < 640) x += 40;
      if (e.a == BK_K_SPACE) {
        bk_play_options_default(&options);
        options.pan = (float)x / 320 - 1;                   /* from where the player is */
        options.bus = sfx;
        bk_mixer_play(mixer, jump, &options, &voice);
      }
    }
    bk_surface_fill(screen, 0x10121cff);
    bk_draw_circle(screen, x, 180, 20, 0xf0aa3cff);
    bk_display_flip(window);
    wait_ms(16);
  }
  bk_audio_stream_free(song);
  bk_mixer_free(mixer);
  bk_audio_output_free(speakers);
  bk_display_close(window);
  return 0;
}
```

`demos/audio/audio_demo.c` is a complete example: a ball whose jumps, coins and bumps come from the side of the room
they happen on, a hum that follows it, music that fades out, pauses and goes under water, an echo, volume keys and drum
pads. `demos/audio/sound_demo.c` plays an arpeggio and a short beat from a soundboard.

### Pitfalls

- `loops` 1 (the default) plays a sound **once**; `loops` 0 plays it until it is stopped.
- Start from `bk_play_options_default`: options of zeros are silent (`volume` 0) and loop for ever.
- Times are in **frames**, not seconds: multiply by the output's rate, which is the sound card's own (often 48000,
  sometimes 44100), not by a number you assume.
- Load sounds once, not every time they play: loading converts the whole sound to the mixer's rate.
- A stream plays once: open the file again to play it again.
- No sound at all? The output was freed, the program ended before the sound did, the bus is muted, or it is a silent
  output.
- `bk_audio_tone` and its like are not declared? Define `BK_AUDIO` before including the header.
- A pad's `pitch_semitones` is in semitones; a voice's `pitch` is a speed (2 is an octave up).
- AAC, ALAC, Opus and WMA files are not read; convert them to Ogg Vorbis, FLAC, MP3 or WAV. Sound is written as WAV.

## 22. Images and photos

`BkSurface` is for drawing a game. For photos and image files of every kind there are the `bk_img_*` calls: rasters
in any pixel format (8 or 16 bits or floats, grey, RGB, RGBA, a palette or CMYK), their metadata, every format
brightkiln reads and writes (PNG and APNG, JPEG, WebP, TIFF, GIF, BMP, QOI, PNM), filters, resizing, colour
adjustments and batch runs over whole folders. The [imaging guide](imaging.md) is the full guide.

### Open, change, save

`bk_img_open` reads any image file, turned upright as its camera said. Every operation is a **step** written as JSON
text, which `bk_img_apply` runs on a raster, giving a new one. The options for saving are text too, under the format's
name:

```c
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

/* Replaces an image by what a step makes of it. */
static int step(BkImgImage *image, const char *text) {
  BkImgImage out = {0};
  if (bk_img_apply(image->raster, image->meta, S(text), NULL, NULL, &out)) return 1;
  bk_img_raster_free(image->raster);
  bk_img_meta_free(image->meta);
  *image = out;
  return 0;
}

int main(void) {
  /* Make a "photo" to work on: sky blue with a bright square. */
  const BkImgPixelFormat rgb = {BK_IMG_MODE_RGB, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
  static uint8_t square[100 * 100 * 3];
  for (size_t i = 0; i < sizeof square; i += 3) memcpy(square + i, (uint8_t[3]){250, 240, 200}, 3);
  BkImgRaster *photo = NULL;
  if (bk_img_raster_new(400, 300, &rgb, &photo)) return 1;
  bk_img_raster_fill(photo, (float[4]){0.25f, 0.45f, 0.7f, 1});
  bk_img_raster_write(photo, &(BkImgRect){150, 100, 100, 100}, &rgb, square, sizeof square, 300);      /* bytes a row */
  if (bk_img_save(S("photo.jpg"), photo, NULL, S("{\"jpeg\": {\"quality\": 92}}"), NULL)) return 1;
  bk_img_raster_free(photo);

  BkImgDecoded pic = {0};
  uint32_t w = 0, h = 0;
  if (bk_img_open(S("photo.jpg"), NULL, 0, NULL, &pic)) return 1;
  bk_img_raster_info(pic.raster, &w, &h, NULL);
  assert(pic.format == BK_IMG_FORMAT_JPEG && w == 400 && h == 300);
  BkImgImage thumb = {pic.raster, pic.meta};
  if (step(&thumb, "{\"resize\": {\"long_edge\": 160}}") || step(&thumb, "{\"sharpen\": {}}")) return 1;
  if (step(&thumb, "{\"brightness_contrast\": {\"contrast\": 1.1}}")) return 1;
  if (bk_img_save(S("thumb.png"), thumb.raster, thumb.meta, NULL, 0, NULL)) return 1;  /* the format from the name */
  const char *webp = "{\"webp\": {\"lossy\": {\"quality\": 80}}}";
  if (bk_img_save(S("thumb.webp"), thumb.raster, thumb.meta, S(webp), NULL)) return 1;
  bk_img_raster_info(thumb.raster, &w, &h, NULL);
  assert(w == 160 && h == 120);

  if (step(&thumb, "{\"resize\": {\"long_edge\": -1}}") == 0) return 1;    /* a wrong setting says where it is */
  uint8_t why[256];
  size_t n = bk_last_error_message(why, sizeof why);
  printf("%.*s\n", (int)(n < sizeof why ? n : sizeof why), (const char *)why);
  bk_img_raster_free(thumb.raster);
  bk_img_meta_free(thumb.meta);
  return 0;
}
```

The last call prints `line 1, column 26: resize.long_edge: expected a whole number ...`. A step's text is exactly what a
pipeline file holds, so what you try here can go into one unchanged.

### The same steps for many files

A `BkImgPipeline` keeps steps in order, and a `BkImgBatch` runs one over many files, on all cores, writing the results
under names you choose. Nothing half-written is ever left behind, and the report says what happened to each file:

```c
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

static int32_t on_item(void *user, const BkImgItem *item) {
  (void)user;
  const char *status = item->status == BK_IMG_ITEM_DONE ? "done" : "not done";
  printf("%.*s: %s\n", (int)item->name_len, (const char *)item->name, status);
  return 0;                                                 /* anything else stops the run */
}

int main(void) {
  const BkImgPixelFormat rgb = {BK_IMG_MODE_RGB, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
  mkdir("holiday", 0755);
  for (uint32_t i = 0; i < 5; i++) {
    BkImgRaster *r = NULL;
    char path[32];
    snprintf(path, sizeof path, "holiday/day%u.png", i);
    if (bk_img_raster_new(300 + 40 * i, 200, &rgb, &r)) return 1;
    bk_img_raster_fill(r, (float[4]){0.2f * (float)i, 0.6f, 0.9f, 1});
    if (bk_img_save(S(path), r, NULL, NULL, 0, NULL)) return 1;
    bk_img_raster_free(r);
  }

  BkImgPipeline *steps = NULL;
  BkImgBatch *batch = NULL;
  if (bk_img_pipeline_new(&steps)) return 1;
  if (bk_img_pipeline_insert_step(steps, 0, S("{\"resize\": {\"long_edge\": 120}}"), NULL)) return 1;
  if (bk_img_pipeline_insert_step(steps, 1, S("{\"auto_levels\": {}}"), NULL)) return 1;
  if (bk_img_pipeline_save(steps, S("thumbs.json"))) return 1;             /* to use again (from Rust or Python too) */
  if (bk_img_batch_new(steps, &batch)) return 1;
  const char *output = "{\"folder\": {\"path\": \"small\", \"template\": \"{stem}_{width}.{ext}\"}}";
  if (bk_img_batch_set_output(batch, S(output), NULL, 0)) return 1;
  if (bk_img_batch_add_input(batch, S("{\"folder\": {\"path\": \"holiday\"}}"), NULL, 0)) return 1;
  if (bk_img_batch_set_settings(batch, S("{\"existing\": \"replace\"}"))) return 1;     /* a second run writes over */

  BkControl *control = NULL;                                /* a Cancel button calls bk_control_cancel(control) */
  BkImgReport *report = NULL;
  bk_control_new(&control);
  if (bk_img_batch_run(batch, NULL, 0, control, on_item, NULL, &report)) return 1;
  uint8_t line[64];
  size_t len = 0;
  bk_img_report_summary(report, line, sizeof line, &len);
  const char *wanted = "5 items: 5 done";
  assert(len == strlen(wanted) && memcmp(line, wanted, len) == 0);
  FILE *made = fopen("small/day0_120.png", "rb");
  assert(made);
  fclose(made);
  bk_img_report_free(report);
  bk_control_free(control);
  bk_img_batch_free(batch);
  bk_img_pipeline_free(steps);
  return 0;
}
```

A batch never writes over a file unless you say so: `existing` is an error by default, or `"skip"`, `"replace"` or
`"skip_up_to_date"`. `bk_control_cancel` from another thread stops a run: files already written stay, the rest are not
written. (`mkdir` with a mode is the Unix call; on Windows it is `_mkdir`.)

### Pitfalls

- Operations give **new** rasters; the one you passed is unchanged, and both are yours to free. Copies are cheap: they
  share their pixels until one is changed.
- An image is two handles, the raster and its metadata: free both (null is fine).
- `bk_img_raster_write` and `bk_img_raster_read` take the bytes in one row (the stride), not in one pixel.
- `quality` and other options belong to the format: `{"png": {"quality": 90}}` is an error (PNG has no `quality`).
- A `BkSurface` and a `BkImgRaster` are different things: `bk_img_raster_from_surface` and `bk_img_raster_to_surface`
  move pictures between the game side and imaging.

## 23. An image editor

brightkiln's image editor is an app in its own window: documents in tabs, a toolbox, menus, panels for the layers
and the history, filter dialogs with previews. Opening it takes a few lines:

```c window
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
  BkEditorOptions options;
  bk_editor_options_defaults(&options);                     /* always start from this call */
  options.settings = "editor-settings";
  options.settings_len = strlen(options.settings);
  if (bk_editor_run(&options, NULL, NULL, 0)) {             /* the window; returns when the app quits */
    fprintf(stderr, "could not open the editor\n");
    return 1;
  }
  return 0;
}
```

The last arguments are the paths of files to open, their lengths and how many there are. `settings` is a folder where
the app keeps its layout, recent files and choices between runs (leave it null to keep nothing).
`demos/editor/image_editor.c` is the demo as a C program: given a file, it opens the window with it. The [editor
guide](editor.md) covers the app in full, and every library call under it.

This chapter paints a small landscape in the app: a sky, a sun, hills and warmer colours. Each step says what to do
with the mouse and keyboard, then gives the same actions as lines of an **app script**, which drives the app with no
window and draws screenshots. The pictures below are those screenshots. Put the steps' lines one after another in a
file and give its text to `bk_editor_run_script`:

```c
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
  const char *script = "brightkiln editor script 1\n"
                       "size 960 600\n"
                       "command file.new\n"
                       "answer 1\n"
                       "screenshot \"first.png\"\n"
                       "quit\n";
  BkEditorOptions options;
  BkEditorReport report = {0};
  bk_editor_options_defaults(&options);
  options.platform = BK_EDITOR_PLATFORM_OTHER;              /* Ctrl shortcuts, on a Mac too */
  options.out = "out";                                      /* screenshots and saved files go into this folder */
  options.out_len = 3;
  if (bk_editor_run_script(script, strlen(script), &options, &report)) {
    uint8_t why[256];
    size_t n = bk_last_error_message(why, sizeof why);
    fprintf(stderr, "%.*s\n", (int)(n < sizeof why ? n : sizeof why), (const char *)why);
    return 1;
  }
  printf("%zu lines, %zu screenshot\n", report.lines, report.screenshots);
  assert(report.lines == 5 && report.screenshots == 1 && report.quit);
  return 0;
}
```

A script's lines name what a user does: `command` runs a menu item by name, `click` and `press`, `move` and
`release` use the mouse on a named widget or a point of the canvas, `set` fills in a field, `answer` closes a
dialog, `wait` lets the canvas and previews finish, and `screenshot` saves the window as a picture.

### A new picture

**File > New** (Ctrl+N; Cmd+N on the Mac) asks for the size: type 480 and 320 and press **Create**. The picture
opens in a tab, fitted to the window, on a white background layer.

```app-script
brightkiln editor script 1
size 1280 800 1
command file.new
set dialog.width "480"
set dialog.height "320"
answer 1
wait
screenshot "01-new.png"
```

![The editor with a new white picture](images/editor/01-new.png)

### The sky

Every part of the picture goes on a **layer** of its own, so each can be changed later without touching the others.
**Layer > New Layer** adds one above the background; **Layer > Rename** names it "Sky". In the **Colours** panel, a
click on the front swatch opens the colour picker for the foreground colour (deep blue, `#1d4e89`) and the back
swatch the background colour (warm orange, `#f6c177`). The **gradient** tool (in the Tools menu) then fills the
layer: drag from the top of the picture to the bottom.

```app-script
command layer.new
command layer.rename
type "Sky"
answer 1
show colors
click colors.foreground
set dialog.picker "#1d4e89"
answer 1
click colors.background
set dialog.picker "#f6c177"
answer 1
command tool.gradient
press left canvas 240 0
move canvas 240 160
release left canvas 240 320
wait
screenshot "02-sky.png"
```

![A gradient from blue to orange on the Sky layer](images/editor/02-sky.png)

`canvas 240 0` is a point of the picture in its own pixels (x across, y down), wherever it shows in the window.

### The sun

A new layer, "Sun", and a pale yellow. The **marquee** tool (M) selects a rectangle; Shift+M switches it to an
ellipse. Drag a circle, fill it with the **paint bucket** (a click inside the selection) and drop the selection
(**Select > None**, Ctrl+D). Then **Filter > Gaussian Blur** softens its edge: the dialog shows a preview on the
canvas while you change the radius, and **OK** keeps it.

```app-script
command layer.new
command layer.rename
type "Sun"
answer 1
click colors.foreground
set dialog.picker "#ffd35c"
answer 1
command tool.marquee
command tool.marquee_shape
press left canvas 300 50
move canvas 340 90
release left canvas 380 130
command tool.fill
click canvas 340 90
command select.none
command filter.gaussian_blur
set dialog.sigma_x.text "3"
set dialog.sigma_y.text "3"
wait
screenshot "03-blur-preview.png"
answer 1
wait
```

![The blur dialog over its preview](images/editor/03-blur-preview.png)

### The hills

The **brush** (B) paints: `]` makes it larger, `[` smaller. On a new layer, "Hills", in a dark green, paint one
wavy stroke along the bottom. **Layer > Group Layers** (Ctrl+G) then puts the hills in a group, which the layers
panel shows as a folder to open and close.

```app-script
command layer.new
command layer.rename
type "Hills"
answer 1
click colors.foreground
set dialog.picker "#2e6b3a"
answer 1
command tool.brush
command brush.larger
command brush.larger
command brush.larger
command brush.larger
press left canvas 0 280
move canvas 120 230
move canvas 240 260
move canvas 360 220
move canvas 480 270
release left canvas 480 270
command layer.group
wait
screenshot "04-hills.png"
```

![The hills painted with the brush](images/editor/04-hills.png)

### Warmer colours

An **adjustment layer** changes the colours of everything below it without changing their pixels: hide it, or open
it again to change its settings, at any time. **Layer > New Adjustment Layer > Hue/Saturation** adds one at the top;
raise the saturation to 1.4 and turn the hue a little (-6), then **OK**. The **History** panel lists every step so
far: a click on a row goes back to it.

```app-script
command layer.adjustment.hsl
set dialog.saturation.text "1.4"
set dialog.hue.text "-6"
answer 1
show history
wait
screenshot "05-adjusted.png"
```

![The finished picture, with the history panel](images/editor/05-adjusted.png)

### Undo, and a look at a colour

**Image > Rotate Canvas > Flip Horizontal** mirrors the whole picture, and **Edit > Undo** (Ctrl+Z) puts it back.
The **Info** panel shows the point under the pointer and the colour there.

```app-script
command image.flip_horizontal
key primary+z
show info
move canvas 340 90
wait
screenshot "06-info.png"
```

![The info panel reading the sun's colour](images/editor/06-info.png)

`primary` is Ctrl (Cmd on the Mac); scripts follow Ctrl, so they run alike everywhere.

### Saving

**File > Save** asks where, the first time: a `.bkimage` file keeps every layer, the group and the adjustment layer,
to edit again later. **File > Export** writes a flattened copy for sharing (a PNG here), and **File > Quit** ends the
app (it would ask about any unsaved picture first).

```app-script
command file.save
answer file "landscape.bkimage"
command file.export
answer file "landscape.png"
quit
```

Put together, these steps are the demo's own script, `demos/editor/image_editor.txt`; `demos/editor/image_editor.c` with
`--script out` runs it (and so do the Rust and Python demos, with the same results).

### File dialogs

The app's open and save dialogs are the library's own, and any program with a `ui` can have them: `BkImgFileDialog` is a
dialog that lists folders with places, details and thumbnails, asks before replacing a file, and gives back the path and
the format chosen. A **Save As...** command needs four things:

- **One dialog, made once** on the `BkUi` and opened by the command, so that it stays in the folder where the user left
  it.
- **Every frame**: each event the UI gives goes to the dialog first (`bk_img_file_dialog_handle`), and
  `bk_img_file_dialog_update` takes in what its worker threads have read since the last frame. `handle` gives a result
  once, when the user is done; the dialog is closed by then.
- **The result**: the path, and the format with the options set in the dialog, which `bk_img_doc_save_as` takes as they
  come (given no format, it goes by the path's extension). An error (a full disk, a folder that is read only) is the app's to show; here as a message.
- **The state**, kept between runs: `bk_img_file_dialog_state` is what to put in the app's settings: the folder, the
  view and the order.

```c
#include <assert.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)
#define SETTINGS "save_dialog.json"

typedef struct {
  BkImgDoc *doc;
  BkUi *ui;
  BkImgFileDialog *dialog;
  uint32_t save_as;
  char saved[1024];
} App;

static void save(App *app) {
  char path[1024], format[4096], message[512];
  size_t n = 0, len = 0;
  uint32_t shown = 0;
  if (bk_img_file_dialog_result_path(app->dialog, 0, (uint8_t *)path, sizeof path - 1, &n) || n >= sizeof path) return;
  if (bk_img_file_dialog_result_format(app->dialog, (uint8_t *)format, sizeof format - 1, &len) ||
      len >= sizeof format)
    return;
  path[n] = format[len] = 0;
  if (bk_img_doc_save_as(app->doc, path, n, format, len, NULL) == BK_OK) {
    strcpy(app->saved, path);
  } else { /* a full disk, a folder that is read only */
    len = bk_last_error_message((uint8_t *)message, sizeof message);
    bk_ui_message_dialog(app->ui, S("Save As"), message, len < sizeof message ? len : sizeof message, &shown);
  }
}

static int app_new(App *app) {
  uint32_t bar = 0, file = 0, item = 0;
  memset(app, 0, sizeof *app);
  if (bk_img_doc_new(64, 48, BK_IMG_DEPTH_U8, &app->doc) || bk_ui_new(1000, 680, &app->ui)) return 1;
  bk_ui_set_platform(app->ui, BK_UI_PLATFORM_OTHER); /* Ctrl, on the Mac too (only so that the keys below fit) */
  bk_ui_add_menu_bar(app->ui, BK_UI_ROOT, &bar);
  bk_ui_set_size(app->ui, bar, (BkUiSize){BK_UI_SIZE_FILL, 1}, (BkUiSize){BK_UI_SIZE_FIT, 0});
  bk_ui_command_add(app->ui, S("file.save_as"), &app->save_as);
  if (bk_ui_shortcut_bind(app->ui, app->save_as, S("primary+shift+s"), 0)) return 1;
  bk_ui_add_menu(app->ui, bar, S("&File"), &file);
  bk_ui_add_menu_item(app->ui, file, S("Save &As..."), app->save_as, &item);
  const char *options = "{\"mode\": \"save\", \"name\": \"Untitled\", \"browser\": {\"folder\": \".\"}}";
  if (bk_img_file_dialog_new(app->ui, S(options), NULL, NULL, &app->dialog)) return 1;
  FILE *f = fopen(SETTINGS, "rb");
  if (f) { /* the folder, the view, the sort: as they were left */
    char state[4096];
    size_t n = fread(state, 1, sizeof state, f);
    fclose(f);
    if (bk_img_file_dialog_set_state(app->dialog, app->ui, state, n))
      printf("the save dialog's folder is gone\n"); /* (the dialog starts at its own) */
  }
  return 0;
}

/* Once a frame, after the window's events went to the UI (bk_ui_handle_event) and before drawing it. Gives 1 if the
 * dialog changed. */
static int app_frame(App *app) {
  BkUiEvent e;
  size_t n = 0;
  bk_ui_layout(app->ui);
  while (bk_ui_poll(app->ui, &e) == 1) {
    if (bk_img_file_dialog_handle(app->dialog, app->ui, &e) == 1) { /* every event, before the app looks at it */
      if (bk_img_file_dialog_result(app->dialog, &n) == BK_IMG_DIALOG_SAVED) save(app);
    } else if (e.kind == BK_UI_EVENT_COMMAND && e.data == app->save_as) {
      bk_img_file_dialog_open(app->dialog, app->ui);
    }
  }
  return bk_img_file_dialog_update(app->dialog, app->ui) == 1; /* what was read and made on other threads */
}

static void app_close(App *app) {
  char state[4096];
  size_t len = 0;
  if (!bk_img_file_dialog_state(app->dialog, app->ui, (uint8_t *)state, sizeof state, &len) && len <= sizeof state) {
    FILE *f = fopen(SETTINGS, "wb");
    if (f) fwrite(state, 1, len, f), fclose(f);
  }
  bk_img_file_dialog_free(app->dialog);
  bk_ui_free(app->ui);
  bk_img_doc_free(app->doc);
}

/* Runs frames until the dialog has nothing left to do; in a window they come by themselves. */
static void settle(App *app) {
  struct timespec t = {0, 5000000};
  for (int quiet = 0; quiet < 3;) {
    int working = app_frame(app) || bk_img_file_dialog_busy(app->dialog, app->ui) == 1;
    quiet = working ? 0 : quiet + 1;
    nanosleep(&t, NULL);
  }
}

int main(void) {
  App app;
  uint8_t head[2] = {0}, folder[1024];
  size_t n = 0;
  mkdir("pictures", 0755);
  if (app_new(&app)) return 1;
  bk_ui_key(app.ui, BK_K_S, 1, BK_MOD_CTRL | BK_MOD_SHIFT); /* the user presses Ctrl+Shift+S... */
  bk_ui_key(app.ui, BK_K_S, 0, 0);
  settle(&app);
  assert(bk_img_file_dialog_is_open(app.dialog, app.ui) == 1);
  bk_ui_key(app.ui, BK_K_A, 1, BK_MOD_CTRL);   /* ...selects the whole name (only its stem was) and types... */
  bk_ui_type_text(app.ui, S("pictures/sun.jpg")); /* ...another: its extension picks the format... */
  bk_ui_key(app.ui, BK_K_RETURN, 1, 0);           /* ...and presses Enter */
  bk_ui_key(app.ui, BK_K_RETURN, 0, 0);
  settle(&app);
  assert(bk_img_file_dialog_is_open(app.dialog, app.ui) == 0 && strstr(app.saved, "sun.jpg"));
  FILE *f = fopen(app.saved, "rb");
  assert(f && fread(head, 1, 2, f) == 2 && head[0] == 0xff && head[1] == 0xd8); /* a JPEG */
  fclose(f);
  bk_img_file_dialog_go(app.dialog, app.ui, S("pictures"));
  settle(&app);
  app_close(&app);

  if (app_new(&app)) return 1; /* the next run: the dialog is where it was left */
  bk_img_file_dialog_folder(app.dialog, folder, sizeof folder, &n);
  assert(n > 8 && memcmp(folder + n - 8, "pictures", 8) == 0);
  app_close(&app);
  return 0;
}
```

In a window, the loop gives the UI the window's events, calls `app_frame` and draws the UI, with `bk_display_run` or by
polling (sections 7 and 16). An open dialog is the same with `"mode": "open"`: its result is a list of paths, one or
several. The [editor guide](editor.md#the-open-and-save-dialogs) has every part, key and option of both, and the browser
as a panel.

## 24. Numbers and charts

Games and tools gather numbers: scores, times, readings, prices. The numerics part (`bk_array_*`, `bk_stats_*`, `bk_chart_*`) works them out, with arrays, statistics and much
more, and draws charts of what it finds. It gives the same bits on every system. The [numerics guide](numerics.md) has all of it.

### A table of lap times

A racing game has kept the times of three players over six laps. An array holds them as a table, a row for each player, and
works on all of it at once. Axis 1 goes along the rows, axis 0 down the columns:

```c
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  const double seconds[3][6] = {{61.2, 60.4, 59.1, 58.7, 57.9, 57.5},   /* Ana */
                                {59.8, 60.1, 59.5, 60.3, 59.7, 60.0},   /* Ben */
                                {60.9, 58.8, 58.9, 57.2, 57.6, 56.1}};  /* Cleo */
  const size_t shape[2] = {3, 6};
  const int64_t players = 0, laps = 1;
  BkArray *times = NULL, *best = NULL, *who = NULL, *last = NULL;
  if (bk_array_new(BK_DTYPE_F64, shape, 2, seconds, &times)) return 1;

  double quickest[3], ends[3];
  int64_t winner[6];
  if (bk_array_reduce(BK_ARRAY_MIN, times, &laps, 0, &best)) return 1;        /* each player's best lap */
  if (bk_array_reduce(BK_ARRAY_ARGMIN, times, &players, 0, &who)) return 1;   /* who was the quickest in each lap */
  const BkSlice column[2] = {{BK_SLICE_ALL, 0, 0, 0}, {BK_SLICE_AT, -1, 0, 0}};
  if (bk_array_slice(times, column, 2, &last)) return 1;                      /* the last lap of each player */
  bk_array_read(best, quickest, sizeof quickest);
  bk_array_read(who, winner, sizeof winner);
  bk_array_read(last, ends, sizeof ends);
  printf("Cleo's best lap: %g s, the last one: %g s\n", quickest[2], ends[2]);

  int32_t saved = bk_npy_save(times, "times.npy", 9);   /* NumPy and many other tools read this file */
  bk_array_free(last);
  bk_array_free(who);
  bk_array_free(best);
  bk_array_free(times);
  return saved == 0 && quickest[2] == 56.1 && ends[2] == 56.1 && winner[0] == 1 && winner[5] == 2 ? 0 : 1;
}
```

There is a `BkSlice` for each axis, and a place below 0 counts from the end, so `{BK_SLICE_AT, -1, 0, 0}` is the last lap of every player.
Taking a part copies no numbers, but a change to the part never shows in the table. Every array that a call gives you is yours to free.

### Is it more than chance?

Ana seems to get quicker. A regression puts the straight line through the laps that is nearest to them, and says how often chance
alone would make a line as steep (`p`). A t test asks the same of two players:

```c
#include <stdio.h>
#include "brightkiln.h"

static BkArray *list(const double *numbers) {
  const size_t six = 6;
  BkArray *a = NULL;
  bk_array_new(BK_DTYPE_F64, &six, 1, numbers, &a);
  return a;
}

int main(void) {
  const double numbers[4][6] = {{1, 2, 3, 4, 5, 6},
                                {61.2, 60.4, 59.1, 58.7, 57.9, 57.5},
                                {59.8, 60.1, 59.5, 60.3, 59.7, 60.0},
                                {60.9, 58.8, 58.9, 57.2, 57.6, 56.1}};
  BkArray *laps = list(numbers[0]), *ana = list(numbers[1]), *ben = list(numbers[2]), *cleo = list(numbers[3]);
  BkArray *apart = NULL;
  BkLinearFit fit;
  BkTest test;
  double low, high;
  if (bk_stats_linear_fit(laps, ana, &fit)) return 1;
  double under = (55 - fit.intercept) / fit.slope;                /* when the line gets to 55 seconds */
  printf("%.2f s a lap (p = %.5f); under 55 s after lap %.1f\n", fit.slope, fit.p, under);

  if (bk_stats_t_test_two(ben, cleo, 0, BK_SIDE_BOTH, &test)) return 1;
  if (bk_array_binary(BK_ARRAY_SUB, ben, cleo, &apart)) return 1;
  if (bk_stats_mean_interval(apart, 0.95, &low, &high)) return 1; /* by how much: it may still be nothing */
  printf("Ben and Cleo: p = %.3f, from %.1f to %.1f s apart\n", test.p, low, high);

  BkArray *all[] = {laps, ana, ben, cleo, apart};
  for (int i = 0; i < 5; i++) bk_array_free(all[i]);
  return fit.p < 0.001 && 8 < under && under < 10 && 0.05 < test.p && test.p < 0.1 && low < 0 && 0 < high ? 0 : 1;
}
```

A small p speaks against chance, and 0.05 is where many people draw the line. A larger one does not show that two things are the same:
here Cleo's mean is lower, and the test says to drive more laps.

### A chart

A chart takes one `BkChartSeries` after another. `bk_chart_save` writes an SVG file, which stays sharp at any size, or with a name in `.png` a
picture:

```c
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

static BkChartSeries line(const double *x, const double *y, size_t n, const char *label) {
  BkChartSeries s;
  bk_chart_series_defaults(&s);                         /* always first: it sets all that you leave out */
  s.kind = BK_CHART_LINE;
  s.x = x, s.y = y, s.n = n;
  s.label = label, s.label_len = strlen(label);
  return s;
}

int main(void) {
  const double laps[] = {1, 2, 3, 4, 5, 6}, ends[] = {1, 6}, trend[] = {61.0, 57.3};
  const double ana[] = {61.2, 60.4, 59.1, 58.7, 57.9, 57.5}, cleo[] = {60.9, 58.8, 58.9, 57.2, 57.6, 56.1};
  const double exact[] = {0.3, 0.3, 0.3, 0.3, 0.3, 0.3};  /* how exact the times are */
  BkChart *chart = NULL;
  if (bk_chart_new(&chart)) return 1;
  bk_chart_set_title(chart, S("Lap times"));
  bk_chart_set_label(chart, BK_CHART_AXIS_X, S("lap"));
  bk_chart_set_label(chart, BK_CHART_AXIS_Y, S("seconds"));

  BkChartSeries s = line(laps, ana, 6, "Ana");
  s.marker = BK_CHART_MARKER_CIRCLE;
  int32_t code = bk_chart_add(chart, &s);                 /* the numbers are copied */
  s = line(laps, cleo, 6, "Cleo");
  s.marker = BK_CHART_MARKER_SQUARE;
  s.y_error = exact;
  if (!code) code = bk_chart_add(chart, &s);
  s = line(ends, trend, 2, "Ana's trend");
  s.dashed = 1;
  if (!code) code = bk_chart_add(chart, &s);

  if (!code) code = bk_chart_save(chart, S("laps.svg"));
  if (!code) code = bk_chart_save(chart, S("laps.png"));
  bk_chart_free(chart);
  return code ? 1 : 0;
}
```

The axes choose their own range and steps, and the legend comes by itself with two named lines. There are bars, histograms
and heat maps too; `bk_chart_set_theme(chart, BK_CHART_THEME_DARK)` suits a dark screen.

### A chart in the game

In a [user interface](#16-user-interface) a chart is a widget, which can tell what is under the pointer. Here it is drawn to a
surface; in a window it works the same:

```c
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  const double laps[] = {1, 2, 3, 4, 5, 6}, ana[] = {61.2, 60.4, 59.1, 58.7, 57.9, 57.5};
  BkChart *chart = NULL;
  BkChartSeries s;
  if (bk_chart_new(&chart) || bk_chart_series_defaults(&s)) return 1;
  bk_chart_set_title(chart, "Ana", 3);
  bk_chart_set_theme(chart, BK_CHART_THEME_DARK);
  s.x = laps, s.y = ana, s.n = 6;
  s.marker = BK_CHART_MARKER_CIRCLE;
  if (bk_chart_add(chart, &s)) return 1;

  BkUi *menu = NULL;
  BkSurface *screen = NULL;
  uint32_t box = 0;
  if (bk_ui_new(640, 400, &menu) || bk_ui_add_chart(menu, BK_UI_ROOT, chart, &box)) return 1;
  bk_ui_set_size(menu, box, (BkUiSize){BK_UI_SIZE_FILL, 1}, (BkUiSize){BK_UI_SIZE_FILL, 1});
  if (bk_surface_new(640, 400, &screen)) return 1;
  bk_ui_draw(menu, screen);

  double lap = 0, seconds = 0, x, y;
  int over = bk_ui_chart_at(menu, box, 320, 200, &lap, &seconds); /* the numbers at a pixel, as for the mouse */
  int outside = bk_ui_chart_at(menu, box, 0, 0, &x, &y);          /* 0: not over the data */
  printf("lap %.1f, %.1f s\n", lap, seconds);

  bk_chart_set_title(chart, "Ana, today", 10);
  int32_t code = bk_ui_set_chart(menu, box, chart);               /* the widget shows the new one from here on */
  bk_surface_free(screen);
  bk_ui_free(menu);
  bk_chart_free(chart);
  return !code && over == 1 && outside == 0 && 1 < lap && lap < 6 && 57 < seconds && seconds < 62 ? 0 : 1;
}
```

### Pitfalls

- Whole numbers and floats differ: an array of `BK_DTYPE_I64` holds no fractions (`bk_array_cast` changes the type), and a sum that does not fit is `BK_ERR_LIMIT`, never a wrong number.
- Arrays are matched from the last axis. To take one number for each player from a table of theirs, turn it into a column first with `bk_array_reshape`.
- A chart that a widget shows is a copy. After a change to yours, show it again.
- `bk_array_read` wants the size of your memory in bytes, and counts and places are `int64_t`, not `double`.

`demos/num/firing_lab.c` puts it all together: twelve hours of a kiln's
thermometers, from the readings to what was wrong with one of them, when the kiln may be opened, and five charts.

## 25. Curves, motion and shapes

The last chapter described numbers. This one finds what is behind them: the curve that a player's times follow, where a ball lands, the steps in a shaky
signal, and the shape of an island. The [numerics guide](numerics.md) has the formulas and the rest.

### A curve through measured values

A new player gets quicker, a lot at first and then less: the times come down to a best one, $b + g\, e^{-k\, \text{lap}}$. `bk_fit` finds the three numbers
for which the curve comes nearest to what was driven. One lap went into a wall, and is not to count:

```c
#include <math.h>
#include <stdio.h>
#include "brightkiln.h"

static double model(double lap, const double *p, size_t n, double *slope, void *user) {
  (void)n, (void)slope, (void)user;
  return p[0] + p[1] * bk_num_exp(-p[2] * lap);
}

static double not_ready(double lap, void *p) {
  return model(lap, p, 3, NULL, NULL) - ((double *)p)[0] - 0.1;
}

int main(void) {
  const double times[12] = {70.1, 66.4, 64.0, 61.9, 60.6, 75.0, 59.1, 58.2, 58.1, 57.6, 57.3, 57.4}, low[3] = {0, 0, 0};
  double laps[12], p[3] = {55, 20, 0.5}, errors[3] = {0}, weights[12] = {1};
  for (int i = 0; i < 12; i++) laps[i] = i + 1;

  const BkFitting how = {.low = low, .outliers = BK_OUTLIERS_IGNORE};    /* all that is left out is the usual way */
  BkFit fit;
  BkFound ready;
  if (bk_fit(model, NULL, 0, laps, times, 12, p, 3, &how, &fit) < 0) return 1;
  bk_array_read(fit.errors, errors, sizeof errors);
  bk_array_read(fit.weights, weights, sizeof weights);
  bk_fit_free(&fit);
  printf("the best time there is for this player: %.1f s, give or take %.1f\n", p[0], errors[0]);
  if (bk_root(not_ready, p, 1, 100, &ready) < 0) return 1;
  printf("after %.0f laps, practice gains less than a tenth\n", ready.x);
  return fabs(p[0] - 56.8) < 0.3 && errors[0] < 0.3 && weights[5] == 0 && 12 < ready.x && ready.x < 18 ? 0 : 1;
}
```

`p` begins as a rough guess: about the best time, how much slower the first laps are, and how quickly that goes. `low` keeps the search to numbers that make sense.
The parameters of `bk_fit` after the model are for a pointer of yours, and for models that write down their own slopes.

### Where does it land?

A catapult throws a stone, and the air slows it down. There is no formula for where it lands, but it is known how everything changes at each moment: the place by the
speed, and the speed by weight and drag. `bk_ode_solve` follows that, and an event says when the stone is on the ground:

```c
#include <math.h>
#include <stdio.h>
#include "brightkiln.h"

static void fly(double t, const double *s, size_t n, double *change, void *user) {   /* s: x, y and the speeds along them */
  (void)t, (void)n, (void)user;
  double drag = 0.01 * bk_num_hypot(s[2], s[3]);
  change[0] = s[2];
  change[1] = s[3];
  change[2] = -drag * s[2];
  change[3] = -9.81 - drag * s[3];
}

static double height(double t, const double *s, size_t n, void *user) {
  (void)t, (void)n, (void)user;
  return s[1];
}

/* How far a stone flies at 45 degrees. Writes 30 places on its way, to draw, if they are wanted. */
static double throw(double speed, double path[30][4]) {
  const BkEvent ground = {height, NULL, BK_EVENT_FALLING, 1};        /* 1: it ends there */
  const BkSolving how = {.events = &ground, .n_events = 1};
  const double start[4] = {0, 0, speed * bk_num_cos_pi(0.25), speed * bk_num_sin_pi(0.25)};
  BkSolution *stone = NULL;
  BkSolutionInfo info;
  double end[4] = {NAN};
  if (bk_ode_solve(fly, NULL, 0, 60, start, 4, &how, &stone) < 0) return NAN;
  bk_solution_info(stone, &info);
  bk_solution_at(stone, info.end, end);
  for (int i = 0; path && i < 30; i++) bk_solution_at(stone, info.end * i / 29, path[i]);
  bk_solution_free(stone);
  return end[0];
}

static double too_far(double speed, void *user) {
  return throw(speed, NULL) - *(double *)user;
}

int main(void) {
  double path[30][4], castle = 80, far = throw(30, path);            /* without the air it would be 92 */
  BkFound speed;                                                     /* how fast must it be for a castle 80 away? */
  if (bk_root(too_far, &castle, 10, 100, &speed) < 0) return 1;
  printf("at 30 it flies %.1f; for %.0f it takes %.1f\n", far, castle, speed.x);
  return 55 < far && far < 60 && path[15][1] > 10 && fabs(throw(speed.x, NULL) - castle) < 1e-6 ? 0 : 1;
}
```

The same bits come out on every system, so a stone that hits for one player of an online game hits for all. Your own functions are part of that: compile them with
`-ffp-contract=off`, or some compilers round a product and a sum as one.

### Steps in a shaky signal

A phone counts steps by how hard it is shaken. The signal has noise, and each step is a wave in it. A filter takes out what is quicker than any
step, and `bk_signal_peaks` finds the waves:

```c
#include <math.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  const size_t n = 1000;                                             /* 20 seconds, 50 numbers a second */
  const BkDistribution normal = {BK_DIST_NORMAL, 0, 0.6};
  double x[1000];
  BkGenerator *rng = NULL;
  BkArray *noise = NULL, *shaken = NULL, *clean = NULL, *steps = NULL, *shakes = NULL;
  BkFilter *slow = NULL;
  BkArrayInfo many = {0}, few = {0};
  int32_t ok = bk_random_new(3, &rng);
  if (ok >= 0) ok = bk_random_array(rng, &n, 1, &normal, &noise);
  if (ok >= 0) ok = bk_array_read(noise, x, sizeof x);
  for (size_t i = 0; i < n && ok >= 0; i++) x[i] += bk_num_sin_pi(2 * 1.8 * (double)i / 50);   /* 1.8 steps a second */
  if (ok >= 0) ok = bk_array_new(BK_DTYPE_F64, &n, 1, x, &shaken);

  if (ok >= 0) ok = bk_filter_new(BK_DESIGN_BUTTERWORTH, 4, 0, BK_BAND_LOW, 4, 0, 50, &slow);
  if (ok >= 0) ok = bk_filter_apply(slow, shaken, 1, &clean);                     /* 1: both ways */
  if (ok >= 0) ok = bk_signal_peaks(clean, 0.3, NAN, NAN, 12, &steps, NULL);      /* no two steps within a quarter of a second */
  if (ok >= 0) ok = bk_signal_peaks(shaken, NAN, NAN, NAN, 0, &shakes, NULL);     /* without the filter, every shake counts */
  if (ok >= 0) ok = bk_array_info(steps, &few);
  if (ok >= 0) ok = bk_array_info(shakes, &many);
  printf("%zu steps, of %zu shakes\n", few.len, many.len);

  BkArray *all[] = {noise, shaken, clean, steps, shakes};
  for (int i = 0; i < 5; i++) bk_array_free(all[i]);
  bk_filter_free(slow);
  bk_random_free(rng);
  return ok >= 0 && few.len == 36 && many.len > 200 ? 0 : 1;
}
```

`bk_filter_apply` is for a signal that is there as a whole. Live, a `BkRunningFilter` takes one number after another.

### An island

Shapes are lists of corners, and can be joined, cut, and grown. Here is an island with a bay and a lake, a beach around it, and the question of who stands where. A shape is
two arrays: the corners of all its outlines, and how many corners each outline has.

```c
#include <stdio.h>
#include "brightkiln.h"

static BkArray *numbers(const double *v, size_t rows, size_t cols) {
  const size_t shape[2] = {rows, cols};
  BkArray *a = NULL;
  bk_array_new(BK_DTYPE_F64, shape, 2, v, &a);
  return a;
}

static BkArray *counts(const int64_t *v, size_t n) {
  BkArray *a = NULL;
  bk_array_new(BK_DTYPE_I64, &n, 1, v, &a);
  return a;
}

int main(void) {
  const double land[10] = {0, 0, 100, 0, 100, 60, 60, 90, 0, 70}, people[6] = {10, 10, 30, 50, 50, 5}, hero[2] = {70, 40};
  const double water[14] = {40, -10, 60, -10, 50, 30, /* the bay */ 20, 40, 40, 40, 40, 60, 20, 60 /* the lake */};
  const int64_t five = 5, three_four[2] = {3, 4};
  const double low[2] = {0, 0}, high[2] = {100, 90};
  BkArray *a[13] = {numbers(land, 5, 2), counts(&five, 1), numbers(water, 7, 2), counts(three_four, 2), numbers(people, 3, 2), numbers(hero, 1, 2)};
  BkArray **island = &a[6], **beach = &a[8], **where = &a[10], **triangles = &a[11], **trees = &a[12];
  BkGenerator *rng = NULL;
  double size = 0, with_beach = 0;
  int8_t on_land[3] = {0};
  BkArrayInfo drawn = {0}, planted = {0};
  int32_t ok = bk_geometry_combine(a[0], a[1], a[2], a[3], BK_COMBINE_SUBTRACT, &island[0], &island[1]);
  if (ok >= 0) ok = bk_geometry_inside(island[0], island[1], a[4], where);
  if (ok >= 0) ok = bk_array_read(*where, on_land, sizeof on_land);

  if (ok >= 0) ok = bk_geometry_grow(island[0], island[1], 3, BK_CORNERS_ROUND, &beach[0], &beach[1]);
  if (ok >= 0) ok = bk_geometry_area(island[0], island[1], &size);
  if (ok >= 0) ok = bk_geometry_area(beach[0], beach[1], &with_beach);
  if (ok >= 0) ok = bk_geometry_triangulate_outlines(island[0], island[1], triangles);   /* three places in the corners for each */
  if (ok >= 0) ok = bk_array_info(*triangles, &drawn);

  /* trees that are nowhere nearer than 6 to each other; bk_geometry_inside says which are on land */
  if (ok >= 0) ok = bk_random_new(8, &rng);
  if (ok >= 0) ok = bk_geometry_scatter(rng, low, high, 2, 6, trees);
  if (ok >= 0) ok = bk_array_info(*trees, &planted);
  printf("%.0f of land, %.0f with the beach, %zu triangles, %zu trees\n", size, with_beach, drawn.shape[0], planted.shape[0]);

  bk_random_free(rng);
  for (int i = 0; i < 13; i++) bk_array_free(a[i]);
  return ok >= 0 && on_land[0] == 1 && on_land[1] == -1 && on_land[2] == -1 && with_beach > size && planted.shape[0] > 100 ? 0 : 1;
}
```

Heights that are known at some places make a map: a surface goes through them, and contours show it.

```c
#include <string.h>
#include "brightkiln.h"

#define S(t) (t), strlen(t)

int main(void) {
  const double places[12] = {0, 0, 100, 0, 100, 90, 0, 90, 50, 45, 70, 30}, heights[6] = {0, 2, 1, 0, 30, 18};
  const double levels[5] = {5, 10, 15, 20, 25}, extent[4] = {-0.5, 100.5, -0.5, 90.5};
  const size_t shape[2] = {6, 2};
  static double map[91][101];
  BkArray *p = NULL, *h = NULL, *x = NULL, *y = NULL, *table = NULL;
  BkScattered *hills = NULL;
  BkChart *chart = NULL;
  int32_t ok = bk_array_new(BK_DTYPE_F64, shape, 2, places, &p);
  if (ok >= 0) ok = bk_array_new(BK_DTYPE_F64, shape, 1, heights, &h);
  if (ok >= 0) ok = bk_array_linspace(BK_DTYPE_F64, 0, 100, 101, &x);
  if (ok >= 0) ok = bk_array_linspace(BK_DTYPE_F64, 0, 90, 91, &y);
  if (ok >= 0) ok = bk_scattered_new(p, h, 1, &hills);               /* 1: smooth */
  if (ok >= 0) ok = bk_scattered_grid(hills, x, y, &table);
  if (ok >= 0) ok = bk_array_read(table, map, sizeof map);

  if (ok >= 0) ok = bk_chart_new(&chart);
  if (ok >= 0) ok = bk_chart_set_title(chart, S("The island"));
  if (ok >= 0) ok = bk_chart_set_size(chart, 640, 560);
  for (int lines = 0; lines < 2 && ok >= 0; lines++) {               /* the colours, and then the lines over them */
    BkChartSeries s;
    bk_chart_series_defaults(&s);
    s.kind = lines ? BK_CHART_CONTOURS : BK_CHART_HEAT_MAP;
    s.y = map[0], s.rows = 91, s.cols = 101;
    if (lines) s.x = levels, s.n = 5;
    s.has_extent = 1;
    memcpy(s.extent, extent, sizeof extent);
    ok = bk_chart_add(chart, &s);
  }
  if (ok >= 0) ok = bk_chart_save(chart, S("island.svg"));

  bk_chart_free(chart);
  bk_scattered_free(hills);
  BkArray *all[] = {p, h, x, y, table};
  for (int i = 0; i < 5; i++) bk_array_free(all[i]);
  return ok >= 0 ? 0 : 1;
}
```

### Pitfalls

- A fit gives the best curve of the kind you ask for, also when the kind is wrong. Draw it over the values, and look at `errors`: a large one says that the values do not settle that number.
- A search that begins far away can end in the wrong valley. Start with numbers of the right size.
- Events are looked for between steps. If something is above 0 for a moment only, give `longest`, so that no step jumps over it.
- A filter needs the rate, in numbers for each unit of time, and can only hold back frequencies below half of it.
- Outlines go without the first corner again at the end.

`demos/num/kiln_design.c` puts it all together: a kiln's wall made of shapes, the heat through it, a firing with its
controller and its log, and the cheapest wall that is good enough.

## 26. When something goes wrong

| You see | Why, and what to do |
|---|---|
| `cannot find -lbrightkiln`, or the program does not start because the library is not found | Build the library (`cargo build --release`), and point `-L` and `LD_LIBRARY_PATH` (`DYLD_LIBRARY_PATH` on macOS) at `target/release` ("Before you start"). |
| `implicit declaration of function bk_display_open` (or a `bk_gpu_` or `bk_audio_` call) | The header shows those parts when `BK_WINDOW`, `BK_GPU` or `BK_AUDIO` is defined ("Before you start"). |
| `undefined reference to bk_gpu_...` | The library was built without that feature: `cargo build --release --features gpu`. |
| Any call returns a negative number | `bk_last_error_message` says why, in words, until the next failure on that thread. |
| `BK_ERR_HANDLE` | The handle is null, freed or of another kind. Look for an earlier call that failed and was not checked. |
| `bk_display_open` fails | No display is available (a remote shell?), or it was not called on the main thread. |
| A message about different GPU contexts | An image was made on one context and drawn on a canvas from another. Make images on the context of the canvas you draw on (section 10). |
| The window freezes on macOS while held | Use the callback loop, `bk_display_run` (section 7). |
| Nothing is drawn | You forgot `bk_display_flip` in a polling loop, you are drawing on a different surface than the window's, or a colour's last two digits (alpha) are `00`. |
| `bk_tile_layer_from_text` fails with a line | The tile text is wrong at that line: check the `size`, the number of cells in each row, and that flag letters come in the order `x`, `y`, `d` (section 14). |
| Sprites drawn through the camera spill outside it | Set the clip to the camera's viewport first (section 14). |
| "No such widget" | A UI widget id that was removed (with its parent, perhaps); ids are never reused (section 16). |
| "inside a row callback" | A UI source's callback called into the same `BkUi` (section 16). |
| Text ends in garbage | What calls copy out is not zero-terminated: use the length they give. |
| `BK_ERR_DECODE` from a `bk_data_` call | The file is not valid: `bk_data_error_position` gives the line and column (section 18). |
| `deeper than the limit of 256` | A guard against hostile input: set `max_depth` to 0 (or a larger number) for files you trust (section 18). |
| An XML element's first child is `"\n  "` | That is the indentation; read with `xml_whitespace` 0 (section 18). |
| `bk_html_parse` is not declared | Compile with `-DBK_HTML` (section 19). |
| `bk_data_query` finds nothing in a table | The tree has a `<tbody>` that the page may not show: write `table tr`, not `table > tr` (section 19). |
| `bk_audio_output_start_default` fails | There is no sound output here; use `bk_audio_output_start_silent` instead, and the game runs without sound (section 21). |
| A sound is not heard, or stops early | The output was freed, the program ended, the bus is muted, or the options started from zeros (section 21). |
| A sound plays forever, or only once | `loops` 0 means until stopped; the default, 1, plays it once (section 21). |
| `line 1, column 26: resize.long_edge: ...` | An imaging step's or format's text is wrong at that place (section 22). |
| `bk_img_open` fails with a byte | The image file is damaged or of a kind brightkiln does not read; `bk_img_error` gives the byte (section 22). |
| `line N: ...` from `bk_editor_run_script` | That line of the app script is wrong: a word, a widget name or a command the app does not have, or a dialog that is not open (section 23). |

## Where next

- The [C guide](c-api.md) describes every function, area by area, with examples; `include/brightkiln.h` says the same at
  each declaration. [Keys](keys.md) lists every key.
- The other guides go through one area each, with Rust, C and Python side by side: [imaging](imaging.md) (rasters, every
  format, operations, pipelines and batch runs), [the image editor](editor.md) (layered documents, their history,
  selections, painting, filters, the canvas view, the tools and the app itself), [text](text.md) (fonts, styles, rich
  text, layouts), [audio](audio.md) (the formats, buffers, the mixer, effects, the soundboard, output and streaming),
  [web documents](web.md) (HTML, selectors, CSS, encodings, URLs), [numerics](numerics.md) (arrays, linear algebra, statistics,
  curves and charts) and [compression](compress.md) (DEFLATE and zip archives).
- The demos in `demos/` are whole small programs, a folder for each area, with their Rust, C and Python versions side by
  side: windows and sprites, input, collision, tile maps, particles, a UI, a docked level editor, an ECS arena, data
  files, web pages, sound, images, text, the image editor and numbers with charts. [demos/README.md](../demos/README.md) lists them all and says
  how to run them. The `tests/c/` folder has a small C program per area.
- The same tutorial is written for [Rust](tutorial-rust.md) and for [Python](tutorial.md).

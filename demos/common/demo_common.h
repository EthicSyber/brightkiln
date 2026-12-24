/* What the demos with a window share (demo_common.py and demo_common.rs are the same for Python and Rust). Include it
 * first: it includes brightkiln.h with its window calls, and its GPU ones when built with -DBK_GPU (and a library built
 * with --features gpu).
 *
 * The demos have two main loops so you can compare them:
 *   default   the callback loop, bk_display_run: the window system calls the demo, so drawing continues while the
 *             operating system is busy with the window (on macOS, while you hold or drag its edge);
 *   --poll    the game-style polling loop: poll, draw, flip. On macOS this freezes while you hold the window, because
 *             the OS blocks the loop.
 *
 * Other options: --gpu opens a GPU window; --frames N quits after N frames; --log-stalls prints any pause between frames
 * longer than 100 ms, so a freeze shows up as numbers instead of just looking like one; --fps N sets the callback loop's
 * frame rate (0 = as fast as the display allows; default 60 for the software window, 0 for the GPU window).
 *
 * --out FOLDER opens no window: the demo plays its own script on a fixed step and writes what it drew (PNG files) and
 * what it did (log.txt) into the folder. The Rust, C and Python versions write the same files, byte for byte, which is
 * how the tests compare them (built with -ffp-contract=off); Golden does the writing.
 *
 * A demo works out positions in double, as Python does, and rounds to the library's types only when it calls it. */
#ifndef DEMO_COMMON_H
#define DEMO_COMMON_H
#ifndef BK_WINDOW
#define BK_WINDOW 1
#endif
#include <errno.h>
#include <math.h>
#include <stdarg.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include <sys/stat.h>
#include <time.h>
#include "brightkiln.h"
#if !defined(BK_GPU) /* (so that the same code builds without the GPU calls) */
typedef struct BkGpuCanvas BkGpuCanvas;
typedef struct BkGpuContext BkGpuContext;
typedef struct BkGpuImage BkGpuImage;
typedef struct BkGpuWindow BkGpuWindow;
#endif

/* A string literal or variable and its length, as the library takes text. */
#define S(t) (t), strlen(t)
#define COUNT(a) (sizeof(a) / sizeof *(a))
#define DEMO_PI 3.14159265358979323846

static inline uint32_t rgba(uint32_t r, uint32_t g, uint32_t b, uint32_t a) {
  return r << 24 | g << 16 | b << 8 | a;
}

/* Says what failed, with the library's own message, and ends the program with 1. */
static inline void die(const char *what) {
  char message[512];
  size_t n = bk_last_error_message((uint8_t *)message, sizeof message);
  fprintf(stderr, "%s: %.*s\n", what, (int)(n < sizeof message ? n : sizeof message), message);
  exit(1);
}

/* A status that must be good (a yes-or-no call's 1 is). */
static inline void check(int32_t status, const char *what) {
  if (status < 0) die(what);
}

static inline double clampd(double v, double lo, double hi) {
  return v < lo ? lo : v > hi ? hi : v;
}

/* The nearest whole number, halves up. */
static inline int half_up(double v) {
  return (int)floor(v + 0.5);
}

/* How far (x, y) is from the origin. */
static inline double length(double x, double y) {
  return sqrt(x * x + y * y);
}

/* snprintf that always ends the text and gives the length written. */
#if defined(__GNUC__)
__attribute__((format(printf, 3, 4)))
#endif
static inline size_t put(char *buf, size_t cap, const char *format, ...) {
  va_list args;
  va_start(args, format);
  int n = vsnprintf(buf, cap, format, args);
  va_end(args);
  if (n < 0) n = 0, buf[0] = 0;
  return (size_t)n < cap ? (size_t)n : cap - 1;
}

/* Cuts a text (UTF-8) after its first n characters. */
static inline char *cut(char *text, size_t n) {
  for (char *p = text; *p; p++)
    if (((unsigned char)*p & 0xc0) != 0x80 && n-- == 0) {
      *p = 0;
      break;
    }
  return text;
}

/* `text` in double quotes into `buf`, with quotes, backslashes and control characters escaped. */
static inline const char *quoted(char *buf, size_t cap, const char *text) {
  size_t n = put(buf, cap, "\"");
  for (const unsigned char *p = (const unsigned char *)text; *p && n + 6 < cap; p++) {
    if (*p == '"' || *p == '\\') n += put(buf + n, cap - n, "\\%c", *p);
    else if (*p == '\n') n += put(buf + n, cap - n, "\\n");
    else if (*p == '\r') n += put(buf + n, cap - n, "\\r");
    else if (*p == '\t') n += put(buf + n, cap - n, "\\t");
    else if (*p < 32 || *p == 127) n += put(buf + n, cap - n, "\\x%02x", *p);
    else buf[n++] = (char)*p, buf[n] = 0;
  }
  put(buf + n, cap - n, "\"");
  return buf;
}

/* ---- options, frame counts and files */

typedef struct {
  int argc;
  char **argv;
  int poll, gpu, log_stalls;
  long frames; /* -1: no end */
  long fps;    /* -1: the window's default */
  const char *out;
} Options;

static inline int has_option(const Options *o, const char *name) {
  for (int i = 1; i < o->argc; i++)
    if (strcmp(o->argv[i], name) == 0) return 1;
  return 0;
}

/* The argument after `name`, or NULL. */
static inline const char *option_value(const Options *o, const char *name) {
  for (int i = 1; i + 1 < o->argc; i++)
    if (strcmp(o->argv[i], name) == 0) return o->argv[i + 1];
  return NULL;
}

static inline Options read_options(int argc, char **argv) {
  Options o = {argc, argv, 0, 0, 0, -1, -1, NULL};
  o.poll = has_option(&o, "--poll");
  o.gpu = has_option(&o, "--gpu");
  o.log_stalls = has_option(&o, "--log-stalls");
  if (option_value(&o, "--frames")) o.frames = atol(option_value(&o, "--frames"));
  if (option_value(&o, "--fps")) o.fps = atol(option_value(&o, "--fps"));
  o.out = option_value(&o, "--out");
  setvbuf(stdout, NULL, _IOLBF, 0); /* lines show as they are printed, into a pipe too */
  return o;
}

static inline double now_seconds(void) {
  struct timespec t;
  clock_gettime(CLOCK_MONOTONIC, &t);
  return (double)t.tv_sec + (double)t.tv_nsec / 1e9;
}

/* Frame counter, live fps, window size, and (optionally) a log of stalls. */
typedef struct {
  int log;
  double start, last, fps_t;
  long frames, fps_n, resizes;
  double fps, longest;
  int w, h;
} Stats;

static inline Stats new_stats(int log_stalls, int w, int h) {
  double now = now_seconds();
  return (Stats){log_stalls, now, now, now, 0, 0, 0, 0, 0, w, h};
}

/* Call once per frame; gives the (capped) seconds since the previous frame. */
static inline double tick(Stats *s) {
  double now = now_seconds(), gap = now - s->last;
  s->last = now;
  if (s->frames) {
    if (gap > s->longest) s->longest = gap;
    if (s->log && gap > 0.1) printf("stall: %.0f ms between frame %ld and %ld\n", gap * 1000, s->frames, s->frames + 1);
  }
  s->frames++, s->fps_n++;
  if (now - s->fps_t >= 0.25) s->fps = (double)s->fps_n / (now - s->fps_t), s->fps_n = 0, s->fps_t = now;
  return gap < 0.05 ? gap : 0.05;
}

static inline void resized(Stats *s, int w, int h) {
  s->w = w, s->h = h, s->resizes++;
}

static inline const char *stats_label(const Stats *s, char *buf, size_t cap) {
  put(buf, cap, "fps %.0f   window %dx%d   resizes %ld", s->fps, s->w, s->h, s->resizes);
  return buf;
}

static inline void print_summary(const Stats *s) {
  printf("%ld frames in %.2fs, longest gap between frames %.0f ms\n", s->frames, now_seconds() - s->start,
         s->longest * 1000);
}

/* The files of a run without a window (--out FOLDER): pictures, and log.txt's lines. */
typedef struct {
  const char *folder;
  FILE *log;
} Golden;

static inline const char *golden_path(const Golden *g, const char *name, char *buf, size_t cap) {
  put(buf, cap, "%s/%s", g->folder, name);
  return buf;
}

static inline Golden golden_new(const char *folder) {
  Golden g = {folder, NULL};
  char path[1024];
  if (mkdir(folder, 0755) && errno != EEXIST) perror(folder), exit(1);
  g.log = fopen(golden_path(&g, "log.txt", path, sizeof path), "wb");
  if (!g.log) perror(path), exit(1);
  return g;
}

/* Writes a surface as `name`.png. */
static inline void golden_shot(const Golden *g, const char *name, const BkSurface *surface) {
  char path[1024];
  uint8_t *png = NULL;
  size_t len = 0;
  check(bk_surface_encode_png(surface, &png, &len), "encoding a picture");
  put(path, sizeof path, "%s/%s.png", g->folder, name);
  FILE *f = fopen(path, "wb");
  if (!f || fwrite(png, 1, len, f) != len || fclose(f)) perror(path), exit(1);
  bk_buffer_free(png, len);
}

#if defined(__GNUC__)
__attribute__((format(printf, 2, 3)))
#endif
static inline void golden_log(const Golden *g, const char *format, ...) {
  va_list args;
  va_start(args, format);
  vfprintf(g->log, format, args);
  va_end(args);
  fputc('\n', g->log);
}

static inline void golden_close(Golden *g) {
  if (fclose(g->log)) perror("log.txt"), exit(1);
}

/* ---- drawing on either renderer */

/* What a demo draws on: a software surface or a GPU canvas (the other is NULL), with the same calls and pixels. */
typedef struct {
  BkSurface *surface;
  BkGpuCanvas *canvas;
} Target;

/* A picture to draw: a surface, or an image on the GPU. */
typedef struct {
  BkSurface *surface;
  BkGpuImage *image;
} Picture;

/* The same call on either: ON(t, bk_draw_rect(t->surface, ...), bk_gpu_fill_rect(t->canvas, ...)). */
#if defined(BK_GPU)
#define ON(t, software, gpu) ((t)->canvas ? (gpu) : (software))
#else
#define ON(t, software, gpu) (software)
#endif

static inline void target_size(const Target *t, int *w, int *h) {
  *w = (int)ON(t, bk_surface_width(t->surface), bk_gpu_canvas_width(t->canvas));
  *h = (int)ON(t, bk_surface_height(t->surface), bk_gpu_canvas_height(t->canvas));
}

static inline void fill(const Target *t, uint32_t c) {
  ON(t, bk_surface_fill(t->surface, c), bk_gpu_canvas_clear(t->canvas, c));
}

static inline void fill_rect(const Target *t, int x, int y, int w, int h, uint32_t c) {
  ON(t, bk_draw_rect(t->surface, x, y, w, h, c), bk_gpu_fill_rect(t->canvas, x, y, w, h, c));
}

static inline void outline_rect(const Target *t, int x, int y, int w, int h, int thickness, uint32_t c) {
  ON(t, bk_draw_rect_outline(t->surface, x, y, w, h, thickness, c),
     bk_gpu_rect_outline(t->canvas, x, y, w, h, thickness, c));
}

/* A line `width` pixels thick (1: a one-pixel line). */
static inline void line(const Target *t, int x0, int y0, int x1, int y1, double width, uint32_t c) {
  if (width <= 1) ON(t, bk_draw_line(t->surface, x0, y0, x1, y1, c), bk_gpu_line(t->canvas, x0, y0, x1, y1, c));
  else ON(t, bk_draw_line_thick(t->surface, x0, y0, x1, y1, (float)width, c),
          bk_gpu_line_thick(t->canvas, x0, y0, x1, y1, (float)width, c));
}

static inline void circle(const Target *t, int x, int y, int r, uint32_t c) {
  ON(t, bk_draw_circle(t->surface, x, y, r, c), bk_gpu_fill_circle(t->canvas, x, y, r, c));
}

/* A ring `width` pixels thick inside the radius. */
static inline void ring(const Target *t, int x, int y, int r, int width, uint32_t c) {
  for (int k = 0; k < width && k < (r > 1 ? r : 1); k++)
    ON(t, bk_draw_circle_outline(t->surface, x, y, r - k, c), bk_gpu_circle_outline(t->canvas, x, y, r - k, c));
}

/* `points`: x and y of each of the n corners. */
static inline void polygon(const Target *t, const int32_t *points, size_t n, uint32_t c) {
  ON(t, bk_draw_polygon(t->surface, points, n, c), bk_gpu_fill_polygon(t->canvas, points, n, c));
}

/* The outline of a polygon, a line per side. */
static inline void outline_polygon(const Target *t, const int32_t *p, size_t n, double width, uint32_t c) {
  for (size_t i = 0; i < n; i++) {
    size_t j = (i + 1) % n;
    line(t, p[2 * i], p[2 * i + 1], p[2 * j], p[2 * j + 1], width, c);
  }
}

static inline void text(const Target *t, BkFont *font, const char *s, int x, int y, double px, uint32_t c) {
  ON(t, bk_font_draw(font, t->surface, S(s), x, y, (float)px, c),
     bk_gpu_font_draw(t->canvas, font, S(s), x, y, (float)px, c));
}

static inline void set_clip(const Target *t, int x, int y, int w, int h) {
  ON(t, bk_surface_set_clip(t->surface, x, y, w, h), bk_gpu_canvas_set_clip(t->canvas, x, y, w, h));
}

static inline void reset_clip(const Target *t) {
  ON(t, bk_surface_reset_clip(t->surface), bk_gpu_canvas_reset_clip(t->canvas));
}

/* Draws a picture made for this kind of target (new_picture). */
static inline void blit(const Target *t, const Picture *p, double x, double y, const BkBlitOptions *o) {
  ON(t, bk_surface_blit_ex(t->surface, p->surface, (float)x, (float)y, o),
     bk_gpu_canvas_blit_ex(t->canvas, p->image, (float)x, (float)y, o));
}

/* Draws a tile layer through a camera, its tiles the frames of a picture made for this kind of target. */
static inline void draw_tiles(const Target *t, const BkTileLayer *layer, const Picture *p, const BkSpriteSheet *sheet,
                              const BkCamera *camera) {
  ON(t, bk_surface_draw_tiles(t->surface, layer, p->surface, sheet, camera),
     bk_gpu_canvas_draw_tiles(t->canvas, layer, p->image, sheet, camera));
}

/* Draws particles through a camera; `p` is the picture of a style with a sprite sheet, else NULL. */
static inline void draw_particles(const Target *t, const BkParticle *particles, size_t n, const BkParticleStyle *style,
                                  const Picture *p, const BkCamera *camera) {
  ON(t, bk_surface_draw_particles(t->surface, particles, n, style, p ? p->surface : NULL, camera),
     bk_gpu_canvas_draw_particles(t->canvas, particles, n, style, p ? p->image : NULL, camera));
}

/* Room for `n` particles, kept from call to call (a set or an emitter gives copies of its particles). */
static inline BkParticle *particle_room(size_t n) {
  static BkParticle *room = NULL;
  static size_t have = 0;
  if (n > have) {
    free(room);
    have = 2 * n;
    room = malloc(have * sizeof *room);
    if (!room) die("out of memory");
  }
  return room;
}

/* Draws every particle of a set, as draw_particles does. */
static inline void draw_particle_set(const Target *t, const BkParticleSet *set, const BkParticleStyle *style,
                                     const Picture *p, const BkCamera *camera) {
  size_t n = 0;
  check(bk_particle_set_particle_count(set, &n), "counting particles");
  if (!n) return;
  BkParticle *particles = particle_room(n);
  check(bk_particle_set_particles(set, particles, n, &n), "a set's particles");
  draw_particles(t, particles, n, style, p, camera);
}

/* Draws an emitter's particles, as draw_particles does. */
static inline void draw_emitter(const Target *t, const BkEmitter *emitter, const BkParticleStyle *style,
                                const Picture *p, const BkCamera *camera) {
  size_t n = 0;
  check(bk_emitter_count(emitter, &n), "counting particles");
  if (!n) return;
  BkParticle *particles = particle_room(n);
  check(bk_emitter_particles(emitter, particles, n, &n), "an emitter's particles");
  draw_particles(t, particles, n, style, p, camera);
}

/* A new widget's (or a font's, a command's ...) id from the call that makes it, whose last argument is where the id goes:
 * MADE(bk_ui_add_row, ui, parent). A call that fails ends the program. */
#define MADE(call, ...) made(call(__VA_ARGS__, made_slot()), #call)

static inline uint32_t *made_slot(void) {
  static uint32_t id;
  return &id;
}

static inline uint32_t made(int32_t status, const char *what) {
  check(status, what);
  return *made_slot();
}

/* Draws a user interface on a target. */
static inline void draw_ui(BkUi *ui, const Target *t) {
  ON(t, bk_ui_draw(ui, t->surface), bk_ui_draw_canvas(ui, t->canvas));
}

/* Shows what was drawn off the screen as a registered image of a user interface, of the same size (a GPU canvas stays on
 * the GPU: nothing is read back). */
static inline void show_scene(BkUi *ui, uint32_t image, const Target *scene) {
#if defined(BK_GPU)
  if (scene->canvas) {
    BkGpuImage *drawn = NULL;
    check(bk_gpu_canvas_to_image(scene->canvas, &drawn), "taking a canvas as a picture");
    check(bk_ui_set_gpu_image(ui, image, drawn), "showing a canvas");
    bk_gpu_image_free(drawn);
    return;
  }
#endif
  check(bk_ui_update_image(ui, image, scene->surface), "showing a scene");
}

/* An empty target to draw on off the screen: a surface, or a canvas on the GPU context given. */
static inline Target new_offscreen(BkGpuContext *context, uint32_t w, uint32_t h) {
  Target t = {NULL, NULL};
#if defined(BK_GPU)
  if (context) check(bk_gpu_canvas_new(context, w, h, &t.canvas), "making a canvas");
#endif
  if (!context) check(bk_surface_new(w, h, &t.surface), "making a surface");
  return t;
}

static inline void free_target(Target *t) {
#if defined(BK_GPU)
  if (t->canvas) bk_gpu_canvas_free(t->canvas);
#endif
  if (t->surface) bk_surface_free(t->surface);
  *t = (Target){NULL, NULL};
}

/* `surface` as something to draw: itself (it must outlive the picture), or uploaded to the GPU context given. */
static inline Picture new_picture(BkGpuContext *context, BkSurface *surface) {
  Picture p = {surface, NULL};
#if defined(BK_GPU)
  if (context) check(bk_gpu_image_new(context, surface, &p.image), "uploading a picture");
#else
  (void)context;
#endif
  return p;
}

/* What was drawn on an offscreen target, as a picture: the surface itself, or a copy on the GPU (free_picture it). */
static inline Picture target_picture(const Target *t) {
  Picture p = {t->surface, NULL};
#if defined(BK_GPU)
  if (t->canvas) check(bk_gpu_canvas_to_image(t->canvas, &p.image), "taking a canvas as a picture");
#endif
  return p;
}

/* Frees what the picture has on the GPU; its surface is its owner's. */
static inline void free_picture(Picture *p) {
#if defined(BK_GPU)
  if (p->image) bk_gpu_image_free(p->image);
#endif
  *p = (Picture){NULL, NULL};
}

/* Writes what is on a target as `name`.png (read back from the GPU). */
static inline void golden_shot_target(const Golden *g, const char *name, const Target *t) {
#if defined(BK_GPU)
  if (t->canvas) {
    BkSurface *read = NULL;
    check(bk_gpu_canvas_read(t->canvas, &read), "reading a canvas back");
    golden_shot(g, name, read);
    bk_surface_free(read);
    return;
  }
#endif
  golden_shot(g, name, t->surface);
}

/* ---- a window of either kind and the two loops */

/* A window: software, or on the GPU (the other is NULL). Their calls have the same names: ON_WIN makes one on either. */
typedef struct {
  BkDisplay *display;
  BkGpuWindow *gpu;
  BkGpuContext *context; /* a GPU window's, for pictures and offscreen targets */
} Win;

/* ON_WIN(w, set_title, "a") calls bk_display_set_title(w->display, "a") or bk_gpu_window_set_title(w->gpu, "a"). */
#if defined(BK_GPU)
#define ON_WIN(w, call, ...) \
  ((w)->gpu ? bk_gpu_window_##call((w)->gpu, __VA_ARGS__) : bk_display_##call((w)->display, __VA_ARGS__))
#else
#define ON_WIN(w, call, ...) bk_display_##call((w)->display, __VA_ARGS__)
#endif

static inline Target win_target(const Win *w) {
  Target t = {NULL, NULL};
#if defined(BK_GPU)
  if (w->gpu) check(bk_gpu_window_canvas(w->gpu, &t.canvas), "the window's canvas");
#endif
  if (w->display) check(bk_display_surface(w->display, &t.surface), "the window's surface");
  return t;
}

/* An event as a window gives it, for the runs without one: kind (BK_EV_*) and its whole numbers. */
static inline BkInputEvent new_event(uint32_t kind, int a, int b, int c, int d) {
  BkInputEvent e;
  memset(&e, 0, sizeof e);
  e.kind = kind, e.a = a, e.b = b, e.c = c, e.d = d;
  return e;
}

/* The same with text: BK_EV_TEXTINPUT's characters, a key's text or a drop's path. */
static inline BkInputEvent with_text(BkInputEvent e, const char *text) {
  put((char *)e.text, sizeof e.text, "%s", text);
  return e;
}

/* A dropped or hovered file's whole path: its window's while it keeps it, else the event's (cut to fit). `win` may be
 * NULL. */
static inline const char *drop_path(const BkInputEvent *e, const Win *win, char *buf, size_t cap) {
  size_t n = 0;
  if (win && e->c > 0 && ON_WIN(win, drop_path, (uint32_t)e->c, (uint8_t *)buf, cap - 1, &n) == BK_OK && n < cap)
    buf[n] = 0;
  else
    put(buf, cap, "%s", (const char *)e->text);
  return buf;
}

/* A key's readable name (left shift). */
static inline const char *key_name(int code, char *buf, size_t cap) {
  uint8_t constant[64], name[64];
  int32_t c = 0;
  for (size_t i = 0; bk_key_info(i, &c, constant, sizeof constant, name, sizeof name) == BK_OK; i++)
    if (c == code) {
      put(buf, cap, "%s", (const char *)name);
      return buf;
    }
  put(buf, cap, "unknown key (%d)", code);
  return buf;
}

/* A demo in a window: what to do with an event and with a frame (draw on win_target). Either gives 0 to stop. `opened`
 * (once, before the loop), `flipped` (after a polled frame was shown) and `finished` (after the loop, before the window
 * closes) may be NULL. */
typedef struct {
  int (*event)(void *user, const BkInputEvent *e, Win *win);
  int (*frame)(void *user, Win *win);
  void (*opened)(void *user, Win *win);
  int (*flipped)(void *user);
  void *user;
  void (*finished)(void *user);
} Demo;

typedef struct {
  const Demo *demo;
  Win *win;
} DemoRun;

static inline int32_t demo_on_event(void *user, const BkInputEvent *e) {
  DemoRun *r = user;
  return r->demo->event(r->demo->user, e, r->win);
}

static inline int32_t demo_on_frame(void *user, BkDisplay *d) {
  DemoRun *r = user;
  (void)d;
  return r->demo->frame(r->demo->user, r->win);
}

#if defined(BK_GPU)
static inline int32_t demo_on_gpu_frame(void *user, BkGpuWindow *d) {
  DemoRun *r = user;
  (void)d;
  return r->demo->frame(r->demo->user, r->win);
}
#endif

/* Opens a window (--gpu: on the GPU) and runs the demo in it with the loop asked for. */
static inline void run_demo(const Options *o, const char *title, const BkWindowOptions *options, const Demo *demo) {
  Win win = {NULL, NULL, NULL};
  printf("loop: %s\n", o->poll ? "polling" : "callbacks (run)");
  if (o->gpu) {
#if defined(BK_GPU)
    char name[256];
    size_t n = 0;
    check(bk_gpu_window_open_ex(options, S(title), &win.gpu), "could not open a window");
    check(bk_gpu_window_context(win.gpu, &win.context), "the window's GPU context");
    bk_gpu_window_adapter_name(win.gpu, (uint8_t *)name, sizeof name, &n);
    printf("adapter: %.*s\n", (int)(n < sizeof name ? n : sizeof name), name);
#else
    fprintf(stderr, "this build has no GPU support: build with -DBK_GPU and a library with --features gpu\n");
    exit(1);
#endif
  } else {
    check(bk_display_open_ex(options, S(title), &win.display), "could not open a window");
  }
  if (demo->opened) demo->opened(demo->user, &win);
  if (o->poll) {
    int running = 1;
    double next = now_seconds();
    while (running) {
      BkInputEvent e;
      while (ON_WIN(&win, poll, &e) == 1) running = demo->event(demo->user, &e, &win) && running;
      running = demo->frame(demo->user, &win) && running;
#if defined(BK_GPU)
      if (win.gpu) check(bk_gpu_window_flip(win.gpu), "showing a frame");
#endif
      if (win.display) {
        check(bk_display_flip(win.display), "showing a frame");
        double now = now_seconds(), wait = next - now;
        if (wait > 0) {
          struct timespec t = {0, (long)(wait * 1e9)};
          nanosleep(&t, NULL);
        }
        next = (next > now ? next : now) + 1.0 / 60;
      }
      if (demo->flipped) running = demo->flipped(demo->user) && running;
    }
  } else {
    DemoRun r = {demo, &win};
#if defined(BK_GPU)
    if (win.gpu)
      check(bk_gpu_window_run(win.gpu, demo_on_event, demo_on_gpu_frame, &r, (uint32_t)(o->fps < 0 ? 0 : o->fps)),
            "the main loop");
#endif
    if (win.display)
      check(bk_display_run(win.display, demo_on_event, demo_on_frame, &r, (uint32_t)(o->fps < 0 ? 60 : o->fps)),
            "the main loop");
  }
  puts("main loop finished");
  if (demo->finished) demo->finished(demo->user);
#if defined(BK_GPU)
  if (win.gpu) bk_gpu_context_free(win.context), bk_gpu_window_close(win.gpu);
#endif
  if (win.display) bk_display_close(win.display);
  puts("window closed");
}

/* ---- what a game says, a game in a window, and playing a script */

enum { SAID_LINE = 400, SAID_LAST = 8 };

/* What a game says: printed, shown on the screen (the last `keep` lines) and written into a script's log. */
typedef struct {
  char last[SAID_LAST][SAID_LINE];
  int count, keep;
  const Golden *golden; /* a script's, or NULL */
} Lines;

#if defined(__GNUC__)
__attribute__((format(printf, 2, 3)))
#endif
static inline void say(Lines *l, const char *format, ...) {
  char line[SAID_LINE];
  va_list args;
  va_start(args, format);
  vsnprintf(line, sizeof line, format, args);
  va_end(args);
  puts(line);
  if (l->golden) golden_log(l->golden, "%s", line);
  if (l->count == l->keep) memmove(l->last, l->last + 1, sizeof l->last - sizeof l->last[0]), l->count--;
  strcpy(l->last[l->count++], line);
}

/* A game that a window (run_game) or a script (play_script) can play. */
typedef struct {
  void *user;
  int (*handle)(void *user, const BkInputEvent *e);                      /* a window's event; 0 to stop */
  void (*step)(void *user, double dt);                                   /* moves on by dt seconds */
  void (*draw)(void *user, const Target *target, BkGpuContext *context); /* context: a GPU window's, or NULL */
  int (*running)(const void *user);                                      /* whether to go on */
  void (*state)(void *user, char *line, size_t cap);                     /* a line about where the game is */
  /* These may be NULL. */
  void (*opened)(void *user, const Target *target, BkGpuContext *context, double scale); /* once, before the loop */
  uint32_t (*cursor)(const void *user);                                                  /* the cursor to show */
  int (*word)(void *user, const char *word, const char *rest); /* a script's word of the game's own; 0: unknown */
  /* Whether a script draws every frame, as a window does: for a game that drawing moves on (the UI's immediate style
   * answers for a click until the next draw). */
  int draw_every_frame;
} Game;

typedef struct {
  const Game *game;
  Stats stats;
  long frames;
} GameApp;

static inline void game_opened(void *user, Win *win) {
  const Game *g = ((GameApp *)user)->game;
  Target target = win_target(win);
  double scale = 1;
  ON_WIN(win, scale_factor, &scale);
  if (g->opened) g->opened(g->user, &target, win->context, scale);
}

static inline int game_event(void *user, const BkInputEvent *e, Win *win) {
  const Game *g = ((GameApp *)user)->game;
  (void)win;
  return g->handle(g->user, e);
}

static inline int game_frame(void *user, Win *win) {
  GameApp *app = user;
  const Game *g = app->game;
  g->step(g->user, tick(&app->stats));
  if (g->cursor) ON_WIN(win, set_cursor, g->cursor(g->user));
  Target target = win_target(win);
  g->draw(g->user, &target, win->context);
  return g->running(g->user) && (app->frames < 0 || app->stats.frames < app->frames);
}

/* Runs a game in a window; gives its frame counter, whose summary the demo prints last. */
static inline Stats run_game(const Options *o, const char *title, const BkWindowOptions *options, const Game *game) {
  GameApp app = {game, new_stats(o->log_stalls, (int)options->width, (int)options->height), o->frames};
  Demo demo = {game_event, game_frame, game_opened, NULL, &app, NULL};
  run_demo(o, title, options, &demo);
  return app.stats;
}

/* The path of a file beside a demo (its __FILE__, so run it from where it was compiled, or compile it by its whole
 * path). */
static inline const char *beside(const char *file, const char *name, char *buf, size_t cap) {
  const char *slash = strrchr(file, '/');
  put(buf, cap, "%.*s%s", slash ? (int)(slash - file + 1) : 0, file, name);
  return buf;
}

/* A whole file with a zero after it (free it), or NULL. */
static inline char *read_file(const char *path, size_t *len) {
  FILE *f = fopen(path, "rb");
  if (!f) return NULL;
  size_t n = 0, cap = 4096, got;
  char *data = malloc(cap);
  while (data && (got = fread(data + n, 1, cap - n - 1, f)) > 0)
    if ((n += got) + 1 == cap) data = realloc(data, cap *= 2);
  fclose(f);
  if (!data) fprintf(stderr, "out of memory\n"), exit(1);
  data[n] = 0;
  if (len) *len = n;
  return data;
}

/* A key's code by its readable name, or 0. */
static inline int key_code(const char *name) {
  uint8_t constant[64], known[64];
  int32_t code = 0;
  for (size_t i = 0; bk_key_info(i, &code, constant, sizeof constant, known, sizeof known) == BK_OK; i++)
    if (strcmp((const char *)known, name) == 0) return code;
  return 0;
}

static inline void script_event(const Game *g, BkInputEvent e, uint32_t mods) {
  e.mods = mods;
  g->handle(g->user, &e);
}

static inline void script_frames(const Game *g, int n, const Target *surface) {
  while (n-- > 0) {
    g->step(g->user, 1.0 / 60);
    if (g->draw_every_frame) g->draw(g->user, surface, NULL);
  }
}

/* `tap ctrl+s`: the modifiers down, the key, a frame, all up again, a frame. */
static inline int script_tap(const Game *g, char *keys, const Target *surface) {
  static const struct {
    const char *name;
    uint32_t bit;
    int code;
  } all[] = {{"shift+", BK_MOD_SHIFT, BK_K_LSHIFT},
             {"ctrl+", BK_MOD_CTRL, BK_K_LCTRL},
             {"alt+", BK_MOD_ALT, BK_K_LALT},
             {"super+", BK_MOD_SUPER, BK_K_LSUPER}};
  size_t held[4], n = 0;
  uint32_t mods = 0;
  for (size_t i = 0; i < COUNT(all) && n < COUNT(held);)
    if (strncmp(keys, all[i].name, strlen(all[i].name)) == 0) {
      keys += strlen(all[i].name);
      mods |= all[held[n++] = i].bit;
      script_event(g, new_event(BK_EV_KEYDOWN, all[i].code, 0, 0, 0), mods);
      i = 0;
    } else {
      i++;
    }
  int code = key_code(keys);
  if (!code) return 0;
  script_event(g, new_event(BK_EV_KEYDOWN, code, 0, 0, 0), mods);
  script_frames(g, 1, surface);
  script_event(g, new_event(BK_EV_KEYUP, code, 0, 0, 0), mods);
  while (n) {
    mods &= ~all[held[--n]].bit;
    script_event(g, new_event(BK_EV_KEYUP, all[held[n]].code, 0, 0, 0), mods);
  }
  script_frames(g, 1, surface);
  return 1;
}

/* Plays a script (a text file's lines) on a game and writes what comes of it. The words every script may use:
 *
 *   frames N               N steps of 1/60 s
 *   tap KEY, down KEY, up KEY
 *                          a key by its name (left shift); tap is down, a frame, up, a frame, and may hold modifiers
 *                          (tap ctrl+s)
 *   type TEXT              the text typed
 *   move X Y, press B X Y, release B X Y, click B X Y
 *                          the pointer and its buttons (1 left, 2 middle, 3 right); click is press, a frame, release, a
 *                          frame
 *   wheel DX DY X Y        the wheel turned with the pointer at X, Y
 *   resize W H SCALE       the window's new size in pixels and its scale factor
 *   shot NAME              a picture of the game
 *   state                  the game's state, into the log */
static inline void play_script(const Golden *golden, const char *path, const Game *g, uint32_t w, uint32_t h) {
  char *script = read_file(path, NULL);
  if (!script) perror(path), exit(1);
  Target surface = new_offscreen(NULL, w, h);
  for (char *at = script, *next; *at; at = next) {
    next = at + strcspn(at, "\n");
    if (*next) *next++ = 0;
    if (!*at || *at == '#') continue;
    char *rest = at + strcspn(at, " ");
    if (*rest) *rest++ = 0;
    const char *word = at;
    double v[4] = {0, 0, 0, 0};
    sscanf(rest, "%lf %lf %lf %lf", &v[0], &v[1], &v[2], &v[3]);
    int a = (int)v[0], b = (int)v[1], c = (int)v[2], ok = 1;
    if (strcmp(word, "frames") == 0) {
      script_frames(g, a, &surface);
    } else if (strcmp(word, "tap") == 0) {
      ok = script_tap(g, rest, &surface);
    } else if (strcmp(word, "down") == 0 || strcmp(word, "up") == 0) {
      ok = key_code(rest) != 0;
      script_event(g, new_event(*word == 'd' ? BK_EV_KEYDOWN : BK_EV_KEYUP, key_code(rest), 0, 0, 0), 0);
    } else if (strcmp(word, "type") == 0) {
      script_event(g, with_text(new_event(BK_EV_TEXTINPUT, 0, 0, 0, 0), rest), 0);
    } else if (strcmp(word, "move") == 0) {
      script_event(g, new_event(BK_EV_MOUSEMOTION, a, b, 0, 0), 0);
    } else if (strcmp(word, "press") == 0) {
      script_event(g, new_event(BK_EV_MOUSEDOWN, a, b, c, 0), 0);
    } else if (strcmp(word, "release") == 0) {
      script_event(g, new_event(BK_EV_MOUSEUP, a, b, c, 0), 0);
    } else if (strcmp(word, "click") == 0) {
      script_event(g, new_event(BK_EV_MOUSEDOWN, a, b, c, 0), 0);
      script_frames(g, 1, &surface);
      script_event(g, new_event(BK_EV_MOUSEUP, a, b, c, 0), 0);
      script_frames(g, 1, &surface);
    } else if (strcmp(word, "wheel") == 0) {
      BkInputEvent e = new_event(BK_EV_MOUSEWHEEL, c, (int)v[3], 0, 0);
      e.fx = (float)v[0], e.fy = (float)v[1];
      script_event(g, e, 0);
    } else if (strcmp(word, "resize") == 0) {
      BkInputEvent e = new_event(BK_EV_RESIZED, a, b, half_up(a / v[2]), half_up(b / v[2]));
      free_target(&surface);
      surface = new_offscreen(NULL, (uint32_t)a, (uint32_t)b);
      e.fx = (float)v[2];
      script_event(g, e, 0);
    } else if (strcmp(word, "shot") == 0) {
      g->draw(g->user, &surface, NULL);
      golden_shot_target(golden, rest, &surface);
    } else if (strcmp(word, "state") == 0) {
      char line[2000] = "";
      g->state(g->user, line, sizeof line);
      golden_log(golden, "%s", line);
    } else {
      ok = g->word && g->word(g->user, word, rest);
    }
    if (!ok) fprintf(stderr, "in the script: %s %s\n", word, rest), exit(1);
  }
  free_target(&surface);
  free(script);
}
#endif

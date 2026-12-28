/* The GPU window's size, mode and vsync options from C: a canvas that follows the window's size, switching modes,
 * size limits, vsync. Needs a display and a GPU that can present to it (xvfb plus software Vulkan on Linux CI,
 * where the scale factor is 1).
 * Build: cc -Wall -Wextra -Werror -DBK_GPU -DBK_WINDOW -Iinclude tests/c/gpu_display_smoke.c -Ltarget/release
 *        -lbrightkiln */
#define _POSIX_C_SOURCE 199309L
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"
#include <time.h>

static void nap_ms(long ms) {
  struct timespec t = {0, ms * 1000000L};
  nanosleep(&t, NULL);
}

static const char *last_error(void) {
  static uint8_t buf[256];
  size_t n = bk_last_error_message(buf, sizeof buf - 1);
  buf[n < sizeof buf - 1 ? n : sizeof buf - 1] = 0;
  return (const char *)buf;
}

#define CHECK(c, n) do { if (!(c)) { printf("check %d failed: %s (%s)\n", n, #c, last_error()); return n; } } while (0)

/* Poll until a BK_EV_RESIZED event arrives (or about 200 frames pass); returns 1 if one did, with it in *out. */
static int wait_resized(BkGpuWindow *d, BkInputEvent *out) {
  for (int i = 0; i < 200; i++) {
    BkInputEvent e;
    while (bk_gpu_window_poll(d, &e) == 1)
      if (e.kind == BK_EV_RESIZED) { *out = e; return 1; }
    bk_gpu_window_flip(d);
  }
  return 0;
}

/* One GPU run loop drawing a GPU and a software window with frame callbacks; callbacks released once each. */
typedef struct { BkGpuWindow *main; BkGpuWindow *gextra; BkDisplay *sextra; int frames, g, s, released; } Many;

static void many_release(void *user) { ((Many *)user)->released++; }

/* A GPU window's canvas and a software window's surface (0.36: through out pointers; the same handle every time). */
static BkGpuCanvas *canvas_of(BkGpuWindow *w) {
  BkGpuCanvas *c = NULL;
  bk_gpu_window_canvas(w, &c);
  return c;
}
static BkSurface *surface_of(BkDisplay *d) {
  BkSurface *s = NULL;
  bk_display_surface(d, &s);
  return s;
}

static int32_t gpu_extra(void *user, BkGpuWindow *w) {
  ((Many *)user)->g++;
  return bk_gpu_canvas_clear(canvas_of(w), 0x00a000ffu) == BK_OK;
}

static int32_t soft_extra(void *user, BkDisplay *d) {
  ((Many *)user)->s++;
  return bk_surface_fill(surface_of(d), 0x0000a0ffu) == BK_OK;
}

static int32_t many_frame(void *user, BkGpuWindow *w) {
  Many *m = user;
  bk_gpu_canvas_clear(canvas_of(w), 0xa00000ffu);
  return ++m->frames < 30;
}

static int run_many(void) {
  Many m;
  memset(&m, 0, sizeof m);
  m.main = NULL;
  bk_gpu_window_open(120, 90, "gpu smoke run main", &m.main);
  /* One wide and one tall: neither can cover the other, as a covered window is not drawn. */
  m.gextra = NULL;
  bk_gpu_window_open(200, 60, "gpu smoke run extra", &m.gextra);
  m.sextra = NULL;
  bk_display_open(80, 200, "gpu smoke run software extra", &m.sextra);
  CHECK(m.main != NULL && m.gextra != NULL && m.sextra != NULL, 70);
  BkGpuFrameFn bad = {&m, NULL, many_release};
  CHECK(bk_gpu_window_set_on_frame(m.gextra, &bad) == BK_ERR_INVALID && m.released == 0, 71);
  BkGpuFrameFn g = {&m, gpu_extra, many_release};
  BkDisplayFrameFn s = {&m, soft_extra, many_release};
  CHECK(bk_gpu_window_set_on_frame(m.gextra, &g) == BK_OK && bk_gpu_window_has_on_frame(m.gextra) == 1, 72);
  CHECK(bk_display_set_on_frame(m.sextra, &s) == BK_OK && bk_gpu_window_has_on_frame(NULL) == 0, 73);
  CHECK(bk_gpu_window_run(m.main, NULL, many_frame, &m, 60) == BK_OK, 74);
  CHECK(m.frames == 30 && m.g >= 10 && m.s >= 10 && m.g <= 34 && m.s <= 34, 75);
  CHECK(bk_gpu_window_set_on_frame(m.gextra, NULL) == BK_OK && m.released == 1, 76);
  CHECK(bk_display_close(m.sextra) == BK_OK && m.released == 2, 77);
  CHECK(bk_gpu_window_close(m.gextra) == BK_OK && bk_gpu_window_close(m.main) == BK_OK, 78);
  CHECK(bk_gpu_window_close(NULL) == BK_OK, 79);
  return 0;
}

int main(void) {
  BkWindowOptions o = bk_window_options(160, 120);
  o.vsync = 9;
  BkGpuWindow *none = NULL;
  CHECK(bk_gpu_window_open_ex(&o, "x", 1, &none) == BK_ERR_INVALID && none == NULL, 1); /* refused before any window */
  CHECK(strstr(last_error(), "BK_VSYNC_IMMEDIATE (2)") != NULL, 2);
  o.vsync = BK_VSYNC_FIFO;
  o.window_mode = BK_WINDOW_EXCLUSIVE;
  CHECK(bk_gpu_window_open_ex(&o, "x", 1, &none) == BK_ERR_INVALID, 3);
  CHECK(bk_gpu_window_open_ex(NULL, "x", 1, &none) == BK_ERR_NULL, 4);
  o.window_mode = BK_WINDOW_WINDOWED;

  o.surface = BK_SURFACE_FOLLOW;
  o.vsync = BK_VSYNC_MAILBOX;
  const char *title = "gpu display smoke";
  BkGpuWindow *d = NULL;
  bk_gpu_window_open_ex(&o, title, strlen(title), &d);
  if (!d) { printf("SKIP: no GPU window: %s\n", last_error()); printf("gpu display smoke ok\n"); return 0; }
  BkGpuCanvas *cv = NULL;
  bk_gpu_window_canvas(d, &cv);
  double scale = 0;
  uint32_t w = 0, h = 0;
  CHECK(bk_gpu_window_scale_factor(d, &scale) == BK_OK && scale > 0, 5);
  CHECK(bk_gpu_window_window_size(d, &w, &h) == BK_OK, 6);
  CHECK(bk_gpu_canvas_width(cv) == w && bk_gpu_canvas_height(cv) == h, 7);   /* one canvas pixel per screen pixel */
  CHECK(bk_gpu_window_surface_mode(d) == BK_SURFACE_FOLLOW && bk_gpu_window_high_dpi(d) == 1, 8);

  /* Vsync: the mode asked for, or FIFO where the system lacks it; FIFO is always offered. */
  uint32_t vs[4];
  size_t nv = 0;
  CHECK(bk_gpu_window_vsync_modes(d, vs, 4, &nv) == BK_OK, 62);
  CHECK(nv >= 1 && nv <= 3 && vs[0] == BK_VSYNC_FIFO, 9);
  int v = bk_gpu_window_vsync(d);
  CHECK(v == BK_VSYNC_MAILBOX || v == BK_VSYNC_FIFO, 10);
  for (uint32_t m = 0; m <= BK_VSYNC_IMMEDIATE; m++) {
    int got = bk_gpu_window_set_vsync(d, m);
    int offered = 0;
    for (size_t i = 0; i < nv; i++) offered |= vs[i] == m;
    CHECK(got == (offered ? (int)m : BK_VSYNC_FIFO) && bk_gpu_window_vsync(d) == got, 11);
    CHECK(bk_gpu_window_flip(d) == BK_OK, 12);
  }
  CHECK(bk_gpu_window_set_vsync(d, 3) == BK_ERR_INVALID, 13);

  /* Fixed: the canvas keeps its size. Then a smaller canvas by hand, and back to following: resized at once (the
   * same canvas pointer), with an event to say so. */
  CHECK(bk_gpu_window_set_surface_mode(d, BK_SURFACE_FIXED, 1) == BK_OK, 14);
  bk_gpu_canvas_clear(cv, 0xff0000ffu);
  CHECK(bk_gpu_canvas_resize(cv, 20, 10) == BK_OK && bk_gpu_canvas_width(cv) == 20, 15);
  CHECK(bk_gpu_window_flip(d) == BK_OK, 16);                         /* a fixed canvas is scaled to the window */
  CHECK(bk_gpu_window_set_surface_mode(d, BK_SURFACE_FOLLOW, 1) == BK_OK, 17);
  CHECK(canvas_of(d) == cv, 18);
  CHECK(bk_gpu_canvas_width(cv) == w && bk_gpu_canvas_height(cv) == h, 19);
  BkInputEvent e;
  CHECK(wait_resized(d, &e), 20);
  CHECK(e.a == (int32_t)w && e.b == (int32_t)h && e.fx == (float)scale, 21);
  CHECK(bk_gpu_window_set_surface_mode(d, 5, 1) == BK_ERR_INVALID, 22);
  CHECK(bk_gpu_window_set_surface_mode(d, BK_SURFACE_FOLLOW, 2) == BK_ERR_INVALID, 23);
  CHECK(bk_gpu_canvas_resize(cv, 0, 4) == BK_ERR_INVALID && bk_gpu_canvas_width(cv) == w, 24);

  /* Limits, then a resize the canvas follows. */
  CHECK(bk_gpu_window_set_min_size(d, 50, 40) == BK_OK && bk_gpu_window_set_max_size(d, 40, 0) == BK_ERR_INVALID, 25);
  CHECK(bk_gpu_window_set_max_size(d, 400, 300) == BK_OK, 26);
  CHECK(bk_gpu_window_set_min_size(d, 500, 0) == BK_ERR_INVALID, 27);
  CHECK(bk_gpu_window_set_resizable(d, 0) == BK_OK && bk_gpu_window_set_resizable(d, 1) == BK_OK, 28);
  CHECK(bk_gpu_window_set_size(d, 240, 140) == BK_OK, 29);
  if (wait_resized(d, &e)) {                                          /* the window system may decline */
    CHECK(bk_gpu_canvas_width(cv) == (uint32_t)e.a && bk_gpu_canvas_height(cv) == (uint32_t)e.b, 30);
  }

  /* Modes and monitors (the same calls as the software window's). */
  int monitors = bk_gpu_window_monitor_count(d);
  CHECK(monitors >= 0 && bk_gpu_window_window_mode(d) >= 0, 31);
  CHECK(bk_gpu_window_set_window_mode(d, BK_WINDOW_EXCLUSIVE, -1, NULL) == BK_ERR_INVALID, 32);
  size_t count = 0;
  CHECK(bk_gpu_window_video_modes(d, (uint32_t)monitors, NULL, 0, &count) == BK_ERR_INVALID, 33);
  if (monitors > 0) {
    BkMonitorInfo info;
    CHECK(bk_gpu_window_monitor_info(d, 0, &info) == BK_OK && info.height > 0, 34);
    CHECK(bk_gpu_window_set_window_mode(d, BK_WINDOW_WINDOWED, 0, NULL) == BK_OK, 35);
    CHECK(bk_gpu_window_window_mode_changing(d) == 0, 86);         /* already windowed: nothing to wait for */
    CHECK(bk_gpu_window_set_window_mode(d, BK_WINDOW_BORDERLESS, -1, NULL) == BK_OK, 87);
    CHECK(bk_gpu_window_set_window_mode(d, BK_WINDOW_MAXIMIZED, -1, NULL) == BK_OK, 88);
    CHECK(bk_gpu_window_set_window_mode(d, BK_WINDOW_WINDOWED, -1, NULL) == BK_OK, 89);
    CHECK(bk_gpu_window_window_mode_changing(d) == 1, 90);
    for (int i = 0; i < 2000 && bk_gpu_window_window_mode_changing(d); i++) {
      BkInputEvent x;
      while (bk_gpu_window_poll(d, &x) == 1) {}
      bk_gpu_window_flip(d);
      nap_ms(5);
    }
    CHECK(bk_gpu_window_window_mode_changing(d) == 0 && bk_gpu_window_window_mode(d) == BK_WINDOW_WINDOWED, 91);
  }
  CHECK(bk_gpu_window_window_mode_changing(NULL) == 0, 92);

  /* A second GPU window shares the first one's context, so an image made for one draws in the other. */
  BkSurface *px = NULL;
  bk_surface_new(4, 4, &px);
  BkGpuImage *img = NULL;
  bk_gpu_window_image_new(d, px, &img);
  CHECK(img != NULL, 50);
  BkWindowOptions o2 = bk_window_options(100, 60);
  const char *title2 = "gpu display smoke two";
  BkGpuWindow *d2 = NULL;
  bk_gpu_window_open_ex(&o2, title2, strlen(title2), &d2);
  if (!d2) { printf("no second GPU window: %s\n", last_error()); return 51; }
  uint32_t id1 = bk_gpu_window_id(d), id2 = bk_gpu_window_id(d2);
  CHECK(id1 >= 1 && id2 > id1 && bk_gpu_window_id(NULL) == 0, 52);
  CHECK(bk_gpu_canvas_blit_ex(canvas_of(d2), img, 1, 1, NULL) == BK_OK, 53);
  CHECK(bk_gpu_window_flip(d2) == BK_OK && bk_gpu_window_flip(d) == BK_OK, 54);
  for (int i = 0; i < 20; i++) {                                      /* each window gets only its own events */
    BkInputEvent x;
    while (bk_gpu_window_poll(d, &x) == 1) CHECK(x.window == id1, 55);
    while (bk_gpu_window_poll(d2, &x) == 1) CHECK(x.window == id2, 56);
  }
  /* A window on a context of its own: that image is refused there, one made on its context draws. */
  CHECK(bk_gpu_window_open_shared(&o2, "x", 1, NULL, &none) == BK_ERR_NULL, 57);
  BkGpuContext *own = NULL;
  bk_gpu_context_new(&own);
  BkGpuWindow *d3 = NULL;
  if (own) bk_gpu_window_open_shared(&o2, "gpu display smoke three", 23, own, &d3);
  if (d3) {
    CHECK(bk_gpu_window_id(d3) > id2, 58);
    CHECK(bk_gpu_canvas_blit_ex(canvas_of(d3), img, 1, 1, NULL) == BK_ERR_INVALID, 59);
    BkGpuImage *img3 = NULL;
    bk_gpu_image_new(own, px, &img3);
    CHECK(img3 != NULL && bk_gpu_canvas_blit_ex(canvas_of(d3), img3, 1, 1, NULL) == BK_OK, 60);
    CHECK(bk_gpu_window_flip(d3) == BK_OK, 61);
    bk_gpu_image_free(img3);
    bk_gpu_window_close(d3);
  } else {
    printf("note: no window on a context of its own: %s\n", last_error());
  }
  bk_gpu_context_free(own);
  bk_gpu_window_close(d2);
  bk_gpu_image_free(img);
  bk_surface_free(px);
  CHECK(bk_gpu_window_cursor(d) == BK_CURSOR_ARROW, 80);
  CHECK(bk_gpu_window_set_cursor(d, BK_CURSOR_RESIZE_NWSE) == BK_OK && bk_gpu_window_cursor(d) == 7, 81);
  CHECK(bk_gpu_window_set_cursor(d, 99) == BK_ERR_INVALID && bk_gpu_window_cursor(d) == 7, 82);
  size_t pl = 0;
  CHECK(bk_gpu_window_drop_path(d, 1, NULL, 0, &pl) == BK_ERR_INVALID, 83);
  CHECK(bk_gpu_canvas_free(cv) == BK_ERR_INVALID, 63); /* the window's: it frees it */
  CHECK(bk_gpu_window_close(d) == BK_OK && bk_gpu_window_close(d) == BK_ERR_HANDLE, 64);
  CHECK(bk_gpu_canvas_clear(cv, 0) == BK_ERR_HANDLE, 65); /* the canvas went with its window */
  CHECK(bk_gpu_window_set_cursor(NULL, 0) == BK_ERR_NULL && bk_gpu_window_cursor(NULL) == 0, 84);
  CHECK(bk_gpu_window_drop_path(NULL, 1, NULL, 0, &pl) == BK_ERR_NULL, 85);

  CHECK(bk_gpu_window_vsync(NULL) == BK_ERR_NULL && bk_gpu_window_set_vsync(NULL, 0) == BK_ERR_NULL, 36);
  CHECK(bk_gpu_window_vsync_modes(NULL, NULL, 0, &count) == BK_ERR_NULL && bk_gpu_canvas_resize(NULL, 1, 1) == BK_ERR_NULL, 37);
  CHECK(bk_gpu_window_surface_mode(NULL) == BK_ERR_NULL && bk_gpu_window_scale_factor(NULL, &scale) == BK_ERR_NULL, 38);
  CHECK(bk_gpu_window_set_min_size(NULL, 1, 1) == BK_ERR_NULL && bk_gpu_window_window_mode(NULL) == BK_ERR_NULL, 39);
  BkWindowOptions ok = bk_window_options(1, 1);
  CHECK(bk_gpu_window_open_ex(&ok, NULL, 5, &none) == BK_ERR_NULL, 40); /* a null title with a length */
  int many = run_many();
  if (many) return many;
  printf("gpu display smoke ok\n");
  return 0;
}

/* The GPU window's size, mode and vsync options from C: a canvas that follows the window's size, switching modes,
 * size limits, vsync. Needs a display and a GPU that can present to it (xvfb plus software Vulkan on Linux CI,
 * where the scale factor is 1).
 * Build: cc -Wall -Wextra -Werror -DBK_GPU -DBK_WINDOW -Iinclude tests/c/gpu_display_smoke.c -Ltarget/release
 *        -lbrightkiln */
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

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

int main(void) {
  BkWindowOptions o = bk_window_options(160, 120);
  o.vsync = 9;
  CHECK(bk_gpu_window_open_ex(&o, "x", 1) == NULL, 1);               /* refused before any window is made */
  CHECK(strstr(last_error(), "BK_VSYNC_IMMEDIATE (2)") != NULL, 2);
  o.vsync = BK_VSYNC_FIFO;
  o.window_mode = BK_WINDOW_EXCLUSIVE;
  CHECK(bk_gpu_window_open_ex(&o, "x", 1) == NULL, 3);
  CHECK(bk_gpu_window_open_ex(NULL, "x", 1) == NULL, 4);
  o.window_mode = BK_WINDOW_WINDOWED;

  o.surface = BK_SURFACE_FOLLOW;
  o.vsync = BK_VSYNC_MAILBOX;
  const char *title = "gpu display smoke";
  BkGpuWindow *d = bk_gpu_window_open_ex(&o, title, strlen(title));
  if (!d) { printf("SKIP: no GPU window: %s\n", last_error()); printf("gpu display smoke ok\n"); return 0; }
  BkGpuCanvas *cv = bk_gpu_window_canvas(d);
  double scale = 0;
  uint32_t w = 0, h = 0;
  CHECK(bk_gpu_window_scale_factor(d, &scale) == BK_OK && scale > 0, 5);
  CHECK(bk_gpu_window_window_size(d, &w, &h) == BK_OK, 6);
  CHECK(bk_gpu_canvas_width(cv) == w && bk_gpu_canvas_height(cv) == h, 7);   /* one canvas pixel per screen pixel */
  CHECK(bk_gpu_window_surface_mode(d) == BK_SURFACE_FOLLOW && bk_gpu_window_high_dpi(d) == 1, 8);

  /* Vsync: the mode asked for, or FIFO where the system lacks it; FIFO is always offered. */
  uint32_t vs[4];
  size_t nv = bk_gpu_window_vsync_modes(d, vs, 4);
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
  CHECK(bk_gpu_window_canvas(d) == cv, 18);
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
  CHECK(bk_gpu_window_video_modes(d, (uint32_t)monitors, NULL, 0) == 0, 33);
  if (monitors > 0) {
    BkMonitorInfo info;
    CHECK(bk_gpu_window_monitor_info(d, 0, &info) == BK_OK && info.height > 0, 34);
    CHECK(bk_gpu_window_set_window_mode(d, BK_WINDOW_WINDOWED, 0, NULL) == BK_OK, 35);
  }

  /* A second GPU window shares the first one's context, so an image made for one draws in the other. */
  BkSurface *px = bk_surface_new(4, 4);
  BkGpuImage *img = bk_gpu_window_image_new(d, px);
  CHECK(img != NULL, 50);
  BkWindowOptions o2 = bk_window_options(100, 60);
  const char *title2 = "gpu display smoke two";
  BkGpuWindow *d2 = bk_gpu_window_open_ex(&o2, title2, strlen(title2));
  if (!d2) { printf("no second GPU window: %s\n", last_error()); return 51; }
  uint32_t id1 = bk_gpu_window_id(d), id2 = bk_gpu_window_id(d2);
  CHECK(id1 >= 1 && id2 > id1 && bk_gpu_window_id(NULL) == 0, 52);
  CHECK(bk_gpu_canvas_blit_ex(bk_gpu_window_canvas(d2), img, 1, 1, NULL) == BK_OK, 53);
  CHECK(bk_gpu_window_flip(d2) == BK_OK && bk_gpu_window_flip(d) == BK_OK, 54);
  for (int i = 0; i < 20; i++) {                                      /* each window gets only its own events */
    BkInputEvent x;
    while (bk_gpu_window_poll(d, &x) == 1) CHECK(x.window == id1, 55);
    while (bk_gpu_window_poll(d2, &x) == 1) CHECK(x.window == id2, 56);
  }
  /* A window on a context of its own: that image is refused there, one made on its context draws. */
  CHECK(bk_gpu_window_open_shared(&o2, "x", 1, NULL) == NULL, 57);
  BkGpuContext *own = bk_gpu_context_new();
  BkGpuWindow *d3 = own ? bk_gpu_window_open_shared(&o2, "gpu display smoke three", 23, own) : NULL;
  if (d3) {
    CHECK(bk_gpu_window_id(d3) > id2, 58);
    CHECK(bk_gpu_canvas_blit_ex(bk_gpu_window_canvas(d3), img, 1, 1, NULL) == BK_ERR_INVALID, 59);
    BkGpuImage *img3 = bk_gpu_image_new(own, px);
    CHECK(img3 != NULL && bk_gpu_canvas_blit_ex(bk_gpu_window_canvas(d3), img3, 1, 1, NULL) == BK_OK, 60);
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
  bk_gpu_window_close(d);

  CHECK(bk_gpu_window_vsync(NULL) == BK_ERR_NULL && bk_gpu_window_set_vsync(NULL, 0) == BK_ERR_NULL, 36);
  CHECK(bk_gpu_window_vsync_modes(NULL, NULL, 0) == 0 && bk_gpu_canvas_resize(NULL, 1, 1) == BK_ERR_NULL, 37);
  CHECK(bk_gpu_window_surface_mode(NULL) == BK_ERR_NULL && bk_gpu_window_scale_factor(NULL, &scale) == BK_ERR_NULL, 38);
  CHECK(bk_gpu_window_set_min_size(NULL, 1, 1) == BK_ERR_NULL && bk_gpu_window_window_mode(NULL) == BK_ERR_NULL, 39);
  BkWindowOptions ok = bk_window_options(1, 1);
  CHECK(bk_gpu_window_open_ex(&ok, NULL, 5) == NULL, 40);             /* a null title with a length */
  printf("gpu display smoke ok\n");
  return 0;
}

/* The software window's size options from C: a surface that follows the window's size, switching modes, size limits.
 * Needs a display (run under xvfb-run, where the scale factor is 1).
 * Build: cc -Wall -Wextra -Werror -DBK_WINDOW -Iinclude tests/c/display_smoke.c -Ltarget/release -lbrightkiln */
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

static const char *last_error(void) {
  static uint8_t buf[256];
  size_t n = bk_last_error_message(buf, sizeof buf - 1);
  buf[n < sizeof buf - 1 ? n : sizeof buf - 1] = 0;
  return (const char *)buf;
}

#define CHECK(c, n) do { if (!(c)) { printf("check %d failed: %s\n", n, #c); return n; } } while (0)

/* Poll until a BK_EV_RESIZED event arrives (or about 2 s pass); returns 1 if one did, with it in *out. */
static int wait_resized(BkDisplay *d, BkInputEvent *out) {
  for (int i = 0; i < 200; i++) {
    BkInputEvent e;
    while (bk_display_poll(d, &e) == 1)
      if (e.kind == BK_EV_RESIZED) { *out = e; return 1; }
    bk_display_flip(d);
    for (volatile int spin = 0; spin < 2000000; spin++) {}
  }
  return 0;
}

int main(void) {
  BkWindowOptions o = bk_window_options(200, 100);
  CHECK(o.surface == BK_SURFACE_FIXED && o.high_dpi == 1 && o.resizable == 1 && o.max_width == 0, 1);
  o.surface = 9;
  CHECK(bk_display_open_ex(&o, "x", 1) == NULL, 2);                  /* refused before any window is made */
  CHECK(strstr(last_error(), "BK_SURFACE_FOLLOW") != NULL, 3);
  CHECK(bk_display_open_ex(NULL, "x", 1) == NULL, 4);

  o.surface = BK_SURFACE_FOLLOW;
  o.min_width = 50;
  o.min_height = 40;
  const char *title = "display smoke";
  BkDisplay *d = bk_display_open_ex(&o, title, strlen(title));
  if (!d) { printf("no window: %s\n", last_error()); return 5; }
  BkSurface *s = bk_display_surface(d);
  double scale = 0;
  uint32_t w = 0, h = 0;
  CHECK(bk_display_scale_factor(d, &scale) == BK_OK && scale > 0, 6);
  CHECK(bk_display_window_size(d, &w, &h) == BK_OK, 7);
  CHECK(bk_surface_width(s) == w && bk_surface_height(s) == h, 8);  /* one surface pixel per screen pixel */
  CHECK(bk_display_surface_mode(d) == BK_SURFACE_FOLLOW && bk_display_high_dpi(d) == 1, 9);

  /* Fixed: the surface keeps its size. Then a smaller surface by hand, and back to following: resized at once,
   * with an event to say so. */
  CHECK(bk_display_set_surface_mode(d, BK_SURFACE_FIXED, 1) == BK_OK, 10);
  CHECK(bk_surface_resize(s, 20, 10) == BK_OK && bk_surface_width(s) == 20, 11);
  CHECK(bk_display_flip(d) == BK_OK, 12);                              /* a fixed surface is scaled to the window */
  CHECK(bk_display_set_surface_mode(d, BK_SURFACE_FOLLOW, 1) == BK_OK, 13);
  CHECK(bk_surface_width(s) == w && bk_surface_height(s) == h, 14);
  BkInputEvent e;
  CHECK(wait_resized(d, &e), 15);
  CHECK(e.a == (int32_t)w && e.b == (int32_t)h && e.fx == (float)scale, 16);
  CHECK(bk_display_set_surface_mode(d, 5, 1) == BK_ERR_INVALID, 17);
  CHECK(bk_display_set_surface_mode(d, BK_SURFACE_FOLLOW, 2) == BK_ERR_INVALID, 18);

  /* Limits: a maximum below the minimum is refused; a sensible one is fine. */
  CHECK(bk_display_set_max_size(d, 40, 0) == BK_ERR_INVALID, 19);
  CHECK(bk_display_set_max_size(d, 400, 300) == BK_OK, 20);
  CHECK(bk_display_set_min_size(d, 500, 0) == BK_ERR_INVALID, 21);
  CHECK(bk_display_set_resizable(d, 0) == BK_OK && bk_display_set_resizable(d, 1) == BK_OK, 22);
  CHECK(bk_display_set_size(d, 300, 150) == BK_OK, 23);
  if (wait_resized(d, &e)) {                                           /* the window system may decline */
    CHECK(bk_surface_width(s) == (uint32_t)e.a && bk_surface_height(s) == (uint32_t)e.b, 24);
  }
  bk_display_close(d);
  CHECK(bk_display_surface_mode(NULL) == BK_ERR_NULL && bk_display_scale_factor(NULL, &scale) == BK_ERR_NULL, 25);
  CHECK(bk_display_high_dpi(NULL) == BK_ERR_NULL && bk_display_window_size(NULL, &w, &h) == BK_ERR_NULL, 26);
  CHECK(bk_display_set_surface_mode(NULL, 0, 1) == BK_ERR_NULL && bk_display_set_resizable(NULL, 1) == BK_ERR_NULL, 27);
  CHECK(bk_display_set_min_size(NULL, 1, 1) == BK_ERR_NULL && bk_display_set_max_size(NULL, 1, 1) == BK_ERR_NULL, 28);
  BkWindowOptions ok = bk_window_options(1, 1);
  CHECK(bk_display_open_ex(&ok, NULL, 5) == NULL, 29);                 /* a null title with a length */
  printf("display smoke ok\n");
  return 0;
}

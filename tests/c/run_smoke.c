/* Callback main loop, from C. Build with -DBK_GPU -DBK_WINDOW against a libbrightkiln built with
 * `--features gpu`. Opens a window, so it needs a display; it skips (exit 0) when none is available.
 * Checks that frames keep coming, that a resize requested mid-loop is reported, and that the event loop can
 * be reused: a GPU window, then a software window, one after the other. */
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

typedef struct {
  int frames, resized, events;
} State;

static int32_t on_event(void *user, const BkInputEvent *e) {
  State *s = user;
  s->events++;
  if (e->kind == BK_EV_RESIZED) s->resized++;
  return e->kind != BK_EV_QUIT;
}

static int32_t on_gpu_frame(void *user, BkGpuWindow *w) {
  State *s = user;
  s->frames++;
  BkGpuCanvas *c = NULL;
  bk_gpu_window_canvas(w, &c);
  bk_gpu_canvas_clear(c, 0x102030ffu);
  bk_gpu_fill_rect(c, s->frames % 100, 10, 30, 20, 0xff0000ffu);
  if (s->frames == 3) bk_gpu_window_set_size(w, 220, 140);
  return s->frames < 25;
}

static int32_t on_sw_frame(void *user, BkDisplay *d) {
  State *s = user;
  s->frames++;
  BkSurface *surf = NULL;
  bk_display_surface(d, &surf);
  bk_surface_fill(surf, 0x102030ffu);
  bk_draw_rect(surf, s->frames % 100, 10, 30, 20, 0xff0000ffu);
  if (s->frames == 3) bk_display_set_size(d, 220, 140);
  return s->frames < 25;
}

int main(void) {
  State g = {0, 0, 0}, w = {0, 0, 0};

  BkGpuWindow *gw = NULL;
  bk_gpu_window_open(160, 120, "run smoke (gpu)", &gw);
  if (!gw) {
    char msg[256];
    size_t n = bk_last_error_message((uint8_t *)msg, sizeof msg - 1);
    msg[n < sizeof msg - 1 ? n : sizeof msg - 1] = 0;
    printf("SKIP: cannot open a GPU window (%s)\n", msg);
    return 0;
  }
  int code = bk_gpu_window_run(gw, on_event, on_gpu_frame, &g, 0);
  BkPointerState gps;
  size_t held = 9;
  if (bk_gpu_window_pointer_state(gw, &gps) != BK_OK || bk_gpu_window_pressed_keys(gw, NULL, 0, &held) != BK_OK || held != 0) return 11;
  if (bk_gpu_window_key_down(gw, BK_K_A) != 0 || bk_gpu_window_set_key_repeat(gw, 1) != BK_OK) return 12;
  if (bk_gpu_window_set_cursor_grab(gw, 9) != BK_ERR_INVALID) return 13; /* an invalid mode is refused, not ignored */
  if (bk_gpu_window_set_cursor_grab(gw, BK_GRAB_NONE) != BK_OK) return 17;
  bk_gpu_window_close(gw);
  if (code != BK_OK) return 2;
  if (bk_gpu_window_run(NULL, on_event, on_gpu_frame, &g, 0) != BK_ERR_NULL) return 3;

  BkDisplay *dw = NULL;
  bk_display_open(160, 120, "run smoke (software)", &dw);
  if (!dw) return 4;
  code = bk_display_run(dw, on_event, on_sw_frame, &w, 30);
  BkPointerState dps;
  held = 9;
  if (bk_display_pointer_state(dw, &dps) != BK_OK || bk_display_pressed_keys(dw, NULL, 0, &held) != BK_OK || held != 0) return 14;
  if (bk_display_key_down(dw, BK_K_A) != 0 || bk_display_set_cursor_visible(dw, 1) != BK_OK) return 15;
  if (bk_display_set_cursor_grab(dw, 9) != BK_ERR_INVALID) return 16;
  if (bk_display_set_cursor_grab(dw, BK_GRAB_NONE) != BK_OK || BK_GRAB_CONFINED != 1 || BK_GRAB_LOCKED != 2) return 18;
  bk_display_close(dw);
  if (code != BK_OK) return 5;

  printf("run loop ok: gpu frames=%d resized=%d events=%d | software frames=%d resized=%d events=%d\n", g.frames, g.resized,
         g.events, w.frames, w.resized, w.events);
  return (g.frames >= 25 && g.resized >= 1 && w.frames >= 25 && w.resized >= 1) ? 0 : 6;
}

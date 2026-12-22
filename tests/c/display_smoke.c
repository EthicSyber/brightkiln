/* The software window's size options from C: a surface that follows the window's size, switching modes, size limits,
 * more than one window at once (ids, events routed to the window they belong to), and one run loop drawing several.
 * Needs a display (run under xvfb-run, where the scale factor is 1).
 * Build: cc -Wall -Wextra -Werror -DBK_WINDOW -Iinclude tests/c/display_smoke.c -Ltarget/release -lbrightkiln */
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

/* One run loop driving several windows: a frame callback per extra window, the extra windows' events in the one
 * event callback, a window opened from a callback joining the loop and closing itself, the window running the loop
 * refusing to close, and every callback released exactly once. */
typedef struct {
  BkDisplay *main, *extra, *third;
  int frames, extra_frames, second_frames, third_frames, released, closed_third, run_close, bad_event;
} Many;

static void many_release(void *user) { ((Many *)user)->released++; }

/* A window's surface (0.36: given through an out pointer; the same handle every time). */
static BkSurface *surface_of(BkDisplay *d) {
  BkSurface *s = NULL;
  bk_display_surface(d, &s);
  return s;
}

static int32_t extra_frame(void *user, BkDisplay *d) {
  ((Many *)user)->extra_frames++;
  bk_surface_fill(surface_of(d), 0x005a00ffu);
  return 1;
}

static int32_t second_frame(void *user, BkDisplay *d) {
  ((Many *)user)->second_frames++;
  bk_surface_fill(surface_of(d), 0x00005affu);
  return 1;
}

static int32_t third_frame(void *user, BkDisplay *d) {
  Many *m = user;
  m->third_frames++;
  if (m->third_frames == 3) m->closed_third = bk_display_close(d) == BK_OK; /* itself: freed when this returns */
  return 1;
}

static int32_t many_event(void *user, const BkInputEvent *e) {
  Many *m = user;
  if (e->window == 0) m->bad_event = 1;                               /* every event says whose it is */
  return 1;
}

static int32_t many_frame(void *user, BkDisplay *d) {
  Many *m = user;
  m->frames++;
  bk_surface_fill(surface_of(d), 0x5a0000ffu);
  if (m->frames == 2) {                                                /* opened inside the loop */
    m->third = NULL;
    bk_display_open(60, 40, "display smoke opened in the loop", &m->third);
    if (!m->third) return 0;
    BkDisplayFrameFn f = {m, third_frame, many_release};
    bk_display_set_on_frame(m->third, &f);
  }
  if (m->frames == 4) m->run_close = bk_display_close(d);             /* refused: it runs the loop */
  if (m->frames == 20) {                                               /* replaced: the first one is released */
    BkDisplayFrameFn f = {m, second_frame, many_release};
    bk_display_set_on_frame(m->extra, &f);
  }
  return m->frames < 40;
}

static int run_many(void) {
  Many m;
  memset(&m, 0, sizeof m);
  m.main = NULL;
  bk_display_open(120, 90, "display smoke run main", &m.main);
  m.extra = NULL;
  bk_display_open(80, 60, "display smoke run extra", &m.extra);
  CHECK(m.main != NULL && m.extra != NULL, 101);
  BkDisplayFrameFn bad = {&m, NULL, many_release};
  CHECK(bk_display_set_on_frame(m.extra, &bad) == BK_ERR_INVALID && m.released == 0, 102); /* not taken */
  CHECK(bk_display_set_on_frame(NULL, &bad) == BK_ERR_NULL, 103);
  BkDisplayFrameFn f = {&m, extra_frame, many_release};
  CHECK(bk_display_set_on_frame(m.extra, &f) == BK_OK && bk_display_has_on_frame(m.extra) == 1, 104);
  CHECK(bk_display_has_on_frame(m.main) == 0 && bk_display_has_on_frame(NULL) == 0, 105);
  CHECK(bk_display_run(m.main, many_event, many_frame, &m, 60) == BK_OK, 106);
  CHECK(m.frames == 40 && m.extra_frames >= 10 && m.second_frames >= 10, 107);
  CHECK(m.extra_frames + m.second_frames <= m.frames + 4, 108);        /* at most once per frame (+ resizes) */
  CHECK(m.third_frames == 3 && m.closed_third, 109);                   /* not drawn after closing itself */
  CHECK(m.run_close == BK_ERR_INVALID && strstr(last_error(), "return 0") != NULL, 110);
  CHECK(m.released == 2 && !m.bad_event, 111);              /* the replaced callback and the third window's */
  CHECK(bk_display_set_on_frame(m.extra, NULL) == BK_OK && m.released == 3, 112);
  CHECK(bk_display_has_on_frame(m.extra) == 0, 113);
  BkDisplayFrameFn again = {&m, extra_frame, many_release};
  CHECK(bk_display_set_on_frame(m.extra, &again) == BK_OK, 114);
  CHECK(bk_display_close(m.extra) == BK_OK && m.released == 4, 115);  /* closing releases it */
  CHECK(bk_display_close(m.main) == BK_OK && bk_display_close(NULL) == BK_OK, 116);
  return 0;
}

int main(void) {
  BkWindowOptions o = bk_window_options(200, 100);
  CHECK(o.surface == BK_SURFACE_FIXED && o.high_dpi == 1 && o.resizable == 1 && o.max_width == 0, 1);
  o.surface = 9;
  BkDisplay *none = NULL;
  CHECK(bk_display_open_ex(&o, "x", 1, &none) == BK_ERR_INVALID && none == NULL, 2); /* refused before any window */
  CHECK(strstr(last_error(), "BK_SURFACE_FOLLOW") != NULL, 3);
  CHECK(bk_display_open_ex(NULL, "x", 1, &none) == BK_ERR_NULL, 4);
  CHECK(bk_display_open_ex(&o, "x", 1, NULL) == BK_ERR_NULL, 157);

  o.surface = BK_SURFACE_FOLLOW;
  o.min_width = 50;
  o.min_height = 40;
  const char *title = "display smoke";
  BkDisplay *d = NULL;
  bk_display_open_ex(&o, title, strlen(title), &d);
  if (!d) { printf("no window: %s\n", last_error()); return 5; }
  BkSurface *s = NULL;
  bk_display_surface(d, &s);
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

  /* Window modes and monitors. Under xvfb there is one monitor with one video mode and no window manager, so this
   * checks the calls and their answers' shape; switching modes for real is checked by hand. */
  int monitors = bk_display_monitor_count(d);
  CHECK(monitors >= 0, 30);
  CHECK(bk_display_window_mode(d) == BK_WINDOW_WINDOWED, 31);
  CHECK(bk_display_set_window_mode(d, 7, -1, NULL) == BK_ERR_INVALID, 32);
  CHECK(strstr(last_error(), "BK_WINDOW_EXCLUSIVE (3)") != NULL, 33);
  CHECK(bk_display_set_window_mode(d, BK_WINDOW_EXCLUSIVE, -1, NULL) == BK_ERR_INVALID, 34);
  CHECK(strstr(last_error(), "needs a video mode") != NULL, 35);
  CHECK(bk_display_set_window_mode(d, BK_WINDOW_BORDERLESS, monitors, NULL) == BK_ERR_INVALID, 36);
  CHECK(bk_display_set_window_mode(d, BK_WINDOW_BORDERLESS, -2, NULL) == BK_ERR_INVALID, 37);
  size_t count = 0;
  CHECK(bk_display_video_modes(d, (uint32_t)monitors, NULL, 0, &count) == BK_ERR_INVALID, 38); /* no such monitor */
  BkMonitorInfo info;
  CHECK(bk_display_monitor_info(d, (uint32_t)monitors, &info) == BK_ERR_INVALID, 39);
  if (monitors > 0) {
    uint32_t cur = 0;
    if (bk_display_current_monitor(d, &cur) == BK_OK) CHECK(cur < (uint32_t)monitors, 40);
    CHECK(bk_display_monitor_info(d, 0, &info) == BK_OK && info.width > 0 && info.scale > 0, 41);
    uint8_t name[64];
    size_t name_len = 0;
    CHECK(bk_display_monitor_name(d, 0, name, sizeof name, &name_len) == BK_OK && name_len < 4096, 42);
    BkVideoMode modes[64];
    size_t n = 0;
    CHECK(bk_display_video_modes(d, 0, modes, 64, &n) == BK_OK, 155);
    for (size_t i = 1; i < n && i < 64; i++)                          /* largest first */
      CHECK((uint64_t)modes[i - 1].width * modes[i - 1].height >= (uint64_t)modes[i].width * modes[i].height, 43);
    BkVideoMode bogus = {12345, 3, 32, 1000};
    CHECK(bk_display_set_window_mode(d, BK_WINDOW_EXCLUSIVE, 0, &bogus) == BK_ERR_INVALID, 44);
    CHECK(strstr(last_error(), "not one of the monitor's") != NULL, 45);
    CHECK(bk_display_set_window_mode(d, BK_WINDOW_BORDERLESS, 0, NULL) == BK_OK, 46);
    for (int i = 0; i < 5; i++) { BkInputEvent x; while (bk_display_poll(d, &x) == 1) {} bk_display_flip(d); }
    CHECK(bk_display_set_window_mode(d, BK_WINDOW_MAXIMIZED, -1, NULL) == BK_OK, 47);
    CHECK(bk_display_set_window_mode(d, BK_WINDOW_WINDOWED, -1, NULL) == BK_OK, 48);
    /* Asked for while BORDERLESS is still under way, MAXIMIZED and then WINDOWED are held; only the last is kept. */
    CHECK(bk_display_window_mode_changing(d) == 1, 128);
    for (int i = 0; i < 2000 && bk_display_window_mode_changing(d); i++) {
      BkInputEvent x;
      while (bk_display_poll(d, &x) == 1) {}
      bk_display_flip(d);
      nap_ms(5);
    }
    CHECK(bk_display_window_mode_changing(d) == 0 && bk_display_window_mode(d) == BK_WINDOW_WINDOWED, 129);
  }
  CHECK(bk_display_window_mode_changing(NULL) == 0, 130);

  /* A second window: its own id, its own events. Polling the first pumps the window system for both, and the
   * second's events wait in its own queue. */
  uint32_t id1 = bk_display_window_id(d);
  BkWindowOptions o2 = bk_window_options(120, 80);
  o2.surface = BK_SURFACE_FOLLOW;
  const char *title2 = "display smoke two";
  BkDisplay *d2 = NULL;
  bk_display_open_ex(&o2, title2, strlen(title2), &d2);
  if (!d2) { printf("no second window: %s\n", last_error()); return 60; }
  uint32_t id2 = bk_display_window_id(d2);
  CHECK(id1 >= 1 && id2 > id1 && bk_display_window_id(NULL) == 0, 61);
  CHECK(bk_display_set_surface_mode(d2, BK_SURFACE_FIXED, 1) == BK_OK, 62);
  CHECK(bk_display_set_surface_mode(d2, BK_SURFACE_FOLLOW, 1) == BK_OK, 63);  /* queues a RESIZED for d2 */
  CHECK(bk_display_set_size(d2, 150, 90) == BK_OK, 64);
  for (int i = 0; i < 100; i++) {                                     /* poll only the first window */
    BkInputEvent x;
    while (bk_display_poll(d, &x) == 1) CHECK(x.window == id1, 65);
    bk_display_flip(d);
    bk_display_flip(d2);
    for (volatile int spin = 0; spin < 1000000; spin++) {}
  }
  int seen = 0, sized = 0;
  BkInputEvent x2;
  while (bk_display_poll(d2, &x2) == 1) {
    CHECK(x2.window == id2, 66);
    if (x2.kind == BK_EV_RESIZED) {
      seen++;
      if (x2.a == 150 && x2.b == 90) sized = 1;                       /* routed while the first was polled */
    }
  }
  CHECK(seen >= 1, 67);
  if (!sized) printf("note: the window system kept the second window's size\n");
  BkSurface *s2 = NULL;
  bk_display_surface(d2, &s2);
  CHECK(s2 != s && bk_surface_width(s2) >= 1, 68);
  bk_display_close(d2);
  BkInputEvent x3;
  for (int i = 0; i < 5; i++) while (bk_display_poll(d, &x3) == 1) CHECK(x3.window == id1, 69);
  BkDisplay *d3 = NULL;
  bk_display_open(40, 30, "display smoke three", &d3);
  CHECK(d3 != NULL && bk_display_window_id(d3) > id2, 70);            /* ids are never reused */
  bk_display_close(d3);

  /* Cursor shapes, and dropped-file paths by serial (no file can be dropped here: unknown serials give 0). */
  CHECK(bk_display_cursor(d) == BK_CURSOR_ARROW, 117);
  CHECK(bk_display_set_cursor(d, BK_CURSOR_TEXT) == BK_OK && bk_display_cursor(d) == BK_CURSOR_TEXT, 118);
  CHECK(bk_display_set_cursor_visible(d, 0) == BK_OK && bk_display_cursor(d) == BK_CURSOR_TEXT, 119);
  CHECK(bk_display_set_cursor_visible(d, 1) == BK_OK, 120);
  CHECK(bk_display_set_cursor(d, 13) == BK_ERR_INVALID && strstr(last_error(), "BK_CURSOR_") != NULL, 121);
  CHECK(bk_display_set_cursor(d, BK_CURSOR_AUTO) == BK_ERR_INVALID && bk_display_cursor(d) == BK_CURSOR_TEXT, 122);
  for (uint32_t c = BK_CURSOR_ARROW; c <= BK_CURSOR_GRABBING; c++) {
    CHECK(bk_display_set_cursor(d, c) == BK_OK && bk_display_cursor(d) == c, 123);
  }
  uint8_t pb[8];
  size_t pl = 0;
  CHECK(bk_display_drop_path(d, 1, pb, sizeof pb, &pl) == BK_ERR_INVALID, 124); /* no drop kept */
  CHECK(bk_display_drop_path(d, 0, NULL, 0, &pl) == BK_ERR_INVALID && bk_display_drop_path(d, 0, NULL, 0, NULL) == BK_ERR_NULL, 150);
  CHECK(BK_EV_DROPFILE == 14 && BK_EV_DROPHOVER == 16 && BK_EV_DROPCANCEL == 17, 125);

  /* The monitors' colour profiles (0.36): none may be known here; what is given is whole. */
  uint8_t *icc = (uint8_t *)1;
  size_t icc_len = 9;
  if (bk_display_monitor_count(d) > 0) {
    CHECK(bk_display_monitor_profile(d, 0, &icc, &icc_len) == BK_OK && (icc != NULL) == (icc_len > 0), 157);
    CHECK(bk_buffer_free(icc, icc_len) == BK_OK, 158);
  }
  CHECK(bk_display_monitor_profile(d, 4000, &icc, &icc_len) == BK_ERR_INVALID && icc == NULL && icc_len == 0, 159);
  BkImgProfile *shown = NULL;
  int32_t rc = bk_display_pixel_profile(d, &shown);
  CHECK((rc == BK_OK || rc == BK_ERR_UNSUPPORTED) && (shown == NULL || bk_img_profile_free(shown) == BK_OK), 160);
  CHECK(bk_display_pixel_profile(NULL, &shown) == BK_ERR_NULL && bk_display_pixel_profile(d, NULL) == BK_ERR_NULL, 161);
  /* files dragged out: only while the button is held, and only files (0.36) */
  const char *file = "tests/c/display_smoke.c";
  size_t file_len = strlen(file);
  CHECK(bk_display_drag_files(d, &file, &file_len, 1) < 0 && *last_error(), 162);
  CHECK(bk_display_drag_files(d, NULL, NULL, 0) == BK_ERR_INVALID, 163);
  CHECK(bk_display_drag_files(d, NULL, &file_len, 1) == BK_ERR_NULL, 164);
  CHECK(bk_display_drag_files(NULL, &file, &file_len, 1) == BK_ERR_NULL, 165);

  BkSurface *ds = surface_of(d);
  CHECK(bk_surface_free(ds) == BK_ERR_INVALID, 151); /* the window's: it frees it */
  CHECK(bk_display_close(d) == BK_OK, 152);
  CHECK(bk_display_close(d) == BK_ERR_HANDLE && bk_display_set_title(d, "x") == BK_ERR_HANDLE, 153);
  CHECK(bk_surface_fill(ds, 0) == BK_ERR_HANDLE, 154); /* the surface went with its window */
  CHECK(bk_display_set_cursor(NULL, 0) == BK_ERR_NULL && bk_display_cursor(NULL) == 0, 126);
  CHECK(bk_display_drop_path(NULL, 1, NULL, 0, &pl) == BK_ERR_NULL, 127);
  CHECK(bk_display_window_mode(NULL) == BK_ERR_NULL && bk_display_monitor_count(NULL) == BK_ERR_NULL, 49);
  CHECK(bk_display_video_modes(NULL, 0, NULL, 0, &count) == BK_ERR_NULL, 50);
  CHECK(bk_display_monitor_name(NULL, 0, NULL, 0, &pl) == BK_ERR_NULL, 156);
  CHECK(bk_display_set_window_mode(NULL, 0, -1, NULL) == BK_ERR_NULL, 51);
  CHECK(bk_display_surface_mode(NULL) == BK_ERR_NULL && bk_display_scale_factor(NULL, &scale) == BK_ERR_NULL, 25);
  CHECK(bk_display_high_dpi(NULL) == BK_ERR_NULL && bk_display_window_size(NULL, &w, &h) == BK_ERR_NULL, 26);
  CHECK(bk_display_set_surface_mode(NULL, 0, 1) == BK_ERR_NULL && bk_display_set_resizable(NULL, 1) == BK_ERR_NULL, 27);
  CHECK(bk_display_set_min_size(NULL, 1, 1) == BK_ERR_NULL && bk_display_set_max_size(NULL, 1, 1) == BK_ERR_NULL, 28);
  BkWindowOptions ok = bk_window_options(1, 1);
  CHECK(bk_display_open_ex(&ok, NULL, 5, &none) == BK_ERR_NULL, 29);   /* a null title with a length */
  int many = run_many();
  if (many) return many;
  printf("display smoke ok\n");
  return 0;
}

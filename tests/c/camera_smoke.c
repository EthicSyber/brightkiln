/* The 2D camera C API from C: viewport, centre, scroll, zoom (clamped, about a point), bounds, pixel snap, origin,
 * conversions both ways, the visible area, shared edges from world_rect_to_screen, place (drawn and culled), follow
 * with a dead zone and a follow speed, a seeded shake that fades, update ignoring bad dt, and misuse (null, freed and
 * made-up handles, bad values leaving the camera unchanged).
 * Build: cc -Wall -Wextra -Werror -Iinclude tests/c/camera_smoke.c -Ltarget/release -lbrightkiln -lm */
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

#define CHECK(cond, code)                                                     \
  do {                                                                        \
    if (!(cond)) {                                                            \
      char msg[256];                                                          \
      size_t n = bk_last_error_message((uint8_t *)msg, sizeof msg - 1);       \
      msg[n < sizeof msg - 1 ? n : sizeof msg - 1] = 0;                       \
      fprintf(stderr, "check %d failed at line %d (%s)\n", code, __LINE__, msg); \
      return code;                                                            \
    }                                                                         \
  } while (0)

static BkVec2 v2(float x, float y) {
  BkVec2 v = {x, y};
  return v;
}

static BkRect rect(int32_t x, int32_t y, int32_t w, int32_t h) {
  BkRect r = {x, y, w, h};
  return r;
}

static BkAabb box(float x0, float y0, float x1, float y1) {
  BkAabb a = {{x0, y0}, {x1, y1}};
  return a;
}

int main(void) {
  BkCamera *cam = NULL;
  CHECK(bk_camera_new(rect(10, 20, 200, 100), &cam) == BK_OK && cam, 1);

  BkRect vp;
  BkVec2 p, q;
  float f;
  CHECK(bk_camera_viewport(cam, &vp) == BK_OK && vp.x == 10 && vp.y == 20 && vp.w == 200 && vp.h == 100, 2);
  /* A new camera shows world (w/2, h/2) at the viewport's middle: world and viewport agree. */
  CHECK(bk_camera_center(cam, &p) == BK_OK && p.x == 100.0f && p.y == 50.0f, 3);
  CHECK(bk_camera_world_to_screen(cam, v2(0, 0), &p) == BK_OK && p.x == 10.0f && p.y == 20.0f, 4);
  CHECK(bk_camera_origin(cam, &p) == BK_OK && p.x == 10.0f && p.y == 20.0f, 5);

  /* Scroll and centre. */
  CHECK(bk_camera_scroll(cam, v2(5, -5)) == BK_OK, 6);
  CHECK(bk_camera_center(cam, &p) == BK_OK && p.x == 105.0f && p.y == 45.0f, 7);
  CHECK(bk_camera_set_center(cam, v2(0, 0)) == BK_OK, 8);
  CHECK(bk_camera_world_to_screen(cam, v2(0, 0), &p) == BK_OK && p.x == 110.0f && p.y == 70.0f, 9);
  CHECK(bk_camera_screen_to_world(cam, v2(110, 70), &q) == BK_OK && q.x == 0.0f && q.y == 0.0f, 10);

  /* Zoom: 2 pixels per unit; clamped to the scale range; zoom about a screen point keeps the world point there. */
  CHECK(bk_camera_set_zoom(cam, 2.0f) == BK_OK && bk_camera_zoom(cam, &f) == BK_OK && f == 2.0f, 11);
  CHECK(bk_camera_world_to_screen(cam, v2(10, 0), &p) == BK_OK && p.x == 130.0f, 12);
  CHECK(bk_camera_set_zoom(cam, 1e9f) == BK_OK && bk_camera_zoom(cam, &f) == BK_OK && f == BK_MAX_SCALE, 13);
  CHECK(bk_camera_set_zoom(cam, 1.0f) == BK_OK, 14);
  CHECK(bk_camera_screen_to_world(cam, v2(150, 90), &q) == BK_OK, 15);
  CHECK(bk_camera_zoom_about(cam, v2(150, 90), 4.0f) == BK_OK, 16);
  CHECK(bk_camera_world_to_screen(cam, q, &p) == BK_OK && fabsf(p.x - 150.0f) < 1e-3f && fabsf(p.y - 90.0f) < 1e-3f,
        17);
  CHECK(bk_camera_set_zoom(cam, 1.0f) == BK_OK && bk_camera_set_center(cam, v2(0, 0)) == BK_OK, 18);

  /* Visible area, and shared edges from world_rect_to_screen at an awkward zoom. */
  BkAabb a;
  CHECK(bk_camera_visible_world(cam, &a) == BK_OK && a.min.x == -100.0f && a.min.y == -50.0f && a.max.x == 100.0f &&
            a.max.y == 50.0f,
        19);
  BkRect r1, r2;
  CHECK(bk_camera_set_zoom(cam, 1.37f) == BK_OK, 20);
  CHECK(bk_camera_world_rect_to_screen(cam, box(0, 0, 7, 7), &r1) == BK_OK, 21);
  CHECK(bk_camera_world_rect_to_screen(cam, box(7, 0, 14, 7), &r2) == BK_OK && r1.x + r1.w == r2.x, 22);
  CHECK(bk_camera_set_zoom(cam, 1.0f) == BK_OK, 23);

  /* Bounds: the view stays inside; null clears them. */
  CHECK(bk_camera_bounds(cam, &a) == 0, 24);
  BkAabb b = box(0, 0, 1000, 500);
  CHECK(bk_camera_set_bounds(cam, &b) == BK_OK, 25);
  CHECK(bk_camera_bounds(cam, &a) == 1 && a.max.x == 1000.0f && bk_camera_bounds(cam, NULL) == 1, 26);
  CHECK(bk_camera_center(cam, &p) == BK_OK && p.x == 100.0f && p.y == 50.0f, 27);
  CHECK(bk_camera_set_center(cam, v2(5000, 5000)) == BK_OK, 28);
  CHECK(bk_camera_center(cam, &p) == BK_OK && p.x == 900.0f && p.y == 450.0f, 29);
  CHECK(bk_camera_set_bounds(cam, NULL) == BK_OK && bk_camera_bounds(cam, &a) == 0, 30);
  BkAabb inside_out = box(10, 0, 0, 10);
  CHECK(bk_camera_set_bounds(cam, &inside_out) == BK_ERR_INVALID, 31);

  /* Pixel snap. */
  CHECK(bk_camera_pixel_snap(cam) == 1, 32);
  CHECK(bk_camera_set_center(cam, v2(0.3f, 0.3f)) == BK_OK, 33);
  CHECK(bk_camera_origin(cam, &p) == BK_OK && p.x == floorf(p.x) && p.y == floorf(p.y), 34);
  CHECK(bk_camera_set_pixel_snap(cam, 0) == BK_OK && bk_camera_pixel_snap(cam) == 0, 35);
  CHECK(bk_camera_origin(cam, &p) == BK_OK && p.x != floorf(p.x), 36);
  CHECK(bk_camera_set_pixel_snap(cam, 1) == BK_OK && bk_camera_set_center(cam, v2(0, 0)) == BK_OK, 37);

  /* place: zoom goes into the scale, the pivot lands on the point; far away is culled. */
  BkBlitOptions o, po;
  CHECK(bk_blit_options_init(&o) == BK_OK, 38);
  o.pivot_x = 2.0f;
  o.pivot_y = 2.0f;
  o.flags = BK_BLIT_FLIP_X;
  float x, y;
  CHECK(bk_camera_set_zoom(cam, 2.0f) == BK_OK, 39);
  CHECK(bk_camera_place(cam, 4, 4, v2(0, 0), &o, &x, &y, &po) == 1, 40);
  CHECK(x == 110.0f && y == 70.0f && po.scale_x == 2.0f && po.scale_y == 2.0f && po.flags == BK_BLIT_FLIP_X, 41);
  CHECK(bk_camera_place(cam, 4, 4, v2(0, 0), &o, &x, &y, &o) == 1 && o.scale_x == 2.0f, 42); /* in place */
  CHECK(bk_camera_place(cam, 4, 4, v2(9000, 0), NULL, &x, &y, &po) == 0, 43);
  CHECK(bk_camera_place(cam, 4, 4, v2(0, 0), NULL, NULL, &y, &po) == BK_ERR_NULL, 44);
  CHECK(bk_camera_set_zoom(cam, 1.0f) == BK_OK, 45);

  /* Follow: at once by default, with a dead zone, then at a speed. */
  CHECK(bk_camera_target(cam, &p) == 0, 46);
  CHECK(bk_camera_follow(cam, v2(300, 200)) == BK_OK && bk_camera_target(cam, &p) == 1 && p.x == 300.0f, 47);
  CHECK(bk_camera_update(cam, 1.0f / 60.0f) == BK_OK, 48);
  CHECK(bk_camera_center(cam, &p) == BK_OK && p.x == 300.0f && p.y == 200.0f, 49);
  CHECK(bk_camera_set_dead_zone(cam, v2(40, 20)) == BK_OK, 50);
  CHECK(bk_camera_dead_zone(cam, &p) == BK_OK && p.x == 40.0f && p.y == 20.0f, 51);
  CHECK(bk_camera_follow(cam, v2(310, 200)) == BK_OK && bk_camera_update(cam, 0.1f) == BK_OK, 52);
  CHECK(bk_camera_center(cam, &p) == BK_OK && p.x == 300.0f, 53); /* inside the dead zone */
  CHECK(bk_camera_set_follow_speed(cam, 5.0f) == BK_OK, 54);
  CHECK(bk_camera_follow_speed(cam, &f) == BK_OK && f == 5.0f, 55);
  CHECK(bk_camera_follow(cam, v2(360, 200)) == BK_OK && bk_camera_update(cam, 0.1f) == BK_OK, 56);
  CHECK(bk_camera_center(cam, &p) == BK_OK && p.x == 320.0f, 57); /* half of the 40 past the zone's edge */
  CHECK(bk_camera_update(cam, -1.0f) == BK_OK && bk_camera_update(cam, NAN) == BK_OK, 58);
  CHECK(bk_camera_center(cam, &p) == BK_OK && p.x == 320.0f, 59);
  CHECK(bk_camera_unfollow(cam) == BK_OK && bk_camera_target(cam, NULL) == 0, 60);

  /* Shake: seeded, fades out, the same seed gives the same offsets. */
  uint32_t seed;
  CHECK(bk_camera_set_shake_seed(cam, 7) == BK_OK && bk_camera_shake_seed(cam, &seed) == BK_OK && seed == 7, 61);
  CHECK(bk_camera_is_shaking(cam) == 0, 62);
  CHECK(bk_camera_shake(cam, 8.0f, 0.5f, 20.0f) == BK_OK && bk_camera_is_shaking(cam) == 1, 63);
  CHECK(bk_camera_update(cam, 0.05f) == BK_OK, 64);
  BkVec2 s1;
  CHECK(bk_camera_shake_offset(cam, &s1) == BK_OK && fabsf(s1.x) <= 8.0f && fabsf(s1.y) <= 8.0f, 65);
  CHECK(s1.x != 0.0f || s1.y != 0.0f, 66);
  BkCamera *twin = NULL;
  CHECK(bk_camera_new(rect(10, 20, 200, 100), &twin) == BK_OK, 67);
  CHECK(bk_camera_set_shake_seed(twin, 7) == BK_OK && bk_camera_shake(twin, 8.0f, 0.5f, 20.0f) == BK_OK, 68);
  CHECK(bk_camera_update(twin, 0.05f) == BK_OK && bk_camera_shake_offset(twin, &p) == BK_OK, 69);
  CHECK(p.x == s1.x && p.y == s1.y, 70);
  CHECK(bk_camera_update(cam, 1.0f) == BK_OK && bk_camera_is_shaking(cam) == 0, 71);
  CHECK(bk_camera_shake_offset(cam, &p) == BK_OK && p.x == 0.0f && p.y == 0.0f, 72);
  CHECK(bk_camera_shake(twin, 8.0f, 5.0f, 20.0f) == BK_OK && bk_camera_stop_shake(twin) == BK_OK, 73);
  CHECK(bk_camera_is_shaking(twin) == 0, 74);

  /* Bad values are refused and change nothing. */
  CHECK(bk_camera_center(cam, &q) == BK_OK, 75);
  CHECK(bk_camera_set_center(cam, v2(NAN, 0)) == BK_ERR_INVALID, 76);
  CHECK(bk_camera_set_center(cam, v2(1e30f, 0)) == BK_ERR_INVALID, 77);
  CHECK(bk_camera_center(cam, &p) == BK_OK && p.x == q.x && p.y == q.y, 78);
  CHECK(bk_camera_set_zoom(cam, 0.0f) == BK_ERR_INVALID && bk_camera_set_zoom(cam, INFINITY) == BK_ERR_INVALID, 79);
  CHECK(bk_camera_set_viewport(cam, rect(0, 0, 0, 10)) == BK_ERR_INVALID, 80);
  CHECK(bk_camera_set_dead_zone(cam, v2(-1, 0)) == BK_ERR_INVALID, 81);
  CHECK(bk_camera_set_follow_speed(cam, -1.0f) == BK_ERR_INVALID, 82);
  CHECK(bk_camera_shake(cam, -1.0f, 1.0f, 1.0f) == BK_ERR_INVALID, 83);
  CHECK(bk_camera_set_viewport(cam, rect(0, 0, 320, 240)) == BK_OK, 84);
  CHECK(bk_camera_viewport(cam, &vp) == BK_OK && vp.w == 320 && vp.h == 240, 85);
  BkCamera *none = NULL;
  CHECK(bk_camera_new(rect(0, 0, 10, -1), &none) == BK_ERR_INVALID && none == NULL, 86);
  CHECK(bk_camera_new(rect(0, 0, 10, 10), NULL) == BK_ERR_NULL, 87);
  CHECK(bk_camera_center(cam, NULL) == BK_ERR_NULL, 88);

  /* Handles. */
  CHECK(bk_camera_zoom(NULL, &f) == BK_ERR_NULL, 89);
  CHECK(bk_camera_zoom((BkCamera *)(uintptr_t)0x7fffff, &f) == BK_ERR_HANDLE, 90);
  CHECK(bk_camera_free(twin) == BK_OK && bk_camera_zoom(twin, &f) == BK_ERR_HANDLE, 91);
  CHECK(bk_camera_free(twin) == BK_ERR_HANDLE && bk_camera_free(NULL) == BK_OK, 92);
  CHECK(bk_camera_live_handles() == 1 && bk_camera_free(cam) == BK_OK && bk_camera_live_handles() == 0, 93);
  puts("camera C smoke test ok");
  return 0;
}

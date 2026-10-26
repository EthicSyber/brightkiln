/* The 2D collision C API from C: shape builders and checks, contacts, raycasts and casts between shapes, a grid's
 * lifecycle (ids counting up and never reused, user data, stale ids answering 0), list sizing (cap 0 asks for the
 * count; a short array gets the count in full), ignore ids, move-and-slide onto a floor with clip, and misuse
 * (null, freed and made-up handles, bad shapes).
 * Build: cc -Wall -Wextra -Werror -Iinclude tests/c/collide_smoke.c -Ltarget/release -lbrightkiln */
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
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

static int last_error_contains(const char *needle) {
  char msg[256];
  size_t n = bk_last_error_message((uint8_t *)msg, sizeof msg - 1);
  msg[n < sizeof msg - 1 ? n : sizeof msg - 1] = 0;
  return strstr(msg, needle) != NULL;
}

static BkVec2 v2(float x, float y) {
  BkVec2 v = {x, y};
  return v;
}

static int near(float a, float b) { return fabsf(a - b) < 1e-4f; }

static int shapes(void) {
  BkCollideShape a, b, c, p;
  CHECK(bk_collide_rect(0, 0, 10, 10, &a) == BK_OK, 1);
  CHECK(a.kind == BK_COLLIDE_RECT && a.count == 2 && a.points[1].x == 10.0f, 2);
  CHECK(bk_collide_rect(8, 2, 10, 10, &b) == BK_OK, 3);
  BkCollideContact k;
  CHECK(bk_collide_contact(&a, &b, &k) == 1, 4);
  CHECK(near(k.normal.x, 1) && near(k.normal.y, 0) && near(k.depth, 2) && k.point_count >= 1, 5);
  CHECK(bk_collide_overlaps(&a, &b) == 1, 6);
  CHECK(bk_collide_contact(&a, &b, NULL) == 1, 7);

  CHECK(bk_collide_circle(v2(50, 5), 4, &c) == BK_OK, 8);
  CHECK(bk_collide_overlaps(&a, &c) == 0 && bk_collide_contact(&a, &c, &k) == 0, 9);
  BkCollideRayHit rh;
  CHECK(bk_collide_raycast(&c, v2(30, 5), v2(70, 5), &rh) == 1, 10);
  CHECK(near(rh.t, 0.4f) && near(rh.point.x, 46) && near(rh.normal.x, -1) && rh.inside == 0, 11);
  CHECK(bk_collide_raycast(&c, v2(30, 50), v2(70, 50), &rh) == 0, 12);
  BkCollideCastHit ch;
  CHECK(bk_collide_cast(&a, v2(100, 0), &c, &ch) == 1, 13);
  CHECK(ch.t > 0.3f && ch.t < 0.37f && near(ch.normal.x, -1) && ch.start_overlap == 0, 14);
  CHECK(bk_collide_cast(&a, v2(0, 0), &c, &ch) == 0, 15);

  BkVec2 tri[3] = {{0, 0}, {0, 10}, {10, 0}}; /* counterclockwise on screen: kept clockwise */
  CHECK(bk_collide_polygon(tri, 3, &p) == BK_OK && p.kind == BK_COLLIDE_POLYGON && p.count == 3, 16);
  float cross = (p.points[1].x - p.points[0].x) * (p.points[2].y - p.points[1].y) -
                (p.points[1].y - p.points[0].y) * (p.points[2].x - p.points[1].x);
  CHECK(cross > 0, 17);
  CHECK(bk_collide_contains_point(&p, v2(2, 2)) == 1 && bk_collide_contains_point(&p, v2(9, 9)) == 0, 18);
  BkVec2 center;
  CHECK(bk_collide_center(&a, &center) == BK_OK && center.x == 5 && center.y == 5, 19);
  CHECK(bk_collide_translate(&a, v2(1, 2), &a) == BK_OK && a.points[0].x == 1 && a.points[0].y == 2, 20);
  CHECK(bk_collide_aabb(&c, &b) == BK_OK && b.kind == BK_COLLIDE_RECT && b.points[0].x == 46, 21);
  CHECK(bk_collide_rotated_rect(v2(0, 0), v2(4, 2), 90, &p) == BK_OK && p.count == 4, 22);
  CHECK(bk_collide_regular(v2(0, 0), 5, 6, 0, &p) == BK_OK && p.count == 6, 23);
  BkCollideShape seg;
  CHECK(bk_collide_segment(v2(0, 0), v2(10, 10), &seg) == BK_OK && seg.count == 2, 24);

  /* bad shapes */
  BkVec2 line[3] = {{0, 0}, {5, 5}, {10, 10}};
  CHECK(bk_collide_polygon(line, 3, &p) == BK_ERR_INVALID && last_error_contains("convex"), 30);
  CHECK(bk_collide_polygon(tri, 2, &p) == BK_ERR_INVALID, 31);
  CHECK(bk_collide_regular(v2(0, 0), 5, 9, 0, &p) == BK_ERR_INVALID, 32);
  CHECK(bk_collide_circle(v2(0, 0), -1, &c) == BK_ERR_INVALID, 33);
  CHECK(bk_collide_rect(NAN, 0, 1, 1, &a) == BK_ERR_INVALID, 34);
  BkCollideShape bad;
  memset(&bad, 0, sizeof bad);
  bad.kind = 9;
  CHECK(bk_collide_check(&bad) == BK_ERR_INVALID && last_error_contains("kind"), 35);
  bad.kind = BK_COLLIDE_CIRCLE;
  bad.count = 2;
  CHECK(bk_collide_check(&bad) == BK_ERR_INVALID && last_error_contains("count"), 36);
  CHECK(bk_collide_check(NULL) == BK_ERR_NULL, 37);
  CHECK(bk_collide_overlaps(&bad, &seg) == BK_ERR_INVALID, 38);
  CHECK(bk_collide_rect(0, 0, 1, 1, NULL) == BK_ERR_NULL, 39);
  return 0;
}

static int grid(void) {
  BkCollideGrid *g = NULL;
  CHECK(bk_collide_grid_new(0, &g) == BK_ERR_INVALID, 50);
  CHECK(bk_collide_grid_new(16, &g) == BK_OK && g != NULL, 51);
  size_t live = bk_collide_grid_live_handles();
  CHECK(live >= 1, 52);
  float cell = 0;
  CHECK(bk_collide_grid_cell_size(g, &cell) == BK_OK && cell == 16, 53);

  BkCollideShape a, b, c, got;
  bk_collide_rect(0, 0, 10, 10, &a);
  bk_collide_rect(5, 5, 10, 10, &b);
  bk_collide_circle(v2(100, 100), 5, &c);
  uint32_t ida = 0, idb = 0, idc = 0;
  CHECK(bk_collide_grid_insert(g, &a, 7, &ida) == BK_OK && ida == 1, 54);
  CHECK(bk_collide_grid_insert(g, &b, 8, &idb) == BK_OK && idb == 2, 55);
  CHECK(bk_collide_grid_insert(g, &c, UINT64_MAX, &idc) == BK_OK && idc == 3, 56);
  uint64_t data = 0;
  CHECK(bk_collide_grid_user_data(g, idc, &data) == 1 && data == UINT64_MAX, 57);
  CHECK(bk_collide_grid_set_user_data(g, ida, 70) == 1 && bk_collide_grid_user_data(g, ida, &data) == 1 && data == 70, 58);
  CHECK(bk_collide_grid_get(g, idb, &got) == 1 && memcmp(&got, &b, sizeof got) == 0, 59);

  /* lists: cap 0 asks for the count; a short array still gets the full count */
  size_t n = 99;
  CHECK(bk_collide_grid_ids(g, NULL, 0, &n) == BK_OK && n == 3, 60);
  uint32_t ids[3] = {0, 0, 0};
  CHECK(bk_collide_grid_ids(g, ids, 2, &n) == BK_OK && n == 3 && ids[0] == 1 && ids[1] == 2 && ids[2] == 0, 61);
  CHECK(bk_collide_grid_ids(g, NULL, 1, &n) == BK_ERR_NULL, 62);
  CHECK(bk_collide_grid_query_point(g, v2(7, 7), 0, BK_COLLIDE_ALL_LAYERS, ids, 3, &n) == BK_OK && n == 2, 63);
  CHECK(bk_collide_grid_query_point(g, v2(7, 7), ida, BK_COLLIDE_ALL_LAYERS, ids, 3, &n) == BK_OK && n == 1 && ids[0] == idb, 64);
  CHECK(bk_collide_grid_query_shape(g, &a, ida, BK_COLLIDE_ALL_LAYERS, ids, 3, &n) == BK_OK && n == 1 && ids[0] == idb, 65);
  CHECK(bk_collide_grid_query_aabb(g, 90, 90, 20, 20, ids, 3, &n) == BK_OK && n == 1 && ids[0] == idc, 66);
  BkCollidePair pairs[2];
  CHECK(bk_collide_grid_pairs(g, pairs, 2, &n) == BK_OK && n == 1 && pairs[0].a == 1 && pairs[0].b == 2, 67);
  BkCollidePairContact pc[1];
  CHECK(bk_collide_grid_contacts(g, pc, 1, &n) == BK_OK && n == 1 && near(pc[0].contact.depth, 5), 68);

  /* layers: b on layer 2 colliding only with layer 4 makes no pair with a; filters follow masks */
  uint32_t lay = 0, msk = 0;
  CHECK(bk_collide_grid_layers(g, idb, &lay, &msk) == 1 && lay == BK_COLLIDE_DEFAULT_LAYER &&
            msk == BK_COLLIDE_ALL_LAYERS,
        110);
  CHECK(bk_collide_grid_set_layers(g, idb, 2, 4) == 1 && bk_collide_grid_layers(g, idb, NULL, &msk) == 1 && msk == 4,
        111);
  CHECK(bk_collide_grid_pairs(g, pairs, 2, &n) == BK_OK && n == 0, 112);
  CHECK(bk_collide_grid_query_point(g, v2(7, 7), 0, 2, ids, 3, &n) == BK_OK && n == 1 && ids[0] == idb, 113);
  CHECK(bk_collide_grid_query_point(g, v2(7, 7), idb, BK_COLLIDE_ALL_LAYERS, ids, 3, &n) == BK_OK && n == 0, 114);
  CHECK(bk_collide_grid_set_layers(g, 999, 1, 1) == 0 && bk_collide_grid_layers(g, 999, NULL, NULL) == 0, 115);
  CHECK(bk_collide_grid_set_layers(g, idb, BK_COLLIDE_DEFAULT_LAYER, BK_COLLIDE_ALL_LAYERS) == 1, 116);

  uint32_t hid = 0;
  BkCollideRayHit rh;
  CHECK(bk_collide_grid_raycast(g, v2(-20, 7), v2(200, 7), 0, BK_COLLIDE_ALL_LAYERS, &hid, &rh) == 1 && hid == ida, 69);
  CHECK(bk_collide_grid_raycast(g, v2(-20, 7), v2(200, 7), ida, BK_COLLIDE_ALL_LAYERS, &hid, &rh) == 1 && hid == idb, 70);
  BkCollideShape probe;
  bk_collide_circle(v2(100, 50), 5, &probe);
  BkCollideCastHit ch;
  CHECK(bk_collide_grid_cast(g, &probe, v2(0, 100), 0, BK_COLLIDE_ALL_LAYERS, &hid, &ch) == 1 && hid == idc && near(ch.normal.y, -1), 71);
  CHECK(bk_collide_grid_cast(g, &probe, v2(0, 100), idc, BK_COLLIDE_ALL_LAYERS, NULL, NULL) == 0, 72);

  /* stale and unknown ids answer 0, not an error; ids are never reused */
  CHECK(bk_collide_grid_remove(g, ida, &got) == 1 && memcmp(&got, &a, sizeof got) == 0, 73);
  CHECK(bk_collide_grid_remove(g, ida, NULL) == 0 && bk_collide_grid_get(g, ida, NULL) == 0, 74);
  CHECK(bk_collide_grid_set_shape(g, ida, &a) == 0 && bk_collide_grid_translate(g, ida, v2(1, 1)) == 0, 75);
  CHECK(bk_collide_grid_user_data(g, 0, &data) == 0 && bk_collide_grid_set_user_data(g, 999, 1) == 0, 76);
  CHECK(bk_collide_grid_translate(g, idb, v2(100, 0)) == 1 && bk_collide_grid_get(g, idb, &got) == 1 &&
            got.points[0].x == 105,
        77);
  CHECK(bk_collide_grid_set_shape(g, idb, &a) == 1, 78);
  CHECK(bk_collide_grid_clear(g) == BK_OK && bk_collide_grid_len(g, &n) == BK_OK && n == 0, 79);
  CHECK(bk_collide_grid_insert(g, &a, 0, &ida) == BK_OK && ida == 4, 80);

  /* move-and-slide onto a floor */
  BkCollideShape floor, body;
  bk_collide_rect(-100, 50, 200, 10, &floor);
  CHECK(bk_collide_grid_insert(g, &floor, 0, &idb) == BK_OK, 81);
  bk_collide_circle(v2(0, 20), 10, &body);
  BkSlideOptions o;
  CHECK(bk_collide_slide_defaults(&o) == BK_OK && o.max_iterations == 4 && o.up.y == -1 && o.floor_max_angle == 45, 82);
  BkSlideResult r;
  BkSlideHit hits[8];
  CHECK(bk_collide_grid_move_and_slide(g, &body, v2(20, 100), &o, ida, BK_COLLIDE_ALL_LAYERS, &r, hits, 8, &n) == BK_OK, 83);
  CHECK(r.on_floor == 1 && r.has_floor_normal == 1 && near(r.floor_normal.y, -1) && n >= 1 && hits[0].id == idb, 84);
  CHECK(r.position.y < 40.0f && r.position.y > 39.9f && fabsf(r.position.x - 20) < 0.05f, 85);
  CHECK(bk_collide_grid_move_and_slide(g, &body, v2(20, 100), NULL, ida, BK_COLLIDE_ALL_LAYERS, &r, NULL, 0, &n) == BK_OK && n >= 1, 86);
  BkVec2 vel;
  CHECK(bk_collide_clip(hits, n, v2(3, 9), &vel) == BK_OK && near(vel.x, 3) && near(vel.y, 0), 87);
  o.skin = -1;
  CHECK(bk_collide_grid_move_and_slide(g, &body, v2(0, 1), &o, 0, BK_COLLIDE_ALL_LAYERS, &r, hits, 8, &n) == BK_ERR_INVALID, 88);

  /* handles */
  CHECK(bk_collide_grid_free(g) == BK_OK && bk_collide_grid_live_handles() == live - 1, 90);
  CHECK(bk_collide_grid_free(g) == BK_ERR_HANDLE, 91);
  CHECK(bk_collide_grid_len(g, &n) == BK_ERR_HANDLE && last_error_contains("live grid handle"), 92);
  CHECK(bk_collide_grid_len((BkCollideGrid *)(uintptr_t)12345, &n) == BK_ERR_HANDLE, 93);
  CHECK(bk_collide_grid_len(NULL, &n) == BK_ERR_NULL, 94);
  CHECK(bk_collide_grid_free(NULL) == BK_OK, 95);
  return 0;
}

int main(void) {
  int r = shapes();
  if (r) return r;
  r = grid();
  if (r) return r;
  printf("collide C ABI smoke test passed\n");
  return 0;
}

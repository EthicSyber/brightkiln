/* The rigid-body world C API from C: defaults, adding bodies, a crate falling onto a floor and resting, contacts and
 * begin events, a sensor pickup, layers, accessors answering 0 for unknown ids and wrong kinds, a kinematic slide,
 * settings, and misuse (null, freed and made-up handles, bad definitions).
 * Build: cc -Wall -Wextra -Werror -Iinclude tests/c/physics_smoke.c -Ltarget/release -lbrightkiln -lm */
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

int main(void) {
  BkPhysicsWorld *w = NULL;
  CHECK(bk_physics_world_new(64.0f, &w) == BK_OK && w, 1);

  BkCollideShape floor_shape, crate_shape, coin_shape;
  CHECK(bk_collide_rect(0, 200, 400, 20, &floor_shape) == BK_OK, 2);
  CHECK(bk_collide_rect(100, 0, 20, 20, &crate_shape) == BK_OK, 3);
  CHECK(bk_collide_circle(v2(300, 190), 8, &coin_shape) == BK_OK, 4);

  BkBodyDef def;
  uint32_t floor_id = 0, crate = 0, coin = 0;
  CHECK(bk_body_def_defaults(&def, BK_BODY_STATIC, &floor_shape) == BK_OK, 5);
  CHECK(def.friction == 0.5f && def.mask == BK_COLLIDE_ALL_LAYERS && def.layer == BK_COLLIDE_DEFAULT_LAYER, 6);
  CHECK(bk_physics_world_add(w, &def, &floor_id) == BK_OK && floor_id == 1, 7);
  CHECK(bk_body_def_defaults(&def, BK_BODY_DYNAMIC, &crate_shape) == BK_OK, 8);
  def.user_data = 42;
  CHECK(bk_physics_world_add(w, &def, &crate) == BK_OK && crate == 2, 9);
  CHECK(bk_body_def_defaults(&def, BK_BODY_STATIC, &coin_shape) == BK_OK, 10);
  def.sensor = 1;
  def.layer = 4;
  CHECK(bk_physics_world_add(w, &def, &coin) == BK_OK && coin == 3, 11);

  /* The crate falls and rests on the floor; the static sensor touches only the static floor, which is no pair. */
  uint32_t substeps = 0, began = 0;
  for (int i = 0; i < 120; i++) {
    CHECK(bk_physics_world_step(w, 1.0f / 60.0f, &substeps) == BK_OK, 12);
    BkContactEvent ev[4];
    size_t n = 0;
    CHECK(bk_physics_world_events(w, ev, 4, &n) == BK_OK, 13);
    for (size_t k = 0; k < n && k < 4; k++) {
      if (ev[k].begin) began++;
    }
  }
  BkVec2 p;
  CHECK(bk_physics_world_position(w, crate, &p) == 1 && fabsf(p.y - 190.0f) < 1.0f && fabsf(p.x - 110.0f) < 0.01f, 14);
  CHECK(began == 1, 15);
  BkBodyContact k[2];
  size_t count = 0;
  CHECK(bk_physics_world_contacts(w, NULL, 0, &count) == BK_OK && count == 1, 16);
  CHECK(bk_physics_world_contacts(w, k, 2, &count) == BK_OK, 17);
  CHECK(k[0].a == floor_id && k[0].b == crate && k[0].contact.normal.y < -0.99f && k[0].normal_impulse > 0, 18);
  uint64_t data = 0;
  CHECK(bk_physics_world_user_data(w, crate, &data) == 1 && data == 42, 19);

  /* Slide the crate right into the coin's spot: the sensor gets a begin event; with a mask leaving out layer 4 it
   * would not. */
  CHECK(bk_physics_world_set_position(w, crate, v2(300, 190)) == 1, 20);
  CHECK(bk_physics_world_step_once(w) == BK_OK, 21);
  BkContactEvent ev[4];
  CHECK(bk_physics_world_events(w, ev, 4, &count) == BK_OK, 22);
  int coin_began = 0;
  for (size_t i = 0; i < count && i < 4; i++) {
    if (ev[i].a == crate && ev[i].b == coin && ev[i].begin) coin_began = 1;
  }
  CHECK(coin_began, 23);
  uint32_t ids[4];
  CHECK(bk_physics_world_query_point(w, v2(300, 190), 0, 4, ids, 4, &count) == BK_OK && count == 1 && ids[0] == coin, 24);

  /* Accessors: unknown ids and wrong kinds answer 0; bad values are invalid. */
  CHECK(bk_physics_world_position(w, 99, &p) == 0, 25);
  CHECK(bk_physics_world_set_velocity(w, floor_id, v2(1, 0)) == 0, 26);
  CHECK(bk_physics_world_apply_impulse(w, crate, v2(10, 0)) == 1, 27);
  CHECK(bk_physics_world_set_mass(w, crate, -1.0f) == BK_ERR_INVALID, 28);
  CHECK(bk_physics_world_set_velocity(w, crate, v2(NAN, 0)) == BK_ERR_INVALID, 29);
  float mass = 0;
  CHECK(bk_physics_world_mass(w, crate, &mass) == 1 && fabsf(mass - 400.0f) < 0.01f, 30);
  CHECK(bk_physics_world_mass(w, floor_id, &mass) == 1 && mass == 0.0f, 31);

  /* A kinematic box slides down onto the floor, passing through itself. */
  BkCollideShape box;
  uint32_t player = 0;
  CHECK(bk_collide_rect(20, 100, 20, 20, &box) == BK_OK, 32);
  CHECK(bk_body_def_defaults(&def, BK_BODY_KINEMATIC, &box) == BK_OK, 33);
  CHECK(bk_physics_world_add(w, &def, &player) == BK_OK, 34);
  BkSlideResult r;
  BkSlideHit hits[4];
  CHECK(bk_physics_world_move_and_slide(w, player, v2(0, 200), NULL, BK_COLLIDE_ALL_LAYERS, &r, hits, 4, &count) == 1, 35);
  CHECK(r.on_floor && count == 1 && hits[0].id == floor_id && fabsf(r.delta.y - 80.0f) < 0.1f, 36);
  CHECK(bk_physics_world_move_and_slide(w, 77, v2(0, 1), NULL, BK_COLLIDE_ALL_LAYERS, &r, hits, 4, &count) == 0, 37);

  /* Settings change all at once or not at all. */
  BkPhysicsSettings s;
  CHECK(bk_physics_world_settings(w, &s) == BK_OK && s.gravity.y == 980.0f && s.max_substeps == 8, 38);
  s.fixed_step = -1;
  CHECK(bk_physics_world_set_settings(w, &s) == BK_ERR_INVALID, 39);
  CHECK(bk_physics_world_set_gravity(w, v2(0, 0)) == BK_OK, 40);

  /* Bad definitions and removal. */
  BkCollideShape seg;
  CHECK(bk_collide_segment(v2(0, 0), v2(10, 0), &seg) == BK_OK, 41);
  CHECK(bk_body_def_defaults(&def, BK_BODY_DYNAMIC, &seg) == BK_OK, 42);
  CHECK(bk_physics_world_add(w, &def, NULL) == BK_ERR_INVALID, 43); /* a dynamic segment needs a mass */
  def.mass = 1;
  CHECK(bk_physics_world_add(w, &def, NULL) == BK_OK, 44);
  def.kind = 9;
  CHECK(bk_physics_world_add(w, &def, NULL) == BK_ERR_INVALID, 45);
  CHECK(bk_physics_world_remove(w, coin, NULL) == 1 && bk_physics_world_remove(w, coin, NULL) == 0, 46);
  size_t len = 0;
  CHECK(bk_physics_world_len(w, &len) == BK_OK && len == 4, 47);

  /* Handles. */
  CHECK(bk_physics_world_live_handles() == 1, 48);
  CHECK(bk_physics_world_free(w) == BK_OK, 49);
  CHECK(bk_physics_world_free(w) == BK_ERR_HANDLE, 50);
  CHECK(bk_physics_world_step_once(w) == BK_ERR_HANDLE, 51);
  CHECK(bk_physics_world_step_once(NULL) == BK_ERR_NULL, 52);
  CHECK(bk_physics_world_free(NULL) == BK_OK, 53);
  CHECK(bk_physics_world_live_handles() == 0, 54);
  printf("physics smoke test passed\n");
  return 0;
}

/* Tile collision and parallax from C: a collider built from a tile layer (solid frames, ids, any, a C predicate),
 * its rectangles, syncing into a grid and a world, invalidating and rebuilding one chunk, detaching, the one-target
 * rule, a freed target being forgotten, bk_camera_parallax, and misuse.
 * Build: cc -Wall -Wextra -Werror -Iinclude tests/c/tilecollide_smoke.c -Ltarget/release -lbrightkiln -lm */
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

static int calls;

/* Solid: ids 1 and 2 (frames 0 and 1), not flipped. */
static int32_t solid_low(uint32_t id, void *user) {
  ++*(int *)user;
  return id == 1 || id == 2;
}

int main(void) {
  /* A 12 x 4 level of 8-unit cells: a floor and a pillar. */
  BkTileLayer *layer = NULL;
  CHECK(bk_tile_layer_new(12, 4, 8.0f, 8.0f, &layer) == BK_OK, 1);
  CHECK(bk_tile_layer_fill_rect(layer, 0, 3, 12, 1, 1) == BK_OK, 2);
  CHECK(bk_tile_layer_fill_rect(layer, 2, 1, 1, 2, 2) == BK_OK, 3);

  uint32_t frames[] = {0, 1};
  BkTileCollider *walls = NULL;
  CHECK(bk_tile_collider_new(layer, BK_TILE_SOLID_FRAMES, frames, 2, 0, &walls) == BK_OK, 4);
  BkAabb rects[8];
  size_t n = 0;
  CHECK(bk_tile_collider_rects(walls, rects, 8, &n) == BK_OK && n == 3, 5);
  /* The pillar grows down through the floor; the floor's run starts left of it. */
  CHECK(rects[0].min.x == 16.0f && rects[0].min.y == 8.0f && rects[0].max.y == 32.0f, 6);
  CHECK(rects[1].min.x == 0.0f && rects[1].max.x == 16.0f, 7);
  size_t total = 0;
  CHECK(bk_tile_collider_rects(walls, NULL, 0, &total) == BK_OK && total == 3, 8);

  /* Chunks of 4: the floor splits at x = 32 and 64. */
  CHECK(bk_tile_collider_free(walls) == BK_OK, 9);
  CHECK(bk_tile_collider_new(layer, BK_TILE_SOLID_ANY, NULL, 0, 4, &walls) == BK_OK, 10);
  uint32_t chunk = 0;
  CHECK(bk_tile_collider_chunk(walls, &chunk) == BK_OK && chunk == 4, 11);

  /* Into a world as static bodies, with options. */
  BkPhysicsWorld *world = NULL;
  CHECK(bk_physics_world_new(16.0f, &world) == BK_OK, 12);
  BkTileBodyOptions opts;
  CHECK(bk_tile_body_options_default(&opts) == BK_OK && opts.friction == 0.5f && opts.layer == 1, 13);
  opts.user_data = 42;
  CHECK(bk_tile_collider_sync_world(walls, layer, world, &opts) == BK_OK, 14);
  size_t bodies = 0;
  CHECK(bk_physics_world_len(world, &bodies) == BK_OK && bodies == 5, 15);
  uint32_t ids[8];
  CHECK(bk_tile_collider_ids(walls, ids, 8, &n) == BK_OK && n == 5, 16);
  CHECK(bk_tile_collider_owns(walls, ids[0]) == 1 && bk_tile_collider_owns(walls, 0) == 0, 17);

  /* Break the floor under x = 9: only the last chunk changes; the first body keeps its id. */
  CHECK(bk_tile_layer_set(layer, 9, 3, 0) == BK_OK, 18);
  CHECK(bk_tile_collider_invalidate(walls, 9, 3, 1, 1) == BK_OK, 19);
  size_t changed = 0;
  CHECK(bk_tile_collider_rebuild(walls, layer, &changed) == BK_OK && changed == 1, 20);
  CHECK(bk_tile_collider_sync_world(walls, layer, world, &opts) == BK_OK, 21);
  uint32_t after[8];
  CHECK(bk_tile_collider_ids(walls, after, 8, &n) == BK_OK && n == 6 && after[0] == ids[0], 22);

  /* One target at a time. */
  BkCollideGrid *grid = NULL;
  CHECK(bk_collide_grid_new(16.0f, &grid) == BK_OK, 23);
  CHECK(bk_tile_collider_sync_grid(walls, layer, grid, NULL) == BK_ERR_INVALID, 24);
  CHECK(bk_tile_collider_detach_grid(walls, grid) == BK_ERR_INVALID, 25);
  CHECK(bk_tile_collider_detach_world(walls, world) == BK_OK, 26);
  CHECK(bk_physics_world_len(world, &bodies) == BK_OK && bodies == 0, 27);
  CHECK(bk_tile_collider_sync_grid(walls, layer, grid, NULL) == BK_OK, 28);
  size_t shapes = 0;
  CHECK(bk_collide_grid_len(grid, &shapes) == BK_OK && shapes == 6, 29);

  /* A freed grid is forgotten: the next sync goes to a fresh one. */
  CHECK(bk_collide_grid_free(grid) == BK_OK, 30);
  CHECK(bk_collide_grid_new(16.0f, &grid) == BK_OK, 31);
  CHECK(bk_tile_collider_sync_grid(walls, layer, grid, NULL) == BK_OK, 32);
  CHECK(bk_collide_grid_len(grid, &shapes) == BK_OK && shapes == 6, 33);

  /* A C predicate, asked once per distinct id; exact ids. */
  CHECK(bk_tile_collider_set_solid_fn(walls, solid_low, &calls) == BK_OK, 34);
  CHECK(bk_tile_collider_sync_grid(walls, layer, grid, NULL) == BK_OK && calls == 2, 35);
  uint32_t only_pillar[] = {2};
  CHECK(bk_tile_collider_set_solid(walls, BK_TILE_SOLID_IDS, only_pillar, 1) == BK_OK, 36);
  CHECK(bk_tile_collider_sync_grid(walls, layer, grid, NULL) == BK_OK, 37);
  CHECK(bk_collide_grid_len(grid, &shapes) == BK_OK && shapes == 1, 38);

  /* Misuse. */
  BkTileCollider *bad = NULL;
  CHECK(bk_tile_collider_new(layer, 9, NULL, 0, 4, &bad) == BK_ERR_INVALID, 39);
  CHECK(bk_tile_collider_new(layer, BK_TILE_SOLID_IDS, NULL, 3, 4, &bad) == BK_ERR_NULL, 40);
  CHECK(bk_tile_collider_new_fn(layer, NULL, NULL, 4, &bad) == BK_ERR_NULL, 41);
  CHECK(bk_tile_collider_new(NULL, BK_TILE_SOLID_ANY, NULL, 0, 4, &bad) == BK_ERR_NULL, 42);
  opts.friction = -1.0f;
  CHECK(bk_tile_collider_sync_grid(walls, layer, grid, &opts) == BK_ERR_INVALID, 43);
  CHECK(bk_tile_collider_rects(walls, NULL, 2, &n) == BK_ERR_NULL, 44);

  /* Parallax: half speed across, into another camera handle (or itself). */
  BkRect vp = {0, 0, 200, 100};
  BkCamera *cam = NULL, *far = NULL;
  CHECK(bk_camera_new(vp, &cam) == BK_OK && bk_camera_new(vp, &far) == BK_OK, 45);
  BkVec2 c = {400.0f, 50.0f};
  CHECK(bk_camera_set_center(cam, c) == BK_OK, 46);
  CHECK(bk_camera_parallax(far, cam, 0.5f, 1.0f) == BK_OK, 47);
  BkVec2 got;
  CHECK(bk_camera_center(far, &got) == BK_OK && got.x == 200.0f && got.y == 50.0f, 48);
  CHECK(bk_camera_parallax(far, cam, -1.0f, 1.0f) == BK_ERR_INVALID, 49);
  CHECK(bk_camera_center(far, &got) == BK_OK && got.x == 200.0f, 50);
  CHECK(bk_camera_parallax(cam, cam, 0.0f, 0.0f) == BK_OK, 51);
  CHECK(bk_camera_center(cam, &got) == BK_OK && got.x == 0.0f && got.y == 0.0f, 52);

  CHECK(bk_camera_free(cam) == BK_OK && bk_camera_free(far) == BK_OK, 53);
  CHECK(bk_tile_collider_free(walls) == BK_OK && bk_tile_collider_free(walls) == BK_ERR_HANDLE, 54);
  CHECK(bk_tile_collider_live_handles() == 0, 55);
  CHECK(bk_collide_grid_free(grid) == BK_OK && bk_physics_world_free(world) == BK_OK, 56);
  CHECK(bk_tile_layer_free(layer) == BK_OK, 57);
  printf("tile collision C smoke test ok\n");
  return 0;
}

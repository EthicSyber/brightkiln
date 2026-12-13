/* The particle C API from C: the seeded BkRng, configs (init, validate, colour stops), emitters (bursts, rate,
 * duration, position and angle, local space, replay from a saved generator state, reading particles out, dropping),
 * particle sets (spawn, add, views of emitters in a set, one-shots removing themselves, remove), tint and additive
 * blend in BkBlitOptions, drawing solid and sprite particles onto a software surface with and without a camera, the
 * same on a GPU canvas when built with -DBK_GPU (skipped if there is no GPU), preset text, collision with a grid, a
 * tile collider and a physics world, and misuse.
 * Build: cc -Wall -Wextra -Werror -Iinclude tests/c/particles_smoke.c -Ltarget/release -lbrightkiln -lm
 * (add -DBK_GPU for the GPU part, with a library built with --features gpu). */
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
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

#define BLACK 0x000000FFu
#define WHITE 0xFFFFFFFFu

static BkVec2 v2(float x, float y) {
  BkVec2 v = {x, y};
  return v;
}

static uint32_t px(const BkSurface *s, int x, int y) {
  uint32_t c = 0;
  bk_surface_get_pixel(s, x, y, &c);
  return c;
}

/* A still particle config: `burst` particles at the emitter, no speed, size 4, one colour, long life. */
static BkEmitterConfig still(uint32_t burst, uint32_t color) {
  BkEmitterConfig c;
  bk_emitter_config_init(&c);
  c.rate = 0.0f;
  c.burst = burst;
  c.speed.min = c.speed.max = 0.0f;
  c.life.min = c.life.max = 10.0f;
  c.colors[0] = color;
  c.color_count = 1;
  return c;
}

static int rng_and_config(void) {
  BkRng a, b;
  CHECK(bk_rng_init(&a, 7) == BK_OK && bk_rng_init(&b, 7) == BK_OK, 1);
  uint32_t x = 0, y = 0;
  float f = 0.0f;
  CHECK(bk_rng_next_u32(&a, &x) == BK_OK && bk_rng_next_u32(&b, &y) == BK_OK && x == y, 2);
  BkRng saved = a;
  CHECK(bk_rng_next_f32(&a, &f) == BK_OK && f >= 0.0f && f < 1.0f, 3);
  float g = 0.0f;
  CHECK(bk_rng_next_f32(&saved, &g) == BK_OK && g == f, 4); /* a copy replays */
  CHECK(bk_rng_range(&a, -1.0f, 1.0f, &f) == BK_OK && f >= -1.0f && f < 1.0f, 5);
  CHECK(bk_rng_below(&a, 6, &x) == BK_OK && x < 6, 6);
  CHECK(bk_rng_below(&a, 0, &x) == BK_OK && x == 0, 7);
  CHECK(bk_rng_chance(&a, 1.0f) == 1 && bk_rng_chance(&a, 0.0f) == 0, 8);
  uint32_t before = a.state;
  CHECK(bk_rng_chance(&a, NAN) == BK_ERR_INVALID && bk_rng_range(&a, 0.0f, INFINITY, &f) == BK_ERR_INVALID, 9);
  CHECK(a.state == before, 10);
  CHECK(bk_rng_init(NULL, 1) == BK_ERR_NULL && bk_rng_next_u32(&a, NULL) == BK_ERR_NULL, 11);

  BkEmitterConfig c;
  CHECK(bk_emitter_config_init(&c) == BK_OK && bk_emitter_config_validate(&c) == BK_OK, 12);
  CHECK(c.rate == 10.0f && c.max_particles == 256 && c.direction == 270.0f && c.colors[0] == WHITE, 13);
  CHECK(c.shape == BK_SPAWN_POINT && c.space == BK_SPACE_WORLD && c.color_count == 1, 14);
  c.colors[0] = 0xFFC800FFu;
  c.colors[1] = 0xFF000000u;
  c.color_count = 2;
  uint32_t mid = 0;
  CHECK(bk_emitter_config_color_at(&c, 0.5f, &mid) == BK_OK && mid == 0xFF640080u, 15);
  BkEmitterConfig bad = c;
  bad.spread = 400.0f;
  CHECK(bk_emitter_config_validate(&bad) == BK_ERR_INVALID, 16);
  bad = c;
  bad.life.min = 2.0f; /* above max */
  CHECK(bk_emitter_config_validate(&bad) == BK_ERR_INVALID, 17);
  bad = c;
  bad.shape = 99;
  CHECK(bk_emitter_config_validate(&bad) == BK_ERR_INVALID, 18);
  bad = c;
  bad.color_count = BK_MAX_COLOR_STOPS + 1;
  CHECK(bk_emitter_config_validate(&bad) == BK_ERR_INVALID, 19);
  bad = c;
  bad.max_particles = BK_MAX_PARTICLES + 1;
  CHECK(bk_emitter_config_validate(&bad) == BK_ERR_INVALID, 20);
  CHECK(bk_emitter_config_validate(NULL) == BK_ERR_NULL, 21);
  return 0;
}

static int emitters(void) {
  BkEmitterConfig c = still(5, WHITE);
  BkEmitter *e = NULL;
  CHECK(bk_emitter_new(&c, 3, &e) == BK_OK && e, 30);
  CHECK(bk_emitter_is_emitting(e) == 0 && bk_emitter_is_done(e) == 1, 31);
  CHECK(bk_emitter_set_position(e, v2(10.0f, 20.0f)) == BK_OK, 32);
  CHECK(bk_emitter_start(e) == BK_OK && bk_emitter_is_emitting(e) == 1, 33);
  size_t n = 0;
  CHECK(bk_emitter_count(e, &n) == BK_OK && n == 5, 34);
  BkParticle ps[8];
  CHECK(bk_emitter_particles(e, ps, 2, &n) == BK_OK && n == 5, 35); /* count is the full number */
  CHECK(ps[0].pos.x == 10.0f && ps[0].pos.y == 20.0f && ps[0].color == WHITE && ps[0].size == 4.0f, 36);
  CHECK(bk_emitter_particles(e, NULL, 0, &n) == BK_OK && n == 5, 37);
  CHECK(bk_emitter_particles(e, NULL, 1, &n) == BK_ERR_NULL, 38);

  /* Local space carries live particles along; angle and rng state round-trip. */
  c.space = BK_SPACE_LOCAL;
  CHECK(bk_emitter_set_config(e, &c) == BK_OK, 39);
  CHECK(bk_emitter_set_position(e, v2(15.0f, 20.0f)) == BK_OK, 40);
  CHECK(bk_emitter_particles(e, ps, 8, &n) == BK_OK && ps[4].pos.x == 15.0f, 41);
  float a = 0.0f;
  CHECK(bk_emitter_set_angle(e, 45.0f) == BK_OK && bk_emitter_angle(e, &a) == BK_OK && a == 45.0f, 42);
  CHECK(bk_emitter_set_angle(e, NAN) == BK_ERR_INVALID && bk_emitter_set_position(e, v2(NAN, 0)) == BK_ERR_INVALID, 43);
  BkVec2 p;
  CHECK(bk_emitter_position(e, &p) == BK_OK && p.x == 15.0f, 44);
  BkEmitterConfig back;
  CHECK(bk_emitter_config(e, &back) == BK_OK && memcmp(&back, &c, sizeof c) == 0, 45);

  /* Drop beyond max_particles. */
  c.max_particles = 6;
  CHECK(bk_emitter_set_config(e, &c) == BK_OK && bk_emitter_burst(e, 3) == BK_OK, 46);
  uint64_t dropped = 0;
  CHECK(bk_emitter_dropped(e, &dropped) == BK_OK && dropped == 2, 47);
  CHECK(bk_emitter_clear(e) == BK_OK && bk_emitter_count(e, &n) == BK_OK && n == 0, 48);
  CHECK(bk_emitter_stop(e) == BK_OK && bk_emitter_is_done(e) == 1, 49);
  {
    BkEmitterConfig bad = c;
    bad.drag = -1.0f;
    CHECK(bk_emitter_set_config(e, &bad) == BK_ERR_INVALID, 50);
    CHECK(bk_emitter_config(e, &back) == BK_OK && back.drag == c.drag, 51);
  }

  /* Replay: the same seed and steps give the same particles, bit for bit, and so does a saved generator state. */
  BkEmitterConfig fountain;
  bk_emitter_config_init(&fountain);
  fountain.rate = 90.0f;
  fountain.spread = 60.0f;
  fountain.speed.min = 30.0f;
  fountain.speed.max = 80.0f;
  fountain.gravity = v2(0.0f, 120.0f);
  fountain.life.min = 0.5f;
  BkEmitter *f1 = NULL, *f2 = NULL;
  CHECK(bk_emitter_new(&fountain, 99, &f1) == BK_OK && bk_emitter_new(&fountain, 99, &f2) == BK_OK, 52);
  bk_emitter_start(f1);
  bk_emitter_start(f2);
  for (int i = 0; i < 40; i++) {
    bk_emitter_update(f1, 1.0f / 60.0f);
    bk_emitter_update(f2, 1.0f / 60.0f);
  }
  BkParticle a1[256], a2[256];
  size_t n1 = 0, n2 = 0;
  CHECK(bk_emitter_particles(f1, a1, 256, &n1) == BK_OK && bk_emitter_particles(f2, a2, 256, &n2) == BK_OK, 53);
  CHECK(n1 == n2 && n1 > 30 && memcmp(a1, a2, n1 * sizeof a1[0]) == 0, 54);
  float prog = -1.0f;
  CHECK(bk_particle_progress(&a1[0], &prog) == BK_OK && prog > 0.0f && prog < 1.0f, 55);
  BkEmitter *copy = NULL;
  CHECK(bk_emitter_clone(f1, &copy) == BK_OK, 56);
  uint32_t st = 0;
  CHECK(bk_emitter_rng_state(f1, &st) == BK_OK, 57);
  bk_emitter_update(f1, 0.1f);
  bk_emitter_update(copy, 0.1f);
  CHECK(bk_emitter_particles(f1, a1, 256, &n1) == BK_OK && bk_emitter_particles(copy, a2, 256, &n2) == BK_OK, 58);
  CHECK(n1 == n2 && memcmp(a1, a2, n1 * sizeof a1[0]) == 0, 59);
  CHECK(bk_emitter_set_rng_state(copy, st) == BK_OK, 60);
  bk_emitter_free(copy);
  bk_emitter_free(f1);
  bk_emitter_free(f2);

  /* Handles and misuse. */
  CHECK(bk_emitter_free(e) == BK_OK && bk_emitter_free(e) == BK_ERR_HANDLE, 61);
  CHECK(bk_emitter_start(e) == BK_ERR_HANDLE && bk_emitter_start(NULL) == BK_ERR_NULL, 62);
  CHECK(bk_emitter_free(NULL) == BK_OK, 63);
  BkEmitter *none = NULL;
  BkEmitterConfig bad = c;
  bad.rate = INFINITY;
  CHECK(bk_emitter_new(&bad, 0, &none) == BK_ERR_INVALID && !none, 64);
  CHECK(bk_emitter_new(&c, 0, NULL) == BK_ERR_NULL, 65);
  return 0;
}

static int sets(void) {
  BkParticleSet *s = NULL;
  CHECK(bk_particle_set_new(1, &s) == BK_OK && s, 70);
  BkEmitterConfig puff = still(12, WHITE);
  puff.duration = 0.01f;
  puff.life.min = puff.life.max = 0.25f;
  uint32_t one = 0, two = 0;
  CHECK(bk_particle_set_spawn(s, &puff, v2(40.0f, 60.0f), &one) == BK_OK && one == 1, 71);
  CHECK(bk_particle_set_is_one_shot(s, one) == 1 && bk_particle_set_contains(s, one) == 1, 72);

  BkEmitterConfig torch = still(0, WHITE);
  torch.rate = 30.0f;
  BkEmitter *mine = NULL;
  CHECK(bk_emitter_new(&torch, 5, &mine) == BK_OK, 73);
  CHECK(bk_particle_set_add(s, mine, &two) == BK_OK && two == 2 && bk_particle_set_is_one_shot(s, two) == 0, 74);
  size_t n = 0;
  CHECK(bk_particle_set_len(s, &n) == BK_OK && n == 2, 75);
  uint32_t ids[4];
  CHECK(bk_particle_set_ids(s, ids, 4, &n) == BK_OK && n == 2 && ids[0] == 1 && ids[1] == 2, 76);

  /* A view of the emitter in the set: start it there; the handle I added from is unchanged. */
  BkEmitter *view = NULL;
  CHECK(bk_particle_set_emitter(s, two, &view) == 1 && view, 77);
  CHECK(bk_emitter_set_position(view, v2(5.0f, 5.0f)) == BK_OK && bk_emitter_start(view) == BK_OK, 78);
  CHECK(bk_emitter_is_emitting(mine) == 0 && bk_emitter_is_emitting(view) == 1, 79);
  BkEmitter *missing = (BkEmitter *)1;
  CHECK(bk_particle_set_emitter(s, 77, &missing) == 0 && !missing, 80);
  uint32_t three = 0;
  CHECK(bk_particle_set_add(s, view, &three) == BK_OK && three == 3, 81); /* a view of the same set */

  CHECK(bk_particle_set_particle_count(s, &n) == BK_OK && n == 12, 82);
  for (int i = 0; i < 30; i++) CHECK(bk_particle_set_update(s, 1.0f / 60.0f) == BK_OK, 83);
  CHECK(bk_particle_set_contains(s, one) == 0, 84); /* the one-shot removed itself */
  BkParticle ps[64];
  CHECK(bk_particle_set_particles(s, ps, 64, &n) == BK_OK && n > 0 && ps[0].pos.x == 5.0f, 85);

  BkEmitter *taken = NULL;
  CHECK(bk_particle_set_remove(s, two, &taken) == 1 && taken, 86);
  CHECK(bk_emitter_count(view, &n) == BK_ERR_INVALID, 87); /* left the set */
  CHECK(bk_emitter_count(taken, &n) == BK_OK && n > 0, 88);
  CHECK(bk_particle_set_remove(s, two, NULL) == 0 && bk_particle_set_remove(s, three, NULL) == 1, 89);
  CHECK(bk_particle_set_clear(s) == BK_OK && bk_particle_set_len(s, &n) == BK_OK && n == 0, 90);
  uint32_t four = 0;
  CHECK(bk_particle_set_spawn(s, &puff, v2(0, 0), &four) == BK_OK && four == 4, 91); /* ids never reused */

  BkEmitter *later = NULL;
  CHECK(bk_particle_set_emitter(s, four, &later) == 1, 92);
  CHECK(bk_particle_set_free(s) == BK_OK && bk_particle_set_free(s) == BK_ERR_HANDLE, 93);
  CHECK(bk_emitter_start(later) == BK_ERR_INVALID, 94); /* its set is gone */
  CHECK(bk_particle_set_len(s, &n) == BK_ERR_HANDLE && bk_particle_set_len(NULL, &n) == BK_ERR_NULL, 95);
  CHECK(bk_particle_set_add((BkParticleSet *)mine, mine, &four) == BK_ERR_HANDLE, 96);
  bk_emitter_free(later);
  bk_emitter_free(view);
  bk_emitter_free(taken);
  bk_emitter_free(mine);
  CHECK(bk_emitter_live_handles() == 0 && bk_particle_set_live_handles() == 0, 97);
  return 0;
}

/* Draws a 4x4 red square at (8, 8) (top-left (6, 6)) and an additive 2x2 green one at (2, 2): checks the result. */
static int check_solid(const BkSurface *s) {
  CHECK(px(s, 6, 6) == 0xC80000FFu && px(s, 9, 9) == 0xC80000FFu && px(s, 10, 10) == 0x000032FFu, 111);
  CHECK(px(s, 1, 1) == 0x00FF32FFu && px(s, 3, 3) == 0x000032FFu, 112);
  return 0;
}

static int drawing(void) {
  BkSurface *dst = NULL;
  bk_surface_new(16, 16, &dst);
  CHECK(dst, 100);
  bk_surface_fill(dst, 0x000032FFu);
  BkEmitterConfig red = still(1, 0xC80000FFu);
  BkEmitter *e = NULL;
  CHECK(bk_emitter_new(&red, 0, &e) == BK_OK, 101);
  bk_emitter_set_position(e, v2(8.0f, 8.0f));
  bk_emitter_start(e);
  BkParticleStyle st;
  CHECK(bk_particle_style_init(&st) == BK_OK && st.shape == BK_PARTICLE_SQUARE && st.blend == BK_BLEND_ALPHA, 102);
  CHECK(bk_surface_draw_emitter(dst, e, &st, NULL, NULL) == BK_OK, 103);
  BkParticle green = {{2.0f, 2.0f}, {0, 0}, 0.0f, 1.0f, 2.0f, 0.0f, 0x00FF00FFu, 2.0f, 2.0f, 0.0f};
  st.blend = BK_BLEND_ADD;
  CHECK(bk_surface_draw_particles(dst, &green, 1, &st, NULL, NULL) == BK_OK, 104);
  CHECK(check_solid(dst) == 0, 105);

  /* A set and a camera: the camera at zoom 2 doubles the size and keeps drawing in its viewport. */
  BkParticleSet *set = NULL;
  uint32_t id = 0;
  CHECK(bk_particle_set_new(0, &set) == BK_OK && bk_particle_set_add(set, e, &id) == BK_OK, 106);
  BkSurface *cv = NULL;
  bk_surface_new(16, 16, &cv);
  bk_surface_fill(cv, BLACK);
  BkRect vp = {0, 0, 16, 16};
  BkCamera *cam = NULL;
  CHECK(bk_camera_new(vp, &cam) == BK_OK && bk_camera_set_zoom(cam, 2.0f) == BK_OK, 107);
  st.blend = BK_BLEND_ALPHA;
  st.shape = BK_PARTICLE_DISC;
  CHECK(bk_surface_draw_particle_set(cv, set, &st, NULL, cam) == BK_OK, 108);
  CHECK(px(cv, 8, 8) == 0xC80000FFu && px(cv, 0, 0) == BLACK, 109);

  /* Sprites: a 2x2 white image tinted by the particle colour, scaled to size 4. */
  BkSurface *img = NULL;
  bk_surface_new(2, 2, &img);
  bk_surface_fill(img, WHITE);
  bk_surface_fill(cv, BLACK);
  CHECK(bk_surface_draw_emitter(cv, e, NULL, img, NULL) == BK_OK, 110);
  CHECK(px(cv, 6, 6) == 0xC80000FFu && px(cv, 9, 9) == 0xC80000FFu && px(cv, 5, 5) == BLACK, 113);
  BkSpriteSheet sheet;
  bk_sprite_sheet_init(&sheet, 2, 2, 1, 1, 0, 0);
  st.sheet = &sheet;
  st.first = 0;
  st.frames = 4;
  CHECK(bk_surface_draw_emitter(cv, e, &st, img, NULL) == BK_OK, 114);
  BkSpriteSheet zero;
  memset(&zero, 0, sizeof zero);
  st.sheet = &zero;
  CHECK(bk_surface_draw_emitter(cv, e, &st, img, NULL) == BK_ERR_INVALID, 115);
  st.sheet = NULL;

  /* Tint and additive blend through BkBlitOptions. */
  BkBlitOptions o;
  CHECK(bk_blit_options_init(&o) == BK_OK && o.tint == WHITE && o.blend == BK_BLEND_ALPHA, 116);
  bk_surface_fill(cv, 0x000032FFu);
  o.flags = BK_BLIT_TINT;
  o.tint = 0x80FF00FFu;
  CHECK(bk_surface_blit_ex(cv, img, 0.0f, 0.0f, &o) == BK_OK && px(cv, 0, 0) == 0x80FF00FFu, 117);
  o.blend = BK_BLEND_ADD;
  CHECK(bk_surface_blit_ex(cv, img, 4.0f, 0.0f, &o) == BK_OK && px(cv, 4, 0) == 0x80FF32FFu, 118);
  o.flags = 0; /* tint is ignored without the flag: a zeroed struct draws untinted */
  o.tint = 0;
  o.blend = BK_BLEND_ALPHA;
  CHECK(bk_surface_blit_ex(cv, img, 8.0f, 0.0f, &o) == BK_OK && px(cv, 8, 0) == WHITE, 119);
  o.blend = 7;
  CHECK(bk_surface_blit_ex(cv, img, 8.0f, 0.0f, &o) == BK_ERR_INVALID, 120);

  /* Misuse. */
  st.shape = 9;
  CHECK(bk_surface_draw_emitter(cv, e, &st, NULL, NULL) == BK_ERR_INVALID, 121);
  st.shape = BK_PARTICLE_SQUARE;
  st.blend = 9;
  CHECK(bk_surface_draw_emitter(cv, e, &st, NULL, NULL) == BK_ERR_INVALID, 122);
  CHECK(bk_surface_draw_emitter(cv, e, NULL, cv, NULL) == BK_ERR_INVALID, 123);
  CHECK(bk_surface_draw_emitter(NULL, e, NULL, NULL, NULL) == BK_ERR_NULL, 124);
  CHECK(bk_surface_draw_particles(cv, NULL, 1, NULL, NULL, NULL) == BK_ERR_NULL, 125);
  CHECK(bk_surface_draw_particles(cv, NULL, 0, NULL, NULL, NULL) == BK_OK, 126);
  CHECK(bk_surface_draw_emitter(cv, e, NULL, NULL, (BkCamera *)e) == BK_ERR_HANDLE, 127);
  CHECK(bk_surface_draw_particle_set(cv, (BkParticleSet *)e, NULL, NULL, NULL) == BK_ERR_HANDLE, 128);

#ifdef BK_GPU
  BkGpuContext *ctx = NULL;
  bk_gpu_context_new(&ctx);
  if (!ctx) {
    puts("SKIP: GPU particle drawing (no GPU adapter)");
  } else {
    BkGpuCanvas *gc = NULL;
    bk_gpu_canvas_new(ctx, 16, 16, &gc);
    BkGpuImage *gimg = NULL;
    bk_gpu_image_new(ctx, img, &gimg);
    CHECK(gc && gimg, 130);
    CHECK(bk_gpu_canvas_clear(gc, 0x000032FFu) == BK_OK, 131);
    BkParticleStyle gs;
    bk_particle_style_init(&gs);
    CHECK(bk_gpu_canvas_draw_emitter(gc, e, &gs, NULL, NULL) == BK_OK, 132);
    gs.blend = BK_BLEND_ADD;
    CHECK(bk_gpu_canvas_draw_particles(gc, &green, 1, &gs, NULL, NULL) == BK_OK, 133);
    BkSurface *got = NULL;
    bk_gpu_canvas_read(gc, &got);
    CHECK(got && check_solid(got) == 0, 134);
    bk_surface_free(got);
    CHECK(bk_gpu_canvas_clear(gc, BLACK) == BK_OK, 135);
    CHECK(bk_gpu_canvas_draw_particle_set(gc, set, NULL, gimg, NULL) == BK_OK, 136);
    got = NULL;
    bk_gpu_canvas_read(gc, &got);
    CHECK(got && px(got, 6, 6) == 0xC80000FFu && px(got, 5, 5) == BLACK, 137);
    bk_surface_free(got);
    BkGpuContext *other = NULL;
    bk_gpu_context_new(&other);
    if (other) {
      BkGpuImage *foreign = NULL;
      bk_gpu_image_new(other, img, &foreign);
      CHECK(bk_gpu_canvas_draw_emitter(gc, e, NULL, foreign, NULL) == BK_ERR_INVALID, 138);
      bk_gpu_image_free(foreign);
      bk_gpu_context_free(other);
    }
    CHECK(bk_gpu_canvas_draw_emitter(NULL, e, NULL, NULL, NULL) == BK_ERR_NULL, 139);
    bk_gpu_image_free(gimg);
    bk_gpu_canvas_free(gc);
    bk_gpu_context_free(ctx);
  }
#endif

  bk_camera_free(cam);
  bk_particle_set_free(set);
  bk_emitter_free(e);
  bk_surface_free(img);
  bk_surface_free(cv);
  bk_surface_free(dst);
  return 0;
}

static int presets(void) {
  const char *text =
      "brightkiln particles 1\n"
      "# sparks\n"
      "shape ring 5\n"
      "speed 40 90   # min max\n"
      "spread 360\n"
      "colors ffdc50ff ff3c0000\n"
      "space local\n";
  BkEmitterConfig c, back;
  uint32_t line = 0;
  CHECK(bk_emitter_config_from_text(text, strlen(text), &line, &c) == BK_OK, 300);
  CHECK(c.shape == BK_SPAWN_RING && c.shape_a == 5.0f && c.speed.min == 40.0f && c.speed.max == 90.0f, 301);
  CHECK(c.color_count == 2 && c.colors[0] == 0xffdc50ffu && c.colors[3] == 0xff3c0000u, 302);
  CHECK(c.space == BK_SPACE_LOCAL && c.rate == 10.0f, 303); /* left out: the default */
  size_t len = 0;
  CHECK(bk_emitter_config_to_text(&c, NULL, 0, &len) == BK_OK && len > 0, 304);
  char *buf = malloc(len);
  CHECK(buf != NULL, 305);
  CHECK(bk_emitter_config_to_text(&c, (uint8_t *)buf, len, &len) == BK_OK, 306);
  CHECK(bk_emitter_config_from_text(buf, len, NULL, &back) == BK_OK, 307);
  CHECK(memcmp(&back, &c, sizeof c) == 0, 308);
  free(buf);
  const char *bad = "brightkiln particles 1\nrate 1\nrate 2\n";
  back.rate = 7.0f;
  CHECK(bk_emitter_config_from_text(bad, strlen(bad), &line, &back) == BK_ERR_INVALID && line == 3, 309);
  CHECK(back.rate == 7.0f, 310); /* unchanged */
  const char *path = "/no/such/dir/preset.txt";
  CHECK(bk_emitter_config_load(path, strlen(path), &line, &back) == BK_ERR_IO, 311);
  CHECK(bk_emitter_config_save(&c, path, strlen(path)) == BK_ERR_IO, 312);
  CHECK(bk_emitter_config_from_text(NULL, 1, &line, &back) == BK_ERR_NULL, 313);
  CHECK(bk_emitter_config_to_text(&c, NULL, 0, NULL) == BK_ERR_NULL, 314);
  return 0;
}

/* Particle collision: dying and bouncing on a grid fed by a tile collider, a physics world, masks and misuse. */
static int collisions(void) {
  const char *tiles = "brightkiln tiles 1\nsize 8 4\ntile 16 16\nrows\n. . . . . . . .\n. . . . . . . .\n"
                      ". . . . . . . .\n1 1 1 1 1 1 1 1\n";
  BkTileLayer *layer = NULL;
  BkTileCollider *solid = NULL;
  BkCollideGrid *grid = NULL;
  CHECK(bk_tile_layer_from_text(tiles, strlen(tiles), NULL, &layer) == BK_OK, 400);
  CHECK(bk_tile_collider_new(layer, BK_TILE_SOLID_ANY, NULL, 0, 0, &solid) == BK_OK, 401);
  CHECK(bk_collide_grid_new(32.0f, &grid) == BK_OK, 402);
  CHECK(bk_tile_collider_sync_grid(solid, layer, grid, NULL) == BK_OK, 403);

  BkEmitterConfig c;
  CHECK(bk_emitter_config_init(&c) == BK_OK, 404);
  CHECK(c.collision == BK_COLLISION_OFF && c.restitution == 0.5f && c.friction == 0.0f, 405);
  CHECK(c.collision_mask == 0xFFFFFFFFu, 406);
  c.rate = 120.0f;
  c.direction = 90.0f; /* down, onto the floor at y = 48 */
  c.spread = 4.0f;
  c.speed.min = 100.0f;
  c.speed.max = 3000.0f; /* up to 50 units a step: faster than the floor is thick */
  c.gravity = v2(0.0f, 600.0f);
  c.life.min = c.life.max = 3.0f;
  c.collision = BK_COLLISION_BOUNCE;
  c.friction = 0.5f;
  BkEmitter *e = NULL;
  CHECK(bk_emitter_new(&c, 5, &e) == BK_OK, 407);
  CHECK(bk_emitter_set_position(e, v2(64.0f, 8.0f)) == BK_OK, 408);
  CHECK(bk_emitter_start(e) == BK_OK, 409);
  for (int i = 0; i < 90; i++) CHECK(bk_emitter_update_grid(e, 1.0f / 60.0f, grid) == BK_OK, 410);
  BkParticle ps[512];
  size_t n = 0;
  uint64_t hits = 0;
  CHECK(bk_emitter_particles(e, ps, 512, &n) == BK_OK && n > 100, 411);
  for (size_t i = 0; i < n; i++) CHECK(ps[i].pos.y < 48.0f, 412); /* none got through */
  CHECK(bk_emitter_hits(e, &hits) == BK_OK && hits > 0, 413);

  /* Dying, through a set and a physics world with the same tiles as static bodies. */
  BkPhysicsWorld *world = NULL;
  BkTileCollider *solid2 = NULL;
  CHECK(bk_physics_world_new(32.0f, &world) == BK_OK, 414);
  CHECK(bk_tile_collider_new(layer, BK_TILE_SOLID_ANY, NULL, 0, 0, &solid2) == BK_OK, 415);
  CHECK(bk_tile_collider_sync_world(solid2, layer, world, NULL) == BK_OK, 416);
  c.collision = BK_COLLISION_DIE;
  c.rate = 0.0f;
  c.burst = 40;
  c.duration = 0.01f;
  c.life.min = c.life.max = 100.0f;
  BkParticleSet *set = NULL;
  uint32_t id = 0;
  CHECK(bk_particle_set_new(3, &set) == BK_OK, 417);
  CHECK(bk_particle_set_spawn(set, &c, v2(64.0f, 8.0f), &id) == BK_OK, 418);
  for (int i = 0; i < 120; i++) CHECK(bk_particle_set_update_world(set, 1.0f / 60.0f, world) == BK_OK, 419);
  CHECK(bk_particle_set_contains(set, id) == 0, 420); /* all died on the floor: the one-shot ended */

  /* A mask with no layer of the tiles' collides with nothing. */
  c.collision_mask = 0;
  CHECK(bk_particle_set_spawn(set, &c, v2(64.0f, 8.0f), &id) == BK_OK, 421);
  for (int i = 0; i < 120; i++) CHECK(bk_particle_set_update_grid(set, 1.0f / 60.0f, grid) == BK_OK, 422);
  CHECK(bk_particle_set_contains(set, id) == 1, 423);

  /* Misuse. */
  c.collision = 7;
  CHECK(bk_emitter_config_validate(&c) == BK_ERR_INVALID, 424);
  c.collision = BK_COLLISION_BOUNCE;
  c.restitution = 1.5f;
  CHECK(bk_emitter_config_validate(&c) == BK_ERR_INVALID, 425);
  c.restitution = 0.5f;
  c.friction = NAN;
  CHECK(bk_emitter_config_validate(&c) == BK_ERR_INVALID, 426);
  CHECK(bk_emitter_update_grid(e, 0.1f, NULL) == BK_ERR_NULL, 427);
  CHECK(bk_emitter_update_world(e, 0.1f, (BkPhysicsWorld *)grid) == BK_ERR_HANDLE, 428);
  CHECK(bk_emitter_hits(e, NULL) == BK_ERR_NULL, 429);
  CHECK(bk_particle_set_update_grid(NULL, 0.1f, grid) == BK_ERR_NULL, 430);

  CHECK(bk_particle_set_free(set) == BK_OK && bk_emitter_free(e) == BK_OK, 431);
  CHECK(bk_tile_collider_free(solid2) == BK_OK && bk_physics_world_free(world) == BK_OK, 432);
  CHECK(bk_tile_collider_free(solid) == BK_OK && bk_collide_grid_free(grid) == BK_OK, 433);
  CHECK(bk_tile_layer_free(layer) == BK_OK, 434);
  return 0;
}

int main(void) {
  int r;
  if ((r = rng_and_config())) return r;
  if ((r = emitters())) return r;
  if ((r = sets())) return r;
  if ((r = drawing())) return r;
  if ((r = presets())) return r;
  if ((r = collisions())) return r;
  puts("particles C smoke test passed");
  return 0;
}

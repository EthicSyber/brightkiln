/* The tile layer C API from C: tile ids and frames, a layer's settings, cells (get, set, fill, clear, the whole grid
 * out and in), geometry (cell rectangles, bounds, cell_at, cells_in), the text format (to/from text, line-numbered
 * errors, save and load), drawing onto a software surface through a camera (frames, flips, hidden layers, the
 * viewport), the same on a GPU canvas when built with -DBK_GPU (skipped if there is no GPU), and misuse.
 * Build: cc -Wall -Wextra -Werror -Iinclude tests/c/tiles_smoke.c -Ltarget/release -lbrightkiln -lm
 * (add -DBK_GPU for the GPU part, with a library built with --features gpu). */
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

#define RED 0xFF0000FFu
#define GREEN 0x00FF00FFu
#define BLUE 0x0000FFFFu
#define BLACK 0x000000FFu

static BkVec2 v2(float x, float y) {
  BkVec2 v = {x, y};
  return v;
}

static BkAabb box(float x0, float y0, float x1, float y1) {
  BkAabb a = {{x0, y0}, {x1, y1}};
  return a;
}

static uint32_t px(const BkSurface *s, int x, int y) {
  uint32_t c = 0;
  bk_surface_get_pixel(s, x, y, &c);
  return c;
}

/* A 4 x 2 tile image: frame 0 solid red; frame 1 green on the left column, blue on the right. */
static BkSurface *tile_image(void) {
  BkSurface *img = NULL;
  bk_surface_new(4, 2, &img);
  bk_surface_fill(img, RED);
  for (int y = 0; y < 2; y++) {
    bk_surface_set_pixel(img, 2, y, GREEN);
    bk_surface_set_pixel(img, 3, y, BLUE);
  }
  return img;
}

/* Checks what tests draw: an 8 x 8 target, a 4 x 4 layer of 2 x 2 cells, world = screen. */
static int check_drawn(const BkSurface *s) {
  CHECK(px(s, 0, 0) == RED && px(s, 1, 1) == RED, 101);                     /* cell (0,0): frame 0 */
  CHECK(px(s, 2, 0) == GREEN && px(s, 3, 0) == BLUE, 102);                  /* cell (1,0): frame 1 */
  CHECK(px(s, 4, 0) == BLUE && px(s, 5, 0) == GREEN, 103);                  /* cell (2,0): frame 1, flip x */
  CHECK(px(s, 6, 0) == GREEN && px(s, 7, 0) == GREEN, 104);                 /* cell (3,0): frame 1, diag */
  CHECK(px(s, 6, 1) == BLUE && px(s, 7, 1) == BLUE, 105);
  CHECK(px(s, 0, 2) == BLACK && px(s, 7, 7) == BLACK, 106);                 /* empty cells */
  return 0;
}

static int fill_layer(BkTileLayer *l) {
  uint32_t id;
  CHECK(bk_tile_layer_set(l, 0, 0, 1) == BK_OK && bk_tile_layer_set(l, 1, 0, 2) == BK_OK, 110);
  CHECK(bk_tile_id(1, 1, 0, 0, &id) == 1 && bk_tile_layer_set(l, 2, 0, id) == BK_OK, 111);
  CHECK(bk_tile_id(1, 0, 0, 1, &id) == 1 && bk_tile_layer_set(l, 3, 0, id) == BK_OK, 112);
  return 0;
}

int main(void) {
  /* Ids and frames. */
  uint32_t id = 0, frame = 99;
  CHECK(bk_tile_id(0, 0, 0, 0, &id) == 1 && id == 1, 1);
  CHECK(bk_tile_id(4, 1, 0, 1, &id) == 1 && id == (5u | BK_TILE_FLIP_X | BK_TILE_DIAG), 2);
  CHECK(bk_tile_id(BK_TILE_FRAME_MASK, 0, 0, 0, &id) == 0, 3);
  CHECK(bk_tile_frame(id, &frame) == 1 && frame == 4, 4);
  CHECK(bk_tile_frame(0, &frame) == 0 && bk_tile_frame(BK_TILE_FLIP_Y, &frame) == 0 && frame == 4, 5);
  CHECK(bk_tile_id(0, 0, 0, 0, NULL) == BK_ERR_NULL, 6);

  /* A layer and its settings. */
  BkTileLayer *l = NULL;
  CHECK(bk_tile_layer_new(4, 4, 2.0f, 2.0f, &l) == BK_OK && l, 7);
  uint32_t w, h;
  float tw, th;
  CHECK(bk_tile_layer_size(l, &w, &h) == BK_OK && w == 4 && h == 4, 8);
  CHECK(bk_tile_layer_tile_size(l, &tw, &th) == BK_OK && tw == 2.0f && th == 2.0f, 9);
  CHECK(bk_tile_layer_set_tile_size(l, 3.0f, 5.0f) == BK_OK && bk_tile_layer_tile_size(l, &tw, NULL) == BK_OK, 10);
  CHECK(tw == 3.0f && bk_tile_layer_set_tile_size(l, 0.0f, 1.0f) == BK_ERR_INVALID, 11);
  BkVec2 off;
  CHECK(bk_tile_layer_set_offset(l, v2(10, -4)) == BK_OK && bk_tile_layer_offset(l, &off) == BK_OK, 12);
  CHECK(off.x == 10.0f && off.y == -4.0f && bk_tile_layer_set_offset(l, v2(NAN, 0)) == BK_ERR_INVALID, 13);
  uint8_t op;
  CHECK(bk_tile_layer_opacity(l, &op) == BK_OK && op == 255, 14);
  CHECK(bk_tile_layer_set_opacity(l, 128) == BK_OK && bk_tile_layer_opacity(l, &op) == BK_OK && op == 128, 15);
  CHECK(bk_tile_layer_visible(l) == 1 && bk_tile_layer_set_visible(l, 0) == BK_OK && bk_tile_layer_visible(l) == 0, 16);

  /* Geometry with 3 x 5 cells at (10, -4). */
  BkAabb a;
  CHECK(bk_tile_layer_cell_rect(l, 1, 2, &a) == 1 && a.min.x == 13.0f && a.min.y == 6.0f && a.max.x == 16.0f, 17);
  CHECK(bk_tile_layer_cell_rect(l, 4, 0, &a) == 0, 18);
  CHECK(bk_tile_layer_world_bounds(l, &a) == BK_OK && a.max.x == 22.0f && a.max.y == 16.0f, 19);
  uint32_t cx, cy;
  CHECK(bk_tile_layer_cell_at(l, v2(13.0f, 6.0f), &cx, &cy) == 1 && cx == 1 && cy == 2, 20);
  CHECK(bk_tile_layer_cell_at(l, v2(0, 0), &cx, &cy) == 0, 21);
  uint32_t x0, y0, x1, y1;
  CHECK(bk_tile_layer_cells_in(l, box(13.5f, 6.5f, 14.0f, 7.0f), &x0, &y0, &x1, &y1) == BK_OK, 22);
  CHECK(x0 <= 1 && x1 >= 2 && y0 <= 2 && y1 >= 3 && x1 <= 3 && y1 <= 4, 23);
  CHECK(bk_tile_layer_cells_in(l, box(-900, -900, -800, -800), &x0, &y0, &x1, &y1) == BK_OK, 24);
  CHECK(x0 == x1 || y0 == y1, 25);
  CHECK(bk_tile_layer_cells_in(l, box(5, 0, 0, 5), &x0, &y0, &x1, &y1) == BK_ERR_INVALID, 26);

  /* Cells. */
  CHECK(bk_tile_layer_get(l, 0, 0, &id) == 1 && id == 0, 27);
  CHECK(bk_tile_layer_set(l, 3, 3, 7) == BK_OK && bk_tile_layer_get(l, 3, 3, &id) == 1 && id == 7, 28);
  CHECK(bk_tile_layer_set(l, 4, 0, 1) == BK_ERR_INVALID && bk_tile_layer_get(l, 4, 0, &id) == 0, 29);
  CHECK(bk_tile_layer_fill_rect(l, 2, 2, 10, 10, 9) == BK_OK, 30);
  uint32_t cells[16];
  size_t count = 0;
  CHECK(bk_tile_layer_tiles(l, NULL, 0, &count) == BK_OK && count == 16, 31);
  CHECK(bk_tile_layer_tiles(l, cells, 16, &count) == BK_OK && cells[10] == 9 && cells[15] == 9 && cells[9] == 0, 32);
  cells[0] = 3;
  CHECK(bk_tile_layer_set_tiles(l, cells, 16) == BK_OK && bk_tile_layer_get(l, 0, 0, &id) == 1 && id == 3, 33);
  CHECK(bk_tile_layer_set_tiles(l, cells, 15) == BK_ERR_INVALID && bk_tile_layer_set_tiles(l, NULL, 16) == BK_ERR_NULL,
        34);
  CHECK(bk_tile_layer_clear(l) == BK_OK && bk_tile_layer_get(l, 3, 3, &id) == 1 && id == 0, 35);

  /* Text: round trip, errors with their line, files. */
  CHECK(bk_tile_layer_set(l, 1, 0, 2u | BK_TILE_FLIP_X) == BK_OK, 36);
  size_t len = 0;
  CHECK(bk_tile_layer_to_text(l, NULL, 0, &len) == BK_OK && len > 0 && len < 512, 37);
  char text[512];
  CHECK(bk_tile_layer_to_text(l, (uint8_t *)text, sizeof text, &len) == BK_OK, 38);
  CHECK(strncmp(text, "brightkiln tiles 1", 18) == 0, 39);
  BkTileLayer *copy = NULL;
  uint32_t line = 0;
  CHECK(bk_tile_layer_from_text(text, len, &line, &copy) == BK_OK && copy, 40);
  CHECK(bk_tile_layer_get(copy, 1, 0, &id) == 1 && id == (2u | BK_TILE_FLIP_X) && bk_tile_layer_visible(copy) == 0, 41);
  CHECK(bk_tile_layer_offset(copy, &off) == BK_OK && off.x == 10.0f && bk_tile_layer_opacity(copy, &op) == BK_OK &&
            op == 128,
        42);
  const char *bad = "brightkiln tiles 1\nsize 2 1\ntile 8 8\nrows\n1 zz\n";
  BkTileLayer *none = NULL;
  CHECK(bk_tile_layer_from_text(bad, strlen(bad), &line, &none) == BK_ERR_INVALID && line == 5 && !none, 43);
  CHECK(bk_tile_layer_from_text(bad, strlen(bad), NULL, &none) == BK_ERR_INVALID, 44);
  const char *path = "/tmp/bk_tiles_smoke.txt";
  CHECK(bk_tile_layer_save(copy, path, strlen(path)) == BK_OK, 45);
  BkTileLayer *loaded = NULL;
  CHECK(bk_tile_layer_load(path, strlen(path), NULL, &loaded) == BK_OK && loaded, 46);
  CHECK(bk_tile_layer_get(loaded, 1, 0, &id) == 1 && id == (2u | BK_TILE_FLIP_X), 47);
  const char *missing = "/nonexistent/dir/bk.txt";
  CHECK(bk_tile_layer_load(missing, strlen(missing), NULL, &none) == BK_ERR_IO, 48);
  CHECK(bk_tile_layer_save(l, missing, strlen(missing)) == BK_ERR_IO, 49);
  remove(path);

  /* Drawing on a software surface: world = screen with an 8 x 8 viewport. */
  BkTileLayer *d = NULL;
  CHECK(bk_tile_layer_new(4, 4, 2.0f, 2.0f, &d) == BK_OK, 50);
  CHECK(fill_layer(d) == 0, 51);
  BkCamera *cam = NULL;
  BkRect vp = {0, 0, 8, 8};
  CHECK(bk_camera_new(vp, &cam) == BK_OK, 52);
  BkSurface *img = tile_image();
  BkSpriteSheet sheet;
  CHECK(bk_sprite_sheet_init(&sheet, 4, 2, 2, 2, 0, 0) == BK_OK, 53);
  BkSurface *dst = NULL;
  bk_surface_new(8, 8, &dst);
  bk_surface_fill(dst, BLACK);
  CHECK(bk_surface_draw_tiles(dst, d, img, &sheet, cam) == BK_OK, 54);
  CHECK(check_drawn(dst) == 0, 55);
  /* Hidden: nothing. A viewport cut: only inside it. */
  bk_surface_fill(dst, BLACK);
  CHECK(bk_tile_layer_set_visible(d, 0) == BK_OK && bk_surface_draw_tiles(dst, d, img, &sheet, cam) == BK_OK, 56);
  CHECK(px(dst, 0, 0) == BLACK, 57);
  CHECK(bk_tile_layer_set_visible(d, 1) == BK_OK, 58);
  BkRect half = {0, 0, 4, 8};
  CHECK(bk_camera_set_viewport(cam, half) == BK_OK && bk_camera_set_center(cam, v2(2, 4)) == BK_OK, 59);
  CHECK(bk_surface_draw_tiles(dst, d, img, &sheet, cam) == BK_OK && px(dst, 3, 0) == BLUE && px(dst, 4, 0) == BLACK,
        60);
  CHECK(bk_camera_set_viewport(cam, vp) == BK_OK && bk_camera_set_center(cam, v2(4, 4)) == BK_OK, 61);
  /* Misuse. */
  BkSpriteSheet zero;
  memset(&zero, 0, sizeof zero);
  CHECK(bk_surface_draw_tiles(dst, d, img, &zero, cam) == BK_ERR_INVALID, 62);
  CHECK(bk_surface_draw_tiles(dst, d, img, NULL, cam) == BK_ERR_NULL, 63);
  CHECK(bk_surface_draw_tiles(dst, d, dst, &sheet, cam) == BK_ERR_INVALID, 64);
  CHECK(bk_surface_draw_tiles(NULL, d, img, &sheet, cam) == BK_ERR_NULL, 65);
  CHECK(bk_surface_draw_tiles(dst, d, img, &sheet, NULL) == BK_ERR_NULL, 66);
  CHECK(bk_surface_draw_tiles(dst, d, img, &sheet, (BkCamera *)d) == BK_ERR_HANDLE, 67);

#ifdef BK_GPU
  BkGpuContext *ctx = NULL;
  bk_gpu_context_new(&ctx);
  if (!ctx) {
    puts("SKIP: GPU tile drawing (no GPU adapter)");
  } else {
    BkGpuCanvas *cv = NULL;
    bk_gpu_canvas_new(ctx, 8, 8, &cv);
    BkGpuImage *gimg = NULL;
    bk_gpu_image_new(ctx, img, &gimg);
    CHECK(cv && gimg, 70);
    CHECK(bk_gpu_canvas_clear(cv, BLACK) == BK_OK, 71);
    CHECK(bk_gpu_canvas_draw_tiles(cv, d, gimg, &sheet, cam) == BK_OK, 72);
    BkSurface *got = NULL;
    bk_gpu_canvas_read(cv, &got);
    CHECK(got && check_drawn(got) == 0, 73);
    CHECK(bk_gpu_canvas_draw_tiles(cv, d, gimg, &zero, cam) == BK_ERR_INVALID, 74);
    CHECK(bk_gpu_canvas_draw_tiles(cv, d, NULL, &sheet, cam) == BK_ERR_NULL, 75);
    BkGpuContext *other = NULL;
    bk_gpu_context_new(&other);
    if (other) {
      BkGpuImage *foreign = NULL;
      bk_gpu_image_new(other, img, &foreign);
      CHECK(bk_gpu_canvas_draw_tiles(cv, d, foreign, &sheet, cam) == BK_ERR_INVALID, 76);
      bk_gpu_image_free(foreign);
      bk_gpu_context_free(other);
    }
    bk_surface_free(got);
    bk_gpu_image_free(gimg);
    bk_gpu_canvas_free(cv);
    bk_gpu_context_free(ctx);
  }
#endif

  /* Handles. */
  CHECK(bk_tile_layer_new(0, 4, 1.0f, 1.0f, &none) == BK_ERR_INVALID && !none, 80);
  CHECK(bk_tile_layer_new(4, 4, 1.0f, 1.0f, NULL) == BK_ERR_NULL, 81);
  CHECK(bk_tile_layer_visible(NULL) == BK_ERR_NULL, 82);
  CHECK(bk_tile_layer_visible((BkTileLayer *)cam) == BK_ERR_HANDLE, 83);
  CHECK(bk_tile_layer_free(copy) == BK_OK && bk_tile_layer_visible(copy) == BK_ERR_HANDLE, 84);
  CHECK(bk_tile_layer_free(copy) == BK_ERR_HANDLE && bk_tile_layer_free(NULL) == BK_OK, 85);
  bk_tile_layer_free(loaded);
  bk_tile_layer_free(d);
  bk_tile_layer_free(l);
  CHECK(bk_tile_layer_live_handles() == 0, 86);
  bk_camera_free(cam);
  bk_surface_free(img);
  bk_surface_free(dst);
  puts("tiles C smoke test ok");
  return 0;
}

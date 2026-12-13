/* GPU C ABI smoke test. Build with -DBK_GPU against a libbrightkiln built with `--features gpu`.
 * Skips (exit 0) when no GPU adapter is available. */
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkGpuContext *ctx = NULL;
  bk_gpu_context_new(&ctx);
  if (!ctx) {
    char msg[256];
    size_t n = bk_last_error_message((uint8_t *)msg, sizeof msg - 1);
    msg[n < sizeof msg - 1 ? n : sizeof msg - 1] = 0;
    printf("SKIP: no GPU adapter (%s)\n", msg);
    return 0;
  }
  BkGpuCanvas *cv = NULL;
  bk_gpu_canvas_new(ctx, 32, 32, &cv);
  if (!cv) return 2;
  if (bk_gpu_canvas_clear(cv, 0x102030ffu)) return 3;
  if (bk_gpu_fill_circle(cv, 16, 16, 6, 0xff0000ffu)) return 4;
  /* A null handle and a self-evidently bad size must fail cleanly, never crash. */
  if (bk_gpu_fill_rect(NULL, 0, 0, 1, 1, 0) != BK_ERR_NULL) return 5;
  BkGpuCanvas *bad = NULL;
  if (bk_gpu_canvas_new(ctx, 0, 5, &bad) != BK_ERR_INVALID || bad != NULL) return 6;
  if (bk_gpu_canvas_new(ctx, 4, 4, NULL) != BK_ERR_NULL) return 9;
  /* A transformed blit under a clip draws the same pixels as on a software surface. */
  {
    BkGpuCanvas *cv2 = NULL;
    bk_gpu_canvas_new(ctx, 32, 32, &cv2);
    BkSurface *spr = NULL, *soft = NULL;
    if (!cv2 || bk_surface_new(5, 3, &spr) || bk_surface_new(32, 32, &soft)) return 20;
    for (uint32_t i = 0; i < 15; i++) bk_surface_set_pixel(spr, (int32_t)(i % 5), (int32_t)(i / 5), 0x00a050ffu + i * 0x11100000u);
    BkGpuImage *img = NULL;
    bk_gpu_image_new(ctx, spr, &img);
    if (!img) return 21;
    BkBlitOptions o;
    bk_blit_options_init(&o);
    o.angle = 33.0f; o.scale_x = 3.0f; o.scale_y = 2.5f; o.pivot_x = 2.5f; o.pivot_y = 1.5f; o.flags = BK_BLIT_FLIP_Y;
    if (bk_gpu_canvas_clear(cv2, 0x102030ffu) || bk_surface_fill(soft, 0x102030ffu)) return 22;
    int32_t cx = 0, cy = 0, cw = 0, ch = 0;
    if (bk_gpu_canvas_set_clip(cv2, 4, 6, 20, 30) || bk_gpu_canvas_clip(cv2, &cx, &cy, &cw, &ch)) return 23;
    if (cx != 4 || cy != 6 || cw != 20 || ch != 26) return 24;
    bk_surface_set_clip(soft, 4, 6, 20, 30);
    if (bk_gpu_canvas_clear(cv2, 0x000000ffu) || bk_surface_fill(soft, 0x000000ffu)) return 25;
    if (bk_gpu_canvas_blit_ex(cv2, img, 15.25f, 16.5f, &o) || bk_surface_blit_ex(soft, spr, 15.25f, 16.5f, &o)) return 26;
    if (bk_gpu_canvas_reset_clip(cv2) || bk_gpu_canvas_clip(cv2, NULL, NULL, &cw, &ch) || cw != 32 || ch != 32) return 27;
    o.flags = 0x100;
    if (bk_gpu_canvas_blit_ex(cv2, img, 0.0f, 0.0f, &o) != BK_ERR_INVALID) return 28;
    if (bk_gpu_canvas_blit_ex(NULL, img, 0.0f, 0.0f, NULL) != BK_ERR_NULL || bk_gpu_canvas_set_clip(NULL, 0, 0, 1, 1) != BK_ERR_NULL) return 29;
    if (bk_gpu_canvas_reset_clip(NULL) != BK_ERR_NULL || bk_gpu_canvas_clip(NULL, &cx, 0, 0, 0) != BK_ERR_NULL) return 30;
    /* Render to texture: the canvas copied into an image and drawn 1:1 onto a cleared canvas gives it back. */
    BkGpuImage *snap = NULL;
    bk_gpu_canvas_to_image(cv2, &snap);
    if (!snap || bk_gpu_image_width(snap) != 32 || bk_gpu_image_height(snap) != 32 || bk_gpu_canvas_to_image(NULL, &snap) != BK_ERR_NULL) return 33;
    if (bk_gpu_canvas_clear(cv2, 0xff00ffffu) || bk_gpu_blit(cv2, snap, 0, 0)) return 34;
    bk_gpu_image_free(snap);
    BkSurface *got = NULL;
    bk_gpu_canvas_read(cv2, &got);
    if (!got) return 31;
    int differ = 0, sprite = 0;
    for (int32_t y = 0; y < 32; y++)
      for (int32_t x = 0; x < 32; x++) {
        uint32_t g = 0, w = 0;
        bk_surface_get_pixel(got, x, y, &g);
        bk_surface_get_pixel(soft, x, y, &w);
        differ += g != w;
        sprite += w != 0x000000ffu && w != 0x102030ffu;
      }
    bk_surface_free(got);
    bk_gpu_image_free(img);
    bk_gpu_canvas_free(cv2);
    bk_surface_free(spr);
    bk_surface_free(soft);
    if (differ || sprite < 40) {
      printf("transformed blit: %d pixels differ from software (%d sprite pixels)\n", differ, sprite);
      return 32;
    }
  }
  BkSurface *s = NULL;
  bk_gpu_canvas_read(cv, &s);
  if (!s) return 7;
  uint32_t center = 0, corner = 0;
  bk_surface_get_pixel(s, 16, 16, &center);
  bk_surface_get_pixel(s, 0, 0, &corner);
  char name[128];
  size_t n = 0;
  if (bk_gpu_context_adapter_name(ctx, (uint8_t *)name, sizeof name - 1, &n)) return 8;
  name[n < sizeof name - 1 ? n : sizeof name - 1] = 0;
  bk_surface_free(s);
  if (bk_gpu_canvas_free(cv) || bk_gpu_canvas_free(cv) != BK_ERR_HANDLE) return 10;
  if (bk_gpu_canvas_clear(cv, 0) != BK_ERR_HANDLE) return 11; /* freed: refused, never used */
  if (bk_gpu_context_free(ctx) || bk_gpu_context_free(ctx) != BK_ERR_HANDLE) return 12;
  printf("GPU C ABI ok on %s: center=%08x corner=%08x\n", name, center, corner);
  return (center == 0xff0000ffu && corner == 0x102030ffu) ? 0 : 8;
}

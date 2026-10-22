/* GPU C ABI smoke test. Build with -DBK_GPU against a libbrightkiln built with `--features gpu`.
 * Skips (exit 0) when no GPU adapter is available. */
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkGpuContext *ctx = bk_gpu_context_new();
  if (!ctx) {
    char msg[256];
    size_t n = bk_last_error_message((uint8_t *)msg, sizeof msg - 1);
    msg[n < sizeof msg - 1 ? n : sizeof msg - 1] = 0;
    printf("SKIP: no GPU adapter (%s)\n", msg);
    return 0;
  }
  BkGpuCanvas *cv = bk_gpu_canvas_new(ctx, 32, 32);
  if (!cv) return 2;
  if (bk_gpu_canvas_clear(cv, 0x102030ffu)) return 3;
  if (bk_gpu_fill_circle(cv, 16, 16, 6, 0xff0000ffu)) return 4;
  /* A null handle and a self-evidently bad size must fail cleanly, never crash. */
  if (bk_gpu_fill_rect(NULL, 0, 0, 1, 1, 0) != BK_ERR_NULL) return 5;
  if (bk_gpu_canvas_new(ctx, 0, 5) != NULL) return 6;
  BkSurface *s = bk_gpu_canvas_read(cv);
  if (!s) return 7;
  uint32_t center = 0, corner = 0;
  bk_surface_get_pixel(s, 16, 16, &center);
  bk_surface_get_pixel(s, 0, 0, &corner);
  char name[128];
  size_t n = bk_gpu_context_adapter_name(ctx, (uint8_t *)name, sizeof name - 1);
  name[n < sizeof name - 1 ? n : sizeof name - 1] = 0;
  bk_surface_free(s);
  bk_gpu_canvas_free(cv);
  bk_gpu_context_free(ctx);
  printf("GPU C ABI ok on %s: center=%08x corner=%08x\n", name, center, corner);
  return (center == 0xff0000ffu && corner == 0x102030ffu) ? 0 : 8;
}

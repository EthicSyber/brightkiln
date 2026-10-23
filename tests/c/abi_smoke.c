#include <stdio.h>
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"
int main(void){
  BkSurface *s = bk_surface_new(16, 16);
  if(!s) return 1;
  if(bk_surface_fill(s, 0x102030ffu)) return 2;
  if(bk_draw_circle(s, 8, 8, 5, 0xff0000ffu)) return 3;
  uint32_t px = 0;
  if(bk_surface_get_pixel(s, 8, 8, &px)) return 4;
  uint8_t *buf = 0; size_t n = 0;
  if(bk_surface_encode_png(s, &buf, &n)) return 5;
  BkSurface *back = bk_surface_load(buf, n);
  uint32_t px2 = 0; bk_surface_get_pixel(back, 8, 8, &px2);
  bk_buffer_free(buf, n); bk_surface_free(back); bk_surface_free(s);
  /* the key table: ascending codes, and the well-known keys are where they should be */
  size_t nk = bk_key_count();
  int32_t prev = 0, found_space = 0, found_a = 0;
  for (size_t i = 0; i < nk; i++) {
    int32_t code = 0; char constant[64], name[64];
    if (bk_key_info(i, &code, (uint8_t *)constant, sizeof constant, (uint8_t *)name, sizeof name)) return 7;
    if (code <= prev) return 8;
    prev = code;
    if (code == BK_K_SPACE && !strcmp(name, "space") && !strcmp(constant, "K_SPACE")) found_space = 1;
    if (code == BK_K_A && !strcmp(name, "a") && !strcmp(constant, "K_a")) found_a = 1;
  }
  if (nk < 190 || !found_space || !found_a) return 9;
  if (bk_key_info(nk, 0, 0, 0, 0, 0) != BK_ERR_INVALID) return 10;
  printf("key table ok: %zu keys\n", nk);
  printf("C ABI ok: center=%08x roundtrip=%08x png=%zu bytes\n", px, px2, n);
  return px == 0xff0000ffu && px2 == px ? 0 : 6;
}

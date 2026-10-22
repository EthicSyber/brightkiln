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
  printf("C ABI ok: center=%08x roundtrip=%08x png=%zu bytes\n", px, px2, n);
  return px == 0xff0000ffu && px2 == px ? 0 : 6;
}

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
  /* timers, on a manual clock so the check is exact and instant */
  BkTimers *tm = bk_timers_new(1);
  uint32_t once = 0, rep = 0, due[4];
  if (!tm || bk_timers_add(tm, 10, 0, &once) || bk_timers_add(tm, 4, 4, &rep)) return 20;
  if (bk_timers_poll(tm, due, 4) != 0 || bk_timers_next_due(tm) != 4 || bk_timers_count(tm) != 2) return 21;
  bk_timers_advance(tm, 4);
  if (bk_timers_poll(tm, due, 4) != 1 || due[0] != rep) return 22;
  bk_timers_advance(tm, 6); /* now 10: the repeater (due 8) and the one-shot (due 10) */
  if (bk_timers_poll(tm, due, 4) != 2 || due[0] != rep || due[1] != once) return 23;
  if (bk_timers_is_active(tm, once) != 0 || bk_timers_is_active(tm, rep) != 1) return 24;
  if (bk_timers_cancel(tm, rep) != 1 || bk_timers_cancel(tm, rep) != 0) return 25;
  BkTimers *real = bk_timers_new(0);
  if (bk_timers_advance(real, 5) != BK_ERR_INVALID) return 26; /* only a manual clock can be advanced */
  if (bk_timers_add(NULL, 1, 0, &once) != BK_ERR_NULL || bk_timers_poll(NULL, due, 4) != 0) return 27;
  bk_timers_free(tm);
  bk_timers_free(real);
  printf("timers ok\n");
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

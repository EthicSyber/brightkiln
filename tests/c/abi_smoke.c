#include <stdio.h>
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

/* An animation's frame and step (0.36: these give a status and write the value). */
static uint32_t anim_frame(const BkAnimation *a) {
  uint32_t f = 0;
  return bk_animation_frame(a, &f) == BK_OK ? f : 0;
}
static size_t anim_step(const BkAnimation *a) {
  size_t s = 0;
  return bk_animation_step(a, &s) == BK_OK ? s : 0;
}

int main(void){
  BkSurface *s = NULL;
  bk_surface_new(16, 16, &s);
  if(!s) return 1;
  if(bk_surface_fill(s, 0x102030ffu)) return 2;
  if(bk_draw_circle(s, 8, 8, 5, 0xff0000ffu)) return 3;
  uint32_t px = 0;
  if(bk_surface_get_pixel(s, 8, 8, &px)) return 4;
  uint8_t *buf = 0; size_t n = 0;
  if(bk_surface_encode_png(s, &buf, &n)) return 5;
  BkSurface *back = NULL;
  bk_surface_load(buf, n, &back);
  uint32_t px2 = 0; bk_surface_get_pixel(back, 8, 8, &px2);
  bk_buffer_free(buf, n); bk_surface_free(back); bk_surface_free(s);
  /* timers, on a manual clock so the check is exact and instant */
  BkTimers *tm = NULL;
  bk_timers_new(1, &tm);
  uint32_t once = 0, rep = 0, due[4];
  if (!tm || bk_timers_add(tm, 10, 0, &once) || bk_timers_add(tm, 4, 4, &rep)) return 20;
  if (bk_timers_poll(tm, due, 4) != 0 || bk_timers_next_due(tm) != 4 || bk_timers_count(tm) != 2) return 21;
  bk_timers_advance(tm, 4);
  if (bk_timers_poll(tm, due, 4) != 1 || due[0] != rep) return 22;
  bk_timers_advance(tm, 6); /* now 10: the repeater (due 8) and the one-shot (due 10) */
  if (bk_timers_poll(tm, due, 4) != 2 || due[0] != rep || due[1] != once) return 23;
  if (bk_timers_is_active(tm, once) != 0 || bk_timers_is_active(tm, rep) != 1) return 24;
  if (bk_timers_cancel(tm, rep) != 1 || bk_timers_cancel(tm, rep) != 0) return 25;
  BkTimers *real = NULL;
  bk_timers_new(0, &real);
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
  /* transformed blits and the clip rectangle */
  {
    BkSurface *spr = NULL, *dst = NULL;
    if (bk_surface_new(4, 2, &spr) || bk_surface_new(8, 8, &dst)) return 30;
    bk_draw_rect(spr, 0, 0, 2, 2, 0xff0000ffu); /* left half red, right half green */
    bk_draw_rect(spr, 2, 0, 2, 2, 0x00ff00ffu);
    BkBlitOptions o;
    if (bk_blit_options_init(&o) || o.scale_x != 1.0f || o.scale_y != 1.0f || o.alpha != 255 || o.flags) return 31;
    if (BK_MAX_SCALE != 1024.0f || BK_MIN_SCALE * 1024.0f != 1.0f || BK_MAX_COORD != 2147483648.0f) return 32;
    uint32_t a = 0, b = 0, c = 0;
    o.flags = BK_BLIT_FLIP_X; /* mirrored: green on the left */
    if (bk_surface_blit_ex(dst, spr, 0.0f, 0.0f, &o)) return 33;
    bk_surface_get_pixel(dst, 0, 0, &a); bk_surface_get_pixel(dst, 3, 1, &b);
    if (a != 0x00ff00ffu || b != 0xff0000ffu) return 34;
    bk_surface_fill(dst, 0);
    bk_blit_options_init(&o);
    o.angle = 90.0f; /* a quarter turn clockwise about the top-left corner, placed at (4, 0): x 2..3, y 0..3 */
    if (bk_surface_blit_ex(dst, spr, 4.0f, 0.0f, &o)) return 35;
    bk_surface_get_pixel(dst, 3, 0, &a); bk_surface_get_pixel(dst, 2, 3, &b); bk_surface_get_pixel(dst, 1, 0, &c);
    if (a != 0xff0000ffu || b != 0x00ff00ffu || c != 0) return 36;
    bk_surface_fill(dst, 0);
    bk_blit_options_init(&o);
    o.flags = BK_BLIT_AREA; o.area_x = 2; o.area_y = 0; o.area_w = 2; o.area_h = 2; o.scale_x = 2.0f; o.alpha = 128;
    if (bk_surface_blit_ex(dst, spr, 0.0f, 0.0f, &o)) return 37; /* the green half, twice as wide, half faded */
    bk_surface_get_pixel(dst, 3, 1, &a); bk_surface_get_pixel(dst, 4, 0, &b);
    if (a != 0x00800080u || b != 0) return 38;
    /* the clip rectangle limits fills and blits, not reads */
    int32_t cx = -1, cy = -1, cw = -1, ch = -1;
    if (bk_surface_set_clip(dst, 1, 1, 2, 100) || bk_surface_clip(dst, &cx, &cy, &cw, &ch)) return 39;
    if (cx != 1 || cy != 1 || cw != 2 || ch != 7 || bk_surface_clip(dst, NULL, NULL, &cw, NULL) || cw != 2) return 40;
    bk_surface_fill(dst, 0x0000ffffu);
    if (bk_surface_blit_ex(dst, spr, 0.0f, 0.0f, NULL)) return 41;
    bk_surface_get_pixel(dst, 0, 0, &a); bk_surface_get_pixel(dst, 1, 1, &b); bk_surface_get_pixel(dst, 2, 2, &c);
    if (a != 0x00800080u || b != 0xff0000ffu || c != 0x0000ffffu) return 42;
    if (bk_surface_reset_clip(dst) || bk_surface_clip(dst, &cx, &cy, &cw, &ch) || cx || cy || cw != 8 || ch != 8) return 43;
    /* bad calls fail cleanly; options that cannot be drawn draw nothing */
    o.flags = 0x80;
    if (bk_surface_blit_ex(dst, spr, 0.0f, 0.0f, &o) != BK_ERR_INVALID) return 44;
    if (bk_surface_blit_ex(dst, dst, 0.0f, 0.0f, NULL) != BK_ERR_INVALID) return 45;
    if (bk_surface_blit_ex(NULL, spr, 0.0f, 0.0f, NULL) != BK_ERR_NULL || bk_surface_set_clip(NULL, 0, 0, 1, 1) != BK_ERR_NULL) return 46;
    if (bk_surface_reset_clip(NULL) != BK_ERR_NULL || bk_surface_clip(NULL, &cx, 0, 0, 0) != BK_ERR_NULL || bk_blit_options_init(NULL) != BK_ERR_NULL) return 47;
    bk_blit_options_init(&o);
    o.scale_y = 0.0f;
    bk_surface_fill(dst, 0);
    if (bk_surface_blit_ex(dst, spr, 0.0f, 0.0f, &o)) return 48;
    bk_surface_get_pixel(dst, 0, 0, &a);
    if (a != 0) return 49;
    bk_surface_free(spr);
    bk_surface_free(dst);
    printf("transformed blits and clip ok\n");
  }
  {
    /* Sprite sheets and animations. */
    BkSpriteSheet sh;
    int32_t fx = -1, fy = -1, fw = -1, fh = -1;
    if (bk_sprite_sheet_init(&sh, 2 + 3 * 16 + 2 + 2, 2 + 2 * 16 + 1 + 2, 16, 16, 2, 1)) return 60;
    if (sh.columns != 3 || sh.rows != 2) return 61;
    if (bk_sprite_sheet_frame(&sh, 4, &fx, &fy, &fw, &fh) || fx != 2 + 17 || fy != 2 + 17 || fw != 16 || fh != 16) return 62;
    if (bk_sprite_sheet_frame(&sh, 6, &fx, NULL, NULL, NULL) != BK_ERR_INVALID) return 63;
    if (bk_sprite_sheet_init(&sh, 10, 10, 0, 4, 0, 0) != BK_ERR_INVALID || bk_sprite_sheet_init(NULL, 1, 1, 1, 1, 0, 0) != BK_ERR_NULL) return 64;
    uint32_t frames[4] = {10, 11, 12, 13};
    double times[4] = {0.1, 0.1, 0.1, 0.1};
    BkAnimation *an = NULL;
    bk_animation_new(frames, times, 4, BK_ANIM_PINGPONG, &an);
    if (!an) return 65;
    uint32_t want[8] = {10, 11, 12, 13, 12, 11, 10, 11};
    for (int i = 0; i < 8; i++) {
      if (anim_frame(an) != want[i]) return 66;
      if (bk_animation_update(an, 0.1)) return 67;
    }
    if (bk_animation_finished(an) || bk_animation_set_time(an, 0.25) || anim_step(an) != 2) return 68;
    double t = 0.0;
    if (bk_animation_time(an, &t) || t != 0.25) return 69;
    if (bk_animation_free(an) != BK_OK || bk_animation_free(an) != BK_ERR_HANDLE) return 74;
    if (bk_animation_frame(an, &want[0]) != BK_ERR_HANDLE) return 75;
    times[2] = 0.0;
    if (bk_animation_new(frames, times, 4, BK_ANIM_LOOP, &an) != BK_ERR_INVALID ||
        bk_animation_new(frames, NULL, 4, BK_ANIM_LOOP, &an) != BK_ERR_NULL)
      return 70;
    if (bk_animation_new(frames, times, 0, BK_ANIM_LOOP, &an) != BK_ERR_INVALID ||
        bk_animation_new(frames, times, 1, 99, &an) != BK_ERR_INVALID)
      return 71;
    times[0] = 0.05;
    an = NULL;
    bk_animation_new(frames, times, 1, BK_ANIM_ONCE, &an);
    if (!an || bk_animation_update(an, 0.06) || !bk_animation_finished(an) || anim_frame(an) != 10) return 72;
    if (bk_animation_free(an) || bk_animation_free(NULL)) return 76;
    if (bk_animation_update(NULL, 1.0) != BK_ERR_NULL || anim_frame(NULL) != 0) return 73;
    printf("sprite sheets and animations ok\n");
  }
  /* One set of modifier bits since 0.37, there without BK_WINDOW; the UI's old names stay as aliases until 0.38 (left out
   * with BK_NO_DEPRECATED). */
  if (BK_MOD_SHIFT != 1 || BK_MOD_CTRL != 2 || BK_MOD_ALT != 4 || BK_MOD_SUPER != 8) return 90;
  if (BK_UI_MOD_SHIFT != BK_MOD_SHIFT || BK_UI_MOD_CTRL != BK_MOD_CTRL || BK_UI_MOD_ALT != BK_MOD_ALT ||
      BK_UI_MOD_SUPER != BK_MOD_SUPER) return 91;
  /* Every object is a checked handle: a freed one is refused, never used. */
  {
    BkSurface *g = NULL;
    size_t live = bk_surface_live_handles();
    if (bk_surface_new(2, 2, &g) || bk_surface_live_handles() != live + 1) return 92;
    if (bk_surface_free(g) || bk_surface_free(g) != BK_ERR_HANDLE || bk_surface_fill(g, 0) != BK_ERR_HANDLE) return 93;
    if (bk_surface_live_handles() != live) return 94;
  }
  /* Option structs as text (0.36): read, write back, and refuse wrong text without changing the struct. */
  {
    const char *t = "{\"scale\": [2.0, 2.0], \"blend\": \"add\"}";
    BkBlitOptions o;
    bk_blit_options_init(&o);
    if (bk_blit_options_from_text(t, strlen(t), &o) || o.scale_x != 2.0f || o.blend != BK_BLEND_ADD) return 95;
    char back[128];
    size_t len = 0;
    if (bk_blit_options_to_text(&o, (uint8_t *)back, sizeof back, &len) || len != strlen(t) ||
        memcmp(back, t, len) != 0) return 96;
    const char *bad = "{\"alpha\": 300}";
    if (bk_blit_options_from_text(bad, strlen(bad), &o) != BK_ERR_INVALID || o.scale_x != 2.0f) return 97;
    const char *w = "{\"width\": 320, \"height\": 200, \"surface\": \"follow\"}";
    BkWindowOptions wo = bk_window_options(1, 1);
    if (bk_window_options_from_text(w, strlen(w), &wo) || wo.width != 320 || wo.surface != BK_SURFACE_FOLLOW ||
        bk_window_options_check(&wo)) return 98;
    BkTileBodyOptions tb;
    const char *b = "{\"friction\": 0.0}";
    if (bk_tile_body_options_from_text(b, strlen(b), &tb) || tb.friction != 0.0f || tb.restitution != 0.0f) return 99;
  }
  /* The text engine's structs (0.35): sizes fixed on 64-bit targets, as tests/ffi_text.rs checks from Rust. */
  if (sizeof(void *) == 8) {
    if (sizeof(BkTextRect) != 16 || sizeof(BkTextLine) != 56 || sizeof(BkTextGlyph) != 96) return 80;
    if (sizeof(BkTextDecoration) != 64 || sizeof(BkTextGlyphBitmap) != 16) return 81;
    if (sizeof(BkUnicodeSegment) != 24 || sizeof(BkUnicodeBreak) != 16) return 82;
    printf("text struct sizes ok\n");
  }
  printf("C ABI ok: center=%08x roundtrip=%08x png=%zu bytes\n", px, px2, n);
  return px == 0xff0000ffu && px2 == px ? 0 : 6;
}

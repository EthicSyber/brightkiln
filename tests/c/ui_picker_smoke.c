/* The colour picker from C (0.34): a picker at 16 bits, its fields typed into, the square clicked, presets and
 * recent colours, a colour dialog answered, the images the UI owns read back, and misuse.
 * Build: cc -Wall -Wextra -Werror -Iinclude tests/c/ui_picker_smoke.c -Ltarget/release -lbrightkiln -lm */
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

#define CHECK(cond, code)                                                        \
  do {                                                                           \
    if (!(cond)) {                                                               \
      char msg[256];                                                             \
      size_t n = bk_last_error_message((uint8_t *)msg, sizeof msg - 1);          \
      msg[n < sizeof msg - 1 ? n : sizeof msg - 1] = 0;                          \
      fprintf(stderr, "check %d failed at line %d (%s)\n", code, __LINE__, msg); \
      return code;                                                               \
    }                                                                            \
  } while (0)

#define S(t) (t), strlen(t)

static int same(const uint16_t *a, uint16_t r, uint16_t g, uint16_t b, uint16_t al) {
  return a[0] == r && a[1] == g && a[2] == b && a[3] == al;
}

int main(void) {
  BkUi *ui = NULL;
  uint32_t picker, hex, square, w, bits = 0, d, dp;
  uint16_t c[4], start[4] = {65535, 32768, 0, 65535};
  BkUiRect r;
  BkUiEvent e;
  CHECK(bk_ui_new(640, 480, &ui) == BK_OK, 1);
  CHECK(bk_ui_add_color_picker(ui, BK_UI_ROOT, start, 16, &picker) == BK_OK, 2);
  CHECK(bk_ui_color_picker_value(ui, picker, c, &bits) == BK_OK && same(c, 65535, 32768, 0, 65535) && bits == 16, 3);

  /* The hex field: 8-bit digits scale up exactly; one "changed" event on the picker. */
  CHECK(bk_ui_color_picker_part(ui, picker, BK_UI_PICKER_HEX, &hex) == BK_OK, 10);
  CHECK(bk_ui_focus(ui, hex) == BK_OK, 11);
  CHECK(bk_ui_set_text(ui, hex, S("#2060a0")) == BK_OK, 12);
  CHECK(bk_ui_key(ui, BK_K_RETURN, 1, 0) == 1, 13);
  CHECK(bk_ui_color_picker_value(ui, picker, c, NULL) == BK_OK && same(c, 0x2020, 0x6060, 0xa0a0, 65535), 14);
  CHECK(bk_ui_poll(ui, &e) == 1 && e.kind == BK_UI_EVENT_CHANGED && e.widget == picker, 15);
  CHECK(bk_ui_poll(ui, &e) == 0, 16);

  /* The square's bottom-left corner is black. */
  CHECK(bk_ui_color_picker_part(ui, picker, BK_UI_PICKER_SQUARE, &square) == BK_OK, 20);
  CHECK(bk_ui_layout(ui) == BK_OK && bk_ui_rect(ui, square, &r) == 1, 21);
  bk_ui_pointer_button(ui, 1, 1, r.x, r.y + r.h - 1);
  bk_ui_pointer_button(ui, 1, 0, r.x, r.y + r.h - 1);
  CHECK(bk_ui_color_picker_value(ui, picker, c, NULL) == BK_OK && same(c, 0, 0, 0, 65535), 22);

  /* Depth and floats. */
  CHECK(bk_ui_set_color_picker_depth(ui, picker, 8) == BK_OK, 30);
  float f[4] = {1.0f, 0.5f, 0.0f, 1.0f};
  CHECK(bk_ui_set_color_picker_float(ui, picker, f) == BK_OK, 31);
  CHECK(bk_ui_color_picker_value(ui, picker, c, &bits) == BK_OK && same(c, 255, 128, 0, 255) && bits == 8, 32);

  /* A colour dialog: Enter answers OK; the colour joins the recent ones (16-bit codes). */
  uint16_t blue[4] = {20, 40, 200, 255};
  CHECK(bk_ui_color_dialog(ui, S("Fill colour"), blue, 8, &d) == BK_OK, 40);
  CHECK(bk_ui_dialog_color_picker(ui, d, &dp) == BK_OK && dp != 0, 41);
  CHECK(bk_ui_key(ui, BK_K_RETURN, 1, 0) == 1, 42);
  int closed = 0;
  while (bk_ui_poll(ui, &e) == 1)
    if (e.kind == BK_UI_EVENT_DIALOG_CLOSED && e.widget == d && e.data == 1) closed = 1;
  CHECK(closed, 43);
  uint16_t recent[64];
  size_t n = 0;
  CHECK(bk_ui_recent_colors(ui, recent, 16, &n) == BK_OK && n == 1 && same(recent, 20 * 257, 40 * 257, 200 * 257, 65535),
        44);

  /* The images the UI owns: the square's pixels read back at its size. */
  uint32_t iw = 0, ih = 0;
  CHECK(bk_ui_image_size(ui, 0x80000000u, &iw, &ih) == BK_OK && iw == 160 && ih == 160, 50);
  BkSurface *s = NULL;
  bk_surface_new(1, 1, &s);
  CHECK(bk_ui_image_read(ui, 0x80000000u, s) == BK_OK, 51);
  bk_surface_free(s);
  CHECK(bk_ui_image_owner(ui, 0x80000000u, &w) == 1 && w == picker, 52);
  size_t owned = 0;
  CHECK(bk_ui_owned_image_count(ui, &owned) == BK_OK && owned >= 10, 53);

  /* Colour text and misuse. */
  CHECK(bk_ui_parse_color(S("#ff800080"), 16, c) == BK_OK && same(c, 65535, 32896, 0, 32896), 60);
  CHECK(bk_ui_parse_color(S("#ff80"), 8, c) == BK_ERR_INVALID, 61);
  CHECK(bk_ui_set_color_picker_depth(ui, picker, 10) == BK_ERR_INVALID, 62);
  CHECK(bk_ui_color_picker_value(ui, BK_UI_ROOT, c, NULL) == BK_ERR_INVALID, 63);
  CHECK(bk_ui_remove(ui, square) == BK_ERR_INVALID, 64);
  CHECK(bk_ui_remove(ui, picker) == BK_OK, 65);
  CHECK(bk_ui_image_owner(ui, 0x80000000u, &w) == 0, 66);
  CHECK(bk_ui_free(ui) == BK_OK, 67);
  CHECK(bk_ui_color_picker_value(ui, picker, c, NULL) == BK_ERR_HANDLE, 68);
  puts("ui picker smoke ok");
  return 0;
}

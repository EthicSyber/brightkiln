/* Thumbnail grids from C (0.34): a grid of 10 000 items from a row source, the thumbnails asked for answered,
 * the keys moving the cursor by item and row, a context menu opened on an item, the budget, and misuse.
 * Build: cc -Wall -Wextra -Werror -Iinclude tests/c/ui_thumbs_smoke.c -Ltarget/release -lbrightkiln -lm */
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

static size_t rows_made = 0;

static size_t count(void *user, int32_t has_parent, uint64_t parent) {
  (void)has_parent;
  (void)parent;
  return *(size_t *)user;
}

/* Keys are 100 + the index; labels "Photo N". */
static void row(void *user, int32_t has_parent, uint64_t parent, size_t index, BkUiRow *r) {
  (void)user;
  (void)has_parent;
  (void)parent;
  char label[32];
  rows_made++;
  snprintf(label, sizeof label, "Photo %zu", index);
  bk_ui_row_set_key(r, 100 + index);
  bk_ui_row_add_cell(r, label, strlen(label));
}

static int32_t find(void *user, int32_t has_parent, uint64_t parent, uint64_t key, size_t *index) {
  (void)has_parent;
  (void)parent;
  if (key < 100 || key - 100 >= *(size_t *)user) return 0;
  *index = (size_t)(key - 100);
  return 1;
}

int main(void) {
  BkUi *ui = NULL;
  uint32_t grid, img = 0, menu, item;
  size_t n = 10000, cols = 0, count_ = 0, bytes = 0;
  BkUiEvent e;
  BkUiRect r;
  BkUiRowSource src = {&n, count, row, NULL, NULL, find, NULL};
  CHECK(bk_ui_new(480, 320, &ui) == BK_OK, 1);
  CHECK(bk_ui_add_thumbnail_grid(ui, BK_UI_ROOT, &grid) == BK_OK, 2);
  BkUiSize fill = {BK_UI_SIZE_FILL, 1.0f};
  CHECK(bk_ui_set_size(ui, grid, fill, fill) == BK_OK, 3);
  CHECK(bk_ui_set_view_source(ui, grid, &src) == BK_OK, 4);

  /* Only what shows is asked for: 4 across, 3 rows. */
  CHECK(bk_ui_layout(ui) == BK_OK, 10);
  CHECK(rows_made <= 16, 11);
  CHECK(bk_ui_grid_columns(ui, grid, &cols) == BK_OK && cols == 4, 12);
  BkSurface *pic = NULL;
  bk_surface_new(320, 200, &pic);
  bk_surface_fill(pic, 0x3070c0ffu);
  int asked = 0;
  while (bk_ui_poll(ui, &e) == 1) {
    CHECK(e.kind == BK_UI_EVENT_THUMBNAIL_WANTED && e.widget == grid && e.data == 100u + (uint64_t)asked, 13);
    CHECK(bk_ui_set_thumbnail(ui, grid, e.data, pic) == BK_OK, 14);
    asked++;
  }
  CHECK(asked == 12, 15);
  CHECK(bk_ui_thumbnail_usage(ui, grid, &count_, &bytes) == BK_OK && count_ == 12 && bytes == 12u * 96 * 60 * 4, 16);
  uint32_t iw = 0, ih = 0;
  CHECK(bk_ui_thumbnail_image(ui, grid, 100, &img) == 1 && bk_ui_image_size(ui, img, &iw, &ih) == BK_OK, 17);
  CHECK(iw == 96 && ih == 60, 18);

  /* Keys: Right, Down, End; the cursor scrolls into view and new items are asked for. */
  uint64_t key = 0;
  CHECK(bk_ui_focus(ui, grid) == BK_OK, 20);
  CHECK(bk_ui_key(ui, BK_K_RIGHT, 1, 0) == 1 && bk_ui_key(ui, BK_K_RIGHT, 0, 0) >= 0, 21);
  CHECK(bk_ui_key(ui, BK_K_RIGHT, 1, 0) == 1 && bk_ui_key(ui, BK_K_DOWN, 1, 0) == 1, 22);
  CHECK(bk_ui_view_cursor(ui, grid, &key) == 1 && key == 105, 23);
  CHECK(bk_ui_key(ui, BK_K_END, 1, 0) == 1 && bk_ui_layout(ui) == BK_OK, 24);
  CHECK(bk_ui_view_cursor(ui, grid, &key) == 1 && key == 100 + 9999, 25);
  int last = 0;
  while (bk_ui_poll(ui, &e) == 1)
    if (e.kind == BK_UI_EVENT_THUMBNAIL_WANTED && e.data == 100 + 9999) last = 1;
  CHECK(last, 26);
  CHECK(rows_made <= 40, 27);

  /* A context menu: a right press on an item moves the cursor and selects it first. */
  CHECK(bk_ui_add_menu(ui, BK_UI_ROOT, S("Photo"), &menu) == BK_OK, 30);
  CHECK(bk_ui_add_menu_item(ui, menu, S("Open"), 0, &item) == BK_OK, 31);
  CHECK(bk_ui_set_context_menu(ui, grid, menu) == BK_OK, 32);
  CHECK(bk_ui_key(ui, BK_K_HOME, 1, 0) == 1 && bk_ui_layout(ui) == BK_OK, 33);
  CHECK(bk_ui_thumbnail_rect(ui, grid, 102, &r) == 1, 34);
  CHECK(bk_ui_pointer_button(ui, 3, 1, r.x + 5, r.y + 5) == 1, 35);
  CHECK(bk_ui_view_cursor(ui, grid, &key) == 1 && key == 102, 36);
  uint64_t sel[4];
  size_t ns = 0;
  CHECK(bk_ui_selection(ui, grid, sel, 4, &ns) == BK_OK && ns == 1 && sel[0] == 102, 37);
  bk_ui_close_menus(ui);

  /* The budget: 0 keeps only what shows. */
  CHECK(bk_ui_set_thumbnail(ui, grid, 100 + 5000, pic) == BK_OK, 40);
  CHECK(bk_ui_set_thumbnail_budget(ui, grid, 0) == BK_OK, 41);
  CHECK(bk_ui_thumbnail_image(ui, grid, 100 + 5000, &img) == 0, 42);
  CHECK(bk_ui_thumbnail_image(ui, grid, 100, &img) == 1, 43);

  /* Misuse. */
  BkSurface *empty = NULL;
  bk_surface_new(0, 0, &empty);
  CHECK(bk_ui_set_thumbnail(ui, grid, 1, empty) == BK_ERR_INVALID, 50);
  CHECK(bk_ui_set_thumbnail(ui, grid, 1, NULL) == BK_ERR_NULL, 51);
  CHECK(bk_ui_set_thumbnail_size(ui, grid, 8.0f) == BK_ERR_INVALID, 52);
  CHECK(bk_ui_set_thumbnail(ui, BK_UI_ROOT, 1, pic) == BK_ERR_INVALID, 53);
  bk_surface_free(empty);
  bk_surface_free(pic);
  CHECK(bk_ui_remove(ui, grid) == BK_OK, 54);
  size_t owned = 1;
  CHECK(bk_ui_owned_image_count(ui, &owned) == BK_OK && owned == 0, 55);
  CHECK(bk_ui_free(ui) == BK_OK, 56);
  CHECK(bk_ui_grid_columns(ui, grid, &cols) == BK_ERR_HANDLE, 57);
  puts("ui thumbs smoke ok");
  return 0;
}

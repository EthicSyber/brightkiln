/* Commands, menus, context menus and shortcuts from C (0.34 3b1): a menu bar opened and chosen from the keyboard and
 * the pointer, a context menu, shortcuts in and out of a text input, shortcuts text, and misuse.
 * Build: cc -Wall -Wextra -Werror -Iinclude tests/c/ui_menus_smoke.c -Ltarget/release -lbrightkiln -lm */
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

/* The next event's kind and data, or -1 when there is none. */
static int next(BkUi *ui, uint32_t *widget, uint64_t *data) {
  BkUiEvent e;
  if (bk_ui_poll(ui, &e) != 1) return -1;
  *widget = e.widget;
  *data = e.data;
  return (int)e.kind;
}

/* Skip events until one of `kind`; its data, or UINT64_MAX. */
static uint64_t find(BkUi *ui, uint32_t kind, uint32_t *widget) {
  uint64_t data = 0;
  int k;
  while ((k = next(ui, widget, &data)) >= 0)
    if ((uint32_t)k == kind) return data;
  return UINT64_MAX;
}

int main(void) {
  BkUi *ui = NULL;
  uint32_t col, bar, file, edit, save_item, input, ctx, w, n;
  uint32_t save, undo, grid, anon;
  CHECK(bk_ui_new(400, 300, &ui) == BK_OK, 1);
  CHECK(bk_ui_set_platform(ui, BK_UI_PLATFORM_OTHER) == BK_OK, 2);
  CHECK(bk_ui_add_column(ui, BK_UI_ROOT, &col) == BK_OK, 3);
  CHECK(bk_ui_add_menu_bar(ui, col, &bar) == BK_OK, 4);
  CHECK(bk_ui_command_add(ui, S("file.save"), &save) == BK_OK, 5);
  CHECK(bk_ui_command_add(ui, S("edit.undo"), &undo) == BK_OK, 6);
  CHECK(bk_ui_command_add(ui, S("view.grid"), &grid) == BK_OK, 7);
  CHECK(bk_ui_command_set_check(ui, grid, BK_UI_CHECK_CHECK, 0) == BK_OK, 8);
  CHECK(bk_ui_shortcut_bind(ui, save, S("primary+s"), 0) == BK_OK, 9);
  CHECK(bk_ui_shortcut_bind(ui, undo, S("primary+z"), 0) == BK_OK, 10);
  CHECK(bk_ui_shortcut_bind(ui, grid, S("g"), 0) == BK_OK, 11);
  CHECK(bk_ui_shortcut_bind(ui, undo, S("ctrl+s"), 0) == BK_ERR_INVALID, 12); /* collides with primary+s */
  CHECK(bk_ui_add_menu(ui, bar, S("&File"), &file) == BK_OK, 13);
  CHECK(bk_ui_add_menu_item(ui, file, S("&Save"), save, &save_item) == BK_OK, 14);
  CHECK(bk_ui_add_menu_separator(ui, file, &w) == BK_OK, 15);
  CHECK(bk_ui_add_menu_item(ui, file, S("Show &grid"), grid, &w) == BK_OK, 16);
  CHECK(bk_ui_add_menu(ui, bar, S("&Edit"), &edit) == BK_OK, 17);
  CHECK(bk_ui_add_menu_item(ui, edit, S("&Undo"), undo, &w) == BK_OK, 18);
  CHECK(bk_ui_add_menu_item(ui, edit, S("Anything"), 0, &w) == BK_OK, 19);
  CHECK(bk_ui_menu_item_command(ui, w, &anon) == BK_OK && anon == 4, 20);
  CHECK(bk_ui_add_text_input(ui, col, S(""), &input) == BK_OK, 21);
  CHECK(bk_ui_add_menu(ui, col, S("Context"), &ctx) == BK_OK, 22);
  CHECK(bk_ui_add_menu_item(ui, ctx, S("&Undo"), undo, &w) == BK_OK, 23);
  CHECK(bk_ui_set_context_menu(ui, input, ctx) == BK_OK, 24);

  /* Keyboard: Alt+F opens File, Down skips the separator... G chooses Show grid by its mnemonic. */
  uint32_t ev_widget;
  CHECK(bk_ui_key(ui, BK_K_F, 1, BK_UI_MOD_ALT) == 1, 30);
  size_t count = 0;
  uint32_t open[4];
  CHECK(bk_ui_open_menus(ui, open, 4, &count) == BK_OK && count == 1 && open[0] == file, 31);
  CHECK(bk_ui_menu_highlight(ui, &w) == BK_OK && w == save_item, 32);
  CHECK(bk_ui_key(ui, BK_K_G, 1, 0) == 1, 33);
  CHECK(bk_ui_command_checked(ui, grid) == 1, 34);
  CHECK(find(ui, BK_UI_EVENT_COMMAND, &ev_widget) == grid, 35);
  CHECK(bk_ui_menus_active(ui) == 0, 36);

  /* The pointer: click the Edit title, then its Undo row. */
  BkUiRect r;
  CHECK(bk_ui_layout(ui) == BK_OK, 40);
  CHECK(bk_ui_menu_title_rect(ui, edit, &r) == 1, 41);
  CHECK(bk_ui_pointer_button(ui, 1, 1, r.x + 2, r.y + 2) == 1, 42);
  CHECK(bk_ui_pointer_button(ui, 1, 0, r.x + 2, r.y + 2) == 1, 43);
  CHECK(bk_ui_menu_popup_rect(ui, edit, &r) == 1, 44);
  uint32_t undo_row = edit + 1;
  CHECK(bk_ui_menu_row_rect(ui, undo_row, &r) == 1, 45);
  bk_ui_pointer_moved(ui, r.x + 3, r.y + 3);
  bk_ui_pointer_button(ui, 1, 1, r.x + 3, r.y + 3);
  bk_ui_pointer_button(ui, 1, 0, r.x + 3, r.y + 3);
  CHECK(find(ui, BK_UI_EVENT_COMMAND, &ev_widget) == undo && ev_widget == undo_row, 46);

  /* Shortcuts: g types into the focused input, Ctrl+S runs Save; the Menu key opens the input's context menu. */
  CHECK(bk_ui_focus(ui, input) == BK_OK, 50);
  CHECK(bk_ui_key(ui, BK_K_G, 1, 0) == 1, 51);
  CHECK(bk_ui_type_text(ui, S("g")) == 1, 52);
  CHECK(bk_ui_key(ui, BK_K_S, 1, BK_UI_MOD_CTRL) == 1, 53);
  CHECK(find(ui, BK_UI_EVENT_COMMAND, &ev_widget) == save && ev_widget == input, 54);
  CHECK(bk_ui_command_checked(ui, grid) == 1, 55); /* g went to the text */
  CHECK(bk_ui_key(ui, BK_K_MENU, 1, 0) == 1, 56);
  CHECK(bk_ui_menu_target(ui, ctx, &w) == BK_OK && w == input, 57);
  CHECK(bk_ui_key(ui, BK_K_ESCAPE, 1, 0) == 1, 58);

  /* Shortcuts text: written, changed, read back; an error names its line. */
  char buf[512];
  size_t len = 0;
  CHECK(bk_ui_shortcuts_text(ui, (uint8_t *)buf, sizeof buf, &len) == BK_OK, 60);
  const char *want = "brightkiln shortcuts 1\nfile.save = primary+s\nedit.undo = primary+z\nview.grid = g\n";
  CHECK(len == strlen(want) && memcmp(buf, want, len) == 0, 61);
  CHECK(bk_ui_set_shortcuts_text(ui, S("brightkiln shortcuts 1\nview.grid = f5\n"), NULL) == BK_OK, 62);
  uint32_t line = 0;
  CHECK(bk_ui_set_shortcuts_text(ui, S("brightkiln shortcuts 1\n\nnope = f6\n"), &line) == BK_ERR_INVALID && line == 3, 63);
  CHECK(bk_ui_shortcut_count(ui, grid, &n) == BK_OK && n == 1, 64);
  CHECK(bk_ui_shortcut_label(ui, S("primary+shift+z"), (uint8_t *)buf, sizeof buf, &len) == BK_OK, 65);
  CHECK(len == 12 && memcmp(buf, "Ctrl+Shift+Z", 12) == 0, 66);

  /* Misuse fails cleanly. */
  CHECK(bk_ui_shortcut_bind(ui, save, S("ctrl+"), 0) == BK_ERR_INVALID, 70);
  CHECK(bk_ui_command_set_enabled(ui, 99, 1) == BK_ERR_INVALID, 71);
  CHECK(bk_ui_add_menu_item(ui, BK_UI_ROOT, S("x"), 0, &w) == BK_ERR_INVALID, 72);
  CHECK(bk_ui_open_menus(ui, NULL, 0, NULL) == BK_ERR_NULL, 73);
  CHECK(bk_ui_free(ui) == BK_OK, 74);
  CHECK(bk_ui_menus_active(ui) == BK_ERR_HANDLE, 75);
  puts("ui menus smoke ok");
  return 0;
}

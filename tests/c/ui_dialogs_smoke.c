/* Modal dialogs from C (0.34): a dialog built and opened, the focus inside and given back, Enter and Escape,
 * a press outside taken, a question stacked over it, a holding dialog, the theme's dim, and misuse.
 * Build: cc -Wall -Wextra -Werror -Iinclude tests/c/ui_dialogs_smoke.c -Ltarget/release -lbrightkiln -lm */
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

/* Skip events until one of `kind` on `widget`; its data, or UINT64_MAX. */
static uint64_t find(BkUi *ui, uint32_t kind, uint32_t widget) {
  BkUiEvent e;
  while (bk_ui_poll(ui, &e) == 1)
    if (e.kind == kind && e.widget == widget) return e.data;
  return UINT64_MAX;
}

int main(void) {
  BkUi *ui = NULL;
  uint32_t col, save, dialog, body, field, ok, cancel, q, w, yes;
  BkUiRect r;
  CHECK(bk_ui_new(480, 320, &ui) == BK_OK, 1);
  CHECK(bk_ui_add_column(ui, BK_UI_ROOT, &col) == BK_OK, 2);
  CHECK(bk_ui_add_button(ui, col, S("Save"), &save) == BK_OK, 3);
  CHECK(bk_ui_add_dialog(ui, S("Rename"), &dialog) == BK_OK, 4);
  CHECK(bk_ui_dialog_body(ui, dialog, &body) == BK_OK, 5);
  CHECK(bk_ui_add_text_input(ui, body, S("Layer 1"), &field) == BK_OK, 6);
  CHECK(bk_ui_add_dialog_button(ui, dialog, S("OK"), 1, &ok) == BK_OK, 7);
  CHECK(bk_ui_add_dialog_button(ui, dialog, S("Cancel"), 2, &cancel) == BK_OK, 8);
  CHECK(bk_ui_set_dialog_default(ui, dialog, ok) == BK_OK, 9);
  CHECK(bk_ui_set_dialog_cancel(ui, dialog, 1, 2) == BK_OK, 10);

  /* Opened: the focus is inside; typing and Enter answer OK; the focus comes back. */
  CHECK(bk_ui_focus(ui, save) == BK_OK, 20);
  CHECK(bk_ui_open_dialog(ui, dialog) == BK_OK, 21);
  CHECK(bk_ui_focused(ui, &w) == 1 && w == field, 22);
  CHECK(bk_ui_type_text(ui, S("!")) == 1, 23);
  CHECK(bk_ui_key(ui, BK_K_RETURN, 1, 0) == 1, 24);
  CHECK(find(ui, BK_UI_EVENT_DIALOG_CLOSED, dialog) == 1, 25);
  CHECK(bk_ui_focused(ui, &w) == 1 && w == save, 26);

  /* A press outside is taken and clicks nothing; Escape answers Cancel. */
  CHECK(bk_ui_open_dialog(ui, dialog) == BK_OK, 30);
  CHECK(bk_ui_rect(ui, save, &r) == 1, 31);
  CHECK(bk_ui_pointer_button(ui, 1, 1, r.x + 2, r.y + 2) == 1, 32);
  CHECK(bk_ui_pointer_button(ui, 1, 0, r.x + 2, r.y + 2) == 1, 33);
  CHECK(bk_ui_clicked(ui, save) == 0, 34);
  CHECK(bk_ui_key(ui, BK_K_ESCAPE, 1, 0) == 1, 35);
  CHECK(find(ui, BK_UI_EVENT_DIALOG_CLOSED, dialog) == 2, 36);

  /* A question stacked over the dialog; the dim drawn once. */
  CHECK(bk_ui_open_dialog(ui, dialog) == BK_OK, 40);
  CHECK(bk_ui_question_dialog(ui, S("Sure?"), S("Rename it?"), BK_UI_BUTTONS_YES_NO, &q) == BK_OK, 41);
  uint32_t open[4];
  size_t n = 0;
  CHECK(bk_ui_dialogs(ui, open, 4, &n) == BK_OK && n == 2 && open[0] == dialog && open[1] == q, 42);
  CHECK(bk_ui_dialog_default(ui, q, &yes) == BK_OK && bk_ui_focused(ui, &w) == 1 && w == yes, 43);
  CHECK(bk_ui_rect(ui, yes, &r) == 1, 44);
  bk_ui_pointer_moved(ui, r.x + 2, r.y + 2);
  bk_ui_pointer_button(ui, 1, 1, r.x + 2, r.y + 2);
  bk_ui_pointer_button(ui, 1, 0, r.x + 2, r.y + 2);
  CHECK(find(ui, BK_UI_EVENT_DIALOG_CLOSED, q) == BK_UI_ANSWER_YES, 45);
  CHECK(bk_ui_focused(ui, &w) == 1 && w == field, 46);

  /* A holding dialog responds and stays until closed. */
  CHECK(bk_ui_set_dialog_hold(ui, dialog, 1) == BK_OK, 50);
  CHECK(bk_ui_key(ui, BK_K_ESCAPE, 1, 0) == 1, 51);
  CHECK(find(ui, BK_UI_EVENT_DIALOG_RESPONSE, dialog) == 2, 52);
  CHECK(bk_ui_is_dialog_open(ui, dialog) == 1, 53);
  CHECK(bk_ui_close_dialog(ui, dialog, 9) == BK_OK, 54);
  CHECK(find(ui, BK_UI_EVENT_DIALOG_CLOSED, dialog) == 9, 55);
  CHECK(bk_ui_is_dialog_open(ui, dialog) == 0, 56);

  /* The theme's dim. */
  BkUiTheme t = {.struct_size = sizeof(BkUiTheme)};
  CHECK(bk_ui_theme(ui, &t) == BK_OK && t.dim == 0x00000066u, 60);

  /* Misuse fails cleanly. */
  CHECK(bk_ui_close_dialog(ui, dialog, 1) == BK_ERR_INVALID, 70);
  CHECK(bk_ui_open_dialog(ui, save) == BK_ERR_INVALID, 71);
  CHECK(bk_ui_remove(ui, body) == BK_ERR_INVALID, 72);
  CHECK(bk_ui_question_dialog(ui, S("x"), S("y"), 9, &w) == BK_ERR_INVALID, 73);
  CHECK(bk_ui_dialogs(ui, NULL, 0, NULL) == BK_ERR_NULL, 74);
  CHECK(bk_ui_free(ui) == BK_OK, 75);
  CHECK(bk_ui_open_dialog(ui, dialog) == BK_ERR_HANDLE, 76);
  puts("ui dialogs smoke ok");
  return 0;
}

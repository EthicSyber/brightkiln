/* The UI C API from C: a menu built from every kind of widget, layout settings and rectangles, styles and themes,
 * fonts and images, the controls (checkbox, slider, text input, viewport), focus and keys, the pointer, actions
 * navigation, events, the draw list, drawing onto a software surface, window events with -DBK_WINDOW, a GPU canvas
 * with -DBK_GPU (skipped if there is no GPU), misuse, and the panels, docking, views and text editing (codes 250+).
 * Build: cc -Wall -Wextra -Werror -Iinclude tests/c/ui_smoke.c -Ltarget/release -lbrightkiln -lm
 * (add -DBK_GPU -DBK_WINDOW for those parts, with a library built with --features gpu). */
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include <stdlib.h>
#include <string.h>
#include "brightkiln.h"

#define CHECK(cond, code)                                                     \
  do {                                                                        \
    if (!(cond)) {                                                            \
      char msg[256];                                                          \
      size_t n = bk_last_error_message((uint8_t *)msg, sizeof msg - 1);       \
      msg[n < sizeof msg - 1 ? n : sizeof msg - 1] = 0;                       \
      fprintf(stderr, "check %d failed at line %d (%s)\n", code, __LINE__, msg); \
      return code;                                                            \
    }                                                                         \
  } while (0)

#define S(t) (t), strlen(t)
#define BG 0x283C46FFu

static BkUiSize fixed(float v) {
  BkUiSize s = {BK_UI_SIZE_FIXED, v};
  return s;
}

static BkUiSize fit(void) {
  BkUiSize s = {BK_UI_SIZE_FIT, 0};
  return s;
}

static BkUiSize fill(float w) {
  BkUiSize s = {BK_UI_SIZE_FILL, w};
  return s;
}

static BkUiEdges all(float v) {
  BkUiEdges e = {v, v, v, v};
  return e;
}

static uint32_t px(const BkSurface *s, int x, int y) {
  uint32_t c = 0;
  bk_surface_get_pixel((BkSurface *)s, x, y, &c);
  return c;
}

/* 0.29: panels, docking, views and text editing. */

typedef struct {
  size_t n;
} Rows;

static size_t rows_count(void *user, int32_t has_parent, uint64_t parent) {
  const Rows *r = (const Rows *)user;
  if (!has_parent) return r->n;
  return parent < 10000 && parent % 2 == 0 ? 3 : 0; /* even top-level rows have three children */
}

static void rows_row(void *user, int32_t has_parent, uint64_t parent, size_t index, BkUiRow *row) {
  (void)user;
  uint64_t key = has_parent ? parent * 10 + index : 1000 + index;
  char cell[32];
  snprintf(cell, sizeof cell, "row %llu", (unsigned long long)key);
  bk_ui_row_set_key(row, key);
  bk_ui_row_add_cell(row, S(cell));
  bk_ui_row_add_cell(row, S(key % 2 ? "odd" : "even"));
  bk_ui_row_set_has_children(row, !has_parent && key % 2 == 0);
}

static int32_t rows_parent(void *user, uint64_t key, uint64_t *parent) {
  (void)user;
  if (key < 10000) return 0;
  *parent = key / 10;
  return 1;
}

static int released;
static void rows_release(void *user) {
  (void)user;
  released++;
}

static BkUi *outer_ui;
static int32_t inner_code;
static size_t sneaky_count(void *user, int32_t has_parent, uint64_t parent) {
  (void)user, (void)has_parent, (void)parent;
  size_t n;
  inner_code = bk_ui_view_row_count(outer_ui, 2, &n);
  return 1;
}

typedef struct {
  char text[256];
  size_t len;
  int has;
} Board;

static int32_t board_get(void *user, uint8_t *buf, size_t cap, size_t *len) {
  Board *b = (Board *)user;
  if (!b->has) return 0;
  *len = b->len;
  if (b->len <= cap) memcpy(buf, b->text, b->len);
  return 1;
}

static void board_set(void *user, const char *text, size_t len) {
  Board *b = (Board *)user;
  b->len = len < sizeof b->text ? len : sizeof b->text;
  memcpy(b->text, text, b->len);
  b->has = 1;
}

static int advanced(void) {
  BkUi *ui;
  CHECK(bk_ui_new(640, 480, &ui) == BK_OK, 250);
  uint32_t split, tabs, scroll, page1, page2, x;
  CHECK(bk_ui_add_split(ui, BK_UI_ROOT, BK_UI_HORIZONTAL, &split) == BK_OK, 251);
  CHECK(bk_ui_set_size(ui, split, fill(1), fill(1)) == BK_OK, 252);
  CHECK(bk_ui_add_tabs(ui, split, &tabs) == BK_OK && bk_ui_add_scroll(ui, split, &scroll) == BK_OK, 253);
  CHECK(bk_ui_set_pane_weight(ui, scroll, 2) == BK_OK, 254);
  CHECK(bk_ui_add_column(ui, tabs, &page1) == BK_OK && bk_ui_add_column(ui, tabs, &page2) == BK_OK, 255);
  CHECK(bk_ui_set_tab_title(ui, page1, S("Scene")) == BK_OK, 256);
  CHECK(bk_ui_set_tab_title(ui, page2, S("Log")) == BK_OK, 257);
  CHECK(bk_ui_select_tab(ui, page2) == BK_OK && bk_ui_selected_tab(ui, tabs, &x) == 1 && x == page2, 258);
  for (int i = 0; i < 40; i++) CHECK(bk_ui_add_label(ui, scroll, S("a line of text"), &x) == BK_OK, 259);
  CHECK(bk_ui_layout(ui) == BK_OK, 260);
  BkUiRect r;
  CHECK(bk_ui_rect(ui, scroll, &r) == 1, 261);
  CHECK(bk_ui_pointer_wheel(ui, 0, -3, r.x + 4, r.y + 4) == 1, 262);
  BkUiEvent e;
  CHECK(bk_ui_poll(ui, &e) == 1 && e.kind == BK_UI_EVENT_SCROLLED && e.widget == scroll, 263);
  float ox, oy, cw, ch;
  CHECK(bk_ui_scroll_offset(ui, scroll, &ox, &oy) == BK_OK && oy == 120.0f, 264);
  CHECK(bk_ui_scroll_content_size(ui, scroll, &cw, &ch) == BK_OK && ch > 400, 265);
  CHECK(bk_ui_tab_rect(ui, page1, &r) == 1 && r.w > 0, 266);
  CHECK(bk_ui_set_scroll_axes(ui, tabs, 1, 1) == BK_ERR_INVALID, 267);
  CHECK(bk_ui_remove(ui, split) == BK_OK, 268);

  /* Docking. */
  uint32_t dock, scene, props, root, floats[4];
  size_t n;
  CHECK(bk_ui_add_dock(ui, BK_UI_ROOT, &dock) == BK_OK, 270);
  CHECK(bk_ui_set_size(ui, dock, fill(1), fill(1)) == BK_OK, 271);
  CHECK(bk_ui_add_dock_panel(ui, dock, S("scene"), S("Scene"), &scene) == BK_OK, 272);
  CHECK(bk_ui_add_dock_panel(ui, dock, S("props"), S("Properties"), &props) == BK_OK, 273);
  CHECK(bk_ui_dock_root(ui, dock, &root) == 1, 274);
  BkUiDockTarget to = {0};
  to.kind = BK_UI_DOCK_SPLIT;
  to.node = root;
  to.side = BK_UI_SIDE_RIGHT;
  CHECK(bk_ui_dock_move(ui, props, &to) == BK_OK, 275);
  to.kind = BK_UI_DOCK_FLOAT;
  to.rect[0] = 40, to.rect[1] = 40, to.rect[2] = 200, to.rect[3] = 150;
  CHECK(bk_ui_dock_move(ui, props, &to) == BK_OK, 276);
  CHECK(bk_ui_dock_floats(ui, dock, floats, 4, &n) == BK_OK && n == 1, 277);
  CHECK(bk_ui_dock_of(ui, floats[0], &x) == 1 && x == dock, 278);
  CHECK(bk_ui_dock_panel(ui, dock, S("props"), &x) == 1 && x == props, 279);
  char layout[1024];
  size_t len;
  CHECK(bk_ui_dock_layout_text(ui, dock, (uint8_t *)layout, sizeof layout, &len) == BK_OK, 280);
  CHECK(len < sizeof layout && strncmp(layout, "brightkiln dock 1\n", 18) == 0, 281);
  uint32_t line = 0;
  const char *wrong = "brightkiln dock 1\nwhat\n";
  CHECK(bk_ui_set_dock_layout_text(ui, dock, S(wrong), &line) == BK_ERR_INVALID && line == 2, 282);
  CHECK(bk_ui_set_dock_layout_text(ui, dock, layout, len, NULL) == BK_OK, 283);
  CHECK(bk_ui_remove(ui, dock) == BK_OK, 284);

  /* Views: a tree from C callbacks. */
  uint32_t tree;
  Rows rows = {20};
  BkUiRowSource src = {0};
  src.user = &rows;
  src.count = rows_count;
  src.row = rows_row;
  src.parent = rows_parent;
  src.release = rows_release;
  CHECK(bk_ui_add_tree(ui, BK_UI_ROOT, &tree) == BK_OK, 290);
  CHECK(bk_ui_set_size(ui, tree, fill(1), fill(1)) == BK_OK, 291);
  CHECK(bk_ui_set_view_source(ui, tree, &src) == BK_OK, 292);
  CHECK(bk_ui_view_row_count(ui, tree, &n) == BK_OK && n == 20, 293);
  CHECK(bk_ui_set_expanded(ui, tree, 1000, 1) == BK_OK, 294);
  CHECK(bk_ui_view_row_count(ui, tree, &n) == BK_OK && n == 23, 295);
  uint64_t key;
  CHECK(bk_ui_view_row_at(ui, tree, 2, &key) == 1 && key == 10001, 296);
  CHECK(bk_ui_focus(ui, tree) == BK_OK && bk_ui_set_view_cursor(ui, tree, 1002) == BK_OK, 297);
  CHECK(bk_ui_key(ui, BK_K_RIGHT, 1, 0) == 1, 298);
  CHECK(bk_ui_poll(ui, &e) == 1 && e.kind == BK_UI_EVENT_EXPANDED && e.data == 1002, 299);
  CHECK(bk_ui_key(ui, BK_K_DOWN, 1, 0) == 1, 300);
  CHECK(bk_ui_poll(ui, &e) == 1 && e.kind == BK_UI_EVENT_CHANGED, 301);
  uint64_t sel[4];
  CHECK(bk_ui_selection(ui, tree, sel, 4, &n) == BK_OK && n == 1 && sel[0] == 10020, 302);
  CHECK(bk_ui_set_view_source(ui, tree, NULL) == BK_OK && released == 1, 303);
  outer_ui = ui;
  src.count = sneaky_count;
  src.release = NULL;
  CHECK(bk_ui_set_view_source(ui, tree, &src) == BK_OK && bk_ui_layout(ui) == BK_OK, 304);
  CHECK(inner_code == BK_ERR_INVALID, 305); /* a callback can't call back into its Ui */
  CHECK(bk_ui_remove(ui, tree) == BK_OK, 306);

  /* A table. */
  uint32_t table;
  size_t col;
  CHECK(bk_ui_add_table(ui, BK_UI_ROOT, &table) == BK_OK, 310);
  CHECK(bk_ui_add_table_column(ui, table, S("Name"), fill(1), &col) == BK_OK && col == 0, 311);
  CHECK(bk_ui_add_table_column(ui, table, S("Parity"), fixed(80), &col) == BK_OK && col == 1, 312);
  src.count = rows_count;
  CHECK(bk_ui_set_view_source(ui, table, &src) == BK_OK, 313);
  CHECK(bk_ui_set_sort_indicator(ui, table, &col, 1) == BK_OK, 314);
  int32_t asc;
  CHECK(bk_ui_sort_indicator(ui, table, &col, &asc) == 1 && col == 1 && asc == 1, 315);
  CHECK(bk_ui_set_selection_mode(ui, table, BK_UI_SELECT_MULTI) == BK_OK, 316);
  uint64_t keys[2] = {1001, 1003};
  CHECK(bk_ui_set_selection(ui, table, keys, 2) == BK_OK && bk_ui_is_selected(ui, table, 1003) == 1, 317);
  CHECK(bk_ui_remove(ui, table) == BK_OK, 318);

  /* Text editing with a C clipboard. */
  uint32_t area;
  Board board = {{0}, 0, 0};
  BkUiClipboard clip = {0};
  clip.user = &board;
  clip.get = board_get;
  clip.set = board_set;
  CHECK(bk_ui_set_clipboard(ui, &clip) == BK_OK, 320);
  CHECK(bk_ui_add_text_area(ui, BK_UI_ROOT, S("hello\nworld"), &area) == BK_OK, 321);
  CHECK(bk_ui_text_line_count(ui, area, &n) == BK_OK && n == 2, 322);
  CHECK(bk_ui_set_text_selection(ui, area, 6, 11) == BK_OK, 323);
  char buf[64];
  CHECK(bk_ui_selected_text(ui, area, (uint8_t *)buf, sizeof buf, &len) == BK_OK && len == 5, 324);
  CHECK(memcmp(buf, "world", 5) == 0, 325);
  CHECK(bk_ui_focus(ui, area) == BK_OK && bk_ui_key(ui, BK_K_C, 1, BK_MOD_CTRL) == 1, 326);
  CHECK(board.has && board.len == 5, 327);
  CHECK(bk_ui_set_text_selection(ui, area, 0, 5) == BK_OK, 328);
  CHECK(bk_ui_key(ui, BK_K_V, 1, BK_MOD_CTRL) == 1, 329);
  CHECK(bk_ui_text(ui, area, (uint8_t *)buf, sizeof buf, &len) == BK_OK && len == 11, 330);
  CHECK(memcmp(buf, "world\nworld", 11) == 0, 331);
  CHECK(bk_ui_undo(ui, area) == 1 && bk_ui_can_redo(ui, area) == 1, 332);
  CHECK(bk_ui_replace_range(ui, area, 0, 5, S("HELLO")) == BK_OK, 333);
  CHECK(bk_ui_text_len(ui, area, &n) == BK_OK && n == 11, 334);
  BkUiRange cur = {0, 2};
  CHECK(bk_ui_ime_preedit(ui, S("ab"), &cur) == 1 && bk_ui_ime_commit(ui, S("ab")) == 1, 335);
  CHECK(bk_ui_set_wrap(ui, area, 1) == BK_OK && bk_ui_wrap(ui, area) == 1, 336);
  CHECK(bk_ui_set_undo_limit(ui, area, 10) == BK_OK, 337);
  CHECK(bk_ui_step(ui, 0.5f) == BK_OK, 338);
  double t;
  CHECK(bk_ui_time(ui, &t) == BK_OK && t == 0.5, 339);
  CHECK(bk_ui_replace_range(ui, area, 9, 2, S("x")) == BK_ERR_INVALID, 340);
  {
    uint32_t find_area, found = 0, flags = 0;
    size_t current = 0, count = 0, qn = 0;
    uint8_t q[8];
    CHECK(bk_ui_add_text_area(ui, BK_UI_ROOT, S("one ONE stone"), &find_area) == BK_OK, 360);
    CHECK(bk_ui_set_find(ui, find_area, S("one"), BK_FIND_WHOLE_WORD) == BK_OK, 361);
    CHECK(bk_ui_find_query(ui, find_area, q, sizeof q, &qn, &flags) == BK_OK && qn == 3 && flags == 2, 362);
    CHECK(bk_ui_find_next(ui, find_area, 1, &found) == BK_OK && found == 1, 363);
    CHECK(bk_ui_find_status(ui, find_area, &current, &count) == BK_OK && current == 1 && count == 2, 364);
    CHECK(bk_ui_replace_match(ui, find_area, S("two"), &found) == BK_OK && found == 1, 365);
    CHECK(bk_ui_set_find(ui, find_area, S("one"), 0) == BK_OK, 366);
    CHECK(bk_ui_replace_all(ui, find_area, S("1"), 0, &count) == BK_OK && count == 2, 367);
    CHECK(bk_ui_text(ui, find_area, q, 0, &qn) == BK_OK && qn == 9, 368); /* "two 1 st1" */
    CHECK(bk_ui_remove(ui, find_area) == BK_OK, 369);
  }
  /* Byte offsets (0.36): "é" is two bytes; the converters give Python's character offsets. */
  uint32_t accent = 0;
  size_t chars = 0, byte = 0;
  CHECK(bk_ui_add_text_input(ui, BK_UI_ROOT, S("caf\xc3\xa9!"), &accent) == BK_OK, 341);
  CHECK(bk_ui_text_len(ui, accent, &n) == BK_OK && n == 6, 342);
  CHECK(bk_ui_text_chars(ui, accent, &chars) == BK_OK && chars == 5, 343);
  CHECK(bk_ui_set_text_selection(ui, accent, 3, 4) == BK_ERR_INVALID, 344);
  CHECK(bk_ui_set_text_selection(ui, accent, 3, 5) == BK_OK, 345);
  CHECK(bk_ui_text_bytes_to_chars(ui, accent, 5, &chars) == BK_OK && chars == 4, 346);
  CHECK(bk_ui_text_chars_to_bytes(ui, accent, 4, &byte) == BK_OK && byte == 5, 347);
  /* No link under the pointer (0.36: links are tagged spans of rich labels; see the text smoke test). */
  CHECK(bk_ui_hovered_link(ui, NULL, NULL) == 0 && BK_UI_EVENT_LINK == 24, 348);

  /* Immediate-style panels: a split of a scroll box and tabs; the user's tab choice persists. */
  uint32_t ipanel = 0, isplit = 0, ibox = 0, itabs = 0, ipage = 0, isplit2 = 0, itabs2 = 0;
  CHECK(bk_ui_add_column(ui, BK_UI_ROOT, &ipanel) == BK_OK, 350);
  int shown[2][2] = {{0, 0}, {0, 0}};
  for (int f = 0; f < 2; f++) {
    CHECK(bk_ui_imm_begin(ui, ipanel) == BK_OK, 351);
    CHECK(bk_ui_imm_begin_split(ui, BK_UI_HORIZONTAL, f ? &isplit2 : &isplit) == BK_OK, 352);
    CHECK(bk_ui_imm_begin_scroll(ui, &ibox) == BK_OK && bk_ui_imm_pane_weight(ui, 2.0f) == BK_OK, 353);
    CHECK(bk_ui_imm_label(ui, S("line"), NULL) == BK_OK && bk_ui_imm_end_scope(ui) == BK_OK, 354);
    CHECK(bk_ui_imm_begin_tabs(ui, f ? &itabs2 : &itabs) == BK_OK, 355);
    shown[f][0] = bk_ui_imm_begin_tab(ui, S("Scene"));
    CHECK(bk_ui_imm_end_scope(ui) == BK_OK, 356);
    shown[f][1] = bk_ui_imm_begin_tab(ui, S("Assets"));
    CHECK(bk_ui_imm_last(ui, &ipage) == BK_OK && ipage != 0, 357);
    CHECK(bk_ui_imm_end(ui) == BK_OK, 358);
    if (f == 0) CHECK(bk_ui_select_tab(ui, ipage) == BK_OK, 359);
  }
  CHECK(shown[0][0] == 1 && shown[0][1] == 0 && shown[1][0] == 0 && shown[1][1] == 1, 360);
  CHECK(isplit == isplit2 && itabs == itabs2, 361);
  float iw = 0.0f;
  CHECK(bk_ui_pane_weight(ui, ibox, &iw) == BK_OK && iw == 2.0f, 362);
  CHECK(bk_ui_imm_begin(ui, ipanel) == BK_OK && bk_ui_imm_begin_tab(ui, S("x")) == BK_ERR_INVALID, 363);
  CHECK(bk_ui_imm_pane_weight(ui, 1.0f) == BK_ERR_INVALID && bk_ui_imm_end(ui) == BK_OK, 364);
  CHECK(bk_ui_free(ui) == BK_OK, 349);
  return 0;
}

/* An inspector's data (keys 1 to 4): a group, a number, a read-only bool and a choice. */
static float speed = 2.5f;
static int insp_released;
static uint32_t last_kind;
static size_t last_index;

static size_t props_count(void *user) {
  (void)user;
  return 4;
}

static void props_property(void *user, size_t index, BkUiProperty *p) {
  (void)user;
  bk_ui_property_set_key(p, index + 1);
  switch (index) {
  case 0:
    bk_ui_property_set_name(p, S("Motion")); /* a group: the default */
    break;
  case 1:
    bk_ui_property_set_name(p, S("Speed"));
    bk_ui_property_set_depth(p, 1);
    bk_ui_property_number(p, speed, 0, 10, 0.5f);
    break;
  case 2:
    bk_ui_property_set_name(p, S("Locked"));
    bk_ui_property_bool(p, 1);
    bk_ui_property_set_read_only(p, 1);
    break;
  default:
    bk_ui_property_set_name(p, S("Mode"));
    bk_ui_property_choice(p, 0);
    bk_ui_property_add_option(p, S("walk"));
    bk_ui_property_add_option(p, S("run"));
    break;
  }
}

static int32_t props_set(void *user, uint64_t key, const BkUiPropValue *v) {
  (void)user;
  last_kind = v->kind;
  last_index = v->index;
  if (key == 2 && v->kind == BK_UI_PROP_NUMBER) speed = v->number;
  return key == 2 || key == 4;
}

static void props_release(void *user) {
  (void)user;
  insp_released++;
}

static int insp_anim(void) {
  BkUi *ui;
  uint32_t insp, ed, x, btn, a1, a2;
  int32_t open;
  float w, v4[4];
  BkUiEvent e;
  BkUiRect r;
  CHECK(bk_ui_new(400, 300, &ui) == BK_OK, 370);
  CHECK(bk_ui_add_inspector(ui, BK_UI_ROOT, &insp) == BK_OK, 371);
  CHECK(bk_ui_set_size(ui, insp, fill(1), fill(1)) == BK_OK, 408);
  BkUiPropertySource src = {NULL, props_count, props_property, props_set, props_release};
  CHECK(bk_ui_set_inspector_source(ui, insp, &src) == BK_OK, 372);
  CHECK(bk_ui_layout(ui) == BK_OK && bk_ui_inspector_widget(ui, insp, 4, &ed) == 1, 373);
  CHECK(bk_ui_rect(ui, ed, &r) == 1, 374);
  bk_ui_pointer_button(ui, 1, 1, r.x + 3, r.y + 3);
  bk_ui_pointer_button(ui, 1, 0, r.x + 3, r.y + 3);
  int edited = 0;
  while (bk_ui_poll(ui, &e) == 1)
    if (e.kind == BK_UI_EVENT_EDITED && e.data == 4) edited++;
  CHECK(last_kind == BK_UI_PROP_CHOICE && last_index == 1, 409);
  CHECK(edited == 1, 375);
  CHECK(bk_ui_inspector_widget(ui, insp, 99, &x) == 0 && x == 0, 376);
  CHECK(bk_ui_set_inspector_name_width(ui, insp, 90) == BK_OK, 377);
  CHECK(bk_ui_inspector_name_width(ui, insp, &w) == BK_OK && w == 90, 378);
  CHECK(bk_ui_set_inspector_expanded(ui, insp, 1, 0) == BK_OK, 379);
  CHECK(bk_ui_inspector_expanded(ui, insp, 1, &open) == 1 && open == 0, 380);
  CHECK(bk_ui_inspector_widget(ui, insp, 2, &x) == 0, 381); /* under the collapsed group */
  CHECK(bk_ui_inspector_expanded(ui, insp, 2, &open) == 0, 382); /* not a group */
  CHECK(bk_ui_inspector_refresh(ui, insp) == BK_OK, 383);
  CHECK(bk_ui_set_inspector_source(ui, insp, NULL) == BK_OK && insp_released == 1, 384);
  CHECK(bk_ui_set_inspector_source(ui, BK_UI_ROOT, &src) == BK_ERR_INVALID, 385);
  BkUiPropertySource bad = {NULL, NULL, props_property, NULL, NULL};
  CHECK(bk_ui_set_inspector_source(ui, insp, &bad) == BK_ERR_NULL, 386);
  CHECK(bk_ui_property_bool(NULL, 1) == BK_ERR_NULL, 387);
  CHECK(bk_ui_set_inspector_source(ui, insp, &src) == BK_OK, 388);

  /* Animation. */
  const float to[4] = {12, -4, 0, 0};
  const float half[4] = {0.5f, 0, 0, 0};
  CHECK(bk_ui_add_button(ui, BK_UI_ROOT, S("Go"), &btn) == BK_OK, 389);
  CHECK(bk_ui_animate(ui, btn, BK_UI_ANIM_OFFSET, to, 0.5f, 0, BK_UI_EASE_LINEAR, &a1) == BK_OK && a1 >= 1, 390);
  CHECK(bk_ui_animate(ui, btn, BK_UI_ANIM_OPACITY, half, 0.2f, 0.1f, BK_UI_EASE_OUT_BACK, &a2) == BK_OK, 391);
  CHECK(a2 == a1 + 1 && bk_ui_animating(ui, btn) == 1, 392);
  CHECK(bk_ui_step(ui, 0.25f) == BK_OK, 393);
  CHECK(bk_ui_anim_value(ui, btn, BK_UI_ANIM_OFFSET, v4) == 1 && v4[0] == 6 && v4[1] == -2, 394);
  CHECK(bk_ui_anim_value(ui, btn, BK_UI_ANIM_SCROLL, v4) == 0 && v4[0] == 0, 395);
  CHECK(bk_ui_finish_anims(ui, btn) == BK_OK && bk_ui_animating(ui, btn) == 0, 396);
  int done = 0;
  while (bk_ui_poll(ui, &e) == 1)
    if (e.kind == BK_UI_EVENT_ANIM_DONE && e.widget == btn && (e.data == a1 || e.data == a2)) done++;
  CHECK(done == 2, 397);
  CHECK(bk_ui_anim_value(ui, btn, BK_UI_ANIM_OFFSET, v4) == 1 && v4[0] == 12, 398);
  CHECK(bk_ui_animate(ui, btn, BK_UI_ANIM_VALUE, to, 1, 0, 0, NULL) == BK_ERR_INVALID, 399); /* not a slider */
  CHECK(bk_ui_animate(ui, btn, 9, to, 1, 0, 0, NULL) == BK_ERR_INVALID, 400);
  CHECK(bk_ui_animate(ui, btn, BK_UI_ANIM_OFFSET, NULL, 1, 0, 0, NULL) == BK_ERR_NULL, 401);
  CHECK(bk_ui_cancel_anim(ui, btn, BK_UI_ANIM_TINT) == BK_OK, 402);
  CHECK(bk_ui_imm_animate(ui, BK_UI_ANIM_OFFSET, to, 1, 0, 0) == BK_ERR_INVALID, 403); /* no frame open */

  /* Theme transitions. */
  BkUiTheme t = {.struct_size = sizeof(BkUiTheme)};
  CHECK(bk_ui_theme_default(&t) == BK_OK && t.hover_fade == 0, 404);
  t.hover_fade = 0.15f;
  CHECK(bk_ui_set_theme(ui, &t) == BK_OK, 405);
  t.float_fade = -1;
  CHECK(bk_ui_set_theme(ui, &t) == BK_ERR_INVALID, 406);
  CHECK(bk_ui_free(ui) == BK_OK && insp_released == 2, 407);
  return 0;
}

int main(void) {
  BkUi *ui = NULL;
  CHECK(bk_ui_new(320, 240, &ui) == BK_OK, 1);
  CHECK(bk_ui_live_handles() == 1, 2);
  CHECK(bk_ui_contains(ui, BK_UI_ROOT) == 1, 3);

  /* A centred menu: a title, a row of buttons, a form grid. */
  uint32_t menu, title, buttons, play, quit, form, check, slider, name, img_id, image, view, abox;
  CHECK(bk_ui_add_column(ui, BK_UI_ROOT, &menu) == BK_OK, 10);
  CHECK(bk_ui_set_anchor(ui, menu, BK_UI_ANCHOR_CENTER, 0, 0) == BK_OK, 11);
  CHECK(bk_ui_set_gap(ui, menu, 4) == BK_OK, 12);
  BkUiEdges pad = all(6);
  CHECK(bk_ui_set_padding(ui, menu, &pad) == BK_OK, 13);
  CHECK(bk_ui_set_align(ui, menu, BK_UI_ALIGN_STRETCH) == BK_OK, 14);
  CHECK(bk_ui_add_label(ui, menu, S("Main menu"), &title) == BK_OK, 15);
  CHECK(bk_ui_add_row(ui, menu, &buttons) == BK_OK, 16);
  CHECK(bk_ui_set_gap(ui, buttons, 4) == BK_OK, 17);
  CHECK(bk_ui_add_button(ui, buttons, S("Play"), &play) == BK_OK, 18);
  CHECK(bk_ui_add_button(ui, buttons, S("Quit"), &quit) == BK_OK, 19);
  CHECK(bk_ui_set_size(ui, quit, fixed(60), fit()) == BK_OK, 20);
  BkUiSize cols[2] = {fit(), fill(1)};
  CHECK(bk_ui_add_grid(ui, menu, cols, 2, &form) == BK_OK, 21);
  CHECK(bk_ui_set_columns(ui, form, cols, 2) == BK_OK, 22);
  uint32_t lbl;
  CHECK(bk_ui_add_label(ui, form, S("Sound"), &lbl) == BK_OK, 23);
  CHECK(bk_ui_add_checkbox(ui, form, S("On"), 1, &check) == BK_OK, 24);
  CHECK(bk_ui_add_label(ui, form, S("Volume"), &lbl) == BK_OK, 25);
  CHECK(bk_ui_add_slider(ui, form, 0, 10, 5, &slider) == BK_OK, 26);
  CHECK(bk_ui_add_label(ui, form, S("Name"), &lbl) == BK_OK, 27);
  CHECK(bk_ui_add_text_input(ui, form, S("Ada"), &name) == BK_OK, 28);
  CHECK(bk_ui_set_margin(ui, name, all(1)) == BK_OK, 29);
  CHECK(bk_ui_set_min_max(ui, name, 10, 0, INFINITY, 100) == BK_OK, 30);
  CHECK(bk_ui_add_anchor_box(ui, BK_UI_ROOT, &abox) == BK_OK, 31);

  /* Images: a 4 x 2 picture and a 16 x 8 render target. */
  BkSurface *pic = NULL;
  bk_surface_new(4, 2, &pic);
  CHECK(bk_surface_fill(pic, 0xFF8000FFu) == BK_OK, 40);
  CHECK(bk_ui_register_image(ui, pic, &img_id) == BK_OK && img_id == 1, 41);
  CHECK(bk_ui_add_image(ui, menu, img_id, &image) == BK_OK, 42);
  CHECK(bk_ui_set_size(ui, image, fixed(20), fixed(10)) == BK_OK, 43);
  CHECK(bk_ui_set_tint(ui, image, 0xFFFFFFFFu) == BK_OK, 44);
  BkSurface *target = NULL;
  bk_surface_new(16, 8, &target);
  CHECK(bk_surface_fill(target, 0x0000FFFFu) == BK_OK, 45);
  uint32_t target_id;
  CHECK(bk_ui_register_image(ui, target, &target_id) == BK_OK && target_id == 2, 46);
  CHECK(bk_ui_add_viewport(ui, BK_UI_ROOT, target_id, &view) == BK_OK, 47);
  CHECK(bk_ui_set_size(ui, view, fixed(32), fixed(16)) == BK_OK, 48);
  BkUiEdges none = all(0);
  CHECK(bk_ui_set_padding(ui, view, &none) == BK_OK, 49);
  CHECK(bk_ui_set_anchor(ui, view, BK_UI_ANCHOR_BOTTOM_RIGHT, 0, 0) == BK_OK, 50);
  CHECK(bk_surface_fill(target, 0x00FF00FFu) == BK_OK, 51);
  CHECK(bk_ui_update_image(ui, target_id, target) == BK_OK, 52);
  CHECK(bk_ui_set_image(ui, view, target_id) == BK_OK, 53);

  /* The tree. */
  uint32_t kids[8], parent, kind;
  size_t count;
  CHECK(bk_ui_children(ui, menu, kids, 8, &count) == BK_OK && count == 4 && kids[0] == title && kids[3] == image, 60);
  CHECK(bk_ui_parent(ui, play, &parent) == BK_OK && parent == buttons, 61);
  CHECK(bk_ui_parent(ui, BK_UI_ROOT, &parent) == BK_OK && parent == 0, 62);
  CHECK(bk_ui_kind(ui, slider, &kind) == BK_OK && kind == BK_UI_KIND_SLIDER, 63);
  CHECK(bk_ui_kind(ui, view, &kind) == BK_OK && kind == BK_UI_KIND_VIEWPORT, 64);
  char buf[64];
  size_t len;
  CHECK(bk_ui_text(ui, title, (uint8_t *)buf, sizeof buf, &len) == BK_OK && len == 9 && !memcmp(buf, "Main menu", 9), 65);
  CHECK(bk_ui_set_text(ui, title, S("Menu")) == BK_OK, 66);
  CHECK(bk_ui_text(ui, title, NULL, 0, &len) == BK_OK && len == 4, 67);
  BkUiSize w, h;
  CHECK(bk_ui_size(ui, quit, &w, &h) == BK_OK && w.kind == BK_UI_SIZE_FIXED && w.value == 60 && h.kind == BK_UI_SIZE_FIT, 68);

  /* Scale and viewport. */
  float scale;
  uint32_t vw, vh;
  CHECK(bk_ui_set_scale(ui, 2) == BK_OK && bk_ui_scale(ui, &scale) == BK_OK && scale == 2, 70);
  CHECK(bk_ui_set_scale(ui, 1) == BK_OK, 71);
  CHECK(bk_ui_set_viewport(ui, 320, 240) == BK_OK && bk_ui_viewport(ui, &vw, &vh) == BK_OK && vw == 320, 72);

  /* Layout and rectangles. */
  BkUiRect r, vr;
  CHECK(bk_ui_layout(ui) == BK_OK, 80);
  CHECK(bk_ui_rect(ui, menu, &r) == 1 && r.x + r.w / 2 >= 158 && r.x + r.w / 2 <= 162, 81);
  CHECK(bk_ui_rect(ui, view, &vr) == 1 && vr.w == 32 && vr.h == 16 && vr.x + vr.w <= 320 && vr.x > 200, 82);
  CHECK(bk_ui_set_visible(ui, abox, 0) == BK_OK && bk_ui_is_visible(ui, abox) == 0, 83);
  CHECK(bk_ui_layout(ui) == BK_OK && bk_ui_rect(ui, abox, &r) == 0, 84);

  /* Styles and themes. */
  BkUiTheme theme = {.struct_size = sizeof(BkUiTheme)};
  CHECK(bk_ui_theme_default(&theme) == BK_OK, 90);
  theme.focus = 0xFFFF00FFu;
  CHECK(bk_ui_set_theme(ui, &theme) == BK_OK, 91);
  BkUiTheme back = {.struct_size = sizeof(BkUiTheme)};
  CHECK(bk_ui_theme(ui, &back) == BK_OK && back.focus == 0xFFFF00FFu, 92);
  BkUiStyle style;
  CHECK(bk_ui_style(ui, quit, &style) == BK_OK && style.text_px == back.button.text_px, 93);
  style.normal.background = 0xA02828FFu;
  CHECK(bk_ui_set_style(ui, quit, &style) == BK_OK, 94);
  style.text_px = 0;
  CHECK(bk_ui_set_style(ui, quit, &style) == BK_ERR_INVALID, 95);

  /* Fonts: the built-in font is 1; a loaded font becomes 2 (the handle stays ours). */
  {
    BkFont *font = NULL;
    bk_font_builtin(&font);
    uint32_t font_id;
    CHECK(font && bk_ui_register_font(ui, font, &font_id) == BK_OK && font_id == 2, 100);
    bk_font_free(font);
    CHECK(bk_ui_set_font(ui, title, font_id) == BK_OK, 101);
  }
  CHECK(bk_ui_set_font(ui, title, BK_UI_BUILTIN_FONT) == BK_OK, 102);

  /* Controls. */
  CHECK(bk_ui_checked(ui, check) == 1 && bk_ui_set_checked(ui, check, 0) == BK_OK && bk_ui_checked(ui, check) == 0, 110);
  float v, lo, hi, step = 2;
  CHECK(bk_ui_set_slider_step(ui, slider, &step) == BK_OK && bk_ui_slider_step(ui, slider, &step) == 1, 111);
  CHECK(bk_ui_value(ui, slider, &v) == BK_OK && (v == 4 || v == 6), 112);
  CHECK(bk_ui_set_value(ui, slider, 7.2f) == BK_OK && bk_ui_value(ui, slider, &v) == BK_OK && v == 8, 113);
  CHECK(bk_ui_slider_range(ui, slider, &lo, &hi) == BK_OK && lo == 0 && hi == 10, 114);
  CHECK(bk_ui_set_slider_step(ui, slider, NULL) == BK_OK && bk_ui_slider_step(ui, slider, &step) == 0, 115);
  size_t caret, max = 5;
  CHECK(bk_ui_caret(ui, name, &caret) == BK_OK && caret == 3, 116);
  CHECK(bk_ui_set_max_chars(ui, name, &max) == BK_OK && bk_ui_max_chars(ui, name, &max) == 1 && max == 5, 117);

  /* Focus and keys: typing goes to the focused text input. */
  uint32_t focused;
  BkUiEvent e;
  CHECK(bk_ui_type_text(ui, S("xyz")) == 0, 120);
  CHECK(bk_ui_focus(ui, name) == BK_OK && bk_ui_focused(ui, &focused) == 1 && focused == name, 121);
  CHECK(bk_ui_type_text(ui, S("xyz")) == 1, 122);
  CHECK(bk_ui_text(ui, name, (uint8_t *)buf, sizeof buf, &len) == BK_OK && len == 5 && !memcmp(buf, "Adaxy", 5), 123);
  CHECK(bk_ui_poll(ui, &e) == 1 && e.widget == name && e.kind == BK_UI_EVENT_CHANGED, 124);
  CHECK(bk_ui_key(ui, BK_K_RETURN, 1, 0) == 1, 125);
  CHECK(bk_ui_poll(ui, &e) == 1 && e.kind == BK_UI_EVENT_SUBMITTED, 126);
  CHECK(bk_ui_key(ui, BK_K_RETURN, 0, 0) == 1, 127);
  CHECK(bk_ui_clear_focus(ui) == BK_OK && bk_ui_focused(ui, &focused) == 0, 128);
  CHECK(bk_ui_key(ui, BK_K_TAB, 1, BK_MOD_SHIFT) == 1, 129); /* from nothing, Shift+Tab: the last one */
  CHECK(bk_ui_focused(ui, &focused) == 1 && focused == view, 130);
  CHECK(bk_ui_key(ui, BK_K_ESCAPE, 1, 0) == 0, 131); /* a focused viewport leaves keys to the game, but Tab */
  CHECK(bk_ui_key(ui, BK_K_TAB, 1, 0) == 1 && bk_ui_focused(ui, &focused) == 1 && focused == play, 134);
  CHECK(bk_ui_key(ui, BK_K_ESCAPE, 1, 0) == 1 && bk_ui_poll(ui, &e) == 1 && e.widget == play && e.kind == BK_UI_EVENT_BACK, 135);
  CHECK(bk_ui_set_key_nav(ui, 0) == BK_OK && bk_ui_key_nav(ui) == 0, 132);
  CHECK(bk_ui_set_key_nav(ui, 1) == BK_OK && bk_ui_key_nav(ui) == 1, 133);

  /* The pointer: click Play. */
  CHECK(bk_ui_layout(ui) == BK_OK && bk_ui_rect(ui, play, &r) == 1, 140);
  CHECK(bk_ui_pointer_moved(ui, r.x + 2, r.y + 2) == 1 && bk_ui_is_hovered(ui, play) == 1, 141);
  CHECK(bk_ui_pointer_button(ui, 1, 1, r.x + 2, r.y + 2) == 1 && bk_ui_is_pressed(ui, play) == 1, 142);
  CHECK(bk_ui_pointer_button(ui, 1, 0, r.x + 2, r.y + 2) == 1 && bk_ui_clicked(ui, play) == 1, 143);
  CHECK(bk_ui_poll(ui, &e) == 1 && e.widget == play && e.kind == BK_UI_EVENT_CLICKED, 144);
  CHECK(bk_ui_pointer_left(ui) == BK_OK && bk_ui_is_hovered(ui, play) == 0, 145);
  /* Cursors: a text input shows an I-beam, a widget can have its own, BK_CURSOR_AUTO takes it away. */
  uint32_t shape = 99;
  CHECK(bk_ui_cursor(ui, &shape) == BK_OK && shape == BK_CURSOR_ARROW, 410);
  CHECK(bk_ui_layout(ui) == BK_OK && bk_ui_rect(ui, name, &r) == 1, 411);
  CHECK(bk_ui_pointer_moved(ui, r.x + 2, r.y + 2) == 1 && bk_ui_cursor(ui, &shape) == BK_OK, 412);
  CHECK(shape == BK_CURSOR_TEXT, 413);
  CHECK(bk_ui_widget_cursor(ui, name, &shape) == BK_OK && shape == BK_CURSOR_AUTO, 414);
  CHECK(bk_ui_set_widget_cursor(ui, name, BK_CURSOR_HAND) == BK_OK && bk_ui_cursor(ui, &shape) == BK_OK, 415);
  CHECK(shape == BK_CURSOR_HAND && bk_ui_set_widget_cursor(ui, name, 13) == BK_ERR_INVALID, 416);
  CHECK(bk_ui_set_widget_cursor(ui, name, BK_CURSOR_AUTO) == BK_OK, 417);
  CHECK(bk_ui_widget_cursor(ui, 999999, &shape) != BK_OK && bk_ui_cursor(ui, NULL) != BK_OK, 418);
  CHECK(bk_ui_pointer_left(ui) == BK_OK, 419);
  float ix, iy;
  CHECK(bk_ui_viewport_point(ui, view, vr.x + 4, vr.y + 2, &ix, &iy) == 1 && ix == 2 && iy == 1, 146);
  CHECK(bk_ui_pointer_button(ui, 1, 1, vr.x + 4, vr.y + 2) == 0, 147); /* passes through to the game */
  CHECK(bk_ui_pointer_button(ui, 1, 0, vr.x + 4, vr.y + 2) == 0, 148);

  /* Actions navigation: down focuses the first focusable widget, accept presses it. */
  BkActions *acts = NULL;
  BkUiNav nav;
  uint32_t *ids[6] = {&nav.up, &nav.down, &nav.left, &nav.right, &nav.accept, &nav.back};
  const char *names[6] = {"up", "down", "left", "right", "accept", "back"};
  const char *keys[6] = {"key up", "key down", "key left", "key right", "key return", "key escape"};
  CHECK(bk_actions_new(&acts) == BK_OK, 150);
  for (int i = 0; i < 6; i++) {
    CHECK(bk_actions_add_button(acts, S(names[i]), ids[i]) == BK_OK, 151);
    CHECK(bk_actions_bind(acts, *ids[i], S(keys[i])) == BK_OK, 152);
  }
  CHECK(bk_ui_clear_focus(ui) == BK_OK, 153);
  CHECK(bk_actions_handle_input(acts, BK_ACTION_INPUT_KEY, 0, BK_K_DOWN, 1) == BK_OK && bk_actions_update(acts) == BK_OK, 154);
  CHECK(bk_ui_handle_actions(ui, acts, &nav) == 1 && bk_ui_focused(ui, &focused) == 1 && focused == play, 155);
  CHECK(bk_actions_handle_input(acts, BK_ACTION_INPUT_KEY, 0, BK_K_RETURN, 1) == BK_OK && bk_actions_update(acts) == BK_OK, 156);
  CHECK(bk_ui_handle_actions(ui, acts, &nav) == 1 && bk_ui_clicked(ui, play) == 1, 157);
  nav.back = 99;
  CHECK(bk_ui_handle_actions(ui, acts, &nav) == BK_ERR_INVALID, 158);
  bk_actions_free(acts);

  /* The draw list, then a software draw. */
  CHECK(bk_ui_draw_list(ui, NULL, 0, &count) == BK_OK && count > 10, 160);
  BkUiDrawCmd *cmds = calloc(count, sizeof *cmds);
  size_t got;
  CHECK(bk_ui_last_draw_list(ui, cmds, count, &got) == BK_OK && got == count, 161);
  int texts = 0, images = 0;
  for (size_t i = 0; i < count; i++) {
    if (cmds[i].kind == BK_UI_DRAW_TEXT) {
      CHECK(bk_ui_draw_text(ui, i, (uint8_t *)buf, sizeof buf, &len) == BK_OK && len == cmds[i].text_len, 162);
      texts++;
    }
    if (cmds[i].kind == BK_UI_DRAW_IMAGE) images++;
  }
  CHECK(texts >= 6 && images == 2, 163);
  free(cmds);
  CHECK(bk_ui_clicked(ui, play) == 0, 164); /* the draw list ended the frame */
  BkSurface *screen = NULL;
  bk_surface_new(320, 240, &screen);
  CHECK(bk_surface_fill(screen, BG) == BK_OK && bk_ui_draw(ui, screen) == BK_OK, 165);
  CHECK(px(screen, vr.x + 4, vr.y + 4) == 0x00FF00FFu, 166); /* the viewport shows the target */
  CHECK(px(screen, 2, 2) == BG, 167);

#ifdef BK_WINDOW
  {
    BkInputEvent ev;
    memset(&ev, 0, sizeof ev);
    ev.kind = BK_EV_KEYDOWN;
    ev.a = BK_K_TAB;
    CHECK(bk_ui_handle_event(ui, &ev) == 1, 170);
    memset(&ev, 0, sizeof ev);
    ev.kind = BK_EV_MOUSEMOTION;
    ev.a = 1;
    ev.b = 1;
    CHECK(bk_ui_handle_event(ui, &ev) == 0, 171);
    CHECK(bk_ui_handle_event(ui, NULL) == BK_ERR_NULL, 172);
    /* an event's mods go straight into bk_ui_key: every combination does what the event does */
    for (uint32_t mods = 0; mods < 16; mods++) {
      char got[2][32];
      size_t len[2] = {0, 0};
      int32_t took[2];
      for (int by_key = 0; by_key < 2; by_key++) {
        BkUi *u = NULL;
        uint32_t field = 0;
        CHECK(bk_ui_new(200, 100, &u) == BK_OK && bk_ui_set_platform(u, BK_UI_PLATFORM_OTHER) == BK_OK, 173);
        CHECK(bk_ui_add_text_input(u, BK_UI_ROOT, "one two", 7, &field) == BK_OK && bk_ui_focus(u, field) == BK_OK, 174);
        memset(&ev, 0, sizeof ev);
        ev.kind = BK_EV_KEYDOWN;
        ev.a = BK_K_LEFT;
        ev.mods = mods;
        took[by_key] = by_key ? bk_ui_key(u, ev.a, 1, ev.mods) : bk_ui_handle_event(u, &ev);
        CHECK(bk_ui_type_text(u, "X", 1) >= 0, 175);
        CHECK(bk_ui_text(u, field, (uint8_t *)got[by_key], sizeof got[by_key], &len[by_key]) >= 0, 176);
        CHECK(bk_ui_free(u) == BK_OK, 177);
      }
      CHECK(took[0] == took[1] && len[0] == len[1] && memcmp(got[0], got[1], len[0]) == 0, 178);
    }
  }
#endif

#ifdef BK_GPU
  {
    BkGpuContext *ctx = NULL;
    bk_gpu_context_new(&ctx);
    if (ctx) {
      BkGpuCanvas *cv = NULL;
      bk_gpu_canvas_new(ctx, 320, 240, &cv);
      CHECK(cv && bk_gpu_canvas_clear(cv, BG) == BK_OK, 180);
      BkGpuImage *gimg = NULL;
      bk_gpu_image_new(ctx, target, &gimg);
      CHECK(gimg && bk_ui_set_gpu_image(ui, target_id, gimg) == BK_OK, 181);
      bk_gpu_image_free(gimg); /* the Ui keeps its own reference */
      CHECK(bk_ui_draw_canvas(ui, cv) == BK_OK, 182);
      BkSurface *read = NULL;
      bk_gpu_canvas_read(cv, &read);
      CHECK(read && px(read, vr.x + 4, vr.y + 4) == 0x00FF00FFu && px(read, 2, 2) == BG, 183);
      bk_surface_free(read);
      CHECK(bk_ui_draw_canvas(ui, NULL) == BK_ERR_NULL, 184);
      bk_gpu_canvas_free(cv);
      bk_gpu_context_free(ctx);
    } else {
      printf("ui smoke: no GPU, GPU part skipped\n");
    }
  }
#endif

  /* Themes as text. */
  {
    BkUiTheme dt = {.struct_size = sizeof(BkUiTheme)}, tt = {.struct_size = sizeof(BkUiTheme)};
    CHECK(bk_ui_theme_default(&dt) == BK_OK, 220);
    size_t tlen = 0;
    CHECK(bk_ui_theme_to_text(&dt, NULL, 0, &tlen) == BK_OK && tlen > 100, 221);
    char *tb = malloc(tlen);
    CHECK(tb && bk_ui_theme_to_text(&dt, (uint8_t *)tb, tlen, &tlen) == BK_OK, 222);
    CHECK(strncmp(tb, "brightkiln theme 1\n", 19) == 0, 223);
    uint32_t tline = 0;
    CHECK(bk_ui_theme_from_text(tb, tlen, &tline, &tt) == BK_OK && memcmp(&tt, &dt, sizeof tt) == 0, 224);
    free(tb);
    const char *tbad = "brightkiln theme 1\nfocus = 1 2\n";
    CHECK(bk_ui_theme_from_text(S(tbad), &tline, &tt) == BK_ERR_INVALID && tline == 2, 225);
    CHECK(bk_ui_theme_load(S("/no/such/dir/theme.txt"), &tline, &tt) == BK_ERR_IO, 226);
    CHECK(bk_ui_theme_to_text(NULL, NULL, 0, &tlen) == BK_ERR_NULL, 227);
  }

  /* Immediate style: the same widgets each frame, answers on the next call. */
  {
    uint32_t ipanel, ilbl = 0, ilbl2 = 0, irow = 0, ilast = 0, kids[8];
    size_t nk = 0;
    int on = 0, clicked = 0;
    float vol = 0.25f;
    CHECK(bk_ui_add_column(ui, BK_UI_ROOT, &ipanel) == BK_OK, 230);
    CHECK(bk_ui_imm_label(ui, S("x"), &ilbl) == BK_ERR_INVALID, 231); /* no frame open */
    for (int frame = 0; frame < 3; frame++) {
      CHECK(bk_ui_imm_begin(ui, ipanel) == BK_OK && bk_ui_imm_active(ui) == 1, 232);
      CHECK(bk_ui_imm_label(ui, S("Settings"), frame ? &ilbl2 : &ilbl) == BK_OK, 233);
      CHECK(bk_ui_imm_created(ui) == (frame == 0), 234);
      CHECK(bk_ui_imm_begin_row(ui, &irow) == BK_OK, 235);
      CHECK(bk_ui_imm_checkbox(ui, S("Sound"), &on) == (frame == 2), 236);
      CHECK(bk_ui_imm_slider(ui, 0, 1, &vol) == 0, 237);
      CHECK(bk_ui_imm_end_scope(ui) == BK_OK, 238);
      CHECK(bk_ui_imm_text_input(ui, S("name")) == 0, 239);
      CHECK(bk_ui_imm_id(ui, S("go")) == BK_OK, 240);
      clicked = bk_ui_imm_button(ui, S("Go"));
      CHECK(clicked == 0, 241);
      CHECK(bk_ui_imm_last(ui, &ilast) == BK_OK && ilast != 0, 242);
      CHECK(bk_ui_imm_end(ui) == BK_OK && bk_ui_imm_active(ui) == 0, 243);
      CHECK(bk_ui_children(ui, ipanel, kids, 8, &nk) == BK_OK && nk == 4 && kids[0] == ilbl, 244);
      if (frame == 1) {
        /* Click the checkbox (the row's first child) between frames. */
        uint32_t cb;
        size_t one;
        BkUiRect r;
        CHECK(bk_ui_children(ui, irow, &cb, 1, &one) == BK_OK && one == 2, 245);
        CHECK(bk_ui_layout(ui) == BK_OK && bk_ui_rect(ui, cb, &r) == 1, 246);
        bk_ui_pointer_button(ui, 1, 1, r.x + 2, r.y + 2);
        bk_ui_pointer_button(ui, 1, 0, r.x + 2, r.y + 2);
      }
    }
    CHECK(ilbl2 == ilbl && on == 1, 247);
    CHECK(bk_ui_submitted(ui, ilast) == 0, 248);
    CHECK(bk_ui_remove(ui, ipanel) == BK_OK, 249);
  }

  /* Misuse. */
  uint32_t x;
  CHECK(bk_ui_add_row(ui, play, &x) == BK_ERR_INVALID, 190); /* a button holds no children */
  CHECK(bk_ui_add_row(ui, 999, &x) == BK_ERR_INVALID, 191);
  CHECK(bk_ui_set_text(ui, menu, S("x")) == BK_ERR_INVALID, 192);
  CHECK(bk_ui_set_align(ui, menu, 9) == BK_ERR_INVALID, 193);
  CHECK(bk_ui_set_anchor(ui, menu, 9, 0, 0) == BK_ERR_INVALID, 194);
  CHECK(bk_ui_key(ui, BK_K_TAB, 1, 99) == BK_ERR_INVALID, 195);
  CHECK(bk_ui_value(ui, check, &v) == BK_ERR_INVALID, 196);
  CHECK(bk_ui_remove(ui, BK_UI_ROOT) == BK_ERR_INVALID, 197);
  CHECK(bk_ui_remove(ui, menu) == BK_OK && bk_ui_contains(ui, play) == 0, 198);
  CHECK(bk_ui_focus(ui, play) == BK_ERR_INVALID, 199);
  CHECK(bk_ui_layout(NULL) == BK_ERR_NULL, 200);

  bk_surface_free(screen);
  bk_surface_free(pic);
  bk_surface_free(target);
  CHECK(bk_ui_free(ui) == BK_OK, 210);
  CHECK(bk_ui_free(ui) == BK_ERR_HANDLE, 211);
  CHECK(bk_ui_live_handles() == 0, 212);
  int adv = advanced();
  if (adv) return adv;
  int ia = insp_anim();
  if (ia) return ia;
  CHECK(bk_ui_live_handles() == 0, 213);
  printf("ui smoke: ok\n");
  return 0;
}

/* Input actions demo: a little game read only through named actions, and a controls screen to rebind them.
 *
 *     cc -O2 -ffp-contract=off -Iinclude demos/input/actions_demo.c -Ltarget/release -lbrightkiln -lm -o actions_demo
 *     ./actions_demo                  # software window, callback loop
 *     ./actions_demo --poll           # game-style polling loop instead
 *     ./actions_demo --gpu            # GPU window (built with -DBK_GPU and a library with --features gpu)
 *     ./actions_demo --virtual        # also a virtual pad that plays by itself
 *     ./actions_demo --bindings FILE  # where the controls screen saves and loads (default: your home)
 *
 * Fly the ship to the gems with the arrows, WASD, the left stick or the d-pad; dash with Space, the left mouse button or
 * the bottom face button; hold Left Shift or the left trigger to go slowly. Tab or the pad's Menu/Start button opens the
 * controls screen: pick a row and press what you want to bind (an axis takes a stick, a trigger or two keys/buttons, one
 * for each way); Backspace or the left face button clears a row. A clash with another action asks whether to move the
 * input, keep both or cancel. The screen also saves the bindings to a file, loads them back and resets the defaults;
 * Ctrl+S and Ctrl+O (Cmd on a Mac) save and load too, chords that do not also move the ship down with S. Keyboard, mouse
 * (click a row) and pads all work. Esc quits from the game. --frames N quits after N frames; --log-stalls prints any long
 * pause between frames; --out FOLDER opens no window: it plays actions_demo.txt, a script of keys, clicks and pad
 * buttons, and writes pictures and a log.
 *
 * The game never looks at a key code or a pad button: everything goes through bk_actions_*, so a rebinding is seen
 * everywhere at once. The controls screen is built from bk_ui_* widgets: its focus is the selection, moved by the menu
 * actions through bk_ui_handle_actions (so keys and pads work alike), and only its mouse clicks use the pointer
 * position. This is a one-player game, so its actions read every pad; for two players, give each their own BkActions
 * limited to their pad (bk_actions_set_pad), as tutorial section 12 shows. */
#include "../common/pads.h"

enum { W = 900, H = 600, GEMS = 5, ROW0 = 120, ROWH = 34, PX = 60, TEXT_CAP = 600 };

#define PANEL rgba(28, 32, 48, 255)
#define EDGE rgba(70, 80, 110, 255)
#define TEXT rgba(235, 235, 245, 255)
#define DIM rgba(140, 150, 180, 255)
#define HOT rgba(250, 190, 70, 255)
#define GOLD rgba(255, 220, 90, 255)
#define WHITE rgba(255, 255, 255, 255)

static const char DEFAULTS[] =
    "# The game: these are what the controls screen rebinds.\n"
    "axis move_x (deadzone 0.15) = keys left right, keys a d, pad left_x, pads dpad_left dpad_right\n"
    "axis move_y (deadzone 0.15) = keys up down, keys w s, pad left_y, pads dpad_up dpad_down\n"
    "button dash = key space, mouse left, pad south\n"
    "button slow = key lshift, pad trigger_left\n"
    "# Fixed: quitting and the controls screen. These may share inputs with the game, as menus usually do.\n"
    "button quit = key escape\n"
    "button controls = key tab, pad start\n"
    "button ui_up = key up, key w, pad dpad_up, pad left_y-\n"
    "button ui_down = key down, key s, pad dpad_down, pad left_y+\n"
    "button ui_left = key left, pad dpad_left, pad left_x-\n"
    "button ui_right = key right, pad dpad_right, pad left_x+\n"
    "button ui_select = key return, key space, pad south\n"
    "button ui_back = key escape, pad east\n"
    "button ui_clear = key backspace, key delete, pad west\n"
    "button ui_save = key ctrl+s, key super+s\n"
    "button ui_load = key ctrl+o, key super+o\n";

/* The menu's items; the first REBINDABLE are actions. */
enum { REBINDABLE = 4, SAVE = REBINDABLE, LOAD, RESET, BACK, ITEMS };
static const char *const MENU[ITEMS] = {"move_x", "move_y", "dash", "slow", "save", "load", "reset", "back"};
static const char *const ITEM_TEXT[] = {"Save to file", "Load from file", "Reset to defaults", "Back to the game"};
#define LISTEN_SECONDS 6.0

/* ---- the actions by name */

static uint32_t action(const BkActions *a, const char *name) {
  uint32_t id = 0;
  check(bk_actions_id(a, S(name), &id), name);
  return id;
}

static int pressed(const BkActions *a, const char *name) {
  return bk_actions_pressed(a, action(a, name)) == 1;
}

static int is_axis(const BkActions *a, const char *name) {
  uint32_t kind = 0;
  bk_actions_kind(a, action(a, name), &kind);
  return kind == BK_ACTION_KIND_AXIS;
}

static uint32_t binding_count(const BkActions *a, uint32_t id) {
  uint32_t n = 0;
  bk_actions_binding_count(a, id, &n);
  return n;
}

/* An action's i-th binding as bindings text (key space). */
static const char *binding(const BkActions *a, uint32_t id, uint32_t i, char buf[128]) {
  size_t n = 0;
  bk_actions_binding(a, id, i, (uint8_t *)buf, 127, &n);
  buf[n < 127 ? n : 127] = 0;
  return buf;
}

/* A binding as the player sees it (Space), with the names of a kind of pad. */
static const char *binding_label(const char *text, uint32_t pad_kind, char buf[128]) {
  size_t n = 0;
  bk_actions_label(S(text), pad_kind, (uint8_t *)buf, 127, &n);
  buf[n < 127 ? n : 127] = 0;
  return buf;
}

/* The first `most` of an action's labels, or `none`. */
static const char *labels(const BkActions *a, const char *name, uint32_t pad_kind, uint32_t most, const char *between,
                          const char *none, char buf[TEXT_CAP]) {
  uint32_t id = action(a, name), count = binding_count(a, id);
  char b[128], shown[128];
  size_t n = put(buf, TEXT_CAP, "%s", count ? "" : none);
  for (uint32_t i = 0; i < count && i < most; i++)
    n += put(buf + n, TEXT_CAP - n, "%s%s", i ? between : "", binding_label(binding(a, id, i, b), pad_kind, shown));
  return buf;
}

/* The action's first binding, and its first pad binding too, as the player sees them ("Return / A"). */
static const char *label_of(const BkActions *a, const char *name, uint32_t pad_kind, char buf[300]) {
  uint32_t id = action(a, name), count = binding_count(a, id);
  char b[128], shown[128];
  if (!count) return strcpy(buf, name);
  size_t n = put(buf, 300, "%s", binding_label(binding(a, id, 0, b), pad_kind, shown));
  for (uint32_t i = 1; i < count; i++)
    if (strncmp(binding(a, id, i, b), "pad", 3) == 0) {
      put(buf + n, 300 - n, " / %s", binding_label(b, pad_kind, shown));
      break;
    }
  return buf;
}

/* Do two bindings read any input in common? Asked of a scratch set of actions, the way bk_actions_conflicts sees it. */
static int overlaps(const char *a, const char *b) {
  BkActions *scratch = NULL;
  uint32_t id = 0;
  size_t n = 0;
  check(bk_actions_new(&scratch), "scratch actions");
  bk_actions_add_axis(scratch, S("x"), &id);
  bk_actions_bind(scratch, id, S(a));
  bk_actions_conflicts(scratch, S(b), NULL, 0, &n);
  bk_actions_free(scratch);
  return n > 0;
}

/* ---- the game and its controls screen */

/* The controls screen, built from bk_ui_* widgets: a button per rebindable action with a label showing its bindings, then
 * save, load, reset and back. The focus is the selection: the menu actions move it through bk_ui_handle_actions (keys
 * and pads alike), and a click on a button picks it too. */
typedef struct {
  BkUi *ui; /* NULL while the screen is closed */
  BkUiNav nav;
  uint32_t title, help, prompt_label, buttons[ITEMS], shown[REBINDABLE];
  BkUiStyle normal_button, hot_button;
  enum { BROWSE, LISTEN, CONFIRM } mode;
  double wait;         /* while listening: the seconds left */
  char prompt[400];
  char first[128];     /* the first of an axis's two keys or buttons, once heard */
  char pending[128];   /* while asking about a clash: the binding heard and the actions that use it */
  uint32_t clashes[REBINDABLE];
  size_t clash_count;
  int sel, modal;      /* modal: the row that is hot while the others are disabled, or -1 */
} Screen;

/* Everything but the window. */
typedef struct {
  BkActions *ctl;
  BkGamepads *pads;
  BkFont *font;
  uint32_t pad_kind; /* the first pad's, whose names the labels use */
  const char *path, *shown_path;
  Lines lines;
  Screen menu;
  int running, has_bot;
  uint64_t bot, vpad; /* the pad that plays by itself; the script's */
  double bot_t;
  BkRng rng;
  double x, y, face_x, face_y, dash, cool;
  int score;
  int32_t gems[GEMS][2];
} Play;

static void bind(Play *g, const char *name, const char *text) {
  if (bk_actions_bind(g->ctl, action(g->ctl, name), S(text)) == BK_OK) {
    say(&g->lines, "%s: added %s", name, text);
  } else {
    char message[300] = "";
    bk_last_error_message((uint8_t *)message, sizeof message - 1);
    say(&g->lines, "%s: %s", name, message);
  }
}

/* A label with its own text size and colour, pinned at (x, y) in an anchor box (inside a row: x < 0). */
static uint32_t add_label(BkUi *u, uint32_t parent, int x, int y, float px, uint32_t c) {
  uint32_t id = 0;
  BkUiStyle look;
  check(bk_ui_add_label(u, parent, "", 0, &id), "a label");
  if (x >= 0) bk_ui_set_anchor(u, id, BK_UI_ANCHOR_TOP_LEFT, (float)x, (float)y);
  bk_ui_style(u, id, &look);
  look.text_px = px, look.normal.text = c;
  bk_ui_set_style(u, id, &look);
  return id;
}

static void set_text(BkUi *u, uint32_t label, const char *s) {
  char now[TEXT_CAP];
  size_t n = 0;
  bk_ui_text(u, label, (uint8_t *)now, sizeof now, &n);
  if (n != strlen(s) || memcmp(now, s, n < sizeof now ? n : sizeof now) != 0) bk_ui_set_text(u, label, S(s));
}

/* Brings the widgets up to date: binding labels, the prompt, and while listening or asking, the picked row shown hot and
 * the others disabled. */
static void screen_refresh(Screen *m, const Play *g) {
  BkUi *u = m->ui;
  uint32_t focused = 0;
  char s[TEXT_CAP], select[300], clear[300], back[300];
  if (bk_ui_focused(u, &focused) != 1) bk_ui_focus(u, m->buttons[m->sel]); /* a click on empty space keeps it */
  put(s, sizeof s, "controls   (pad labels: %s)", pad_kind_name(g->pad_kind));
  set_text(u, m->title, s);
  put(s, sizeof s, "%s choose   %s clear   %s back", label_of(g->ctl, "ui_select", g->pad_kind, select),
      label_of(g->ctl, "ui_clear", g->pad_kind, clear), label_of(g->ctl, "ui_back", g->pad_kind, back));
  set_text(u, m->help, s);
  for (int i = 0; i < REBINDABLE; i++) {
    BkUiStyle look;
    uint32_t c = i == m->sel ? HOT : DIM;
    labels(g->ctl, MENU[i], g->pad_kind, UINT32_MAX, ",  ", "(nothing)", s);
    set_text(u, m->shown[i], cut(s, 70));
    bk_ui_style(u, m->shown[i], &look);
    if (look.normal.text != c) look.normal.text = c, bk_ui_set_style(u, m->shown[i], &look);
  }
  int modal = m->mode == BROWSE ? -1 : m->sel;
  if (modal != m->modal) {
    for (int i = 0; i < ITEMS; i++) {
      bk_ui_set_enabled(u, m->buttons[i], modal < 0 || i == modal);
      bk_ui_set_style(u, m->buttons[i], i == modal ? &m->hot_button : &m->normal_button);
    }
    m->modal = modal;
  }
  size_t n = put(s, sizeof s, "%s", m->prompt);
  if (m->mode == LISTEN) put(s + n, sizeof s - n, "   (%.0f s, Esc cancels)", ceil(m->wait));
  set_text(u, m->prompt_label, cut(s, 120));
}

static void screen_open(Play *g) {
  Screen *m = &g->menu;
  *m = (Screen){.modal = -1};
  check(bk_ui_new(W, H, &m->ui), "the controls screen");
  BkUi *u = m->ui;
  const BkUiSize fit = {BK_UI_SIZE_FIT, 0}, fill_all = {BK_UI_SIZE_FILL, 1};
  uint32_t panel = 0, rows = 0;
  BkUiStyle look;
  bk_ui_add_anchor_box(u, BK_UI_ROOT, &panel);
  bk_ui_set_size(u, panel, (BkUiSize){BK_UI_SIZE_FIXED, W - 2 * PX + 40}, (BkUiSize){BK_UI_SIZE_FIXED, H - 100});
  bk_ui_set_anchor(u, panel, BK_UI_ANCHOR_TOP_LEFT, PX - 20, 50);
  bk_ui_style(u, panel, &look);
  look.normal = (BkUiStateColors){PANEL, EDGE, WHITE};
  look.border_width = 1;
  bk_ui_set_style(u, panel, &look);
  m->title = add_label(u, BK_UI_ROOT, PX, 60, 22, GOLD);
  m->help = add_label(u, BK_UI_ROOT, PX, 92, 14, DIM);
  bk_ui_add_column(u, BK_UI_ROOT, &rows);
  bk_ui_set_anchor(u, rows, BK_UI_ANCHOR_TOP_LEFT, PX - 8, ROW0);
  bk_ui_set_gap(u, rows, 4);
  for (int i = 0; i < ITEMS; i++) {
    uint32_t row = 0;
    char name[64];
    bk_ui_add_row(u, rows, &row);
    bk_ui_set_size(u, row, fit, (BkUiSize){BK_UI_SIZE_FIXED, ROWH - 4}); /* a row every ROWH pixels */
    bk_ui_set_gap(u, row, 16);
    bk_ui_set_align(u, row, BK_UI_ALIGN_CENTER);
    if (i < REBINDABLE) put(name, sizeof name, "%s (%s)", MENU[i], is_axis(g->ctl, MENU[i]) ? "axis" : "button");
    else put(name, sizeof name, "%s", ITEM_TEXT[i - REBINDABLE]);
    bk_ui_add_button(u, row, S(name), &m->buttons[i]);
    bk_ui_set_size(u, m->buttons[i], (BkUiSize){BK_UI_SIZE_FIXED, 200}, fill_all);
    if (i < REBINDABLE) m->shown[i] = add_label(u, row, -1, 0, 15, DIM);
  }
  m->prompt_label = add_label(u, BK_UI_ROOT, PX, ROW0 + ITEMS * ROWH + 10, 14, GOLD);
  bk_ui_style(u, m->buttons[0], &m->normal_button);
  m->hot_button = m->normal_button;
  m->hot_button.normal = (BkUiStateColors){rgba(90, 60, 20, 255), HOT, TEXT};
  m->nav = (BkUiNav){action(g->ctl, "ui_up"),    action(g->ctl, "ui_down"),   action(g->ctl, "ui_left"),
                     action(g->ctl, "ui_right"), action(g->ctl, "ui_select"), action(g->ctl, "ui_back")};
  bk_ui_focus(u, m->buttons[0]);
  screen_refresh(m, g);
}

static void screen_close(Play *g) {
  bk_actions_cancel_listen(g->ctl);
  bk_ui_free(g->menu.ui);
  g->menu.ui = NULL;
  say(&g->lines, "controls screen closed");
}

static void browse_again(Screen *m) {
  m->mode = BROWSE, m->prompt[0] = 0;
}

static void listen(Play *g, const char *name) {
  Screen *m = &g->menu;
  /* suits the action: an axis action hears a stick as the whole axis */
  check(bk_actions_listen_for(g->ctl, action(g->ctl, name)), "listening");
  m->mode = LISTEN, m->wait = LISTEN_SECONDS;
  put(m->prompt, sizeof m->prompt, "%s: %s", name,
      !is_axis(g->ctl, name) ? "press a key, mouse button or pad button, or push a stick or trigger"
      : !m->first[0]         ? "move a stick or trigger, or press the key or button for the minus way (left/up)"
                             : "now the key or button for the plus way (right/down)");
}

/* Is it a stick's or a trigger's movement (pad left_x, pad left_y-)? */
static int is_pad_axis(const char *text) {
  if (strncmp(text, "pad ", 4) != 0) return 0;
  for (int i = 0; i < BK_PAD_AXIS_COUNT; i++) {
    size_t n = strlen(axis_name(i));
    if (strncmp(text + 4, axis_name(i), n) == 0 && text[4 + n + strspn(text + 4 + n, "+-")] == 0) return 1;
  }
  return 0;
}

/* An input was heard for the picked action: binds it, or asks about a clash. */
static void screen_heard(Play *g, const char *heard) {
  Screen *m = &g->menu;
  const char *name = MENU[m->sel];
  char whole[128], label[128];
  put(whole, sizeof whole, "%s", heard);
  browse_again(m);
  if (is_axis(g->ctl, name) && !is_pad_axis(heard)) {
    if (strncmp(heard, "mouse", 5) == 0) {
      say(&g->lines, "%s: a mouse button cannot steer; use keys, pad buttons, a stick or a trigger", name);
      return;
    }
    if (strncmp(heard, "key ", 4) == 0 && strchr(heard, '+')) {
      say(&g->lines, "%s: a chord (%s) cannot be one way of an axis", name, binding_label(heard, 0, label));
      return;
    }
    if (!m->first[0]) {
      put(m->first, sizeof m->first, "%s", heard);
      listen(g, name);
      return;
    }
    int keys = strncmp(heard, "key ", 4) == 0;
    if (keys != (strncmp(m->first, "key ", 4) == 0)) {
      say(&g->lines, "%s: the two ways must be two keys or two pad buttons", name);
      return;
    }
    put(whole, sizeof whole, "%s%s%s", keys ? "keys" : "pads", strchr(m->first, ' '), strchr(heard, ' '));
  }
  uint32_t ids[32];
  size_t n = 0, len = 0;
  char names[200] = "", select[300], clear[300], back[300];
  bk_actions_conflicts(g->ctl, S(whole), ids, COUNT(ids), &n);
  m->clash_count = 0;
  for (size_t i = 0; i < n && i < COUNT(ids); i++)
    for (int k = 0; k < REBINDABLE; k++)
      if (k != m->sel && ids[i] == action(g->ctl, MENU[k])) {
        len += put(names + len, sizeof names - len, "%s%s", m->clash_count ? ", " : "", MENU[k]);
        m->clashes[m->clash_count++] = ids[i];
      }
  if (!m->clash_count) {
    bind(g, name, whole);
    return;
  }
  put(m->pending, sizeof m->pending, "%s", whole);
  m->mode = CONFIRM;
  put(m->prompt, sizeof m->prompt, "%s is already used by %s.   %s: move it to %s   %s: keep both   %s: cancel",
      binding_label(whole, g->pad_kind, label), names, label_of(g->ctl, "ui_select", g->pad_kind, select), name,
      label_of(g->ctl, "ui_clear", g->pad_kind, clear), label_of(g->ctl, "ui_back", g->pad_kind, back));
  say(&g->lines, "clash: %s is used by %s", whole, names);
}

/* Answers a clash: moves the input to the picked action, or keeps both. */
static void resolve(Play *g, int move) {
  Screen *m = &g->menu;
  browse_again(m);
  for (size_t i = 0; move && i < m->clash_count; i++) {
    uint32_t other = m->clashes[i];
    char b[128], name[64] = "";
    size_t n = 0;
    bk_actions_name(g->ctl, other, (uint8_t *)name, sizeof name - 1, &n);
    for (uint32_t k = 0; k < binding_count(g->ctl, other);) {
      if (overlaps(binding(g->ctl, other, k, b), m->pending)) {
        bk_actions_unbind(g->ctl, other, S(b));
        say(&g->lines, "%s: removed %s", name, b);
      } else {
        k++;
      }
    }
  }
  bind(g, MENU[m->sel], m->pending);
}

/* Does what an item of the menu says. */
static void activate(Play *g, int item) {
  if (item < REBINDABLE) {
    g->menu.first[0] = 0;
    listen(g, MENU[item]);
  } else if (item == SAVE) {
    size_t n = 0;
    bk_actions_save(g->ctl, NULL, 0, &n);
    uint8_t *data = malloc(n + 1);
    FILE *f = fopen(g->path, "wb");
    if (data) bk_actions_save(g->ctl, data, n, &n);
    if (!f || !data || fwrite(data, 1, n, f) != n) say(&g->lines, "could not save: %s", strerror(errno));
    else say(&g->lines, "saved to %s", g->shown_path);
    if (f) fclose(f);
    free(data);
  } else if (item == LOAD) {
    size_t n = 0;
    char *data = read_file(g->path, &n), message[300] = "";
    if (!data) {
      say(&g->lines, "could not load: %s", strerror(errno));
    } else if (bk_actions_load(g->ctl, data, n)) { /* all or nothing: a bad file changes nothing */
      bk_last_error_message((uint8_t *)message, sizeof message - 1);
      say(&g->lines, "could not load: %s", message);
    } else {
      say(&g->lines, "loaded %s", g->shown_path);
    }
    free(data);
  } else if (item == RESET) {
    check(bk_actions_load(g->ctl, S(DEFAULTS)), "the default bindings");
    say(&g->lines, "bindings reset to the defaults");
  } else {
    screen_close(g);
  }
}

static void screen_browse(Play *g) {
  Screen *m = &g->menu;
  BkUi *u = m->ui;
  uint32_t before = 0, focused = 0;
  BkUiEvent e;
  bk_ui_focused(u, &before);
  bk_ui_handle_actions(u, g->ctl, &m->nav); /* up and down move the focus, ui_select clicks, ui_back queues BACK */
  bk_ui_focused(u, &focused);
  if (focused == before && pressed(g->ctl, "ui_up") && before == m->buttons[0])
    bk_ui_focus(u, m->buttons[ITEMS - 1]); /* wrap around */
  else if (focused == before && pressed(g->ctl, "ui_down") && before == m->buttons[ITEMS - 1])
    bk_ui_focus(u, m->buttons[0]);
  bk_ui_focused(u, &focused);
  for (int i = 0; i < ITEMS; i++)
    if (focused == m->buttons[i]) m->sel = i;
  while (bk_ui_poll(u, &e) == 1) {
    for (int i = 0; e.kind == BK_UI_EVENT_CLICKED && i < ITEMS; i++)
      if (e.widget == m->buttons[i]) {
        m->sel = i;
        activate(g, i);
        return;
      }
    if (e.kind == BK_UI_EVENT_BACK) {
      screen_close(g);
      return;
    }
  }
  if (pressed(g->ctl, "controls")) {
    screen_close(g);
  } else if (pressed(g->ctl, "ui_clear") && m->sel < REBINDABLE) {
    bk_actions_clear_bindings(g->ctl, action(g->ctl, MENU[m->sel]));
    say(&g->lines, "%s: cleared", MENU[m->sel]);
  } else if (pressed(g->ctl, "ui_save")) {
    activate(g, SAVE);
  } else if (pressed(g->ctl, "ui_load")) {
    activate(g, LOAD);
  }
}

static void screen_step(Play *g, double dt) {
  Screen *m = &g->menu;
  if (m->mode == LISTEN) {
    char heard[128] = "";
    size_t n = 0;
    int got = bk_actions_take_listened(g->ctl, (uint8_t *)heard, sizeof heard - 1, &n) == 1;
    int escaped = got && strcmp(heard, "key escape") == 0;
    m->wait -= dt;
    if (escaped || (!got && m->wait <= 0)) {
      bk_actions_cancel_listen(g->ctl);
      browse_again(m);
      say(&g->lines, "%s", escaped ? "not rebound" : "not rebound: nothing was pressed");
    } else if (got) {
      screen_heard(g, heard);
    }
  } else if (m->mode == CONFIRM) {
    if (pressed(g->ctl, "ui_select")) {
      resolve(g, 1);
    } else if (pressed(g->ctl, "ui_clear")) {
      resolve(g, 0);
    } else if (pressed(g->ctl, "ui_back")) {
      browse_again(m);
      say(&g->lines, "not rebound");
    }
  } else {
    screen_browse(g);
  }
  if (m->ui) screen_refresh(m, g);
}

static void new_gem(Play *g, int32_t gem[2]) {
  uint32_t x = 0, y = 0;
  bk_rng_below(&g->rng, W - 80, &x);
  bk_rng_below(&g->rng, H - 120, &y);
  gem[0] = 40 + (int32_t)x, gem[1] = 80 + (int32_t)y;
}

/* A window event: to the actions (they ignore what they do not use). Gives 0 to stop. */
static int play_handle(void *user, const BkInputEvent *e) {
  Play *g = user;
  Screen *m = &g->menu;
  if (e->kind == BK_EV_QUIT) {
    say(&g->lines, "close requested (the window's close button)");
    g->running = 0;
  }
  bk_actions_handle_event(g->ctl, e);
  if (m->ui) { /* its buttons click on release, after the actions saw the press: not heard */
    /* picking needs the screen in its browse mode; releases always go through, so a press is never left held */
    int always = e->kind == BK_EV_MOUSEUP || e->kind == BK_EV_MOUSELEAVE || e->kind == BK_EV_FOCUSLOST;
    if (always || (m->mode == BROWSE && (e->kind == BK_EV_MOUSEMOTION || e->kind == BK_EV_MOUSEDOWN)))
      bk_ui_handle_event(m->ui, e);
  }
  return g->running;
}

static void play_step(void *user, double dt) {
  Play *g = user;
  BkGamepadEvent e;
  BkGamepadInfo info;
  uint32_t first = 0;
  size_t pads = 0;
  if (g->has_bot) { /* the left stick in slow circles and a dash now and then */
    g->bot_t += dt;
    bk_gamepads_virtual_axis(g->pads, g->bot, BK_PAD_AXIS_LEFTX, (float)cos(g->bot_t * 0.9));
    bk_gamepads_virtual_axis(g->pads, g->bot, BK_PAD_AXIS_LEFTY, (float)sin(g->bot_t * 1.3));
    bk_gamepads_virtual_button(g->pads, g->bot, BK_PAD_BUTTON_SOUTH, (int)(g->bot_t * 2) % 5 == 0);
  }
  bk_gamepads_update(g->pads);
  while (bk_gamepads_poll_event(g->pads, &e) == 1) {
    bk_actions_handle_pad(g->ctl, &e);
    if (e.kind == BK_PAD_EV_ADDED || e.kind == BK_PAD_EV_REMOVED) {
      char what[80], about[300] = "";
      if (bk_gamepads_info(g->pads, e.pad, &info) == 1) pad_info_text(&info, about, sizeof about);
      say(&g->lines, "%s  %s", pad_event_text(&e, what, sizeof what), about);
    }
  }
  bk_gamepads_pads(g->pads, &first, 1, &pads);
  g->pad_kind = pads && bk_gamepads_info(g->pads, first, &info) == 1 ? info.kind : BK_PAD_KIND_UNKNOWN;
  bk_actions_update(g->ctl); /* once a frame, after the frame's events */
  if (g->menu.ui) {
    screen_step(g, dt);
    return;
  }
  if (pressed(g->ctl, "quit")) {
    say(&g->lines, "quit pressed");
    g->running = 0;
  }
  if (pressed(g->ctl, "controls")) {
    screen_open(g);
    say(&g->lines, "controls screen opened");
    return;
  }
  float fx = 0, fy = 0;
  bk_actions_vector(g->ctl, action(g->ctl, "move_x"), action(g->ctl, "move_y"), &fx, &fy);
  double vx = fx, vy = fy;
  if (vx != 0 || vy != 0) g->face_x = vx, g->face_y = vy;
  g->cool = clampd(g->cool - dt, 0, 1);
  if (pressed(g->ctl, "dash") && g->cool == 0) g->dash = 0.15, g->cool = 0.5;
  g->dash = clampd(g->dash - dt, 0, 1);
  double speed = 280 * (bk_actions_down(g->ctl, action(g->ctl, "slow")) == 1 ? 0.35 : 1.0);
  if (g->dash > 0) {
    double n = length(g->face_x, g->face_y);
    vx = g->face_x / n, vy = g->face_y / n, speed = 1100;
  }
  g->x = clampd(g->x + vx * speed * dt, 16, W - 16);
  g->y = clampd(g->y + vy * speed * dt, 60, H - 16);
  for (int i = 0; i < GEMS; i++)
    if (length(g->gems[i][0] - g->x, g->gems[i][1] - g->y) < 26) new_gem(g, g->gems[i]), g->score++;
}

static void play_draw(void *user, const Target *t, BkGpuContext *context) {
  Play *g = user;
  char dash[TEXT_CAP], slow[TEXT_CAP], controls[TEXT_CAP], top[2 * TEXT_CAP + TEXT_CAP];
  (void)context;
  fill(t, rgba(14, 16, 26, 255));
  for (int i = 0; i < GEMS; i++) {
    int32_t x = g->gems[i][0], y = g->gems[i][1];
    const int32_t gem[] = {x, y - 10, x + 8, y, x, y + 10, x - 8, y};
    polygon(t, gem, 4, rgba(90, 220, 200, 255));
  }
  double n = length(g->face_x, g->face_y), fx = g->face_x / n, fy = g->face_y / n;
  int x = (int)g->x, y = (int)g->y;
  const int32_t ship[] = {(int32_t)(x + fx * 18),           (int32_t)(y + fy * 18),
                          (int32_t)(x - fx * 12 - fy * 11), (int32_t)(y - fy * 12 + fx * 11),
                          (int32_t)(x - fx * 12 + fy * 11), (int32_t)(y - fy * 12 - fx * 11)};
  polygon(t, ship, 3, g->dash > 0 ? WHITE : rgba(240, 170, 60, 255));
  put(top, sizeof top, "gems %d   dash: %s   slow: %s   controls: %s", g->score,
      labels(g->ctl, "dash", g->pad_kind, 3, " / ", "(unbound)", dash),
      labels(g->ctl, "slow", g->pad_kind, 3, " / ", "(unbound)", slow),
      labels(g->ctl, "controls", g->pad_kind, 3, " / ", "(unbound)", controls));
  text(t, g->font, top, 14, 12, 16, GOLD);
  put(top, sizeof top, "move: %s  and  %s", labels(g->ctl, "move_x", g->pad_kind, 3, " / ", "(unbound)", dash),
      labels(g->ctl, "move_y", g->pad_kind, 3, " / ", "(unbound)", slow));
  text(t, g->font, cut(top, 110), 14, 34, 13, DIM);
  if (g->menu.ui) draw_ui(g->menu.ui, t);
  for (int i = 0; i < g->lines.count; i++) {
    char line[SAID_LINE];
    put(line, sizeof line, "%s", g->lines.last[i]);
    text(t, g->font, cut(line, 120), 14, H - 76 + i * 17, 13, rgba(190, 200, 230, 255));
  }
}

static int play_running(const void *user) {
  return ((const Play *)user)->running;
}

static void play_state(void *user, char *line, size_t cap) {
  const Play *g = user;
  size_t n = put(line, cap, "at %.3f, %.3f, gems %d, pad %s;", g->x, g->y, g->score, pad_kind_name(g->pad_kind));
  for (int i = 0; i < REBINDABLE; i++) {
    uint32_t id = action(g->ctl, MENU[i]), count = binding_count(g->ctl, id);
    char b[128];
    n += put(line + n, cap - n, "%s %s: %s", i ? ";" : "", MENU[i], count ? "" : "none");
    for (uint32_t k = 0; k < count; k++) n += put(line + n, cap - n, "%s%s", k ? ", " : "", binding(g->ctl, id, k, b));
  }
}

/* The script's own word, `pad`: `pad add KIND NAME`, `pad stick X Y` (the left one) and `pad tap BUTTON`. */
static int play_word(void *user, const char *word, const char *rest) {
  Play *g = user;
  float x = 0, y = 0;
  if (strcmp(word, "pad") != 0) return 0;
  if (strncmp(rest, "add ", 4) == 0) {
    for (uint32_t k = 0; k < 4; k++) {
      size_t n = strlen(pad_kind_name(k));
      if (strncmp(rest + 4, pad_kind_name(k), n) == 0 && rest[4 + n] == ' ')
        return bk_gamepads_add_virtual(g->pads, S(rest + 5 + n), k, &g->vpad) == BK_OK;
    }
  } else if (sscanf(rest, "stick %f %f", &x, &y) == 2) {
    bk_gamepads_virtual_axis(g->pads, g->vpad, BK_PAD_AXIS_LEFTX, x);
    return bk_gamepads_virtual_axis(g->pads, g->vpad, BK_PAD_AXIS_LEFTY, y) == BK_OK;
  } else if (strncmp(rest, "tap ", 4) == 0) {
    for (int b = 0; b < BK_PAD_BUTTON_COUNT; b++)
      if (strcmp(rest + 4, button_name(b)) == 0) {
        for (int down = 1; down >= 0; down--) {
          bk_gamepads_virtual_button(g->pads, g->vpad, b, down);
          play_step(g, 1.0 / 60);
        }
        return 1;
      }
  }
  return 0;
}

int main(int argc, char **argv) {
  static Play g;
  Options o = read_options(argc, argv);
  char path[1024];
  g = (Play){.running = 1, .x = W / 2.0, .y = H / 2.0, .face_x = 1, .lines = {.keep = 4}};
  check(bk_font_builtin(&g.font), "the built-in font");
  check(bk_actions_new(&g.ctl), "the actions");
  check(bk_actions_load(g.ctl, S(DEFAULTS)), "the default bindings");
  check(o.out ? bk_gamepads_new_virtual_only(&g.pads) : bk_gamepads_new(&g.pads), "the gamepads");
  bk_rng_init(&g.rng, 1);
  for (int i = 0; i < GEMS; i++) new_gem(&g, g.gems[i]);
  Game game = {.user = &g,
               .handle = play_handle,
               .step = play_step,
               .draw = play_draw,
               .running = play_running,
               .state = play_state,
               .word = play_word};
  if (o.out) {
    Golden golden = golden_new(o.out);
    char script[1024];
    g.path = golden_path(&golden, "controls.txt", path, sizeof path), g.shown_path = "controls.txt";
    g.lines.golden = &golden;
    play_script(&golden, beside(__FILE__, "actions_demo.txt", script, sizeof script), &game, W, H);
    golden_close(&golden);
  } else {
    const char *home = getenv("HOME");
    uint32_t count = 0;
    put(path, sizeof path, "%s/.brightkiln_actions_demo.txt", home ? home : ".");
    g.path = g.shown_path = option_value(&o, "--bindings") ? option_value(&o, "--bindings") : path;
    if (has_option(&o, "--virtual")) {
      g.has_bot = 1;
      check(bk_gamepads_add_virtual(g.pads, S("virtual demo pad"), BK_PAD_KIND_XBOX, &g.bot), "the virtual pad");
    }
    bk_actions_count(g.ctl, &count);
    printf("actions: ");
    for (uint32_t i = 0; i < count; i++) {
      char name[64] = "";
      size_t n = 0;
      bk_actions_name(g.ctl, i, (uint8_t *)name, sizeof name - 1, &n);
      printf("%s%s", i ? ", " : "", name);
    }
    printf("\nbindings file: %s\n", g.path);
    BkWindowOptions options = bk_window_options(W, H);
    Stats stats = run_game(&o, "brightkiln actions", &options, &game);
    printf("gems collected: %d\n", g.score);
    print_summary(&stats);
  }
  if (g.menu.ui) bk_ui_free(g.menu.ui);
  bk_actions_free(g.ctl);
  bk_gamepads_free(g.pads);
  bk_font_free(g.font);
  return 0;
}

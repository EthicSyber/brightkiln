/* UI demo: a settings panel next to a small game shown in a viewport, with a HUD over it, all drawn by bk_ui_*.
 *
 *     cc -O2 -ffp-contract=off -Iinclude demos/ui/ui_demo.c -Ltarget/release -lbrightkiln -lm -o ui_demo
 *     ./ui_demo         # software window, callback loop
 *     ./ui_demo --poll  # game-style polling loop instead
 *     ./ui_demo --gpu   # GPU window (built with -DBK_GPU and a library with --features gpu)
 *
 * Fly the ship with the arrows, WASD, the left stick or the d-pad and boost with Space or the bottom face button; a
 * left click in the game's viewport sends the ship there (the click passes through the UI to the game). Tab and
 * Shift+Tab move the keyboard focus through the panel (and the viewport); the arrows then move it to the nearest
 * widget, step a slider or move a text input's caret, Enter or Space presses, and Esc goes back to the game. On a pad,
 * Start (Menu) jumps into the panel, the d-pad or left stick moves the focus, the bottom face button presses and the
 * right one goes back. Type a name and press Enter to be greeted. F4 (or the pad's Back/View button) shows a debug
 * overlay over the game, built in the immediate style. F2 (or the top face button) switches between the dark and light
 * themes, F3 (or the left face button) the scale between 1x and 1.25x on top of the screen's own (2x on most high-DPI
 * screens). The light theme is the text file demos/ui/themes/light.txt: edit it while the demo runs and press F5 to
 * reload it. Esc quits from the game. --frames N quits after N frames; --log-stalls prints any long pause between
 * frames; --out FOLDER opens no window: it plays ui_demo.txt, a script of keys, clicks and window sizes, and writes
 * pictures and a log.
 *
 * How it is built (see the tutorial's UI chapter):
 *
 * - The window's surface follows its size (BK_SURFACE_FOLLOW) in screen pixels, so it is sharp on a high-DPI screen and
 *   resizing the window reflows the panel instead of stretching it: fit_window gives the UI the surface's size as its
 *   viewport and the window's scale factor (times the F3 factor) as its scale, once after opening and again on every
 *   BK_EV_RESIZED (which has the new surface size and the window's scale factor).
 * - The mouse cursor is what the UI asks for (bk_ui_cursor, applied to the window every frame): a crosshair over the
 *   game's viewport (its own bk_ui_set_widget_cursor), a text bar over the name input, an arrow elsewhere.
 * - One BkUi holds everything. The root is an anchor box; in it a row fills the window: on the left an anchor box
 *   holding the viewport and the HUD over it, on the right the settings column. The settings are a grid (labels in a
 *   BK_UI_SIZE_FIT column, controls in a BK_UI_SIZE_FILL one) with a text input, two sliders and three checkboxes (one
 *   disabled), then rows of buttons (one disabled) and a status label.
 * - The dark theme is bk_ui_theme_default; the light one is read from a theme file with bk_ui_theme_load (a wrong line
 *   is reported with its number, and the old theme kept).
 * - The game is drawn every frame into a render target exactly the size of the viewport's rectangle (it follows the
 *   scale and the window): a surface handed over with bk_ui_update_image when drawing in software, a GPU canvas turned
 *   into an image with bk_gpu_canvas_to_image and handed over with bk_ui_set_gpu_image when drawing on the GPU, so
 *   nothing is read back.
 * - The HUD is an image widget (the ship's icon), labels and a row with a translucent per-widget style, pinned to the
 *   viewport's corners. The title uses a second font (bk_ui_register_font) and a bigger per-widget style; Quit is red.
 * - Keys and the mouse go to the UI first (bk_ui_handle_event); what it does not consume goes on to the actions, which
 *   drive the game. Gamepads go through the actions too: while a panel widget has the focus, bk_ui_handle_actions with
 *   a BkUiNav moves it and presses widgets; otherwise the same pad drives the ship.
 * - The debug overlay (F4) is an immediate-style panel (bk_ui_imm_*): debug_overlay describes it as code every frame,
 *   in call order, from the game's state (a label of live numbers, a checkbox and a slider bound to plain fields, one
 *   row per gem with a bk_ui_imm_id, a button and a cheat-code text input); the helper keeps the same widgets from
 *   frame to frame and removes the ones not called. Its style is set once, when bk_ui_imm_created says a widget was
 *   just made.
 * - A right click on the game (or the Menu key, or Shift+F10, with the game focused) opens its context menu: commands
 *   (bk_ui_command_add) shown as menu items, two of them checkable and kept in step with the panel's checkboxes, and
 *   Reset also on the shortcut Ctrl+R (Cmd+R on a Mac: primary+r). Choosing an item or pressing the shortcut queues a
 *   BK_UI_EVENT_COMMAND event with the command's id, handled once whichever way it came.
 * - The Reset button asks first, in a modal dialog (bk_ui_question_dialog, Yes and No): while it is open it holds the
 *   keyboard and the pointer, the game's keys do nothing and the focus comes back when it closes; its answer is a
 *   BK_UI_EVENT_DIALOG_CLOSED event with BK_UI_ANSWER_YES or BK_UI_ANSWER_NO (Escape). The context menu's Reset and
 *   Ctrl+R reset at once. The Ship colour button opens a colour dialog (bk_ui_color_dialog): a picker in a dialog with
 *   OK and Cancel; OK's event reads the picker's codes (bk_ui_color_picker_value) and recolours the ship, and the
 *   colour joins the picker's recent colours for next time.
 * - The Backdrop grid (bk_ui_add_thumbnail_grid) picks the sky behind the game from 24 backdrops: a BkUiRowSource names
 *   them, and the grid asks for the pictures of the ones that show by BK_UI_EVENT_THUMBNAIL_WANTED events, which the
 *   demo answers one per frame (bk_ui_set_thumbnail), as a browser loading files would; until then each shows a
 *   placeholder. Clicking a backdrop (or moving the cursor to it with the arrows) picks it; its context menu's "Use as
 *   backdrop" acts on the backdrop under the pointer, as a right press moves the grid's cursor there first.
 * - Results come back as BkUiEvents from bk_ui_poll, read once per frame. Everything is on a fixed 1/60 s step. */
#include "../common/pads.h"

/* The window's size, and its smallest: the panel and the game still fit at the 1.25x factor. */
enum { W = 960, H = 600, MIN_W = 800, MIN_H = 500 };
enum { BACKDROPS = 24, GEMS = 5, TRAIL = 30, MAX_CLICKS = 8, NAME_CAP = 100 };
#define STEP (1.0 / 60.0)
/* The game's world; it is drawn scaled to fit the viewport. */
#define WORLD_W 400.0
#define WORLD_H 300.0
#define BG rgba(12, 14, 22, 255)
#define LIGHT_TEXT rgba(240, 240, 250, 255)
#define WHITE rgba(255, 255, 255, 255)

static const char DEFAULTS[] =
    "axis move_x (deadzone 0.2) = keys left right, keys a d, pad left_x, pads dpad_left dpad_right\n"
    "axis move_y (deadzone 0.2) = keys up down, keys w s, pad left_y, pads dpad_up dpad_down\n"
    "button boost = key space, pad south\n"
    "button menu = key f1, pad start\n"
    "button theme = key f2, pad north\n"
    "button scale = key f3, pad west\n"
    "button quit = key escape\n"
    "button reload = key f5\n"
    "button debug = key f4, pad back\n"
    "# The panel's navigation for pads (the keyboard navigates through the UI's own keys).\n"
    "button ui_up = pad dpad_up, pad left_y-\n"
    "button ui_down = pad dpad_down, pad left_y+\n"
    "button ui_left = pad dpad_left, pad left_x-\n"
    "button ui_right = pad dpad_right, pad left_x+\n"
    "button ui_accept = pad south\n"
    "button ui_back = pad east\n";

typedef struct {
  double x, y;
} P;

/* The world's scale and offset inside a render target (letterboxed). */
typedef struct {
  double k, x, y;
} Fit;

/* The user interface's widgets and commands. */
typedef struct {
  uint32_t scene, view, hud, score, hello, hints[2], debug, side, title, name_input, speed_slider, volume_slider,
      trail_box, stars_box, theme_btn, scale_btn, reset_btn, color_btn, quit_btn, backdrops, status;
  uint32_t cmd_reset, cmd_trail, cmd_stars, cmd_quit, cmd_backdrop;
} Parts;

/* The little game: a ship that collects gems, with its settings. */
typedef struct {
  uint64_t ticks;
  int score, has_goal, trail_on, stars_on, frozen, trail_count;
  double x, y, face, speed, volume, orbit, phase, spin; /* orbit and phase: the gems' orbit speed and angle */
  P goal, trail[TRAIL];
  uint64_t backdrop;
  uint32_t ship_color;
} World;

/* What a tick reads: the stick and the boost. */
typedef struct {
  double x, y;
  int boost;
} Held;

/* Everything but the window: the UI, the actions and the little game. */
typedef struct {
  BkActions *ctl;
  BkUiNav nav;
  BkGamepads *pads; /* NULL for a script */
  BkUi *ui;
  Parts parts;
  Lines lines;
  int running, light, debug_on, has_click;
  BkVec2 click;                   /* the last click on the game, in the render target's pixels */
  double acc, base_scale, factor; /* the window's scale factor, and F3's on top of it */
  World world;
  char name[NAME_CAP], cheat[NAME_CAP];
  BkUiTheme light_theme;
  int scene_w, scene_h;
  Target scene; /* the render target, made for the kind of window at its first frame and again for a new size */
  uint32_t reset_question, color_dialog; /* the open dialogs, 0 for none */
  uint64_t thumbs_wanted[BACKDROPS];     /* thumbnails asked for, not made yet */
  int thumbs_count;
} Play;

/* A backdrop's sky (the first is the usual one). */
static uint32_t backdrop(uint64_t i) {
  uint32_t n = (uint32_t)i;
  return n ? rgba(16 + n * 37 % 70, 20 + n * 53 % 80, 38 + n * 29 % 110, 255) : rgba(16, 20, 38, 255);
}

/* The Backdrop grid's items: keys are the backdrops' numbers. */
static size_t count_backdrops(void *user, int32_t has_parent, uint64_t parent) {
  (void)user, (void)has_parent, (void)parent;
  return BACKDROPS;
}

static void backdrop_row(void *user, int32_t has_parent, uint64_t parent, size_t index, BkUiRow *row) {
  char name[32];
  (void)user, (void)has_parent, (void)parent;
  put(name, sizeof name, index ? "Sky %zu" : "Night", index);
  bk_ui_row_add_cell(row, S(name));
}

/* A backdrop's picture for its thumbnail: its sky with a few stars, as the game draws it. */
static BkSurface *backdrop_picture(uint64_t key) {
  BkSurface *s = NULL;
  int i = (int)key;
  check(bk_surface_new(80, 60, &s), "a thumbnail");
  bk_surface_fill(s, backdrop(key));
  for (int j = 0; j < 6; j++)
    bk_draw_circle(s, (j * 29 + i * 7) % 80, (j * 17 + i * 11) % 60, 1, rgba(200, 200, 255, 255));
  return s;
}

/* The HUD's ship icon, a 24x24 image made with the drawing calls. */
static BkSurface *ship_icon(void) {
  static const int32_t HULL[] = {22, 12, 3, 3, 8, 12, 3, 21}, SHINE[] = {18, 12, 9, 8, 11, 12, 9, 16};
  BkSurface *s = NULL;
  check(bk_surface_new(24, 24, &s), "the icon");
  bk_draw_polygon(s, HULL, 4, rgba(240, 170, 60, 255));
  bk_draw_polygon(s, SHINE, 4, rgba(255, 230, 150, 255));
  return s;
}

/* Reads the light theme's file: 1, or 0 with `why`. */
static int load_light_theme(BkUiTheme *theme, char *why, size_t cap) {
  char path[1100], error[300] = "";
  uint32_t bad_line = 0;
  beside(__FILE__, "themes/light.txt", path, sizeof path);
  theme->struct_size = sizeof *theme; /* (says which version of the struct this is) */
  if (bk_ui_theme_load(S(path), &bad_line, theme) == BK_OK) return 1;
  bk_last_error_message((uint8_t *)error, sizeof error - 1);
  put(why, cap, "light.txt: %s", error);
  return 0;
}

/* ---- building the user interface */

static const BkUiSize FILL = {BK_UI_SIZE_FILL, 1}, FIT = {BK_UI_SIZE_FIT, 0};

static void arrange(BkUi *u, uint32_t id, float padding, float gap) {
  BkUiEdges edges = {padding, padding, padding, padding};
  if (padding > 0) bk_ui_set_padding(u, id, &edges);
  bk_ui_set_gap(u, id, gap);
}

/* A slider in a form's row, with its label. */
static uint32_t form_slider(BkUi *u, uint32_t form, const char *label, float lo, float hi, double value, float step) {
  MADE(bk_ui_add_label, u, form, S(label));
  uint32_t id = MADE(bk_ui_add_slider, u, form, lo, hi, (float)value);
  bk_ui_set_slider_step(u, id, &step);
  return id;
}

static uint32_t form_checkbox(BkUi *u, uint32_t form, const char *label, const char *what, int on) {
  MADE(bk_ui_add_label, u, form, S(label));
  return MADE(bk_ui_add_checkbox, u, form, S(what), on);
}

/* Left: the game in a viewport, the HUD pinned over it. */
static void build_stage(BkUi *u, Parts *w, uint32_t main_row, uint32_t icon) {
  BkUiEdges hud_edges = {8, 4, 8, 4};
  uint32_t stage = MADE(bk_ui_add_anchor_box, u, main_row);
  bk_ui_set_size(u, stage, FILL, FILL);
  w->view = MADE(bk_ui_add_viewport, u, stage, w->scene);
  bk_ui_set_widget_cursor(u, w->view, BK_CURSOR_CROSSHAIR); /* a click there sends the ship */
  bk_ui_set_size(u, w->view, FILL, FILL);
  w->hud = MADE(bk_ui_add_row, u, stage);
  bk_ui_set_anchor(u, w->hud, BK_UI_ANCHOR_TOP_LEFT, 8, 8);
  bk_ui_set_padding(u, w->hud, &hud_edges);
  bk_ui_set_gap(u, w->hud, 8);
  bk_ui_set_align(u, w->hud, BK_UI_ALIGN_CENTER);
  MADE(bk_ui_add_image, u, w->hud, icon);
  w->score = MADE(bk_ui_add_label, u, w->hud, S(""));
  w->hello = MADE(bk_ui_add_label, u, stage, S(""));
  bk_ui_set_anchor(u, w->hello, BK_UI_ANCHOR_BOTTOM_LEFT, 8, -10);
  /* Two short lines rather than one long one: the stage is never narrower than what it holds. */
  uint32_t hint = MADE(bk_ui_add_column, u, stage);
  bk_ui_set_anchor(u, hint, BK_UI_ANCHOR_BOTTOM_RIGHT, -8, -8);
  bk_ui_set_align(u, hint, BK_UI_ALIGN_END);
  w->hints[0] = MADE(bk_ui_add_label, u, hint, S("Tab: panel   F2: theme   F3: scale"));
  w->hints[1] = MADE(bk_ui_add_label, u, hint, S("F4: debug   F5: reload   Esc: quit"));
  /* The debug overlay: an empty column the immediate-style helper fills while it is shown (F4). */
  w->debug = MADE(bk_ui_add_column, u, stage);
  bk_ui_set_anchor(u, w->debug, BK_UI_ANCHOR_TOP_RIGHT, -8,
                   52); /* below the HUD, which it would meet in a small window */
  arrange(u, w->debug, 8, 4);
  bk_ui_set_visible(u, w->debug, 0);
}

/* Right: the settings. */
static void build_settings(BkUi *u, Parts *w, uint32_t main_row, uint32_t title_font) {
  const BkUiSize columns[2] = {FIT, FILL}, width = {BK_UI_SIZE_FIXED, 330};
  const size_t name_length = 16;
  const uint64_t first = 0;
  BkUiRowSource source = {.count = count_backdrops, .row = backdrop_row};
  uint32_t side = w->side = MADE(bk_ui_add_column, u, main_row);
  bk_ui_set_size(u, side, width, FILL);
  arrange(u, side, 14, 10);
  w->title = MADE(bk_ui_add_label, u, side, S("Settings"));
  bk_ui_set_font(u, w->title, title_font);
  uint32_t form = MADE(bk_ui_add_grid, u, side, columns, 2);
  bk_ui_set_gap(u, form, 8);
  bk_ui_set_align(u, form, BK_UI_ALIGN_CENTER);
  MADE(bk_ui_add_label, u, form, S("Name"));
  w->name_input = MADE(bk_ui_add_text_input, u, form, S(""));
  bk_ui_set_max_chars(u, w->name_input, &name_length);
  w->speed_slider = form_slider(u, form, "Speed", 60, 300, 140, 20);
  w->volume_slider = form_slider(u, form, "Volume", 0, 100, 60, 5);
  w->trail_box = form_checkbox(u, form, "Trail", "Show the trail", 1);
  w->stars_box = form_checkbox(u, form, "Sky", "Twinkling stars", 1);
  bk_ui_set_enabled(u, form_checkbox(u, form, "Hard", "Hard mode (locked)", 0), 0);

  uint32_t looks = MADE(bk_ui_add_row, u, side);
  bk_ui_set_gap(u, looks, 8);
  w->theme_btn = MADE(bk_ui_add_button, u, looks, S("Theme: dark"));
  w->scale_btn = MADE(bk_ui_add_button, u, looks, S("Scale: 1x"));
  uint32_t more = MADE(bk_ui_add_row, u, side);
  bk_ui_set_gap(u, more, 8);
  w->reset_btn = MADE(bk_ui_add_button, u, more, S("Reset"));
  w->color_btn = MADE(bk_ui_add_button, u, more, S("Ship colour"));
  bk_ui_set_enabled(u, MADE(bk_ui_add_button, u, more, S("Online play")), 0);
  w->quit_btn = MADE(bk_ui_add_button, u, side, S("Quit"));
  bk_ui_set_size(u, w->quit_btn, FILL, FIT);
  MADE(bk_ui_add_label, u, side, S("Backdrop"));
  /* The backdrops fill what is left of the panel (pushing the status to the bottom) and scroll. */
  w->backdrops = MADE(bk_ui_add_thumbnail_grid, u, side);
  bk_ui_set_size(u, w->backdrops, FILL, FILL);
  bk_ui_set_thumbnail_size(u, w->backdrops, 40);
  bk_ui_set_selection_mode(u, w->backdrops, BK_UI_SELECT_SINGLE);
  check(bk_ui_set_view_source(u, w->backdrops, &source), "the backdrops");
  bk_ui_set_selection(u, w->backdrops, &first, 1);
  w->status = MADE(bk_ui_add_label, u, side, S(""));
}

/* The context menus: commands as menu items, Reset also on a shortcut. */
static void build_menus(BkUi *u, Parts *w) {
  w->cmd_reset = MADE(bk_ui_command_add, u, S("game.reset"));
  w->cmd_trail = MADE(bk_ui_command_add, u, S("game.trail"));
  w->cmd_stars = MADE(bk_ui_command_add, u, S("game.stars"));
  w->cmd_quit = MADE(bk_ui_command_add, u, S("game.quit"));
  bk_ui_command_set_check(u, w->cmd_trail, BK_UI_CHECK_CHECK, 0);
  bk_ui_command_set_check(u, w->cmd_stars, BK_UI_CHECK_CHECK, 0);
  bk_ui_command_set_checked(u, w->cmd_trail, 1);
  bk_ui_command_set_checked(u, w->cmd_stars, 1);
  check(bk_ui_shortcut_bind(u, w->cmd_reset, S("primary+r"), 0), "the shortcut");
  uint32_t game_menu = MADE(bk_ui_add_menu, u, BK_UI_ROOT, S("Game"));
  MADE(bk_ui_add_menu_item, u, game_menu, S("&Reset settings"), w->cmd_reset);
  MADE(bk_ui_add_menu_item, u, game_menu, S("Show the &trail"), w->cmd_trail);
  MADE(bk_ui_add_menu_item, u, game_menu, S("Twinkling &stars"), w->cmd_stars);
  MADE(bk_ui_add_menu_separator, u, game_menu);
  MADE(bk_ui_add_menu_item, u, game_menu, S("&Quit"), w->cmd_quit);
  bk_ui_set_context_menu(u, w->view, game_menu);
  w->cmd_backdrop = MADE(bk_ui_command_add, u, S("game.backdrop"));
  uint32_t backdrop_menu = MADE(bk_ui_add_menu, u, BK_UI_ROOT, S("Backdrop"));
  MADE(bk_ui_add_menu_item, u, backdrop_menu, S("Use as &backdrop"), w->cmd_backdrop);
  bk_ui_set_context_menu(u, w->backdrops, backdrop_menu);
}

static void build(BkUi *u, Parts *w) {
  BkFont *font = NULL;
  BkSurface *blank = NULL, *icon = ship_icon();
  /* Fonts and images are registered once and named by ids; the UI keeps copies. */
  check(bk_font_builtin(&font), "the built-in font");
  uint32_t second_font = MADE(bk_ui_register_font, u, font);
  check(bk_surface_new(1, 1, &blank), "an image");
  w->scene = MADE(bk_ui_register_image, u, blank); /* resized to the viewport when first drawn */
  uint32_t icon_id = MADE(bk_ui_register_image, u, icon);
  uint32_t main_row = MADE(bk_ui_add_row, u, BK_UI_ROOT);
  bk_ui_set_size(u, main_row, FILL, FILL);
  arrange(u, main_row, 12, 12);
  build_stage(u, w, main_row, icon_id);
  build_settings(u, w, main_row, second_font);
  build_menus(u, w);
  bk_ui_set_font(u, w->score, second_font);
  bk_surface_free(blank);
  bk_surface_free(icon);
  bk_font_free(font);
}

/* ---- the little game */

static Fit fit(int w, int h) {
  double k = fmin(w / WORLD_W, h / WORLD_H);
  return (Fit){k, (w - WORLD_W * k) / 2, (h - WORLD_H * k) / 2};
}

static void gems(const World *w, P at[GEMS]) {
  double t = w->phase + w->spin * 0.4;
  for (int i = 0; i < GEMS; i++) {
    double a = t + i * 1.2566;
    at[i] = (P){WORLD_W / 2 + cos(a) * (60 + 22 * i), WORLD_H / 2 + sin(a) * (40 + 16 * i)};
  }
}

/* One fixed step, reading only `held` and the point of the world clicked last, if any. */
static void world_tick(World *w, Held held, const P *click) {
  double mx = held.x, my = held.y, speed = w->speed * (held.boost ? 2.2 : 1);
  P at[GEMS];
  w->ticks++;
  if (!w->frozen) w->phase += STEP * w->orbit; /* the overlay's slider sets the speed */
  if (click) w->goal = *click, w->has_goal = 1;
  if (mx != 0 || my != 0) {
    w->has_goal = 0;
  } else if (w->has_goal) {
    double dx = w->goal.x - w->x, dy = w->goal.y - w->y, d = length(dx, dy);
    if (d < 4)
      w->has_goal = 0;
    else
      mx = dx / d, my = dy / d;
  }
  if (mx != 0 || my != 0) w->face = atan2(my, mx) * (180 / DEMO_PI);
  w->x = clampd(w->x + mx * speed * STEP, 10, WORLD_W - 10);
  w->y = clampd(w->y + my * speed * STEP, 10, WORLD_H - 10);
  if (w->trail_on) {
    if (w->trail_count == TRAIL) memmove(w->trail, w->trail + 1, --w->trail_count * sizeof w->trail[0]);
    w->trail[w->trail_count++] = (P){w->x, w->y};
  }
  gems(w, at);
  for (int i = 0; i < GEMS; i++) {
    double dx = at[i].x - w->x, dy = at[i].y - w->y;
    if (dx * dx + dy * dy < 18 * 18) {
      w->score++;
      w->spin += 1.6; /* moves the gems along their orbits, so this one jumps away */
      break;
    }
  }
}

static int px(double offset, double k, double v) {
  return (int)(offset + v * k);
}

/* Draws the game on a render target of either kind; the calls are the same. */
static void paint(const World *w, const Target *t) {
  P at[GEMS];
  int width, height;
  target_size(t, &width, &height);
  Fit f = fit(width, height);
  double k = f.k;
  fill_rect(t, 0, 0, width, height, BG);
  fill_rect(t, (int)f.x, (int)f.y, (int)(WORLD_W * k), (int)(WORLD_H * k), backdrop(w->backdrop));
  for (int i = 0; w->stars_on && i < 40; i++) {
    double sx = fmod(i * 97.0, WORLD_W), sy = fmod(i * 53.0 + i * i * 7.0, WORLD_H);
    uint32_t glow = 120 + (uint32_t)(100 * (0.5 + 0.5 * sin((double)w->ticks * 0.05 + i)));
    circle(t, px(f.x, k, sx), px(f.y, k, sy), k >= 1 ? (int)k : 1, rgba(glow, glow, 255, 255));
  }
  for (int i = 0; i < w->trail_count; i++)
    circle(t, px(f.x, k, w->trail[i].x), px(f.y, k, w->trail[i].y), 3 * k >= 1 ? (int)(3 * k) : 1,
           rgba(240, 170, 60, 20 + (uint32_t)i * 4));
  gems(w, at);
  for (int i = 0; i < GEMS; i++) {
    int x = px(f.x, k, at[i].x), y = px(f.y, k, at[i].y), r = 8 * k >= 2 ? (int)(8 * k) : 2;
    const int32_t points[] = {x, y - r, x + r * 3 / 4, y, x, y + r, x - r * 3 / 4, y};
    polygon(t, points, 4, rgba(90, 220, 200, 255));
  }
  if (w->has_goal)
    ring(t, px(f.x, k, w->goal.x), px(f.y, k, w->goal.y), 6 * k >= 2 ? (int)(6 * k) : 2, 1, rgba(255, 255, 255, 120));
  double a = w->face * (DEMO_PI / 180), fx = cos(a), fy = sin(a);
  const int32_t ship[] = {px(f.x, k, w->x + fx * 14),         px(f.y, k, w->y + fy * 14),
                          px(f.x, k, w->x - fx * 9 - fy * 9), px(f.y, k, w->y - fy * 9 + fx * 9),
                          px(f.x, k, w->x - fx * 9 + fy * 9), px(f.y, k, w->y - fy * 9 - fx * 9)};
  polygon(t, ship, 3, w->ship_color);
}

/* ---- saying and showing */

static void set_text(Play *g, uint32_t id, const char *text) {
  check(bk_ui_set_text(g->ui, id, S(text)), "a widget's text");
}

/* Says a line, and shows it in the panel. */
#define SAY(g, ...) (say(&(g)->lines, __VA_ARGS__), show_status(g))

static void show_status(Play *g) {
  char shown[SAID_LINE];
  put(shown, sizeof shown, "%s", g->lines.last[g->lines.count - 1]);
  set_text(g, g->parts.status, cut(shown, 38));
}

static void show_hud(Play *g) {
  char line[NAME_CAP + 40];
  put(line, sizeof line, "gems %d   speed %.0f   volume %.0f%%", g->world.score, g->world.speed, g->world.volume);
  set_text(g, g->parts.score, line);
  put(line, sizeof line, *g->name ? "Hello, %s!" : "%s", g->name);
  set_text(g, g->parts.hello, line);
}

/* Fits the UI to a following surface on a window with scale factor `scale`: the UI's viewport is the surface and its
 * scale the window's (times the F3 factor), so it reflows when the window is resized and stays sharp on a high-DPI
 * screen. */
static void fit_window(Play *g, int w, int h, double scale) {
  bk_ui_set_viewport(g->ui, (uint32_t)w, (uint32_t)h);
  g->base_scale = scale;
  check(bk_ui_set_scale(g->ui, (float)(scale * g->factor)), "the scale");
}

/* Keeps the registered image the size of the viewport's rectangle (it follows the scale and the window), so the game is
 * drawn pixel for pixel. */
static void fit_target(Play *g) {
  BkUiRect r = {0, 0, 1, 1};
  BkSurface *blank = NULL;
  bk_ui_layout(g->ui);
  bk_ui_rect(g->ui, g->parts.view, &r);
  int w = r.w > 1 ? r.w : 1, h = r.h > 1 ? r.h : 1;
  if (w == g->scene_w && h == g->scene_h) return;
  g->scene_w = w, g->scene_h = h;
  free_target(&g->scene);
  check(bk_surface_new((uint32_t)w, (uint32_t)h, &blank), "a render target");
  check(bk_ui_update_image(g->ui, g->parts.scene, blank), "the scene's size"); /* the image takes the new size */
  bk_surface_free(blank);
}

/* ---- the look */

static BkUiStyle style_of(const Play *g, uint32_t id) {
  BkUiStyle s;
  check(bk_ui_style(g->ui, id, &s), "a widget's style");
  return s;
}

/* Sets the theme, then the per-widget styles on top of it (they are copies of the theme's, changed). */
static void apply_theme(Play *g) {
  BkUi *u = g->ui;
  const Parts *w = &g->parts;
  BkUiTheme dark = {.struct_size = sizeof dark};
  check(bk_ui_theme_default(&dark), "the dark theme");
  check(bk_ui_set_theme(u, g->light ? &g->light_theme : &dark), "the theme");
  BkUiStyle panel = style_of(g, w->side);
  panel.normal.background = g->light ? rgba(240, 242, 248, 255) : rgba(30, 34, 50, 255);
  panel.normal.border = g->light ? rgba(170, 176, 196, 255) : rgba(70, 80, 110, 255);
  panel.hovered = panel.pressed = panel.normal, panel.border_width = 1;
  bk_ui_set_style(u, w->side, &panel);
  BkUiStyle title = style_of(g, w->title);
  title.text_px = 26, title.normal.text = g->light ? rgba(190, 90, 10, 255) : rgba(255, 200, 80, 255);
  bk_ui_set_style(u, w->title, &title);
  BkUiStyle hud = style_of(g, w->hud);
  hud.normal = (BkUiStateColors){rgba(0, 0, 0, 110), rgba(255, 255, 255, 60), WHITE}, hud.border_width = 1;
  bk_ui_set_style(u, w->hud, &hud);
  bk_ui_set_style(u, w->debug, &hud);
  const uint32_t labels[4] = {w->score, w->hello, w->hints[0], w->hints[1]};
  for (int i = 0; i < 4; i++) {
    BkUiStyle s = style_of(g, labels[i]);
    s.normal.text = LIGHT_TEXT, s.text_px = i < 2 ? 18 : 15;
    bk_ui_set_style(u, labels[i], &s);
  }
  BkUiStyle quit = style_of(g, w->quit_btn);
  quit.normal = (BkUiStateColors){rgba(150, 40, 40, 255), rgba(210, 90, 90, 255), rgba(255, 240, 240, 255)};
  quit.hovered = (BkUiStateColors){rgba(185, 55, 55, 255), rgba(240, 130, 130, 255), WHITE};
  quit.pressed = (BkUiStateColors){rgba(110, 30, 30, 255), rgba(240, 130, 130, 255), WHITE};
  bk_ui_set_style(u, w->quit_btn, &quit);
  set_text(g, w->theme_btn, g->light ? "Theme: light" : "Theme: dark");
}

static void toggle_theme(Play *g) {
  g->light = !g->light;
  apply_theme(g);
  SAY(g, "theme: %s", g->light ? "light" : "dark");
}

/* Reads the light theme's file again (F5); a wrong file is reported and the old theme kept. */
static void reload_theme(Play *g) {
  BkUiTheme theme;
  char why[400];
  if (!load_light_theme(&theme, why, sizeof why)) {
    SAY(g, "%s", why);
    return;
  }
  g->light_theme = theme;
  apply_theme(g);
  SAY(g, "light theme reloaded");
}

static void toggle_scale(Play *g) {
  char text[32];
  g->factor = g->factor == 1 ? 1.25 : 1;
  check(bk_ui_set_scale(g->ui, (float)(g->base_scale * g->factor)), "the scale");
  put(text, sizeof text, "Scale: %gx", g->factor);
  set_text(g, g->parts.scale_btn, text);
  SAY(g, "scale: %gx", g->factor);
}

static void reset_settings(Play *g) {
  const Parts *w = &g->parts;
  g->world.speed = 140, g->world.volume = 60, g->world.trail_on = g->world.stars_on = 1;
  bk_ui_set_value(g->ui, w->speed_slider, 140);
  bk_ui_set_value(g->ui, w->volume_slider, 60);
  bk_ui_set_checked(g->ui, w->trail_box, 1);
  bk_ui_set_checked(g->ui, w->stars_box, 1);
  bk_ui_command_set_checked(g->ui, w->cmd_trail, 1);
  bk_ui_command_set_checked(g->ui, w->cmd_stars, 1);
  SAY(g, "settings reset"); /* the set_ calls queue no events */
}

/* ---- what the user did in the UI */

static uint32_t focused(const Play *g) {
  uint32_t id = 0;
  return bk_ui_focused(g->ui, &id) == 1 ? id : 0;
}

/* Whether a panel widget (not the game's viewport) has the focus. */
static int in_panel(const Play *g) {
  uint32_t f = focused(g);
  return f && f != g->parts.view;
}

static void back_to_game(Play *g) {
  bk_ui_focus(g->ui, g->parts.view);
}

/* A widget's text without the spaces at its ends. */
static void trimmed_text(const Play *g, uint32_t id, char text[NAME_CAP]) {
  size_t n = 0, first = 0;
  bk_ui_text(g->ui, id, (uint8_t *)text, NAME_CAP - 1, &n);
  if (n > NAME_CAP - 1) n = NAME_CAP - 1;
  while (n && text[n - 1] == ' ') n--;
  while (first < n && text[first] == ' ') first++;
  memmove(text, text + first, n - first);
  text[n - first] = 0;
}

static void on_clicked(Play *g, uint32_t id) {
  const Parts *w = &g->parts;
  if (id == w->theme_btn) {
    toggle_theme(g);
  } else if (id == w->scale_btn) {
    toggle_scale(g);
  } else if (id == w->color_btn) {
    uint32_t c = g->world.ship_color;
    const uint16_t color[4] = {(uint16_t)(c >> 24), c >> 16 & 255, c >> 8 & 255, 255};
    g->color_dialog = MADE(bk_ui_color_dialog, g->ui, S("Ship colour"), color, 8);
  } else if (id == w->reset_btn) {
    g->reset_question =
        MADE(bk_ui_question_dialog, g->ui, S("Reset"), S("Put every setting back as it was?"), BK_UI_BUTTONS_YES_NO);
  } else if (id == w->quit_btn) {
    SAY(g, "quit clicked");
    g->running = 0;
  }
}

static void on_changed(Play *g, uint32_t id) {
  const Parts *w = &g->parts;
  float value = 0;
  if (id == w->speed_slider || id == w->volume_slider) {
    bk_ui_value(g->ui, id, &value);
    *(id == w->speed_slider ? &g->world.speed : &g->world.volume) = value;
    SAY(g, "slider changed");
  } else if (id == w->trail_box) {
    g->world.trail_on = bk_ui_checked(g->ui, id) == 1, g->world.trail_count = 0;
    bk_ui_command_set_checked(g->ui, w->cmd_trail, (uint32_t)g->world.trail_on);
    SAY(g, "checkbox changed");
  } else if (id == w->stars_box) {
    g->world.stars_on = bk_ui_checked(g->ui, id) == 1;
    bk_ui_command_set_checked(g->ui, w->cmd_stars, (uint32_t)g->world.stars_on);
    SAY(g, "checkbox changed");
  } /* text typed: nothing to do until Enter */
}

/* Puts the grid's current backdrop behind the game (and selects it there). */
static void pick_backdrop(Play *g) {
  uint64_t key = 0;
  if (bk_ui_view_cursor(g->ui, g->parts.backdrops, &key) != 1 || key == g->world.backdrop) return;
  g->world.backdrop = key;
  bk_ui_set_selection(g->ui, g->parts.backdrops, &key, 1);
  SAY(g, "backdrop %llu", (unsigned long long)key);
}

/* A command from the game's context menu or a shortcut (a checkable one has already flipped). */
static void on_command(Play *g, uint32_t command) {
  const Parts *w = &g->parts;
  char name[64] = "";
  size_t n = 0;
  if (command == w->cmd_backdrop) {
    pick_backdrop(g);
  } else if (command == w->cmd_reset) {
    reset_settings(g);
  } else if (command == w->cmd_trail) {
    g->world.trail_on = bk_ui_command_checked(g->ui, command) == 1, g->world.trail_count = 0;
    bk_ui_set_checked(g->ui, w->trail_box, g->world.trail_on);
  } else if (command == w->cmd_stars) {
    g->world.stars_on = bk_ui_command_checked(g->ui, command) == 1;
    bk_ui_set_checked(g->ui, w->stars_box, g->world.stars_on);
  } else if (command == w->cmd_quit) {
    g->running = 0;
  }
  bk_ui_command_name(g->ui, command, (uint8_t *)name, sizeof name - 1, &n);
  SAY(g, "command %s", name);
}

static void on_dialog_closed(Play *g, uint32_t dialog, uint64_t answer) {
  if (dialog == g->color_dialog) {
    uint32_t picker = 0, depth = 0;
    uint16_t c[4] = {0, 0, 0, 0};
    if (answer == 1 && bk_ui_dialog_color_picker(g->ui, dialog, &picker) == BK_OK && picker) {
      bk_ui_color_picker_value(g->ui, picker, c, &depth);
      g->world.ship_color = rgba(c[0], c[1], c[2], 255);
      SAY(g, "ship colour #%02x%02x%02x", c[0], c[1], c[2]);
    }
    bk_ui_remove(g->ui, dialog); /* a colour dialog stays until removed */
    g->color_dialog = 0;
  } else if (dialog == g->reset_question) {
    g->reset_question = 0;
    if (answer == BK_UI_ANSWER_YES)
      reset_settings(g);
    else
      SAY(g, "reset cancelled");
  }
}

static void on_ui(Play *g, const BkUiEvent *e) {
  const Parts *w = &g->parts;
  char shown[3 * NAME_CAP];
  if (e->kind == BK_UI_EVENT_CLICKED) {
    on_clicked(g, e->widget);
  } else if (e->kind == BK_UI_EVENT_THUMBNAIL_WANTED) {
    if (g->thumbs_count < BACKDROPS) g->thumbs_wanted[g->thumbs_count++] = e->data;
  } else if (e->kind == BK_UI_EVENT_CHANGED) {
    if (e->widget == w->backdrops)
      pick_backdrop(g);
    else
      on_changed(g, e->widget);
  } else if (e->kind == BK_UI_EVENT_SUBMITTED && e->widget == w->name_input) {
    trimmed_text(g, w->name_input, g->name);
    SAY(g, "name: %s", quoted(shown, sizeof shown, g->name));
    back_to_game(g);
  } else if (e->kind == BK_UI_EVENT_COMMAND) {
    on_command(g, (uint32_t)e->data);
  } else if (e->kind == BK_UI_EVENT_DIALOG_CLOSED) {
    on_dialog_closed(g, e->widget, e->data);
  } else if (e->kind == BK_UI_EVENT_BACK && e->widget != w->view) {
    back_to_game(g); /* Esc or the pad's back button: from the panel back to the game */
    SAY(g, "back to the game");
  }
}

/* ---- the debug overlay, in the immediate style */

static void toggle_debug(Play *g) {
  uint32_t f = focused(g);
  g->debug_on = !g->debug_on;
  bk_ui_set_visible(g->ui, g->parts.debug, g->debug_on);
  while (f && f != g->parts.debug)
    if (bk_ui_parent(g->ui, f, &f) != BK_OK) f = 0;
  if (f) back_to_game(g); /* the focus was in the overlay */
  SAY(g, "debug overlay %s", g->debug_on ? "on" : "off");
}

/* Light text whatever the theme, as the overlay is dark: for the label or the checkbox that the last call made, if it
 * did make one. */
static void debug_style(Play *g) {
  uint32_t id = 0, kind = 0;
  if (bk_ui_imm_created(g->ui) != 1 || bk_ui_imm_last(g->ui, &id) != BK_OK) return;
  bk_ui_kind(g->ui, id, &kind);
  BkUiStyle s = style_of(g, id);
  s.normal.text = s.hovered.text = s.pressed.text = LIGHT_TEXT, s.text_px = 15;
  if (kind == BK_UI_KIND_CHECKBOX) /* its mark has the text's colour */
    s.normal.background = s.hovered.background = s.pressed.background = rgba(40, 44, 60, 255);
  bk_ui_set_style(g->ui, id, &s);
}

static void debug_label(Play *g, const char *text) {
  MADE(bk_ui_imm_label, g->ui, S(text));
  debug_style(g);
}

/* The overlay's last row: a cheat code to type, and a button. */
static void debug_cheats(Play *g) {
  const size_t cheat_length = 12;
  uint32_t input = 0;
  MADE(bk_ui_imm_begin_row, g->ui);
  int edited = bk_ui_imm_text_input(g->ui, S(g->cheat)) == 1;
  bk_ui_imm_last(g->ui, &input);
  if (edited) trimmed_text(g, input, g->cheat);
  if (bk_ui_imm_created(g->ui) == 1) bk_ui_set_max_chars(g->ui, input, &cheat_length);
  if (bk_ui_submitted(g->ui, input) == 1) {
    for (char *c = g->cheat; *c; c++)
      if (*c >= 'A' && *c <= 'Z') *c += 'a' - 'A';
    if (strcmp(g->cheat, "gems") == 0) {
      g->world.score += 10;
      SAY(g, "cheat: +10 gems");
    }
    *g->cheat = 0; /* the input follows: it empties on the next frame's call */
  }
  if (bk_ui_imm_button(g->ui, S("Teleport home")) == 1) {
    g->world.x = WORLD_W / 2, g->world.y = WORLD_H / 2, g->world.has_goal = 0;
    SAY(g, "teleported home");
  }
  bk_ui_imm_end_scope(g->ui);
}

/* Describes the overlay from the game's state; runs every frame while it is shown (after input, before drawing). Each
 * call answers what the user did since the last frame. */
static void debug_overlay(Play *g) {
  BkUi *u = g->ui;
  World *w = &g->world;
  const float orbit_step = 0.1f;
  float orbit = (float)w->orbit;
  uint32_t slider = 0;
  char line[100];
  P at[GEMS];
  check(bk_ui_imm_begin(u, g->parts.debug), "the overlay");
  put(line, sizeof line, "tick %llu   ship %.0f, %.0f", (unsigned long long)w->ticks, w->x, w->y);
  debug_label(g, line);
  bk_ui_imm_checkbox(u, S("Freeze the gems"), &w->frozen);
  debug_style(g);
  MADE(bk_ui_imm_begin_row, u);
  debug_label(g, "Orbit");
  bk_ui_imm_slider(u, 0, 2, &orbit);
  w->orbit = orbit;
  if (bk_ui_imm_created(u) == 1 && bk_ui_imm_last(u, &slider) == BK_OK) bk_ui_set_slider_step(u, slider, &orbit_step);
  bk_ui_imm_end_scope(u);
  gems(w, at);
  for (int i = 0; i < GEMS; i++) {
    put(line, sizeof line, "gem%d", i);
    bk_ui_imm_id(u, S(line)); /* one row per gem, kept with its gem */
    MADE(bk_ui_imm_begin_row, u);
    put(line, sizeof line, "gem %d: %3.0f px", i + 1, length(at[i].x - w->x, at[i].y - w->y));
    debug_label(g, line);
    if (bk_ui_imm_button(u, S("Go")) == 1) {
      w->goal = at[i], w->has_goal = 1;
      SAY(g, "going to gem %d", i + 1);
    }
    bk_ui_imm_end_scope(u);
  }
  debug_cheats(g);
  check(bk_ui_imm_end(u), "the overlay's end");
}

/* ---- input and the fixed step */

static uint32_t action(const BkActions *a, const char *name) {
  uint32_t id = 0;
  check(bk_actions_id(a, S(name), &id), name);
  return id;
}

static int pressed(const Play *g, const char *name) {
  return bk_actions_pressed(g->ctl, action(g->ctl, name)) == 1;
}

static void read_pads(Play *g) {
  BkGamepadEvent e;
  bk_gamepads_update(g->pads);
  while (bk_gamepads_poll_event(g->pads, &e) == 1) {
    bk_actions_handle_pad(g->ctl, &e);
    if (e.kind == BK_PAD_EV_ADDED || e.kind == BK_PAD_EV_REMOVED) {
      BkGamepadInfo info;
      char what[100], about[300] = "";
      if (bk_gamepads_info(g->pads, e.pad, &info) == 1) pad_info_text(&info, about, sizeof about);
      SAY(g, "%s  %s", pad_event_text(&e, what, sizeof what), about);
    }
  }
}

/* Reads this frame's input, then advances by `dt` seconds of real time in whole 1/60 s ticks. */
static void play_step(void *user, double dt) {
  Play *g = user;
  BkUiEvent e;
  float x = 0, y = 0;
  size_t open = 0;
  if (g->pads) read_pads(g);
  bk_actions_update(g->ctl);
  int panel = in_panel(g);
  if (panel) bk_ui_handle_actions(g->ui, g->ctl, &g->nav); /* pad navigation; the keyboard's came with the events */
  bk_ui_dialogs(g->ui, NULL, 0, &open);
  if (pressed(g, "menu") && !open) { /* (a dialog keeps the focus inside it) */
    bk_ui_focus(g->ui, panel ? g->parts.view : g->parts.speed_slider);
    SAY(g, "%s", panel ? "back to the game" : "panel");
  }
  if (pressed(g, "theme")) toggle_theme(g);
  if (pressed(g, "scale")) toggle_scale(g);
  if (pressed(g, "reload")) reload_theme(g);
  if (pressed(g, "debug")) toggle_debug(g);
  if (pressed(g, "quit") && !panel) {
    SAY(g, "quit pressed");
    g->running = 0;
  }
  while (bk_ui_poll(g->ui, &e) == 1) on_ui(g, &e);
  if (g->thumbs_count) { /* one thumbnail a frame, as a browser loading files would */
    uint64_t key = g->thumbs_wanted[0];
    BkSurface *picture = backdrop_picture(key);
    memmove(g->thumbs_wanted, g->thumbs_wanted + 1, --g->thumbs_count * sizeof g->thumbs_wanted[0]);
    bk_ui_set_thumbnail(g->ui, g->parts.backdrops, key, picture);
    bk_surface_free(picture);
  }
  bk_actions_value(g->ctl, action(g->ctl, "move_x"), &x);
  bk_actions_value(g->ctl, action(g->ctl, "move_y"), &y);
  Held held = {0, 0, 0};
  if (!in_panel(g)) held = (Held){x, y, bk_actions_down(g->ctl, action(g->ctl, "boost")) == 1};
  Fit f = fit(g->scene_w, g->scene_h);
  P point = {((double)g->click.x - f.x) / f.k, ((double)g->click.y - f.y) / f.k};
  const P *click = g->has_click ? &point : NULL;
  g->has_click = 0;
  g->acc = fmin(g->acc + dt, 0.25);
  while (g->acc >= STEP - 1e-9) {
    g->acc -= STEP;
    world_tick(&g->world, held, click);
    click = NULL;
  }
  if (g->debug_on) debug_overlay(g); /* after input and the ticks, before drawing: it shows this frame's state */
  show_hud(g);
}

/* A window event: to the UI first, then (if the UI did not consume it) to the actions. */
static int play_handle(void *user, const BkInputEvent *e) {
  Play *g = user;
  if (e->kind == BK_EV_QUIT) {
    SAY(g, "close requested (the window's close button)");
    return g->running = 0;
  }
  if (e->kind == BK_EV_RESIZED) fit_window(g, e->a, e->b, e->fx > 0 ? e->fx : g->base_scale); /* in screen pixels */
  int used = bk_ui_handle_event(g->ui, e) == 1;
  if (!used || e->kind == BK_EV_KEYUP || e->kind == BK_EV_MOUSEUP) bk_actions_handle_event(g->ctl, e);
  if (e->kind == BK_EV_MOUSEDOWN && e->a == 1 && !used) {
    float at_x, at_y; /* where in the render target, in its pixels */
    if (bk_ui_viewport_point(g->ui, g->parts.view, e->b, e->c, &at_x, &at_y) == 1)
      g->click = (BkVec2){at_x, at_y}, g->has_click = 1;
  }
  return g->running;
}

/* ---- the rest of the game, for a window or a script */

/* Draws a frame: the game into its render target, then the UI. */
static void play_draw(void *user, const Target *t, BkGpuContext *context) {
  Play *g = user;
  int w, h;
  fit_target(g);
  target_size(t, &w, &h);
  fill_rect(t, 0, 0, w, h, BG);
  if (!g->scene.surface && !g->scene.canvas)
    g->scene = new_offscreen(context, (uint32_t)g->scene_w, (uint32_t)g->scene_h);
  paint(&g->world, &g->scene);
  show_scene(g->ui, g->parts.scene, &g->scene);
  draw_ui(g->ui, t);
}

static void play_opened(void *user, const Target *t, BkGpuContext *context, double scale) {
  int w, h;
  (void)context;
  target_size(t, &w, &h);
  fit_window(user, w, h, scale);
}

/* The mouse cursor the UI asks for. */
static uint32_t play_cursor(const void *user) {
  uint32_t shape = 0;
  bk_ui_cursor(((const Play *)user)->ui, &shape);
  return shape;
}

static int play_running(const void *user) {
  return ((const Play *)user)->running;
}

/* Where everything is, for a script's log. */
static void play_state(void *user, char *line, size_t cap) {
  const Play *g = user;
  const World *w = &g->world;
  char goal[64] = "none", on[64] = "", name[3 * NAME_CAP];
  const struct {
    const char *name;
    int on;
  } flags[] = {{"trail", w->trail_on}, {"stars", w->stars_on}, {"debug", g->debug_on}, {"frozen", w->frozen}};
  size_t at = 0, dialogs = 0;
  for (size_t i = 0; i < COUNT(flags); i++)
    if (flags[i].on) at += put(on + at, sizeof on - at, "%s%s", at ? " " : "", flags[i].name);
  if (w->has_goal) put(goal, sizeof goal, "%.3f,%.3f", w->goal.x, w->goal.y);
  bk_ui_dialogs(g->ui, NULL, 0, &dialogs);
  size_t n = put(line, cap, "tick %llu: ship %.3f,%.3f facing %.2f to %s, gems %d at %.4f, speed %.1f, volume %.1f, ",
                 (unsigned long long)w->ticks, w->x, w->y, w->face, goal, w->score, w->phase, w->speed, w->volume);
  n += put(line + n, cap - n, "orbit %.2f, on [%s], theme %s, scale %g of %g, name %s, backdrop %llu, colour #%06x, ",
           w->orbit, on, g->light ? "light" : "dark", g->factor, g->base_scale, quoted(name, sizeof name, g->name),
           (unsigned long long)w->backdrop, w->ship_color >> 8);
  put(line + n, cap - n, "focus %u, dialogs %zu, scene %dx%d, running: %s", focused(g), dialogs, g->scene_w, g->scene_h,
      g->running ? "yes" : "no");
}

int main(int argc, char **argv) {
  static Play g;
  Options o = read_options(argc, argv);
  char why[400];
  g.running = 1, g.lines.keep = 4, g.base_scale = g.factor = 1;
  g.world = (World){.x = WORLD_W / 2,
                    .y = WORLD_H / 2,
                    .speed = 140,
                    .volume = 60,
                    .trail_on = 1,
                    .stars_on = 1,
                    .orbit = 0.4,
                    .ship_color = rgba(240, 170, 60, 255)};
  if (!load_light_theme(&g.light_theme, why, sizeof why)) {
    fprintf(stderr, "%s\n", why);
    return 1;
  }
  check(bk_actions_new(&g.ctl), "the actions");
  check(bk_actions_load(g.ctl, S(DEFAULTS)), "the default bindings");
  g.nav = (BkUiNav){action(g.ctl, "ui_up"),    action(g.ctl, "ui_down"),   action(g.ctl, "ui_left"),
                    action(g.ctl, "ui_right"), action(g.ctl, "ui_accept"), action(g.ctl, "ui_back")};
  check(bk_ui_new(W, H, &g.ui), "the user interface");
  build(g.ui, &g.parts);
  apply_theme(&g);
  show_hud(&g);
  fit_target(&g);
  Game game = {.user = &g,
               .handle = play_handle,
               .step = play_step,
               .draw = play_draw,
               .running = play_running,
               .state = play_state,
               .opened = play_opened,
               .cursor = play_cursor,
               .draw_every_frame = 1}; /* (a click on the debug overlay is answered until the next draw) */
  if (o.out) {
    Golden golden = golden_new(o.out);
    char script[1024];
    g.lines.golden = &golden;
    play_script(&golden, beside(__FILE__, "ui_demo.txt", script, sizeof script), &game, W, H);
    golden_close(&golden);
  } else {
    uint32_t count = 0;
    size_t widgets = 0;
    check(bk_gamepads_new(&g.pads), "the gamepads");
    bk_actions_count(g.ctl, &count);
    printf("actions: ");
    for (uint32_t i = 0; i < count; i++) {
      char name[64] = "";
      size_t n = 0;
      bk_actions_name(g.ctl, i, (uint8_t *)name, sizeof name - 1, &n);
      printf("%s%s", i ? ", " : "", name);
    }
    bk_ui_children(g.ui, g.parts.side, NULL, 0, &widgets);
    printf("\nwidgets: %zu in the panel, focus starts on nothing\n", widgets);
    BkWindowOptions options = bk_window_options(W, H);
    options.surface = BK_SURFACE_FOLLOW, options.min_width = MIN_W, options.min_height = MIN_H;
    Stats stats = run_game(&o, "brightkiln ui", &options, &game);
    printf("ticks: %llu, gems: %d, theme: %s, scale: %g\n", (unsigned long long)g.world.ticks, g.world.score,
           g.light ? "light" : "dark", g.factor);
    print_summary(&stats);
    bk_gamepads_free(g.pads);
  }
  free_target(&g.scene);
  bk_ui_free(g.ui);
  bk_actions_free(g.ctl);
  return 0;
}

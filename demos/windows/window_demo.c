/* Window demo: everything a window can do, from one panel that reflows as the window changes.
 *
 *     cc -O2 -ffp-contract=off -Iinclude demos/windows/window_demo.c -Ltarget/release -lbrightkiln -lm -o window_demo
 *     ./window_demo              # software window, callback loop
 *     ./window_demo --poll       # game-style polling loop instead
 *     ./window_demo --gpu        # GPU window (built with -DBK_GPU and a library with --features gpu)
 *     ./window_demo --second     # open the second window from the start
 *     ./window_demo --tour       # a scripted run through every mode, vsync, window and cursor
 *
 * Keys: F11 toggles borderless fullscreen; Shift+F11 exclusive fullscreen at the video mode picked in the list; M
 * toggles maximized; W goes back to windowed, and so does Esc (Esc in a window that is already windowed quits); F
 * toggles whether the surface follows the window's size; V cycles the vsync modes the GPU window offers; N opens or
 * closes a second window, which shows its own id, size and events; C cycles a forced cursor shape (after the last one,
 * "auto" gives the cursor back to the UI). Tab moves the keyboard focus to the video-mode list, where the arrows move
 * and Enter or a click picks a mode. Drag files from your file manager onto either window: the drop area lists the
 * last 8 hover, drop and cancel events with their window, index and full path. On a pad: Start toggles borderless,
 * the right face button goes back, the top one opens the second window and the left one cycles the cursor.
 * --frames N quits after N frames, --log-stalls prints any long pause between frames, and --tour-frames N sets how many
 * frames each step of --tour lasts (60 by default; a step that changes the window mode or following also waits until the
 * window reports the change and has stopped resizing for 1 s, going on after 5 s); --no-exclusive leaves exclusive
 * fullscreen out of the tour. --out FOLDER opens no window: a made-up one does what the demo asks while window_demo.txt
 * plays, a script of keys, clicks, drops and resizes, and pictures and a log are written.
 *
 * How it is built (see the tutorial's "Opening a window" chapter):
 *
 * - The window's surface follows its size (BK_SURFACE_FOLLOW) in screen pixels, so it is sharp on a high-DPI screen:
 *   fit_window gives the UI the surface's size as its viewport and the window's scale factor as its scale, after opening
 *   and on every BK_EV_RESIZED. With following off (F) the surface keeps its size and is scaled to the window, so the UI
 *   keeps its viewport.
 * - The Panel never touches the window. Each frame the App hands it an Info (mode, sizes, scale, follow, vsync, monitors,
 *   video modes) and applies the Requests it queued. So a script can drive it with made-up events and check its requests
 *   without a window.
 * - The video modes are a list view (bk_ui_add_list with a BkUiRowSource); the picked one starts as the monitor's own
 *   size at its highest refresh rate, so exclusive fullscreen does not change the screen's resolution unless you pick
 *   another.
 * - The cursor grid has one cell per cursor shape, each with bk_ui_set_widget_cursor, so hovering a cell shows its shape;
 *   the window's cursor is panel_cursor every frame: the UI's (bk_ui_cursor), unless C forced one.
 * - Keys go to the UI first (bk_ui_handle_event), then to the actions; Shift+F11 is a chord (key shift+f11), so it does
 *   not also fire plain F11.
 * - The second window is another BkDisplay (or a BkGpuWindow sharing the main one's GPU context) drawn with plain drawing
 *   calls. In the callback loop it joins the running loop through bk_display_set_on_frame; when polling, the App reads its
 *   events and flips it after the main window.
 * - The monitor and video-mode lists are slow to ask for on some systems, so the App reads them only at the start, after
 *   it changed the window, and when the window's monitor changes, never once per frame or per resize. */
#include "../common/demo_common.h"

enum { W = 980, H = 700, SECOND_W = 420, SECOND_H = 300, MIN_W = 820, MIN_H = 660 }; /* (the least that still fits) */
enum { DROPS = 8, EVENTS = 8, CURSORS = 13, STATUS = 11, MAX_MODES = 512, MAX_MONITORS = 16, REQUESTS = 16, STEPS = 40 };
enum { ROW = 1200 };
/* A tour step that changes the window waits in seconds of real time, not frames (a window being animated can run at
 * thousands of frames a second): until the window reports the change, the library says no mode change is under way (a
 * change asked for during another is held until the window settles) and the window has not resized for TOUR_SETTLE s. It
 * goes on with a note after TOUR_WAIT s. */
#define TOUR_SETTLE 1.0
#define TOUR_WAIT 5.0
#define AUTO BK_CURSOR_AUTO
#define TITLE rgba(255, 200, 80, 255)

static const char DEFAULTS[] =
    "button borderless = key f11, pad start\n"
    "button exclusive = key shift+f11\n"
    "button maximize = key m\n"
    "button windowed = key w\n"
    "button back = key escape, pad east\n"
    "button follow = key f\n"
    "button vsync = key v\n"
    "button second = key n, pad north\n"
    "button cursor = key c, pad west\n";
enum { BORDERLESS, EXCLUSIVE, MAXIMIZE, WINDOWED, BACK, FOLLOW, VSYNC, SECOND, CURSOR, ACTIONS };
static const char *const ACTION_NAMES[ACTIONS] = {"borderless", "exclusive", "maximize", "windowed", "back",
                                                  "follow",     "vsync",     "second",   "cursor"};

static const struct {
  uint32_t shape;
  const char *name;
} SHAPES[CURSORS] = {{BK_CURSOR_ARROW, "arrow"},
                     {BK_CURSOR_TEXT, "text"},
                     {BK_CURSOR_HAND, "hand"},
                     {BK_CURSOR_CROSSHAIR, "crosshair"},
                     {BK_CURSOR_WAIT, "wait"},
                     {BK_CURSOR_RESIZE_EW, "resize_ew"},
                     {BK_CURSOR_RESIZE_NS, "resize_ns"},
                     {BK_CURSOR_RESIZE_NWSE, "resize_nwse"},
                     {BK_CURSOR_RESIZE_NESW, "resize_nesw"},
                     {BK_CURSOR_MOVE, "move"},
                     {BK_CURSOR_NOT_ALLOWED, "not_allowed"},
                     {BK_CURSOR_GRAB, "grab"},
                     {BK_CURSOR_GRABBING, "grabbing"}};
static const char *const STATUS_NAMES[STATUS] = {"Mode",     "Window",  "Surface", "Scale",  "Follow", "Vsync",
                                                 "Monitors", "Monitor", "Screen",  "Second", "Cursor"};

static const char *mode_name(uint32_t mode) {
  static const char *const names[] = {"windowed", "borderless", "maximized", "exclusive"};
  return mode < COUNT(names) ? names[mode] : "unknown";
}

static const char *vsync_name(uint32_t vsync) {
  static const char *const names[] = {"FIFO", "MAILBOX", "IMMEDIATE"};
  return vsync < COUNT(names) ? names[vsync] : "unknown";
}

static const char *cursor_name(uint32_t shape) {
  for (int i = 0; i < CURSORS; i++)
    if (SHAPES[i].shape == shape) return SHAPES[i].name;
  return "auto";
}

/* What the App reads from a window for the panel. */
typedef struct {
  uint32_t mode;
  int changing;             /* a mode change is still under way */
  int window_w, window_h;   /* logical pixels */
  int surface_w, surface_h; /* surface pixels */
  double scale;
  int follow, vsync;        /* vsync: -1 for a software window */
  uint32_t offered[8];
  size_t offered_count;
  struct {
    char name[128];
    BkMonitorInfo info;
  } monitors[MAX_MONITORS];
  int monitor_count, monitor; /* monitor: the window's own, or -1 */
  BkVideoMode modes[MAX_MODES];
  size_t mode_count;
} Info;

/* What the panel asks of the window. */
typedef struct {
  enum { ASK_MODE, ASK_EXCLUSIVE, ASK_FOLLOW, ASK_VSYNC, ASK_SECOND } kind;
  uint32_t value;
  BkVideoMode video;
} Request;

/* A drop, hover or cancel, as the drop area lists it. */
typedef struct {
  const char *kind;
  uint32_t window;
  int index;
  char path[1024];
} Drop;

/* The scripted run, one step every `frames` frames. */
typedef struct {
  struct {
    enum { TO_MODE, TO_EXCLUSIVE, TO_FOLLOW, TO_VSYNC, TO_SECOND, TO_CURSOR } kind;
    uint32_t value;
    char name[40];
  } steps[STEPS];
  int count, at, waiting; /* waiting: for the step before `at` */
  long frames, next;
  double since;
} Tour;

/* Everything but the window: the panel, the actions and what the demo asks of the window. A script drives it with made-up
 * events, set_info and panel_step, and reads the requests it queues. */
typedef struct {
  BkActions *ctl;
  uint32_t actions[ACTIONS];
  BkUi *ui;
  BkFont *font;
  uint32_t status[STATUS], drop_lines[DROPS], said, list, picked_label, cells[CURSORS];
  Lines lines;
  Request requests[REQUESTS];
  int request_count, running;
  long frames;
  double clock, last_resize; /* seconds of real time stepped so far; the clock at the window's latest resize */
  Info info;
  int picked;                /* index into info.modes, or -1 */
  uint32_t forced;           /* a forced cursor shape, or AUTO for the UI's */
  Drop drops[DROPS];         /* newest last */
  int drop_count;
  int second_wanted;
  uint32_t second_id;
  char second_events[EVENTS][ROW];
  int second_event_count;
  Tour *tour;
} Panel;

static const char *rate_text(uint32_t millihertz, char buf[32]) {
  if (!millihertz) return "rate unknown";
  put(buf, 32, "%.2f Hz", millihertz / 1000.0);
  return buf;
}

static const char *mode_text(const BkVideoMode *m, char buf[96]) {
  char rate[32];
  put(buf, 96, "%u x %u  %s  %u-bit", m->width, m->height, rate_text(m->refresh_millihertz, rate), m->bit_depth);
  return buf;
}

/* The end of a long path (the file name matters most), for a label. */
static const char *short_path(const char *path, char buf[256]) {
  size_t chars = 0;
  for (const char *p = path; *p; p++) chars += ((unsigned char)*p & 0xc0) != 0x80;
  if (chars <= 44) return path;
  const char *p = path;
  for (size_t skip = chars - 41; skip; skip--)
    do p++;
    while (((unsigned char)*p & 0xc0) == 0x80);
  put(buf, 256, "...%s", p);
  return buf;
}

static const char *drop_text(const Drop *d, char buf[400]) {
  char path[256];
  if (strcmp(d->kind, "cancel") == 0) put(buf, 400, "window %u: cancel", d->window);
  else put(buf, 400, "window %u: %s #%d  %s", d->window, d->kind, d->index, short_path(d->path, path));
  return buf;
}

/* ---- the video-mode list's rows: the current monitor's modes */

static size_t modes_count(void *user, int32_t has_parent, uint64_t parent) {
  (void)parent;
  return has_parent ? 0 : ((const Panel *)user)->info.mode_count;
}

static void modes_row(void *user, int32_t has_parent, uint64_t parent, size_t index, BkUiRow *row) {
  char text[96];
  (void)has_parent, (void)parent;
  mode_text(&((const Panel *)user)->info.modes[index], text);
  bk_ui_row_add_cell(row, S(text));
}

/* ---- the panel */

/* Says a line, and shows it under the keys. */
#define SAY(p, ...)                                                 \
  do {                                                              \
    char shown_[SAID_LINE];                                         \
    say(&(p)->lines, __VA_ARGS__);                                  \
    strcpy(shown_, (p)->lines.last[(p)->lines.count - 1]);          \
    bk_ui_set_text((p)->ui, (p)->said, S(cut(shown_, 70)));         \
  } while (0)

static int pressed(const Panel *p, int action) {
  return bk_actions_pressed(p->ctl, p->actions[action]) == 1;
}

static uint32_t panel_cursor(const Panel *p) {
  uint32_t shape = BK_CURSOR_ARROW;
  if (p->forced != AUTO) return p->forced;
  bk_ui_cursor(p->ui, &shape);
  return shape;
}

/* One look for a box in every state but disabled. */
static void set_box(BkUi *u, uint32_t id, uint32_t background, uint32_t border, uint32_t text_colour) {
  BkUiStyle look;
  bk_ui_style(u, id, &look);
  look.normal = look.hovered = look.pressed = (BkUiStateColors){background, border, text_colour};
  look.border_width = 1;
  bk_ui_set_style(u, id, &look);
}

/* The cell of the forced cursor is lit. */
static void show_cells(Panel *p) {
  for (int i = 0; i < CURSORS; i++)
    if (SHAPES[i].shape == p->forced)
      set_box(p->ui, p->cells[i], rgba(60, 70, 100, 255), rgba(150, 170, 220, 255), rgba(255, 255, 255, 255));
    else set_box(p->ui, p->cells[i], rgba(40, 46, 66, 255), rgba(86, 96, 130, 255), rgba(225, 230, 245, 255));
}

/* The status rows' texts, in the order of STATUS_NAMES. */
static void status_lines(const Panel *p, char out[STATUS][256]) {
  const Info *i = &p->info;
  uint32_t ui_cursor = BK_CURSOR_ARROW;
  size_t n = 0;
  put(out[0], 256, "%s", mode_name(i->mode));
  put(out[1], 256, "%d x %d (logical)", i->window_w, i->window_h);
  put(out[2], 256, "%d x %d px", i->surface_w, i->surface_h);
  put(out[3], 256, "%g", i->scale);
  put(out[4], 256, "%s", i->follow ? "on" : "off (scaled to the window)");
  if (i->vsync < 0) {
    put(out[5], 256, "set by the system (software window)");
  } else {
    n = put(out[5], 256, "%s (offers ", vsync_name((uint32_t)i->vsync));
    for (size_t k = 0; k < i->offered_count; k++)
      n += put(out[5] + n, 256 - n, "%s%s", k ? ", " : "", vsync_name(i->offered[k]));
    put(out[5] + n, 256 - n, ")");
  }
  put(out[6], 256, "%d", i->monitor_count);
  put(out[7], 256, "unknown");
  out[8][0] = 0;
  if (i->monitor >= 0 && i->monitor < i->monitor_count) {
    const char *name = i->monitors[i->monitor].name;
    const BkMonitorInfo *m = &i->monitors[i->monitor].info;
    put(out[7], 256, "%d: %s", i->monitor, name[0] ? name : "unnamed");
    put(out[8], 256, "%u x %u at %d, %d, %.0f Hz, scale %g", m->width, m->height, m->x, m->y,
        m->refresh_millihertz / 1000.0, m->scale);
  }
  if (p->second_id) put(out[9], 256, "open, id %u", p->second_id);
  else put(out[9], 256, "%s", p->second_wanted ? "opening" : "closed");
  bk_ui_cursor(p->ui, &ui_cursor);
  if (p->forced == AUTO) put(out[10], 256, "auto (the UI's: %s)", cursor_name(ui_cursor));
  else put(out[10], 256, "forced: %s", cursor_name(p->forced));
}

static const char *picked_text(const Panel *p, char buf[128]) {
  char rate[32];
  if (p->picked < 0) return "picked: none (no video modes)";
  const BkVideoMode *m = &p->info.modes[p->picked];
  put(buf, 128, "picked: %u x %u at %s", m->width, m->height, rate_text(m->refresh_millihertz, rate));
  return buf;
}

static void show_status(Panel *p) {
  char lines[STATUS][256], text[400];
  status_lines(p, lines);
  for (int i = 0; i < STATUS; i++) bk_ui_set_text(p->ui, p->status[i], S(cut(lines[i], 40)));
  for (int i = 0; i < DROPS; i++) {
    text[0] = 0;
    if (i < p->drop_count) drop_text(&p->drops[p->drop_count - 1 - i], text);
    bk_ui_set_text(p->ui, p->drop_lines[i], S(text));
  }
  const char *picked = picked_text(p, text);
  bk_ui_set_text(p->ui, p->picked_label, S(picked));
}

/* The window's state now. A new mode list keeps the pick if the same mode is in it. */
static void set_info(Panel *p, const Info *info) {
  BkVideoMode old = p->picked >= 0 ? p->info.modes[p->picked] : (BkVideoMode){0, 0, 0, 0};
  int had = p->picked >= 0;
  int changed = info->mode_count != p->info.mode_count ||
                memcmp(info->modes, p->info.modes, info->mode_count * sizeof *info->modes) != 0;
  p->info = *info;
  if (changed) {
    const BkMonitorInfo *own = info->monitor >= 0 ? &info->monitors[info->monitor].info : NULL;
    p->picked = -1;
    for (int i = 0; had && p->picked < 0 && i < (int)info->mode_count; i++)
      if (memcmp(&info->modes[i], &old, sizeof old) == 0) p->picked = i;
    /* else the monitor's own size at its highest refresh rate (the list is sorted largest first, then highest refresh) */
    for (int i = 0; own && p->picked < 0 && i < (int)info->mode_count; i++)
      if (info->modes[i].width == own->width && info->modes[i].height == own->height) p->picked = i;
    if (p->picked < 0 && info->mode_count) p->picked = 0;
    bk_ui_view_invalidate(p->ui, p->list);
    if (p->picked >= 0) bk_ui_set_selection(p->ui, p->list, &(uint64_t){(uint64_t)p->picked}, 1);
  }
  show_status(p);
}

/* Fits the UI to a following surface of w x h pixels on a window with scale factor `scale`. */
static void fit_window(Panel *p, uint32_t w, uint32_t h, double scale) {
  bk_ui_set_viewport(p->ui, w, h);
  bk_ui_set_scale(p->ui, (float)scale);
}

static uint32_t add_text(Panel *p, uint32_t parent, const char *s, float px, uint32_t c) {
  uint32_t id = 0;
  check(bk_ui_add_label(p->ui, parent, S(s), &id), "a label");
  if (px > 0 || c) {
    BkUiStyle look;
    bk_ui_style(p->ui, id, &look);
    if (px > 0) look.text_px = px;
    if (c) look.normal.text = c;
    bk_ui_set_style(p->ui, id, &look);
  }
  return id;
}

static uint32_t add_box(BkUi *u, uint32_t parent, int row, BkUiSize w, BkUiSize h, float gap) {
  uint32_t id = 0;
  check(row ? bk_ui_add_row(u, parent, &id) : bk_ui_add_column(u, parent, &id), "a box");
  bk_ui_set_size(u, id, w, h);
  bk_ui_set_gap(u, id, gap);
  return id;
}

static void panel_open(Panel *p) {
  const BkUiSize fit = {BK_UI_SIZE_FIT, 0}, fill_it = {BK_UI_SIZE_FILL, 1};
  const BkUiSize two[] = {fit, fill_it}, three[] = {fill_it, fill_it, fill_it};
  const BkUiEdges by12 = {12, 12, 12, 12}, by10 = {10, 10, 10, 10}, by6 = {6, 6, 6, 6}, by4 = {4, 3, 4, 3};
  *p = (Panel){.running = 1, .picked = -1, .forced = AUTO, .lines = {.keep = 4}};
  p->info = (Info){.window_w = W, .window_h = H, .surface_w = W, .surface_h = H, .scale = 1, .follow = 1, .vsync = -1,
                   .monitor = -1};
  check(bk_font_builtin(&p->font), "the built-in font");
  check(bk_actions_new(&p->ctl), "the actions");
  check(bk_actions_load(p->ctl, S(DEFAULTS)), "the bindings");
  for (int i = 0; i < ACTIONS; i++) check(bk_actions_id(p->ctl, S(ACTION_NAMES[i]), &p->actions[i]), ACTION_NAMES[i]);
  check(bk_ui_new(W, H, &p->ui), "the panel");
  BkUi *u = p->ui;
  uint32_t row = add_box(u, BK_UI_ROOT, 1, fill_it, fill_it, 12), grid = 0;
  bk_ui_set_padding(u, row, &by12);

  /* Left: the window's state, the drop area and the keys. */
  uint32_t left = add_box(u, row, 0, fill_it, fill_it, 6);
  add_text(p, left, "Window", 24, TITLE);
  bk_ui_add_grid(u, left, two, 2, &grid);
  bk_ui_set_gap(u, grid, 4);
  for (int i = 0; i < STATUS; i++) {
    add_text(p, grid, STATUS_NAMES[i], 0, 0);
    p->status[i] = add_text(p, grid, "", 0, 0);
  }
  add_text(p, left, "Drops (drag files onto either window)", 0, TITLE);
  uint32_t drop_box = add_box(u, left, 0, fill_it, fit, 2);
  bk_ui_set_padding(u, drop_box, &by6);
  for (int i = 0; i < DROPS; i++) p->drop_lines[i] = add_text(p, drop_box, "", 13, 0);
  add_box(u, left, 0, fit, fill_it, 0); /* takes the space over */
  add_text(p, left, "F11 borderless   Shift+F11 exclusive   M maximized   W windowed", 13, 0);
  add_text(p, left, "F follow   V vsync   N second window   C cursor   Esc back / quit", 13, 0);
  p->said = add_text(p, left, "", 0, 0);

  /* Right: the video modes and the cursor grid. */
  uint32_t side = add_box(u, row, 0, (BkUiSize){BK_UI_SIZE_FIXED, 300}, fill_it, 6);
  bk_ui_set_padding(u, side, &by10);
  add_text(p, side, "Video modes", 0, TITLE);
  check(bk_ui_add_list(u, side, &p->list), "the list of video modes");
  bk_ui_set_size(u, p->list, fill_it, fill_it);
  BkUiRowSource source = {.user = p, .count = modes_count, .row = modes_row};
  check(bk_ui_set_view_source(u, p->list, &source), "the list's rows");
  p->picked_label = add_text(p, side, "", 0, 0);
  add_text(p, side, "Cursors (hover a cell)", 0, TITLE);
  bk_ui_add_grid(u, side, three, 3, &grid);
  bk_ui_set_gap(u, grid, 4);
  for (int i = 0; i < CURSORS; i++) {
    bk_ui_add_column(u, grid, &p->cells[i]);
    bk_ui_set_size(u, p->cells[i], fill_it, fit);
    bk_ui_set_padding(u, p->cells[i], &by4);
    bk_ui_set_widget_cursor(u, p->cells[i], SHAPES[i].shape); /* hovering the cell (or its label) shows this shape */
    add_text(p, p->cells[i], SHAPES[i].name, 13, 0);
  }
  set_box(u, side, rgba(30, 34, 50, 255), rgba(70, 80, 110, 255), rgba(220, 225, 240, 255));
  set_box(u, drop_box, rgba(30, 34, 50, 255), rgba(70, 80, 110, 255), rgba(220, 225, 240, 255));
  show_cells(p);
  show_status(p);
}

static void panel_close(Panel *p) {
  bk_ui_free(p->ui);
  bk_actions_free(p->ctl);
  bk_font_free(p->font);
}

/* ---- input */

static int is_drop(uint32_t kind) {
  return kind == BK_EV_DROPHOVER || kind == BK_EV_DROPFILE || kind == BK_EV_DROPCANCEL;
}

static void note_drop(Panel *p, const BkInputEvent *e, const Win *win) {
  char text[400];
  if (p->drop_count == DROPS) memmove(p->drops, p->drops + 1, sizeof p->drops - sizeof p->drops[0]), p->drop_count--;
  Drop *d = &p->drops[p->drop_count++];
  *d = (Drop){e->kind == BK_EV_DROPHOVER ? "hover" : e->kind == BK_EV_DROPFILE ? "drop" : "cancel", e->window, e->a, ""};
  if (e->kind == BK_EV_DROPCANCEL) {
    SAY(p, "%s", drop_text(d, text));
  } else {
    drop_path(e, win, d->path, sizeof d->path);
    SAY(p, "window %u: %s #%d %s", d->window, d->kind, d->index, d->path);
  }
}

/* A main-window event: to the UI first, then (if the UI did not consume it) to the actions. Gives 0 to stop. */
static int panel_handle(Panel *p, const BkInputEvent *e, const Win *win) {
  if (e->kind == BK_EV_QUIT) {
    SAY(p, "close requested (the window's close button)");
    return p->running = 0;
  }
  if (is_drop(e->kind)) {
    note_drop(p, e, win);
    return p->running;
  }
  if (e->kind == BK_EV_RESIZED) {
    uint32_t w = (uint32_t)e->a, h = (uint32_t)e->b;
    p->last_resize = p->clock;
    /* A following surface's new size; a fixed one keeps its size (the event then gives the window's). */
    if (!p->info.follow) bk_ui_viewport(p->ui, &w, &h);
    fit_window(p, w, h, e->fx);
  }
  int used = bk_ui_handle_event(p->ui, e) == 1;
  if (!used || e->kind == BK_EV_KEYUP || e->kind == BK_EV_MOUSEUP) /* releases always reach the actions */
    bk_actions_handle_event(p->ctl, e);
  return p->running;
}

static void ask(Panel *p, Request r) {
  if (p->request_count < REQUESTS) p->requests[p->request_count++] = r;
}

static void set_second(Panel *p, int on) {
  if (on == p->second_wanted) return;
  p->second_wanted = on;
  ask(p, (Request){ASK_SECOND, (uint32_t)on, {0, 0, 0, 0}});
}

/* A line for an event of the second window. */
static void event_text(const BkInputEvent *e, const Win *win, char out[ROW]) {
  char text[1024];
  const char *name;
  switch (e->kind) {
    case BK_EV_KEYDOWN: put(out, ROW, "key down %s", key_name(e->a, text, sizeof text)); break;
    case BK_EV_KEYUP: put(out, ROW, "key up %s", key_name(e->a, text, sizeof text)); break;
    case BK_EV_MOUSEMOTION: put(out, ROW, "motion at %d, %d", e->a, e->b); break;
    case BK_EV_MOUSEDOWN: put(out, ROW, "button down at %d, %d", e->b, e->c); break;
    case BK_EV_MOUSEUP: put(out, ROW, "button up at %d, %d", e->b, e->c); break;
    case BK_EV_MOUSEWHEEL: put(out, ROW, "wheel at %d, %d", e->a, e->b); break;
    case BK_EV_MOUSEENTER: put(out, ROW, "mouse enter at %d, %d", e->a, e->b); break;
    case BK_EV_MOUSELEAVE: put(out, ROW, "mouse leave at %d, %d", e->a, e->b); break;
    case BK_EV_RESIZED: put(out, ROW, "resized %d x %d px, scale %g", e->a, e->b, (double)e->fx); break;
    case BK_EV_TEXTINPUT: put(out, ROW, "text %s", quoted(text, sizeof text, (const char *)e->text)); break;
    case BK_EV_DROPFILE:
    case BK_EV_DROPHOVER:
      drop_path(e, win, text, sizeof text);
      name = strrchr(text, '/');
      put(out, ROW, "%s #%d %s", e->kind == BK_EV_DROPFILE ? "drop" : "hover", e->a, name ? name + 1 : text);
      break;
    case BK_EV_DROPCANCEL: put(out, ROW, "drop cancel"); break;
    case BK_EV_FOCUSGAINED: put(out, ROW, "focus gained"); break;
    case BK_EV_FOCUSLOST: put(out, ROW, "focus lost"); break;
    case BK_EV_QUIT: put(out, ROW, "close"); break;
    default: put(out, ROW, "event %u", e->kind);
  }
}

/* A second-window event: logged, drops listed. Gives 0 when it asks to close. */
static int handle_second(Panel *p, const BkInputEvent *e, const Win *win) {
  if (is_drop(e->kind)) note_drop(p, e, win);
  int n = p->second_event_count;
  if (e->kind == BK_EV_MOUSEMOTION && n && strncmp(p->second_events[n - 1], "motion", 6) == 0) n--; /* one line a run */
  if (n == EVENTS) memmove(p->second_events, p->second_events + 1, sizeof p->second_events - ROW), n--;
  event_text(e, win, p->second_events[n]);
  p->second_event_count = n + 1;
  int closes = e->kind == BK_EV_QUIT || (e->kind == BK_EV_KEYDOWN && e->a == BK_K_ESCAPE);
  if (closes) set_second(p, 0);
  return !closes;
}

/* ---- the requests */

static void set_mode(Panel *p, uint32_t mode) {
  ask(p, (Request){ASK_MODE, mode, {0, 0, 0, 0}});
  SAY(p, "mode: %s", mode_name(mode));
}

static void toggle_mode(Panel *p, uint32_t mode) {
  set_mode(p, p->info.mode == mode ? BK_WINDOW_WINDOWED : mode);
}

static void exclusive(Panel *p) {
  char text[96];
  if (p->info.mode == BK_WINDOW_EXCLUSIVE) {
    set_mode(p, BK_WINDOW_WINDOWED);
  } else if (p->picked < 0) {
    SAY(p, "exclusive fullscreen: this monitor lists no video modes");
  } else {
    ask(p, (Request){ASK_EXCLUSIVE, 0, p->info.modes[p->picked]});
    SAY(p, "mode: exclusive at %s", mode_text(&p->info.modes[p->picked], text));
  }
}

static void go_back(Panel *p) {
  if (p->info.mode != BK_WINDOW_WINDOWED) {
    set_mode(p, BK_WINDOW_WINDOWED);
  } else {
    p->running = 0;
    SAY(p, "Esc pressed");
  }
}

static void set_follow(Panel *p, int on) {
  ask(p, (Request){ASK_FOLLOW, (uint32_t)on, {0, 0, 0, 0}});
  SAY(p, "follow: %s", on ? "on" : "off");
}

static void next_vsync(Panel *p) {
  const Info *i = &p->info;
  size_t next = 0;
  if (i->vsync < 0 || !i->offered_count) {
    SAY(p, "vsync: a software window has no vsync control");
    return;
  }
  for (size_t k = 0; k < i->offered_count; k++)
    if (i->offered[k] == (uint32_t)i->vsync) next = (k + 1) % i->offered_count;
  ask(p, (Request){ASK_VSYNC, i->offered[next], {0, 0, 0, 0}});
  SAY(p, "vsync: %s", vsync_name(i->offered[next]));
}

/* Forces the next shape; after the last one the UI has the cursor back. */
static void next_cursor(Panel *p) {
  int next = 0;
  for (int i = 0; i < CURSORS; i++)
    if (SHAPES[i].shape == p->forced) next = i + 1;
  p->forced = next < CURSORS ? SHAPES[next].shape : AUTO;
  show_cells(p);
  SAY(p, "cursor: %s", cursor_name(p->forced));
}

static void pick(Panel *p, uint64_t index) {
  char text[96];
  if (index >= p->info.mode_count) return;
  p->picked = (int)index;
  SAY(p, "picked %s", mode_text(&p->info.modes[index], text));
}

/* ---- the tour */

static void tour_add(Tour *t, int kind, uint32_t value, const char *name, int number) {
  t->steps[t->count].kind = kind;
  t->steps[t->count].value = value;
  if (number) put(t->steps[t->count].name, sizeof t->steps[0].name, "%s %d", name, number);
  else put(t->steps[t->count].name, sizeof t->steps[0].name, "%s", name);
  t->count++;
}

static Tour new_tour(long frames, int with_exclusive) {
  Tour t = {.frames = frames < 1 ? 1 : frames, .next = frames < 1 ? 1 : frames};
  tour_add(&t, TO_MODE, BK_WINDOW_BORDERLESS, "borderless", 0);
  tour_add(&t, TO_MODE, BK_WINDOW_MAXIMIZED, "maximized", 0);
  if (with_exclusive) tour_add(&t, TO_EXCLUSIVE, 0, "exclusive", 0);
  tour_add(&t, TO_MODE, BK_WINDOW_WINDOWED, "windowed", 0);
  tour_add(&t, TO_FOLLOW, 0, "follow off", 0);
  tour_add(&t, TO_FOLLOW, 1, "follow on", 0);
  for (int i = 1; i <= 3; i++) tour_add(&t, TO_VSYNC, 0, "vsync", i);
  tour_add(&t, TO_SECOND, 1, "second window", 0);
  for (int i = 1; i <= CURSORS + 1; i++) tour_add(&t, TO_CURSOR, 0, "cursor", i);
  tour_add(&t, TO_SECOND, 0, "second window closed", 0);
  tour_add(&t, TO_MODE, BK_WINDOW_WINDOWED, "windowed", 0);
  return t;
}

static void tour_step(Panel *p) {
  Tour *t = p->tour;
  const Info *i = &p->info;
  if (t->waiting) {
    uint32_t value = t->steps[t->at - 1].value;
    const char *name = t->steps[t->at - 1].name;
    int kind = t->steps[t->at - 1].kind;
    double waited = p->clock - t->since, settled = p->last_resize > t->since ? p->last_resize : t->since;
    int reached = kind == TO_MODE        ? i->mode == value
                  : kind == TO_EXCLUSIVE ? i->mode == BK_WINDOW_EXCLUSIVE
                                         : i->follow == (int)value;
    if (reached && !i->changing && p->clock - settled >= TOUR_SETTLE)
      printf("tour: %s reached after %.1f s\n", name, waited);
    else if (waited >= TOUR_WAIT)
      printf("tour: %s not reported after %g s (mode: %s); going on\n", name, TOUR_WAIT, mode_name(i->mode));
    else return;
    t->waiting = 0;
    t->next = p->frames + t->frames;
    return;
  }
  if (p->frames < t->next) return;
  if (t->at == t->count) {
    SAY(p, "tour done");
    p->running = 0;
    return;
  }
  int kind = t->steps[t->at].kind, asked = p->request_count;
  uint32_t value = t->steps[t->at].value;
  printf("tour: %s\n", t->steps[t->at++].name);
  if (kind == TO_MODE) set_mode(p, value);
  if (kind == TO_EXCLUSIVE && i->mode != BK_WINDOW_EXCLUSIVE) exclusive(p);
  if (kind == TO_FOLLOW) set_follow(p, (int)value);
  if (kind == TO_VSYNC) next_vsync(p);
  if (kind == TO_SECOND) set_second(p, (int)value);
  if (kind == TO_CURSOR) next_cursor(p);
  if ((kind == TO_MODE || kind == TO_EXCLUSIVE || kind == TO_FOLLOW) && p->request_count > asked)
    t->waiting = 1, t->since = p->clock;
  else t->next = p->frames + t->frames;
}

/* ---- the frame */

/* Reads this frame's input and does what it asks. */
static void panel_step(Panel *p, double dt, BkGamepads *pads) {
  BkGamepadEvent pad;
  BkUiEvent e;
  if (pads) {
    bk_gamepads_update(pads);
    while (bk_gamepads_poll_event(pads, &pad) == 1) bk_actions_handle_pad(p->ctl, &pad);
  }
  bk_actions_update(p->ctl);
  if (pressed(p, EXCLUSIVE)) exclusive(p);
  if (pressed(p, BORDERLESS)) toggle_mode(p, BK_WINDOW_BORDERLESS);
  if (pressed(p, MAXIMIZE)) toggle_mode(p, BK_WINDOW_MAXIMIZED);
  if (pressed(p, WINDOWED)) set_mode(p, BK_WINDOW_WINDOWED);
  if (pressed(p, BACK)) go_back(p);
  if (pressed(p, FOLLOW)) set_follow(p, !p->info.follow);
  if (pressed(p, VSYNC)) next_vsync(p);
  if (pressed(p, SECOND)) {
    set_second(p, !p->second_wanted);
    SAY(p, "second window: %s", p->second_wanted ? "open" : "closed");
  }
  if (pressed(p, CURSOR)) next_cursor(p);
  while (bk_ui_poll(p->ui, &e) == 1) {
    uint64_t key = 0;
    size_t n = 0;
    if (e.kind == BK_UI_EVENT_BACK) go_back(p); /* Esc while the list has the focus: the UI took it */
    if (e.widget != p->list) continue;
    if (e.kind == BK_UI_EVENT_CHANGED && bk_ui_selection(p->ui, p->list, &key, 1, &n) == BK_OK && n) pick(p, key);
    if (e.kind == BK_UI_EVENT_SUBMITTED && bk_ui_view_cursor(p->ui, p->list, &key) == 1) pick(p, key);
  }
  p->frames++;
  p->clock += dt;
  if (p->tour) tour_step(p);
  show_status(p);
}

/* Draws a frame on a software surface or a GPU canvas. */
static void panel_draw(Panel *p, const Target *t) {
  int w, h;
  uint32_t vw = 0, vh = 0;
  target_size(t, &w, &h);
  bk_ui_viewport(p->ui, &vw, &vh);
  if ((int)vw != w || (int)vh != h) /* a fixed surface keeps its size whatever the window does */
    bk_ui_set_viewport(p->ui, (uint32_t)w, (uint32_t)h);
  fill_rect(t, 0, 0, w, h, rgba(22, 25, 36, 255));
  draw_ui(p->ui, t);
}

/* Draws the second window: its id, its size and its last events. */
static void draw_second(const Panel *p, const Target *t, double scale) {
  int w, h;
  char s[ROW];
  double k = scale > 1 ? scale : 1;
  const uint32_t pale = rgba(220, 230, 240, 255);
  target_size(t, &w, &h);
  int x = (int)(14 * k), y = (int)(12 * k), px = (int)(16 * k), border = (int)(2 * k);
  fill_rect(t, 0, 0, w, h, rgba(18, 30, 40, 255));
  outline_rect(t, 0, 0, w, h, border > 1 ? border : 1, rgba(80, 140, 170, 255));
  put(s, sizeof s, "second window, id %u", p->second_id);
  text(t, p->font, s, x, y, (int)(22 * k), TITLE);
  y += (int)(32 * k);
  put(s, sizeof s, "window %d x %d (logical)", half_up(w / scale), half_up(h / scale));
  text(t, p->font, s, x, y, px, pale);
  y += (int)(22 * k);
  put(s, sizeof s, "surface %d x %d px, scale %g", w, h, scale);
  text(t, p->font, s, x, y, px, pale);
  y += (int)(26 * k);
  text(t, p->font, "events (Esc or the close button closes it):", x, y, px, rgba(160, 200, 220, 255));
  for (int i = 0; i < p->second_event_count; i++) {
    y += (int)(20 * k);
    put(s, sizeof s, "%s", p->second_events[i]);
    text(t, p->font, cut(s, 48), x, y, (int)(14 * k), pale);
  }
}

/* ---- without a window: the panel with a made-up window that does what it asks at once, which window_demo.txt plays */

typedef struct {
  Panel panel;
  Info info;
  uint32_t next_id;
  const Golden *golden;
} Scripted;

/* Does what the panel asked of the window, and logs it. */
static void obey(Scripted *s) {
  Panel *p = &s->panel;
  char text[96];
  for (int i = 0; i < p->request_count; i++) {
    const Request *r = &p->requests[i];
    switch (r->kind) {
      case ASK_MODE:
        s->info.mode = r->value;
        golden_log(s->golden, "asked: mode %s", mode_name(r->value));
        break;
      case ASK_EXCLUSIVE:
        s->info.mode = BK_WINDOW_EXCLUSIVE;
        golden_log(s->golden, "asked: exclusive %s", mode_text(&r->video, text));
        break;
      case ASK_FOLLOW:
        s->info.follow = (int)r->value;
        golden_log(s->golden, "asked: follow %s", r->value ? "on" : "off");
        break;
      case ASK_VSYNC:
        s->info.vsync = (int)r->value;
        golden_log(s->golden, "asked: vsync %s", vsync_name(r->value));
        break;
      case ASK_SECOND:
        p->second_id = r->value ? s->next_id++ : 0;
        golden_log(s->golden, "asked: second %s", r->value ? "open" : "closed");
    }
  }
  p->request_count = 0;
  set_info(p, &s->info);
}

static int scripted_handle(void *user, const BkInputEvent *e) {
  Scripted *s = user;
  if (e->kind == BK_EV_RESIZED) {
    s->info.window_w = e->c, s->info.window_h = e->d, s->info.scale = e->fx;
    if (s->info.follow) s->info.surface_w = e->a, s->info.surface_h = e->b;
  }
  return panel_handle(&s->panel, e, NULL);
}

static void scripted_step(void *user, double dt) {
  panel_step(&((Scripted *)user)->panel, dt, NULL);
  obey(user);
}

static void scripted_draw(void *user, const Target *t, BkGpuContext *context) {
  (void)context;
  panel_draw(&((Scripted *)user)->panel, t);
}

static int scripted_running(const void *user) {
  return ((const Scripted *)user)->panel.running;
}

static void scripted_state(void *user, char *line, size_t cap) {
  const Panel *p = &((const Scripted *)user)->panel;
  char rows[STATUS][256], picked[128];
  size_t n = 0;
  status_lines(p, rows);
  for (int i = 0; i < STATUS; i++) n += put(line + n, cap - n, "%s: %s; ", STATUS_NAMES[i], rows[i]);
  put(line + n, cap - n, "picked %s; running: %s", picked_text(p, picked), p->running ? "yes" : "no");
}

/* The script's own words: `drop KIND WINDOW INDEX PATH` (KIND: hover, drop or cancel), `vsync MODE...` (a GPU window's:
 * the first is on, all are offered), `modes none`, `second EVENT ...` (key NAME, motion X Y, resize W H SCALE, text TEXT
 * or close) and `second-shot NAME W H SCALE`. */
static int scripted_word(void *user, const char *word, const char *rest) {
  Scripted *s = user;
  Panel *p = &s->panel;
  int a = 0, b = 0, used = 0;
  float scale = 1;
  if (strcmp(word, "drop") == 0) {
    char kind[16] = "";
    if (sscanf(rest, "%15s %d %d%n", kind, &a, &b, &used) != 3) return 0;
    BkInputEvent e = new_event(*kind == 'h' ? BK_EV_DROPHOVER : *kind == 'd' ? BK_EV_DROPFILE : BK_EV_DROPCANCEL, b, 0, 0, 0);
    if (rest[used]) e = with_text(e, rest + used + 1);
    e.window = (uint32_t)a;
    if (a == 1) panel_handle(p, &e, NULL);
    else handle_second(p, &e, NULL);
  } else if (strcmp(word, "vsync") == 0) {
    s->info.offered_count = 0;
    for (const char *at = rest; at; at = strchr(at, ' ') ? strchr(at, ' ') + 1 : NULL)
      for (uint32_t v = 0; v < 3; v++)
        if (strncmp(at, vsync_name(v), strlen(vsync_name(v))) == 0) s->info.offered[s->info.offered_count++] = v;
    s->info.vsync = (int)s->info.offered[0];
  } else if (strcmp(word, "modes") == 0) {
    s->info.mode_count = 0;
  } else if (strcmp(word, "second") == 0) {
    BkInputEvent e = new_event(BK_EV_QUIT, 0, 0, 0, 0);
    if (strncmp(rest, "key ", 4) == 0) e = new_event(BK_EV_KEYDOWN, key_code(rest + 4), 0, 0, 0);
    else if (strncmp(rest, "text ", 5) == 0) e = with_text(new_event(BK_EV_TEXTINPUT, 0, 0, 0, 0), rest + 5);
    else if (sscanf(rest, "motion %d %d", &a, &b) == 2) e = new_event(BK_EV_MOUSEMOTION, a, b, 0, 0);
    else if (sscanf(rest, "resize %d %d %f", &a, &b, &scale) == 3)
      e = new_event(BK_EV_RESIZED, a, b, 0, 0), e.fx = scale;
    e.window = 2;
    int open = handle_second(p, &e, NULL);
    golden_log(s->golden, "second: %s, stays open: %s", p->second_events[p->second_event_count - 1], open ? "yes" : "no");
  } else if (strcmp(word, "second-shot") == 0) {
    char name[64] = "";
    if (sscanf(rest, "%63s %d %d %f", name, &a, &b, &scale) != 4) return 0;
    Target t = new_offscreen(NULL, (uint32_t)a, (uint32_t)b);
    draw_second(p, &t, scale);
    golden_shot_target(s->golden, name, &t);
    free_target(&t);
  } else {
    return 0;
  }
  obey(s);
  return 1;
}

static void play(const Golden *golden) {
  static Scripted s;
  char path[1024];
  static const BkVideoMode modes[] = {{2560, 1440, 32, 60000}, {1920, 1080, 32, 120000}, {1920, 1080, 32, 59940},
                                      {1280, 720, 24, 0}};
  panel_open(&s.panel);
  s.golden = s.panel.lines.golden = golden;
  s.next_id = 2;
  s.info = s.panel.info;
  strcpy(s.info.monitors[0].name, "made-up screen");
  s.info.monitors[0].info = (BkMonitorInfo){0, 0, 1920, 1080, 120000, 1};
  s.info.monitor_count = 1, s.info.monitor = 0;
  memcpy(s.info.modes, modes, sizeof modes);
  s.info.mode_count = COUNT(modes);
  set_info(&s.panel, &s.info);
  Game game = {.user = &s,
               .handle = scripted_handle,
               .step = scripted_step,
               .draw = scripted_draw,
               .running = scripted_running,
               .state = scripted_state,
               .word = scripted_word};
  play_script(golden, beside(__FILE__, "window_demo.txt", path, sizeof path), &game, W, H);
  panel_close(&s.panel);
}

/* ---- in a window */

typedef struct {
  Panel panel;
  Info info; /* its monitor and mode lists are read again only when stale */
  int stale, poll;
  Stats stats;
  BkGamepads *pads;
  Win second; /* no window: closed */
  long frames;
} App;

/* Hands the panel the window's state. The monitor and mode lists can be slow to read (tens of milliseconds on some
 * systems), so they are read again only after a change the demo made, or when the window is on another monitor (checked
 * twice a second). */
static void refresh(App *app, Win *win) {
  Info *i = &app->info;
  uint32_t w = 0, h = 0, on = 0;
  Target t = win_target(win);
  if (!app->stale && app->stats.frames % 30 == 0) {
    int now = ON_WIN(win, current_monitor, &on) == BK_OK ? (int)on : -1;
    app->stale = now != i->monitor;
  }
  if (app->stale) {
    size_t n = 0;
#if defined(BK_GPU)
    int count = win->gpu ? bk_gpu_window_monitor_count(win->gpu) : bk_display_monitor_count(win->display);
#else
    int count = bk_display_monitor_count(win->display);
#endif
    i->monitor_count = 0;
    for (int k = 0; k < count && k < MAX_MONITORS; k++) {
      char *name = i->monitors[k].name;
      if (ON_WIN(win, monitor_name, (uint32_t)k, (uint8_t *)name, sizeof i->monitors[k].name - 1, &n)) n = 0;
      name[n < sizeof i->monitors[k].name ? n : sizeof i->monitors[k].name - 1] = 0;
      ON_WIN(win, monitor_info, (uint32_t)k, &i->monitors[k].info);
      i->monitor_count = k + 1;
    }
    i->monitor = ON_WIN(win, current_monitor, &on) == BK_OK ? (int)on : -1;
    n = 0;
    ON_WIN(win, video_modes, i->monitor < 0 ? 0 : (uint32_t)i->monitor, i->modes, MAX_MODES, &n);
    i->mode_count = n < MAX_MODES ? n : MAX_MODES;
    app->stale = 0;
  }
  ON_WIN(win, scale_factor, &i->scale);
  ON_WIN(win, window_size, &w, &h);
  i->window_w = half_up(w / i->scale), i->window_h = half_up(h / i->scale);
  target_size(&t, &i->surface_w, &i->surface_h);
#if defined(BK_GPU)
  if (win->gpu) {
    i->mode = (uint32_t)bk_gpu_window_window_mode(win->gpu);
    i->changing = bk_gpu_window_window_mode_changing(win->gpu) == 1;
    i->follow = bk_gpu_window_surface_mode(win->gpu) == BK_SURFACE_FOLLOW;
    i->vsync = bk_gpu_window_vsync(win->gpu);
    bk_gpu_window_vsync_modes(win->gpu, i->offered, COUNT(i->offered), &i->offered_count);
  }
#endif
  if (win->display) {
    i->mode = (uint32_t)bk_display_window_mode(win->display);
    i->changing = bk_display_window_mode_changing(win->display) == 1;
    i->follow = bk_display_surface_mode(win->display) == BK_SURFACE_FOLLOW;
    i->vsync = -1;
  }
  set_info(&app->panel, i);
}

static void second_frame(App *app) {
  Target t = win_target(&app->second);
  double scale = 1;
  ON_WIN(&app->second, scale_factor, &scale);
  draw_second(&app->panel, &t, scale);
  ON_WIN(&app->second, set_cursor, app->panel.forced == AUTO ? BK_CURSOR_ARROW : app->panel.forced);
}

static int32_t second_on_frame(void *user, BkDisplay *d) {
  (void)d;
  second_frame(user);
  return 1;
}

#if defined(BK_GPU)
static int32_t second_on_gpu_frame(void *user, BkGpuWindow *d) {
  (void)d;
  second_frame(user);
  return 1;
}
#endif

static int second_is_open(const App *app) {
  return app->second.display || app->second.gpu;
}

static int32_t open_second(App *app, const Win *win) {
  static const char title[] = "brightkiln window demo: second";
  BkWindowOptions o = bk_window_options(SECOND_W, SECOND_H);
  int32_t status = BK_OK;
  o.surface = BK_SURFACE_FOLLOW;
#if defined(BK_GPU)
  if (win->gpu) { /* shares the main window's GPU context; with polling it must not wait for vsync a second time */
    o.vsync = app->poll ? BK_VSYNC_IMMEDIATE : BK_VSYNC_FIFO;
    status = bk_gpu_window_open_shared(&o, S(title), win->context, &app->second.gpu);
    if (status == BK_OK && !app->poll)
      bk_gpu_window_set_on_frame(app->second.gpu, &(BkGpuFrameFn){.user = app, .frame = second_on_gpu_frame});
    if (status == BK_OK) app->panel.second_id = bk_gpu_window_id(app->second.gpu);
  }
#endif
  if (win->display) {
    status = bk_display_open_ex(&o, S(title), &app->second.display);
    if (status == BK_OK && !app->poll) /* joins the running loop */
      bk_display_set_on_frame(app->second.display, &(BkDisplayFrameFn){.user = app, .frame = second_on_frame});
    if (status == BK_OK) app->panel.second_id = bk_display_window_id(app->second.display);
  }
  if (status == BK_OK) printf("second window opened (id %u)\n", app->panel.second_id);
  return status;
}

static void close_second(App *app) {
  if (!second_is_open(app)) return;
#if defined(BK_GPU)
  if (app->second.gpu) bk_gpu_window_close(app->second.gpu);
#endif
  if (app->second.display) bk_display_close(app->second.display);
  app->second = (Win){NULL, NULL, NULL};
  app->panel.second_id = 0;
  puts("second window closed");
}

/* Does what the panel asked of the window. */
static void apply(App *app, Win *win) {
  Panel *p = &app->panel;
  int count = p->request_count;
  p->request_count = 0;
  for (int k = 0; k < count; k++) {
    Request r = p->requests[k];
    int32_t status = BK_OK;
    if (r.kind == ASK_MODE) status = ON_WIN(win, set_window_mode, r.value, -1, NULL);
    if (r.kind == ASK_EXCLUSIVE) status = ON_WIN(win, set_window_mode, BK_WINDOW_EXCLUSIVE, p->info.monitor, &r.video);
    if (r.kind == ASK_FOLLOW)
      status = ON_WIN(win, set_surface_mode, r.value ? BK_SURFACE_FOLLOW : BK_SURFACE_FIXED, 1);
#if defined(BK_GPU)
    if (r.kind == ASK_VSYNC && win->gpu) status = bk_gpu_window_set_vsync(win->gpu, r.value);
#endif
    if (r.kind == ASK_SECOND && !r.value) close_second(app);
    if (r.kind == ASK_SECOND && r.value && !second_is_open(app)) status = open_second(app, win);
    if (status < 0) {
      char message[300] = "";
      bk_last_error_message((uint8_t *)message, sizeof message - 1);
      SAY(p, "%s", message);
    }
    if (r.kind == ASK_MODE || r.kind == ASK_EXCLUSIVE) app->stale = 1;
  }
}

static void on_opened(void *user, Win *win) {
  App *app = user;
  Target t = win_target(win);
  double scale = 1;
  int w, h;
  target_size(&t, &w, &h);
  ON_WIN(win, scale_factor, &scale);
  fit_window(&app->panel, (uint32_t)w, (uint32_t)h, scale);
  refresh(app, win);
  printf("monitors: %d, video modes: %zu, scale: %g\n", app->info.monitor_count, app->info.mode_count, app->info.scale);
  apply(app, win);
}

static int on_event(void *user, const BkInputEvent *e, Win *win) {
  App *app = user;
  if (second_is_open(app) && e->window == app->panel.second_id) {
    if (!handle_second(&app->panel, e, &app->second)) close_second(app);
    return app->panel.running;
  }
  return panel_handle(&app->panel, e, win);
}

static int on_frame(void *user, Win *win) {
  App *app = user;
  panel_step(&app->panel, tick(&app->stats), app->pads);
  apply(app, win);
  refresh(app, win);
  ON_WIN(win, set_cursor, panel_cursor(&app->panel)); /* after input, so it is for where the pointer is now */
  Target t = win_target(win);                         /* following may have been switched on or off just now */
  panel_draw(&app->panel, &t);
  return app->panel.running && (app->panel.tour || app->frames < 0 || app->stats.frames < app->frames);
}

/* The polling loop's second window: its events, then its frame. */
static int on_flipped(void *user) {
  App *app = user;
  BkInputEvent e;
  while (second_is_open(app) && ON_WIN(&app->second, poll, &e) == 1)
    if (!handle_second(&app->panel, &e, &app->second)) close_second(app);
  if (second_is_open(app)) {
    second_frame(app);
#if defined(BK_GPU)
    if (app->second.gpu) check(bk_gpu_window_flip(app->second.gpu), "showing the second window");
#endif
    if (app->second.display) check(bk_display_flip(app->second.display), "showing the second window");
  }
  return 1;
}

static void on_finished(void *user) {
  close_second(user);
}

int main(int argc, char **argv) {
  static App app;
  Options o = read_options(argc, argv);
  if (o.out) {
    Golden golden = golden_new(o.out);
    play(&golden);
    golden_close(&golden);
    return 0;
  }
  const char *frames = option_value(&o, "--tour-frames");
  Tour tour = new_tour(frames ? atol(frames) : 60, !has_option(&o, "--no-exclusive"));
  panel_open(&app.panel);
  app.info = app.panel.info;
  app.stale = 1, app.poll = o.poll, app.frames = o.frames;
  app.stats = new_stats(o.log_stalls, W, H);
  check(bk_gamepads_new(&app.pads), "the gamepads");
  printf("actions: ");
  for (int i = 0; i < ACTIONS; i++) printf("%s%s", ACTION_NAMES[i], i + 1 < ACTIONS ? ", " : "\n");
  if (has_option(&o, "--tour")) {
    app.panel.tour = &tour;
    printf("tour: %d steps of %ld frames\n", tour.count, tour.frames);
  }
  set_second(&app.panel, has_option(&o, "--second"));
  BkWindowOptions options = bk_window_options(W, H);
  options.surface = BK_SURFACE_FOLLOW;
  options.min_width = MIN_W, options.min_height = MIN_H;
  Demo demo = {on_event, on_frame, on_opened, on_flipped, &app, on_finished};
  run_demo(&o, "brightkiln window demo", &options, &demo);
  printf("mode: %s, follow: %s, drops: %d, cursor: %s\n", mode_name(app.panel.info.mode),
         app.panel.info.follow ? "on" : "off", app.panel.drop_count, cursor_name(app.panel.forced));
  bk_gamepads_free(app.pads);
  panel_close(&app.panel);
  print_summary(&app.stats);
  return 0;
}

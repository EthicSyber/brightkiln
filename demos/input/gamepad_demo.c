/* Gamepad tester: shows the connected pads and their live state, with a game-style polling loop.
 *
 *     cc -O2 -ffp-contract=off -Iinclude demos/input/gamepad_demo.c -Ltarget/release -lbrightkiln -lm -o gamepad_demo
 *     ./gamepad_demo              # the system's pads (plug one in, or connect it over Bluetooth)
 *     ./gamepad_demo --virtual    # also a virtual pad that plays by itself (no hardware needed)
 *
 * Each pad gets a panel (up to four; more are listed) with its name, ids and kind, both sticks, the triggers and every
 * standard button, drawn in the standard layout: the bottom face button is "south" whatever its label. R rumbles every
 * pad for half a second (where the platform can yet), D toggles the stick deadzones between the defaults and none, Esc
 * or closing the window quits. --frames N quits after N frames; --log-stalls prints any long pause between frames;
 * --out FOLDER opens no window and writes pictures and a log of virtual pads. */
#include "../common/pads.h"

enum { W = 900, H = 760, LOG = 64, SHOWN = 5, LINE = 400, MAX_PADS = 16 };

#define BG rgba(16, 18, 28, 255)
#define PANEL rgba(28, 32, 48, 255)
#define EDGE rgba(70, 80, 110, 255)
#define TEXT rgba(235, 235, 245, 255)
#define DIM rgba(130, 140, 170, 255)
#define ON_COLOUR rgba(250, 190, 70, 255)
#define OFF_COLOUR rgba(55, 62, 88, 255)

/* A button and where it is from the middle of its group. */
typedef struct {
  int button, x, y;
} Place;

static const Place face[] = {
    {BK_PAD_BUTTON_NORTH, 0, -1}, {BK_PAD_BUTTON_SOUTH, 0, 1}, {BK_PAD_BUTTON_WEST, -1, 0}, {BK_PAD_BUTTON_EAST, 1, 0}};
static const Place dpad[] = {{BK_PAD_BUTTON_DPAD_UP, 0, -1},
                             {BK_PAD_BUTTON_DPAD_DOWN, 0, 1},
                             {BK_PAD_BUTTON_DPAD_LEFT, -1, 0},
                             {BK_PAD_BUTTON_DPAD_RIGHT, 1, 0}};
static const int extra[] = {BK_PAD_BUTTON_MISC1,   BK_PAD_BUTTON_PADDLE1, BK_PAD_BUTTON_PADDLE2,
                            BK_PAD_BUTTON_PADDLE3, BK_PAD_BUTTON_PADDLE4, BK_PAD_BUTTON_TOUCHPAD};

static uint32_t colour(uint32_t held, int button) {
  return held >> button & 1 ? ON_COLOUR : OFF_COLOUR;
}

static float axis(const BkGamepads *pads, uint32_t pad, int which) {
  float v = 0;
  bk_gamepads_axis(pads, pad, which, &v);
  return v;
}

/* A stick: its circle, where it is pushed and its numbers. */
static void draw_stick(const Target *s, BkFont *font, int cx, int cy, float x, float y, uint32_t ring_colour,
                       const char *label, int label_x, int label_y) {
  char numbers[40];
  ring(s, cx, cy, 34, 2, ring_colour);
  line(s, cx - 34, cy, cx + 34, cy, 1, EDGE);
  line(s, cx, cy - 34, cx, cy + 34, 1, EDGE);
  circle(s, (int)(cx + (double)x * 30), (int)(cy + (double)y * 30), 7, x != 0 || y != 0 ? ON_COLOUR : TEXT);
  put(numbers, sizeof numbers, "%s %+.2f %+.2f", label, x, y);
  text(s, font, numbers, label_x, label_y, 13, DIM);
}

/* One pad's panel at (x0, y0), w by h. */
static void draw_pad(const Target *s, BkFont *font, const BkGamepads *pads, uint32_t pad, int x0, int y0, int w, int h) {
  BkGamepadInfo info;
  char label[LINE];
  uint32_t held = 0;
  if (bk_gamepads_info(pads, pad, &info) != 1) return;
  bk_gamepads_buttons(pads, pad, &held);
  fill_rect(s, x0, y0, w, h, PANEL);
  outline_rect(s, x0, y0, w, h, 1, EDGE);
  put(label, sizeof label, "player %u: %s", info.slot + 1, info.name[0] ? (const char *)info.name : "(no name)");
  text(s, font, cut(label, 46), x0 + 12, y0 + 10, 17, TEXT);
  put(label, sizeof label, "id %u   %04x:%04x   %s, %s", info.id, info.vendor, info.product, pad_kind_name(info.kind),
      info.known ? "known layout" : "layout guessed");
  text(s, font, label, x0 + 12, y0 + 34, 13, DIM);
  /* shoulders and triggers */
  for (int i = 0; i < 2; i++) {
    int bx = i ? x0 + w - 124 : x0 + 24;
    float t = axis(pads, pad, i ? BK_PAD_AXIS_TRIGGERRIGHT : BK_PAD_AXIS_TRIGGERLEFT);
    fill_rect(s, bx, y0 + 60, 100, 10, OFF_COLOUR);
    fill_rect(s, bx, y0 + 60, (int)(100 * (double)t), 10, ON_COLOUR);
    fill_rect(s, bx, y0 + 76, 100, 14, colour(held, i ? BK_PAD_BUTTON_RIGHTSHOULDER : BK_PAD_BUTTON_LEFTSHOULDER));
    put(label, sizeof label, "%s %.2f   %s", i ? "RT" : "LT", t, i ? "RB" : "LB");
    text(s, font, label, bx, y0 + 94, 12, DIM);
  }
  /* sticks */
  draw_stick(s, font, x0 + 70, y0 + 165, axis(pads, pad, BK_PAD_AXIS_LEFTX), axis(pads, pad, BK_PAD_AXIS_LEFTY),
             colour(held, BK_PAD_BUTTON_LEFTSTICK), "L", x0 + 22, y0 + 204);
  draw_stick(s, font, x0 + w - 150, y0 + 232, axis(pads, pad, BK_PAD_AXIS_RIGHTX), axis(pads, pad, BK_PAD_AXIS_RIGHTY),
             colour(held, BK_PAD_BUTTON_RIGHTSTICK), "R", x0 + w - 108, y0 + 226);
  /* d-pad and face buttons */
  for (size_t i = 0; i < COUNT(dpad); i++)
    fill_rect(s, x0 + 160 + dpad[i].x * 18 - 8, y0 + 232 + dpad[i].y * 18 - 8, 16, 16, colour(held, dpad[i].button));
  int fx = x0 + w - 60, fy = y0 + 165;
  for (size_t i = 0; i < COUNT(face); i++)
    circle(s, fx + face[i].x * 22, fy + face[i].y * 22, 10, colour(held, face[i].button));
  text(s, font, "N", fx - 4, fy - 30, 11, BG);
  /* back, guide, start */
  static const int middle[] = {BK_PAD_BUTTON_BACK, BK_PAD_BUTTON_GUIDE, BK_PAD_BUTTON_START};
  for (int i = 0; i < 3; i++)
    circle(s, x0 + w / 2 - 30 + i * 30, y0 + 165, middle[i] == BK_PAD_BUTTON_GUIDE ? 9 : 6, colour(held, middle[i]));
  /* the rest, by name */
  for (int i = 0; i < (int)COUNT(extra); i++) {
    int bx = x0 + 12 + i * ((w - 24) / (int)COUNT(extra));
    fill_rect(s, bx, y0 + h - 26, 10, 10, colour(held, extra[i]));
    text(s, font, button_name(extra[i]), bx + 14, y0 + h - 28, 11, DIM);
  }
  size_t n = put(label, sizeof label, "held: %s", held ? "" : "-");
  for (int b = 0, any = 0; b < BK_PAD_BUTTON_COUNT; b++)
    if (held >> b & 1) n += put(label + n, sizeof label - n, "%s%s", any++ ? ", " : "", button_name(b));
  text(s, font, cut(label, 70), x0 + 12, y0 + 112, 12, TEXT);
}

/* A virtual pad that plays by itself: sticks in circles, triggers pulsing, buttons tapped in turn. */
typedef struct {
  uint64_t pad;
  double t;
} Bot;

static Bot new_bot(BkGamepads *pads) {
  Bot bot = {0, 0};
  check(bk_gamepads_add_virtual(pads, S("virtual demo pad"), BK_PAD_KIND_XBOX, &bot.pad), "the virtual pad");
  return bot;
}

static void bot_step(Bot *bot, BkGamepads *pads, double dt) {
  double t = bot->t += dt;
  bk_gamepads_virtual_axis(pads, bot->pad, BK_PAD_AXIS_LEFTX, (float)cos(t * 1.7));
  bk_gamepads_virtual_axis(pads, bot->pad, BK_PAD_AXIS_LEFTY, (float)sin(t * 1.7));
  bk_gamepads_virtual_axis(pads, bot->pad, BK_PAD_AXIS_RIGHTX, (float)(0.6 * cos(-t)));
  bk_gamepads_virtual_axis(pads, bot->pad, BK_PAD_AXIS_RIGHTY, (float)(0.6 * sin(-t)));
  bk_gamepads_virtual_axis(pads, bot->pad, BK_PAD_AXIS_TRIGGERLEFT, (float)(0.5 + 0.5 * sin(t * 2.3)));
  bk_gamepads_virtual_axis(pads, bot->pad, BK_PAD_AXIS_TRIGGERRIGHT, (float)(0.5 + 0.5 * cos(t * 1.1)));
  int tap = (int)(t * 4) % BK_PAD_BUTTON_COUNT;
  for (int b = 0; b < BK_PAD_BUTTON_COUNT; b++) bk_gamepads_virtual_button(pads, bot->pad, b, b == tap);
}

/* The pads, the lines of what happened and the page that shows both. */
typedef struct {
  BkGamepads *pads;
  BkFont *font;
  char log[LOG][LINE];
  int log_len, deadzones;
} Tester;

static void note(Tester *t, const char *line) {
  if (t->log_len == LOG) memmove(t->log, t->log + 1, sizeof t->log - sizeof t->log[0]), t->log_len--;
  put(t->log[t->log_len++], LINE, "%s", line);
}

static size_t connected(const Tester *t, uint32_t pads[MAX_PADS]) {
  size_t n = 0;
  bk_gamepads_pads(t->pads, pads, MAX_PADS, &n);
  return n;
}

static void set_deadzones(Tester *t, uint32_t pad) {
  bk_gamepads_set_deadzone(t->pads, pad, t->deadzones ? BK_PAD_DEFAULT_STICK_DEADZONE : 0,
                           t->deadzones ? BK_PAD_DEFAULT_TRIGGER_DEADZONE : 0);
}

/* A window event. Gives 0 to stop. */
static int tester_handle(Tester *t, const BkInputEvent *e) {
  uint32_t pads[MAX_PADS];
  char line[80];
  if (e->kind == BK_EV_QUIT) {
    puts("close requested (the window's close button)");
    return 0;
  }
  if (e->kind != BK_EV_KEYDOWN) return 1;
  if (e->a == BK_K_ESCAPE) {
    puts("Esc pressed");
    return 0;
  }
  if (e->a == BK_K_R) {
    size_t n = connected(t, pads);
    for (size_t i = 0; i < n; i++) {
      int ok = bk_gamepads_rumble(t->pads, pads[i], 0.6f, 0.6f, 500) == BK_OK;
      put(line, sizeof line, "rumble pad %u: %s", pads[i], ok ? "ok" : "this pad cannot rumble here yet");
      note(t, line);
    }
  }
  if (e->a == BK_K_D) {
    size_t n = connected(t, pads);
    t->deadzones = !t->deadzones;
    for (size_t i = 0; i < n; i++) set_deadzones(t, pads[i]);
    note(t, t->deadzones ? "deadzones on (the defaults)" : "deadzones off");
  }
  return 1;
}

/* Reads the pads: what they did since the last frame. */
static void tester_step(Tester *t) {
  BkGamepadEvent e;
  bk_gamepads_update(t->pads);
  while (bk_gamepads_poll_event(t->pads, &e) == 1) {
    char line[LINE], what[80], about[300] = "";
    pad_event_text(&e, what, sizeof what);
    if (e.kind == BK_PAD_EV_ADDED || e.kind == BK_PAD_EV_REMOVED) {
      BkGamepadInfo info;
      if (bk_gamepads_info(t->pads, e.pad, &info) == 1) pad_info_text(&info, about, sizeof about);
      put(line, sizeof line, "%s  %s", what, about);
      puts(line);
      note(t, line);
      if (e.kind == BK_PAD_EV_ADDED && !t->deadzones) set_deadzones(t, e.pad);
    } else if (e.kind != BK_PAD_EV_AXIS) {
      note(t, what);
    }
  }
  if (t->log_len > SHOWN) {
    memmove(t->log, t->log + t->log_len - SHOWN, SHOWN * sizeof t->log[0]);
    t->log_len = SHOWN;
  }
}

static void tester_draw(const Tester *t, const Target *screen) {
  uint32_t pads[MAX_PADS];
  size_t n = connected(t, pads);
  char label[LINE];
  fill(screen, BG);
  put(label, sizeof label, "gamepad tester   %zu pad(s)   R rumble   D deadzones %s   Esc quit", n,
      t->deadzones ? "on" : "off");
  text(screen, t->font, label, 14, 10, 16, rgba(255, 220, 120, 255));
  if (!n)
    text(screen, t->font, "no gamepad connected: plug one in or connect it over Bluetooth (or run with --virtual)", 14,
         60, 15, DIM);
  int pw = (W - 36) / 2, ph = 300;
  for (int i = 0; i < 4 && i < (int)n; i++)
    draw_pad(screen, t->font, t->pads, pads[i], 12 + (i % 2) * (pw + 12), 38 + (i / 2) * (ph + 10), pw, ph);
  if (n > 4) {
    size_t len = put(label, sizeof label, "and %zu more: ids [", n - 4);
    for (size_t i = 4; i < n; i++) len += put(label + len, sizeof label - len, "%s%u", i > 4 ? ", " : "", pads[i]);
    put(label + len, sizeof label - len, "]");
    text(screen, t->font, label, 14, H - 111, 13, DIM);
  }
  for (int i = 0; i < t->log_len; i++) {
    put(label, sizeof label, "%s", t->log[i]);
    text(screen, t->font, cut(label, 110), 14, H - 98 + i * 18, 13, rgba(190, 200, 230, 255));
  }
}

/* The run without a window: the pad that plays by itself, and four more that come and one that goes. */
static void play(const Golden *golden, Tester *t) {
  static const struct {
    const char *name;
    uint32_t kind;
  } more[] = {{"second pad", BK_PAD_KIND_PLAYSTATION},
              {"third pad", BK_PAD_KIND_NINTENDO},
              {"", BK_PAD_KIND_UNKNOWN},
              {"fifth pad", BK_PAD_KIND_XBOX}};
  uint64_t others[COUNT(more)] = {0};
  Bot bot = new_bot(t->pads);
  Target screen = new_offscreen(NULL, W, H);
  tester_draw(t, &screen);
  golden_shot_target(golden, "no-pads", &screen);
  for (int i = 1; i <= 240; i++) {
    if (i == 90 || i == 100 || i == 200) {
      BkInputEvent e = new_event(BK_EV_KEYDOWN, i == 100 ? BK_K_R : BK_K_D, 0, 0, 0);
      tester_handle(t, &e);
    }
    if (i == 60) {
      for (size_t k = 0; k < COUNT(more); k++) bk_gamepads_add_virtual(t->pads, S(more[k].name), more[k].kind, &others[k]);
      bk_gamepads_virtual_axis(t->pads, others[0], BK_PAD_AXIS_LEFTX, 0.1f); /* inside the deadzone, until D takes it */
      bk_gamepads_virtual_axis(t->pads, others[0], BK_PAD_AXIS_LEFTY, -0.1f); /* away */
      bk_gamepads_virtual_button(t->pads, others[1], BK_PAD_BUTTON_NORTH, 1);
    }
    if (i == 180) bk_gamepads_remove_virtual(t->pads, others[0]);
    bot_step(&bot, t->pads, 1.0 / 60);
    tester_step(t);
    if (t->log_len > 1) golden_log(golden, "frame %d: %s | %s", i, t->log[t->log_len - 2], t->log[t->log_len - 1]);
    else golden_log(golden, "frame %d: %s", i, t->log_len ? t->log[0] : "");
    if (i % 40 == 0) {
      char name[16];
      tester_draw(t, &screen);
      put(name, sizeof name, "frame-%03d", i);
      golden_shot_target(golden, name, &screen);
    }
  }
  free_target(&screen);
}

typedef struct {
  Tester *tester;
  Bot bot;
  int has_bot;
  Stats stats;
  long frames;
} App;

static int on_event(void *user, const BkInputEvent *e, Win *win) {
  (void)win;
  return tester_handle(((App *)user)->tester, e);
}

static int on_frame(void *user, Win *win) {
  App *app = user;
  Target target = win_target(win);
  double dt = tick(&app->stats);
  if (app->has_bot) bot_step(&app->bot, app->tester->pads, dt);
  tester_step(app->tester);
  tester_draw(app->tester, &target);
  return app->frames < 0 || app->stats.frames < app->frames;
}

int main(int argc, char **argv) {
  static Tester tester;
  Options o = read_options(argc, argv);
  o.poll = 1, o.gpu = 0; /* events, update, draw, flip */
  tester.deadzones = 1;
  check(bk_font_builtin(&tester.font), "the built-in font");
  /* (without a window not the system's pads: those would change what is drawn) */
  check(o.out ? bk_gamepads_new_virtual_only(&tester.pads) : bk_gamepads_new(&tester.pads), "the gamepads");
  if (o.out) {
    Golden golden = golden_new(o.out);
    play(&golden, &tester);
    golden_close(&golden);
  } else {
    App app = {&tester, {0, 0}, has_option(&o, "--virtual"), new_stats(o.log_stalls, W, H), o.frames};
    if (app.has_bot) app.bot = new_bot(tester.pads);
    BkWindowOptions options = bk_window_options(W, H);
    Demo demo = {on_event, on_frame, NULL, NULL, &app, NULL};
    run_demo(&o, "brightkiln gamepad tester", &options, &demo);
    print_summary(&app.stats);
  }
  bk_gamepads_free(tester.pads);
  bk_font_free(tester.font);
  return 0;
}

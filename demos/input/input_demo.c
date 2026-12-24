/* Input tester: shows what the library reports as you use the keyboard, mouse and window.
 *
 *     cc -O2 -ffp-contract=off -Iinclude demos/input/input_demo.c -Ltarget/release -lbrightkiln -lm -o input_demo
 *     ./input_demo                 # software window
 *     ./input_demo --gpu           # GPU window (built with -DBK_GPU and a library with --features gpu)
 *     ./input_demo --hide-cursor   # also hide the mouse cursor over the window
 *     ./input_demo --grab confined # grab the cursor (or: locked)
 *     ./input_demo --repeat        # report key auto-repeat as repeated presses
 *
 * Press keys, move and click the mouse, scroll, type, drag a file onto the window, click away and back. Every key
 * (Esc included) is for testing: close the window to quit. If a key is shown as "unknown key (0)", it is one the
 * library does not recognise; its scancode is shown so it can be added. On a Mac, F1 to F12 reach the window only while
 * you hold Fn (and F11 not at all: the system keeps it), and the media and volume keys never do. --frames N quits after
 * N frames; --out FOLDER opens no window and writes pictures and a log of made-up events. */
#include "../common/demo_common.h"

enum { W = 820, H = 620, LOG = 16, LINE = 1200, MAX_HELD = 64 };
enum { GRAB_CONFINED = 1, GRAB_LOCKED = 2 }; /* (the header describes the modes by number) */

#define YELLOW rgba(255, 220, 120, 255)
#define WHITE rgba(255, 255, 255, 255)
#define GREEN rgba(140, 220, 160, 255)
#define PALE rgba(190, 200, 230, 255)

/* The names of the events, as Python's constants spell them. */
static const char *event_name(uint32_t kind, char buf[16]) {
  static const struct {
    uint32_t kind;
    const char *name;
  } names[] = {{BK_EV_QUIT, "QUIT"},
               {BK_EV_KEYDOWN, "KEYDOWN"},
               {BK_EV_KEYUP, "KEYUP"},
               {BK_EV_MOUSEMOTION, "MOUSEMOTION"},
               {BK_EV_MOUSEDOWN, "MOUSEBUTTONDOWN"},
               {BK_EV_MOUSEUP, "MOUSEBUTTONUP"},
               {BK_EV_RESIZED, "VIDEORESIZE"},
               {BK_EV_MOUSEWHEEL, "MOUSEWHEEL"},
               {BK_EV_MOUSEENTER, "MOUSEENTER"},
               {BK_EV_MOUSELEAVE, "MOUSELEAVE"},
               {BK_EV_FOCUSGAINED, "FOCUSGAINED"},
               {BK_EV_FOCUSLOST, "FOCUSLOST"},
               {BK_EV_TEXTINPUT, "TEXTINPUT"},
               {BK_EV_DROPFILE, "DROPFILE"},
               {BK_EV_DROPHOVER, "DROPHOVER"},
               {BK_EV_DROPCANCEL, "DROPCANCEL"}};
  for (size_t i = 0; i < COUNT(names); i++)
    if (names[i].kind == kind) return names[i].name;
  put(buf, 16, "%u", kind);
  return buf;
}

static const char *mods_text(uint32_t mods, char buf[32]) {
  static const struct {
    uint32_t bit;
    const char *name;
  } names[] = {{BK_MOD_SHIFT, "SHIFT"}, {BK_MOD_CTRL, "CTRL"}, {BK_MOD_ALT, "ALT"}, {BK_MOD_SUPER, "SUPER"}};
  size_t n = 0;
  for (size_t i = 0; i < COUNT(names); i++)
    if (mods & names[i].bit) n += put(buf + n, 32 - n, "%s%s", n ? " " : "", names[i].name);
  return n ? buf : strcpy(buf, "-");
}

/* One line describing an event. */
static void describe(const BkInputEvent *e, const Win *win, char line[LINE]) {
  char kind[16], mods[32], quote[256], key[80], scancode[16], path[1024];
  const char *t = event_name(e->kind, kind), *text = quoted(quote, sizeof quote, (const char *)e->text);
  switch (e->kind) {
    case BK_EV_KEYDOWN:
    case BK_EV_KEYUP:
      if (e->b < 0) put(scancode, sizeof scancode, "none");
      else put(scancode, sizeof scancode, "%d", e->b);
      put(line, LINE, "%-16s %s (code %d, scancode %s) text=%s mods=%s%s", t, key_name(e->a, key, sizeof key), e->a,
          scancode, text, mods_text(e->mods, mods), e->c ? " repeat" : "");
      break;
    case BK_EV_TEXTINPUT:
      put(line, LINE, "%-16s %s", t, text);
      break;
    case BK_EV_MOUSEMOTION:
      put(line, LINE, "%-16s pos=(%d, %d) rel=(%d, %d)", t, e->a, e->b, e->c, e->d);
      break;
    case BK_EV_MOUSEDOWN:
    case BK_EV_MOUSEUP:
      put(line, LINE, "%-16s button=%d pos=(%d, %d) mods=%s", t, e->a, e->b, e->c, mods_text(e->mods, mods));
      break;
    case BK_EV_MOUSEWHEEL:
      put(line, LINE, "%-16s wheel=(%.2f, %.2f) %spos=(%d, %d)", t, e->fx, e->fy, e->c ? "(touchpad) " : "", e->a, e->b);
      break;
    case BK_EV_MOUSEENTER:
    case BK_EV_MOUSELEAVE:
      put(line, LINE, "%-16s pos=(%d, %d)", t, e->a, e->b);
      break;
    case BK_EV_RESIZED:
      put(line, LINE, "%-16s size=(%d, %d)", t, e->a, e->b);
      break;
    case BK_EV_DROPFILE:
    case BK_EV_DROPHOVER:
      put(line, LINE, "%-16s #%d %s", t, e->a, drop_path(e, win, path, sizeof path));
      break;
    default:
      put(line, LINE, "%s", t);
  }
}

/* What is held down and where the pointer is: read from the window every frame, or followed from the events when there
 * is none. */
typedef struct {
  int32_t held[MAX_HELD]; /* sorted */
  size_t held_count;
  BkPointerState pointer; /* a bit per button, the left one's first */
} State;

static int by_code(const void *a, const void *b) {
  int32_t x = *(const int32_t *)a, y = *(const int32_t *)b;
  return (x > y) - (x < y);
}

static void state_read(State *s, const Win *win) {
  size_t n = 0;
  ON_WIN(win, pressed_keys, s->held, MAX_HELD, &n);
  s->held_count = n < MAX_HELD ? n : MAX_HELD;
  qsort(s->held, s->held_count, sizeof *s->held, by_code);
  ON_WIN(win, pointer_state, &s->pointer);
}

static void state_follow(State *s, const BkInputEvent *e) {
  BkPointerState *p = &s->pointer;
  p->mods = e->mods;
  if (e->kind == BK_EV_KEYDOWN || e->kind == BK_EV_KEYUP) {
    size_t i = 0;
    while (i < s->held_count && s->held[i] != e->a) i++;
    if (e->kind == BK_EV_KEYDOWN && i == s->held_count && i < MAX_HELD) s->held[s->held_count++] = e->a;
    if (e->kind == BK_EV_KEYUP && i < s->held_count) s->held[i] = s->held[--s->held_count];
    qsort(s->held, s->held_count, sizeof *s->held, by_code);
  }
  if (e->kind == BK_EV_MOUSEDOWN) p->buttons |= 1u << (e->a - 1), p->x = e->b, p->y = e->c;
  if (e->kind == BK_EV_MOUSEUP) p->buttons &= ~(1u << (e->a - 1)), p->x = e->b, p->y = e->c;
  if (e->kind == BK_EV_MOUSEMOTION || e->kind == BK_EV_MOUSEWHEEL) p->x = e->a, p->y = e->b;
  if (e->kind == BK_EV_MOUSEENTER || e->kind == BK_EV_MOUSELEAVE)
    p->inside = e->kind == BK_EV_MOUSEENTER, p->x = e->a, p->y = e->b;
  if (e->kind == BK_EV_FOCUSGAINED || e->kind == BK_EV_FOCUSLOST)
    p->focused = e->kind == BK_EV_FOCUSGAINED, s->held_count = 0;
}

/* The page: what is held, what was typed and the last events. */
typedef struct {
  BkFont *font;
  struct {
    uint32_t kind;
    char line[LINE];
  } log[LOG];
  int log_len;
  char typed[512];
  double wheel_x, wheel_y;
} Tester;

/* Notes an event. Gives 0 when the window is to close. */
static int tester_handle(Tester *t, const BkInputEvent *e, const Win *win) {
  if (e->kind == BK_EV_QUIT) {
    puts("close requested (the window's close button)");
    return 0;
  }
  if (e->kind == BK_EV_TEXTINPUT) { /* the last 48 characters */
    size_t n = strlen(t->typed), chars = 0;
    put(t->typed + n, sizeof t->typed - n, "%s", (const char *)e->text);
    char *p = t->typed + strlen(t->typed);
    while (p > t->typed && chars < 48)
      if (((unsigned char)*--p & 0xc0) != 0x80) chars++;
    memmove(t->typed, p, strlen(p) + 1);
  }
  if (e->kind == BK_EV_MOUSEWHEEL) t->wheel_x += e->fx, t->wheel_y += e->fy;
  if (e->kind == BK_EV_MOUSEMOTION && t->log_len && t->log[t->log_len - 1].kind == BK_EV_MOUSEMOTION)
    t->log_len--; /* collapse a run of motion events into the latest one */
  if (t->log_len == LOG) memmove(t->log, t->log + 1, sizeof t->log - sizeof t->log[0]), t->log_len--;
  t->log[t->log_len].kind = e->kind;
  describe(e, win, t->log[t->log_len++].line);
  return 1;
}

static void tester_draw(const Tester *t, const Target *target, const State *state) {
  static const char *const buttons[] = {"LEFT", "MIDDLE", "RIGHT"};
  const BkPointerState *p = &state->pointer;
  char lines[8][LINE] = {"input tester  (close the window to quit)"}, mods[32], name[80];
  const uint32_t colours[8] = {YELLOW, WHITE, WHITE, WHITE, WHITE, GREEN, WHITE, YELLOW};
  size_t n = put(lines[1], LINE, "keys held : %s", state->held_count ? "" : "-");
  for (size_t i = 0; i < state->held_count; i++)
    n += put(lines[1] + n, LINE - n, "%s%s", i ? ", " : "", key_name(state->held[i], name, sizeof name));
  put(lines[2], LINE, "modifiers : %s", mods_text(p->mods, mods));
  n = put(lines[3], LINE, "mouse     : (%d, %d)  buttons %s", p->x, p->y, p->buttons & 7 ? "" : "-");
  for (int i = 0, any = 0; i < 3; i++)
    if (p->buttons >> i & 1) n += put(lines[3] + n, LINE - n, "%s%s", any++ ? " " : "", buttons[i]);
  put(lines[3] + n, LINE - n, "  %s", p->inside ? "over the window" : "outside");
  put(lines[4], LINE, "focus     : %s      wheel total: (%.1f, %.1f)", p->focused ? "yes" : "no", t->wheel_x,
      t->wheel_y);
  put(lines[5], LINE, "typed     : %s", t->typed);
  put(lines[7], LINE, "recent events:");
  fill(target, rgba(16, 18, 28, 255));
  int y = 12;
  for (int i = 0; i < 8; i++, y += 26) text(target, t->font, lines[i], 14, y, 18, colours[i]);
  for (int i = 0; i < t->log_len; i++, y += 22) text(target, t->font, t->log[i].line, 14, y, 16, PALE);
}

static BkInputEvent mods(uint32_t mods, BkInputEvent e) {
  e.mods = mods;
  return e;
}

static BkInputEvent key(uint32_t kind, int code, int scancode, const char *text) {
  return with_text(new_event(kind, code, scancode, 0, 0), text);
}

static BkInputEvent wheel(float x, float y, int touchpad) {
  BkInputEvent e = new_event(BK_EV_MOUSEWHEEL, 412, 46, touchpad, 0);
  e.fx = x, e.fy = y;
  return e;
}

static BkInputEvent plain(uint32_t kind) {
  return new_event(kind, 0, 0, 0, 0);
}

static BkInputEvent typed(const char *text) {
  return with_text(plain(BK_EV_TEXTINPUT), text);
}

/* The run without a window: one of every kind of event, logged and drawn. */
static void play(const Golden *golden, Tester *tester) {
  State state = {.pointer = {.focused = 1}};
  Target surface = new_offscreen(NULL, W, H);
  const uint32_t down = BK_EV_KEYDOWN, up = BK_EV_KEYUP;
  const struct {
    const char *shot; /* the picture taken after the event */
    BkInputEvent e;
  } events[] = {
      {NULL, plain(BK_EV_FOCUSGAINED)},
      {NULL, new_event(BK_EV_MOUSEENTER, 400, 0, 0, 0)},
      {NULL, new_event(BK_EV_MOUSEMOTION, 400, 20, 0, 20)},
      {NULL, new_event(BK_EV_MOUSEMOTION, 410, 45, 10, 25)},
      {NULL, key(down, BK_K_A, 38, "a")},
      {NULL, typed("a")},
      {NULL, with_text(new_event(down, BK_K_A, 38, 1, 0), "a")},
      {NULL, typed("a")},
      {NULL, mods(BK_MOD_SHIFT, key(down, BK_K_LSHIFT, 50, ""))},
      {"keys", mods(BK_MOD_SHIFT, new_event(BK_EV_MOUSEDOWN, 1, 410, 45, 0))},
      {NULL, key(up, BK_K_LSHIFT, 50, "")},
      {NULL, key(up, BK_K_A, 38, "")},
      {NULL, new_event(BK_EV_MOUSEUP, 1, 412, 46, 0)},
      {NULL, key(down, BK_K_RETURN, 36, "\r")},
      {NULL, key(up, BK_K_RETURN, 36, "")},
      {NULL, key(down, BK_K_QUOTE, -1, "'")},
      {NULL, key(up, BK_K_QUOTE, -1, "")},
      {NULL, typed("\xc3\xa9 \"\\")},
      {NULL, key(down, 0, 247, "")},
      {NULL, key(up, 0, 247, "")},
      {NULL, wheel(0, -1, 0)},
      {"wheel", mods(BK_MOD_CTRL, wheel(0.25f, 1.75f, 1))},
      {NULL, new_event(BK_EV_RESIZED, 1000, 700, 0, 0)},
      {NULL, with_text(plain(BK_EV_DROPHOVER), "/tmp/a file.png")},
      {NULL, plain(BK_EV_DROPCANCEL)},
      {NULL, with_text(plain(BK_EV_DROPFILE), "/tmp/a file.png")},
      {NULL, new_event(BK_EV_MOUSEDOWN, 3, 5, 5, 0)},
      {NULL, new_event(BK_EV_MOUSELEAVE, 5, 5, 0, 0)},
      {"away", plain(BK_EV_FOCUSLOST)},
  };
  for (size_t i = 0; i < COUNT(events); i++) {
    tester_handle(tester, &events[i].e, NULL);
    state_follow(&state, &events[i].e);
    golden_log(golden, "%s", tester->log[tester->log_len - 1].line);
    if (events[i].shot) {
      tester_draw(tester, &surface, &state);
      golden_shot_target(golden, events[i].shot, &surface);
    }
  }
  free_target(&surface);
}

typedef struct {
  Tester tester;
  State state;
  Stats stats;
  const Options *options;
} App;

static void on_opened(void *user, Win *win) {
  const Options *o = ((App *)user)->options;
  const char *grab = option_value(o, "--grab");
  ON_WIN(win, set_key_repeat, has_option(o, "--repeat"));
  ON_WIN(win, set_cursor_visible, !has_option(o, "--hide-cursor"));
  if (grab) {
    int locked = strcmp(grab, "locked") == 0;
    if (ON_WIN(win, set_cursor_grab, locked ? GRAB_LOCKED : GRAB_CONFINED) == BK_OK) {
      printf("cursor grab %s: ok\n", grab);
    } else {
      char message[256] = "";
      bk_last_error_message((uint8_t *)message, sizeof message - 1);
      printf("cursor grab %s: not supported here (%s)\n", grab, message);
    }
  }
}

static int on_event(void *user, const BkInputEvent *e, Win *win) {
  return tester_handle(&((App *)user)->tester, e, win);
}

static int on_frame(void *user, Win *win) {
  App *app = user;
  Target target = win_target(win);
  tick(&app->stats);
  state_read(&app->state, win);
  tester_draw(&app->tester, &target, &app->state);
  return app->options->frames < 0 || app->stats.frames < app->options->frames;
}

int main(int argc, char **argv) {
  static App app;
  Options o = read_options(argc, argv);
  o.poll = 0;
  app.options = &o;
  check(bk_font_builtin(&app.tester.font), "the built-in font");
  if (o.out) {
    Golden golden = golden_new(o.out);
    play(&golden, &app.tester);
    golden_close(&golden);
  } else {
    app.stats = new_stats(o.log_stalls, W, H);
    BkWindowOptions options = bk_window_options(W, H);
    Demo demo = {on_event, on_frame, on_opened, NULL, &app, NULL};
    run_demo(&o, "brightkiln input tester", &options, &demo);
    print_summary(&app.stats);
  }
  bk_font_free(app.tester.font);
  return 0;
}

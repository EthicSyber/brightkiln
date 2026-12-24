/* The bouncing ball of bounce.c (a software window) and bounce_gpu.c (a GPU window). */
#ifndef BALL_H
#define BALL_H
#include "demo_common.h"

#define BALL_WIDTH 800
#define BALL_HEIGHT 600
#define TRAIL 36

typedef struct {
  double x, y, vx, vy, r;
  int trail[TRAIL][2], trail_len;
} Ball;

static inline Ball new_ball(void) {
  return (Ball){BALL_WIDTH / 2.0, BALL_HEIGHT / 2.0, 220, 170, 26, {{0}}, 0};
}

static inline void ball_step(Ball *b, double dt) {
  b->x += b->vx * dt;
  b->y += b->vy * dt;
  if (b->x < b->r || b->x > BALL_WIDTH - b->r) b->vx = -b->vx, b->x = clampd(b->x, b->r, BALL_WIDTH - b->r);
  if (b->y < b->r || b->y > BALL_HEIGHT - b->r) b->vy = -b->vy, b->y = clampd(b->y, b->r, BALL_HEIGHT - b->r);
  if (b->trail_len == TRAIL) memmove(b->trail, b->trail + 1, sizeof b->trail - sizeof b->trail[0]), b->trail_len--;
  b->trail[b->trail_len][0] = (int)b->x;
  b->trail[b->trail_len++][1] = (int)b->y;
}

static inline void ball_key(Ball *b, int key) {
  if (key == BK_K_LEFT) b->vx -= 90;
  if (key == BK_K_RIGHT) b->vx += 90;
  if (key == BK_K_UP) b->vy -= 90;
  if (key == BK_K_DOWN) b->vy += 90;
}

/* Draws on a software surface or a GPU canvas; the calls are the same. */
static inline void ball_draw(const Ball *b, const Target *target, double t) {
  int cx = BALL_WIDTH / 2, cy = BALL_HEIGHT / 2, x = (int)b->x, y = (int)b->y;
  double a0 = t * 0.6;
  int32_t star[10];
  fill(target, rgba(16, 18, 28, 255));
  for (int k = 0; k < 5; k++) {
    double a = a0 + k * 4 * DEMO_PI / 5;
    star[2 * k] = (int32_t)(cx + 150 * cos(a));
    star[2 * k + 1] = (int32_t)(cy + 150 * sin(a));
  }
  polygon(target, star, 5, rgba(70, 120, 200, 90));
  for (int i = 0; i < b->trail_len; i++)
    circle(target, b->trail[i][0], b->trail[i][1], (int)b->r / 2,
           rgba(240, 170, 60, (uint32_t)((double)i / b->trail_len * 120)));
  line(target, cx, cy, x, y, 3, rgba(255, 255, 255, 70));
  circle(target, x, y, (int)b->r, rgba(240, 170, 60, 255));
  ring(target, x, y, (int)b->r + 4, 1, rgba(255, 255, 255, 255));
  outline_rect(target, 0, 0, BALL_WIDTH, BALL_HEIGHT, 2, rgba(90, 90, 120, 255));
}

/* Events for a ball and its counters; 0 to stop. */
static inline int ball_handle(const BkInputEvent *e, Ball *b, Stats *stats) {
  if (e->kind == BK_EV_QUIT) {
    puts("close requested (the window's close button)");
    return 0;
  }
  if (e->kind == BK_EV_KEYDOWN && e->a == BK_K_ESCAPE) {
    puts("Esc pressed");
    return 0;
  }
  if (e->kind == BK_EV_KEYDOWN) ball_key(b, e->a);
  if (e->kind == BK_EV_MOUSEDOWN) b->x = e->b, b->y = e->c;
  if (e->kind == BK_EV_RESIZED) resized(stats, e->a, e->b);
  return 1;
}

/* The ball's run without a window: 240 frames at 60 a second, the arrows, a click and a resize on the way. */
static inline void ball_play(const Golden *golden, const Target *target) {
  BkFont *font = NULL;
  check(bk_font_builtin(&font), "the built-in font");
  Ball b = new_ball();
  Stats stats = new_stats(0, BALL_WIDTH, BALL_HEIGHT);
  const struct {
    int frame;
    BkInputEvent e;
  } events[] = {
      {30, new_event(BK_EV_KEYDOWN, BK_K_LEFT, 0, 0, 0)}, {60, new_event(BK_EV_KEYDOWN, BK_K_UP, 0, 0, 0)},
      {100, new_event(BK_EV_MOUSEDOWN, 1, 120, 90, 0)},   {150, new_event(BK_EV_RESIZED, 1024, 768, 0, 0)},
      {200, new_event(BK_EV_KEYDOWN, BK_K_ESCAPE, 0, 0, 0)},
  };
  for (int i = 1; i <= 240; i++) {
    for (size_t k = 0; k < COUNT(events); k++)
      if (events[k].frame == i) {
        int go_on = ball_handle(&events[k].e, &b, &stats);
        golden_log(golden, "frame %d: event %u, goes on %s", i, events[k].e.kind, go_on ? "yes" : "no");
      }
    ball_step(&b, 1.0 / 60);
    if (i % 60 == 0) {
      char label[80], name[16];
      ball_draw(&b, target, i / 60.0);
      put(label, sizeof label, "window %dx%d   resizes %ld", stats.w, stats.h, stats.resizes);
      text(target, font, label, 12, 10, 22, rgba(255, 255, 255, 255));
      put(name, sizeof name, "frame-%03d", i);
      golden_shot_target(golden, name, target);
      golden_log(golden, "frame %d: at %.3f, %.3f moving %.3f, %.3f", i, b.x, b.y, b.vx, b.vy);
    }
  }
  bk_font_free(font);
}

/* The ball in a window. */
typedef struct {
  Ball ball;
  Stats stats;
  BkFont *font;
  long frames;
} BallApp;

static inline int ball_on_event(void *user, const BkInputEvent *e, Win *win) {
  BallApp *app = user;
  (void)win;
  return ball_handle(e, &app->ball, &app->stats);
}

static inline int ball_on_frame(void *user, Win *win) {
  BallApp *app = user;
  Target target = win_target(win);
  char label[80];
  ball_step(&app->ball, tick(&app->stats));
  ball_draw(&app->ball, &target, now_seconds() - app->stats.start);
  text(&target, app->font, stats_label(&app->stats, label, sizeof label), 12, 10, 22, rgba(255, 255, 255, 255));
  return app->frames < 0 || app->stats.frames < app->frames;
}

/* The ball in a window, with the loop the options ask for. */
static inline void ball_window(const Options *o, const char *title) {
  BallApp app = {new_ball(), new_stats(o->log_stalls, BALL_WIDTH, BALL_HEIGHT), NULL, o->frames};
  check(bk_font_builtin(&app.font), "the built-in font");
  BkWindowOptions options = bk_window_options(BALL_WIDTH, BALL_HEIGHT);
  Demo demo = {ball_on_event, ball_on_frame, NULL, NULL, &app, NULL};
  run_demo(o, title, &options, &demo);
  bk_font_free(app.font);
  print_summary(&app.stats);
}
#endif

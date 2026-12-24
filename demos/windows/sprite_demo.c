/* Sprites and transforms: an animated sprite-sheet character, walking, flipping, spinning and fading.
 *
 *     cc -O2 -ffp-contract=off -Iinclude demos/windows/sprite_demo.c -Ltarget/release -lbrightkiln -lm -o sprite_demo
 *     ./sprite_demo            # software window, callback loop
 *     ./sprite_demo --gpu      # GPU window (built with -DBK_GPU and a library with --features gpu)
 *     ./sprite_demo --poll     # the game-style polling loop instead (either window)
 *
 * The character is a 4-frame walk cycle on one sprite sheet, drawn in code at start-up. A BkSpriteSheet gives each
 * frame's rectangle for the area and a BkAnimation picks the frame from the time; BK_BLIT_FLIP_X turns the walker round
 * at the edges, the pivot keeps its feet on the ground as it scales, angle and scale spin and pulse a copy, alpha fades a
 * ring of copies, and set_clip keeps a scrolling strip inside its panel. A radar badge is drawn offscreen each frame and
 * then used as an image (render to texture: bk_gpu_canvas_to_image on the GPU, a plain surface in software). The same
 * scene_draw draws on a software surface or a GPU canvas, with the same pixels.
 *
 * Left/Right turn the walker, Up/Down make it bigger or smaller, Space turns it upside down, a click moves it there,
 * Esc quits. See demo_common.h for --frames, --log-stalls, --fps and --out FOLDER (no window: pictures and a log). */
#include "../common/demo_common.h"

enum { W = 800, H = 600, CELL = 32, FRAMES = 4, GROUND = 470 }; /* the sheet is FRAMES cells of CELL x CELL */

#define WHITE rgba(255, 255, 255, 255)

/* A FRAMES-cell walk cycle facing right, drawn with the drawing calls (no image files needed). */
static BkSurface *make_sheet(void) {
  static const int swing[FRAMES] = {-5, 0, 5, 0}; /* how far the front leg reaches; the back leg mirrors it */
  Target sheet = new_offscreen(NULL, CELL * FRAMES, CELL);
  for (int i = 0; i < FRAMES; i++) {
    int s = swing[i], ox = i * CELL, bob = s != 0;
    line(&sheet, ox + 16, 22, ox + 16 + s, 31, 3, rgba(60, 70, 120, 255)); /* legs */
    line(&sheet, ox + 16, 22, ox + 16 - s, 31, 3, rgba(80, 90, 150, 255));
    fill_rect(&sheet, ox + 10, 11 + bob, 12, 12, rgba(230, 120, 60, 255));                   /* body */
    line(&sheet, ox + 16, 15 + bob, ox + 16 - s, 22 + bob, 2, rgba(240, 200, 150, 255));     /* arm */
    circle(&sheet, ox + 16, 7 + bob, 6, rgba(240, 200, 150, 255));                           /* head */
    circle(&sheet, ox + 19, 6 + bob, 1, rgba(20, 20, 30, 255));                              /* eye: faces right */
    fill_rect(&sheet, ox + 10, 1 + bob, 12, 3, rgba(200, 50, 60, 255));                      /* cap */
    fill_rect(&sheet, ox + 20, 3 + bob, 5, 2, rgba(200, 50, 60, 255)); /* its peak, also facing right */
  }
  return sheet.surface;
}

/* Everything the demo draws, as a function of time. */
typedef struct {
  double x, size;
  int dir; /* 1 right, -1 left */
  int upside_down;
  BkSpriteSheet cells;
  BkAnimation *walk;
  Target badge;
} Scene;

static Scene new_scene(void) {
  Scene s = {.x = W / 3.0, .dir = 1, .size = 3};
  const uint32_t frames[FRAMES] = {0, 1, 2, 3};
  const double seconds[FRAMES] = {0.125, 0.125, 0.125, 0.125}; /* eight a second, looping */
  check(bk_sprite_sheet_init(&s.cells, CELL * FRAMES, CELL, CELL, CELL, 0, 0), "the sheet's cells");
  check(bk_animation_new(frames, seconds, FRAMES, BK_ANIM_LOOP, &s.walk), "the walk cycle");
  return s;
}

static void free_scene(Scene *s) {
  bk_animation_free(s->walk);
  free_target(&s->badge);
}

static uint32_t walk_frame(const Scene *s) {
  uint32_t frame = 0;
  bk_animation_frame(s->walk, &frame);
  return frame;
}

/* Options drawing the sheet's `frame` (counting on round the walk cycle) about `pivot`. */
static BkBlitOptions cell(const Scene *s, uint32_t frame, float pivot_x, float pivot_y, float scale) {
  BkBlitOptions o;
  bk_blit_options_init(&o);
  bk_sprite_sheet_frame(&s->cells, frame % (s->cells.columns * s->cells.rows), &o.area_x, &o.area_y, &o.area_w, &o.area_h);
  o.flags = BK_BLIT_AREA;
  o.pivot_x = pivot_x, o.pivot_y = pivot_y;
  o.scale_x = o.scale_y = scale;
  return o;
}

static void scene_step(Scene *s, double dt) {
  s->x += s->dir * 140 * dt;
  if (s->x < 40 || s->x > W - 40) s->x = clampd(s->x, 40, W - 40), s->dir = -s->dir;
}

static void scene_key(Scene *s, int key) {
  if (key == BK_K_LEFT) s->dir = -1;
  if (key == BK_K_RIGHT) s->dir = 1;
  if (key == BK_K_UP) s->size = clampd(s->size + 0.5, 1, 6);
  if (key == BK_K_DOWN) s->size = clampd(s->size - 0.5, 1, 6);
  if (key == BK_K_SPACE) s->upside_down = !s->upside_down;
}

/* Event handling. Gives 0 to stop the demo. */
static int scene_handle(Scene *s, const BkInputEvent *e, Stats *stats) {
  if (e->kind == BK_EV_QUIT) {
    puts("close requested (the window's close button)");
    return 0;
  }
  if (e->kind == BK_EV_KEYDOWN && e->a == BK_K_ESCAPE) {
    puts("Esc pressed");
    return 0;
  }
  if (e->kind == BK_EV_KEYDOWN) scene_key(s, e->a);
  if (e->kind == BK_EV_MOUSEDOWN) s->x = clampd(e->b, 40, W - 40);
  if (e->kind == BK_EV_RESIZED) resized(stats, e->a, e->b);
  return 1;
}

/* Render to texture: draws a radar badge offscreen, then gives it as something the same kind of target can draw. */
static Picture draw_badge(Scene *s, BkGpuContext *context, double t) {
  if (!s->badge.surface && !s->badge.canvas) s->badge = new_offscreen(context, 48, 48);
  const Target *off = &s->badge;
  double a = t * 2;
  fill(off, rgba(0, 0, 0, 0));
  circle(off, 24, 24, 23, rgba(20, 50, 30, 255));
  ring(off, 24, 24, 23, 2, rgba(60, 200, 90, 255));
  line(off, 24, 24, half_up(24 + 19 * cos(a)), half_up(24 + 19 * sin(a)), 3, rgba(120, 255, 150, 255));
  circle(off, 34, 16, 3, rgba(240, 220, 80, 255));
  return target_picture(off);
}

/* `context` is the GPU context of the target, or NULL for a surface. */
static void scene_draw(Scene *s, const Target *target, BkGpuContext *context, const Picture *sheet, double t) {
  const float half = CELL / 2.0f;
  bk_animation_set_time(s->walk, t);
  uint32_t frame = walk_frame(s);
  BkBlitOptions o;
  fill(target, rgba(22, 26, 40, 255));
  fill_rect(target, 0, GROUND, W, H - GROUND, rgba(40, 60, 50, 255));

  /* The walker: feet on the ground (pivot at the bottom middle of the cell), facing where it walks. */
  o = cell(s, frame, half, s->upside_down ? 0 : CELL, (float)s->size);
  o.flags |= (s->dir < 0 ? BK_BLIT_FLIP_X : 0) | (s->upside_down ? BK_BLIT_FLIP_Y : 0);
  blit(target, sheet, s->x, GROUND, &o);

  /* A spinning, pulsing copy, turning about its middle. */
  o = cell(s, frame, half, half, (float)(3 + 1.5 * sin(t * 2)));
  o.angle = (float)(t * 90);
  blit(target, sheet, 620, 170, &o);

  /* A ring of eight copies orbiting a point, each turned to face along the ring and fading round it. */
  for (int k = 0; k < 8; k++) {
    double a = t * 0.8 + k * DEMO_PI / 4;
    o = cell(s, frame + (uint32_t)k, half, half, 1.5f);
    o.angle = (float)(a * (180 / DEMO_PI) + 90);
    o.alpha = (uint8_t)(255 - k * 28);
    blit(target, sheet, 190 + 110 * cos(a), 190 + 110 * sin(a), &o);
  }

  /* A panel whose clip keeps a scrolling parade of walkers inside it. */
  const int px = 440, py = 300, pw = 320, ph = 120;
  set_clip(target, px, py, pw, ph);
  fill_rect(target, px, py, pw, ph, rgba(30, 34, 56, 255));
  for (int k = 0; k < 7; k++) {
    o = cell(s, frame + (uint32_t)k, half, CELL, 2);
    blit(target, sheet, px - 60 + fmod(t * 60 + k * 64, pw + 120), py + 100, &o);
  }
  reset_clip(target);
  outline_rect(target, px - 2, py - 2, pw + 4, ph + 4, 2, rgba(120, 130, 180, 255));

  /* The whole sheet, plain, with the current frame outlined. */
  bk_blit_options_init(&o);
  blit(target, sheet, 16, 530, &o);
  o = cell(s, frame, 0, 0, 1);
  outline_rect(target, 16 + o.area_x, 530 + o.area_y, o.area_w, o.area_h, 1, rgba(255, 220, 120, 255));

  /* The radar badge, drawn offscreen this frame, placed twice: tilted and big, and small and faded. */
  Picture badge = draw_badge(s, context, t);
  bk_blit_options_init(&o);
  o.pivot_x = o.pivot_y = 24;
  o.angle = -15, o.scale_x = o.scale_y = 1.5f;
  blit(target, &badge, 720, 520, &o);
  o.angle = 0, o.scale_x = o.scale_y = 0.75f, o.alpha = 150;
  blit(target, &badge, 630, 530, &o);
  free_picture(&badge);
}

/* The run without a window: five seconds at 60 frames a second, with the keys and a click on the way. */
static void play(const Golden *golden) {
  Scene scene = new_scene();
  Stats stats = new_stats(0, W, H);
  BkSurface *surface = make_sheet();
  Picture sheet = new_picture(NULL, surface);
  Target target = new_offscreen(NULL, W, H);
  const struct {
    int frame;
    uint32_t kind;
    int a, b, c;
  } events[] = {{40, BK_EV_KEYDOWN, BK_K_UP, 0, 0},     {70, BK_EV_KEYDOWN, BK_K_LEFT, 0, 0},
                {110, BK_EV_KEYDOWN, BK_K_SPACE, 0, 0}, {170, BK_EV_MOUSEDOWN, 1, 700, 300},
                {200, BK_EV_KEYDOWN, BK_K_DOWN, 0, 0},  {210, BK_EV_KEYDOWN, BK_K_RIGHT, 0, 0},
                {220, BK_EV_KEYDOWN, BK_K_SPACE, 0, 0}, {299, BK_EV_KEYDOWN, BK_K_ESCAPE, 0, 0}};
  golden_shot(golden, "sheet", surface);
  for (int i = 1; i <= 300; i++) {
    for (size_t k = 0; k < COUNT(events); k++)
      if (events[k].frame == i) {
        BkInputEvent e = new_event(events[k].kind, events[k].a, events[k].b, events[k].c, 0);
        int go_on = scene_handle(&scene, &e, &stats);
        golden_log(golden, "frame %d: event %u, goes on %s", i, e.kind, go_on ? "yes" : "no");
      }
    scene_step(&scene, 1.0 / 60);
    if (i % 60 == 0) {
      char name[16];
      scene_draw(&scene, &target, NULL, &sheet, i / 60.0);
      put(name, sizeof name, "frame-%03d", i);
      golden_shot_target(golden, name, &target);
      golden_log(golden, "frame %d: at %.3f going %s, size %.1f, %s, cell %u", i, scene.x,
                 scene.dir < 0 ? "left" : "right", scene.size, scene.upside_down ? "upside down" : "upright",
                 walk_frame(&scene));
    }
  }
  free_target(&target);
  bk_surface_free(surface);
  free_scene(&scene);
}

typedef struct {
  Scene scene;
  Stats stats;
  double clock;
  BkFont *font;
  BkSurface *surface;
  Picture sheet;
  long frames;
} App;

static void on_opened(void *user, Win *win) {
  App *app = user;
  app->sheet = new_picture(win->context, app->surface); /* upload once, draw as often as you like */
}

static int on_event(void *user, const BkInputEvent *e, Win *win) {
  App *app = user;
  (void)win;
  return scene_handle(&app->scene, e, &app->stats);
}

static int on_frame(void *user, Win *win) {
  App *app = user;
  Target target = win_target(win);
  char label[80];
  double dt = tick(&app->stats);
  app->clock += dt;
  scene_step(&app->scene, dt);
  scene_draw(&app->scene, &target, win->context, &app->sheet, app->clock);
  text(&target, app->font, stats_label(&app->stats, label, sizeof label), 12, 10, 20, WHITE);
  text(&target, app->font, "Left/Right turn   Up/Down size   Space upside down   click: move   Esc quits", 12, 36, 16,
       rgba(190, 200, 230, 255));
  return app->frames < 0 || app->stats.frames < app->frames;
}

int main(int argc, char **argv) {
  Options o = read_options(argc, argv);
  if (o.out) {
    Golden golden = golden_new(o.out);
    play(&golden);
    golden_close(&golden);
    return 0;
  }
  printf("sprite sheet: %d frames of %dx%d\n", FRAMES, CELL, CELL);
  App app = {new_scene(), new_stats(o.log_stalls, W, H), 0, NULL, make_sheet(), {NULL, NULL}, o.frames};
  check(bk_font_builtin(&app.font), "the built-in font");
  BkWindowOptions options = bk_window_options(W, H);
  Demo demo = {on_event, on_frame, on_opened, NULL, &app, NULL};
  run_demo(&o, "brightkiln sprites", &options, &demo);
  free_picture(&app.sheet);
  bk_surface_free(app.surface);
  free_scene(&app.scene);
  bk_font_free(app.font);
  print_summary(&app.stats);
  return 0;
}

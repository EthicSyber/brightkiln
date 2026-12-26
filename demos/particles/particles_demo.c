/* Particles demo: a fountain, a carried torch, explosions on demand and snow, drawn through a following camera.
 *
 *     cc -O2 -ffp-contract=off -Iinclude demos/particles/particles_demo.c -Ltarget/release -lbrightkiln -lm \
 *        -o particles_demo
 *     ./particles_demo         # software window, callback loop
 *     ./particles_demo --poll  # game-style polling loop instead
 *     ./particles_demo --gpu   # GPU window (built with -DBK_GPU and a library with --features gpu)
 *
 * Carry the torch with the arrows, WASD, the left stick or the d-pad. Space (or the bottom face button) sets off an
 * explosion at the torch and a left click sets one off under the mouse. L switches the torch's flame between local
 * space (the flame moves with the torch) and world space (it leaves a trail), F turns the fountain on and off and N the
 * snow. C turns particle collision on and off. Zoom with = and - (or the shoulder buttons). P reads the preset files
 * again and starts over with them (edit one while the demo runs to tune an effect; a broken file is reported with its
 * line and the old presets stay). T replays everything since the last reset from the same seed and checks that the last
 * frame comes out the same; R resets; Esc quits. --frames N quits after N frames; --log-stalls prints any long pause
 * between frames; --out FOLDER opens no window: it plays particles_demo.txt, a script of keys and clicks, and writes
 * pictures and a log.
 *
 * How it is built: every effect is a BkEmitterConfig, read from a particle preset file in demos/particles/presets/
 * (fountain.txt, flame.txt, sparks.txt, smoke.txt, snow.txt) with bk_emitter_config_load.
 *
 * - The fountain is a BkEmitter of its own, drawn with the frames of a sprite sheet: each droplet plays four (a drop
 *   that flattens into a splash) once over its life, scaled by its size, turned by its angle and tinted by its colour,
 *   which fades from white to clear blue.
 * - The torch's flame is an emitter added to a BkParticleSet; bk_particle_set_emitter gives a view of it inside the
 * set, which the demo moves with the torch every tick and changes its config to switch spaces (the preset's space is
 * only the starting one). The flame and the explosions' sparks are drawn with BK_BLEND_ADD, so they glow where they
 *   overlap.
 * - An explosion is two one-shot effects made with bk_particle_set_spawn: sparks (additive discs) and smoke
 * (see-through squares that grow and drift up). They remove themselves once their particles have died. Each explosion's
 * spark colours replace the preset's, picked with a seeded BkRng.
 * - The snow is a world-space emitter with a wide spawn rectangle, kept just above the camera's view, so the flakes
 * stay where they are in the world as the view scrolls. Behind it, a row of hills is a tile layer drawn through
 *   bk_camera_parallax.
 * - The ground, the fountain's basin, a ledge, a block and a ramp (a segment with no thickness) are shapes in a
 *   BkCollideGrid. The sparks, fountain and snow presets set collision: sparks bounce off them (keeping some speed,
 *   losing some to friction), the fountain's drops splash down and settle in the basin (a low restitution and high
 *   friction), and snowflakes settle where they land. The demo calls bk_emitter_update_grid (and the set's) while
 * collision is on (C) and bk_emitter_update otherwise: then they all fall through. Every particle's move is cast
 * through the grid, so even the fastest sparks never pass through the thin ramp. The HUD counts the hits
 * (bk_emitter_hits).
 * - Everything is drawn through the camera, which maps world to screen, scales with the zoom and keeps inside its
 *   viewport. The same calls draw on a surface and on a GPU canvas.
 *
 * The game runs on a fixed 1/60 s step and keeps every input it read since the last reset. Every random number comes
 * from seeds, so replaying those inputs from the same seeds gives the same particles, bit for bit: T shows that. */
#include "../common/demo_common.h"

enum { W = 960, H = 600, HUD = 44, SEED = 2027, MAX_CLICKS = 8 };
enum { FRAME = 16, DROP = 8 }; /* the hill tiles are 16 x 16, stretched to 32 x 32 cells; the fountain's frames 8 x 8 */
#define STEP (1.0 / 60.0)
static const BkRect VIEWPORT = {0, HUD, W, H - HUD};

#define WORLD_W 2400.0
#define WORLD_H (double)(H - HUD)
#define GROUND 470.0 /* its top */
#define TORCH_W 10.0
#define TORCH_H 30.0
#define TORCH_SPEED 260.0
#define ZOOM_STEP 1.25
#define ZOOM_MIN 0.75
#define ZOOM_MAX 3.0

#define GROUND_COLOR rgba(58, 52, 70, 255)
#define DIM rgba(150, 160, 190, 255)
#define GOLD rgba(255, 220, 90, 255)

/* A point or a direction in the demo's own arithmetic (the library's are floats). */
typedef struct {
  double x, y;
} P;

/* A box's corner and size. */
typedef struct {
  double x, y, w, h;
} Box;

static const Box BASIN = {720, GROUND - 14, 80, 14};                    /* the drops start just above its middle */
static const Box ROCKS[] = {{1000, 380, 160, 16}, {1300, 410, 60, 60}}; /* a ledge and a block */
static const P RAMP[2] = {{1500, GROUND}, {1700, 390}};                 /* a slope, as a segment with no thickness */

static const char DEFAULTS[] =
    "axis move_x (deadzone 0.2) = keys left right, keys a d, pad left_x, pads dpad_left dpad_right\n"
    "axis move_y (deadzone 0.2) = keys up down, keys w s, pad left_y, pads dpad_up dpad_down\n"
    "button explode = key space, pad south\n"
    "button local = key l, pad west\n"
    "button fountain = key f, pad north\n"
    "button snow = key n, pad east\n"
    "button zoom_in = key equals, key kp_plus, pad right_shoulder\n"
    "button zoom_out = key minus, key kp_minus, pad left_shoulder\n"
    "button replay = key t\n"
    "button presets = key p\n"
    "button collide = key c\n"
    "button reset = key r, pad start\n"
    "button quit = key escape\n";

/* The effects, in the order of their preset files. */
enum { FOUNTAIN, FLAME, SPARKS, SMOKE, SNOW, EFFECTS };
static const char *const PRESET_NAMES[EFFECTS] = {"fountain", "flame", "sparks", "smoke", "snow"};

/* Everything one tick reads: the stick, the buttons pressed and the clicks in world coordinates. */
typedef struct {
  double x, y;
  int explode, local, fountain, snow, collide, zoom, click_count;
  BkVec2 clicks[MAX_CLICKS];
} Held;

/* The inputs since the last reset. */
typedef struct {
  Held *ticks;
  size_t count, room;
} Inputs;

/* The live particles of each effect, and how many one-shot emitters are playing. */
typedef struct {
  size_t fire, fountain, snow, sparks, smoke, one_shots;
} Counts;

/* The fountain's frames and the hills' tiles made for a kind of target. */
typedef struct {
  int made;
  BkSpriteSheet drop_cut, hill_cut;
  Picture drops, hills;
} Looks;

/* Everything but the window: the effects, the camera and the torch. */
typedef struct {
  BkActions *ctl;
  BkGamepads *pads; /* NULL for a script */
  BkFont *font;
  BkEmitterConfig presets[EFFECTS];
  BkEmitter *fountain, *snow, *fire; /* fire: a view of the torch's flame inside `glow` */
  BkParticleSet *glow, *smoke;       /* the flame and the sparks, drawn additive; the smoke, drawn see-through */
  BkCamera *cam, *parallax;
  BkSurface *drops, *hill_sheet;
  BkTileLayer *far;
  BkCollideGrid *level;
  Looks looks;
  Lines lines;
  int running, explosions, fountain_on, snow_on, collide_on;
  int click_count;
  BkVec2 clicks[MAX_CLICKS];
  double acc;
  uint64_t ticks, hits, goal; /* goal: the fingerprint a replay should end with */
  Inputs inputs, playback;
  int replaying;
  BkRng rng;
  P torch;
  uint32_t space;
} Play;

static BkVec2 v2(double x, double y) {
  return (BkVec2){(float)x, (float)y};
}

static const char *on(int yes) {
  return yes ? "on" : "off";
}

static const char *space_name(uint32_t space) {
  return space == BK_SPACE_LOCAL ? "local" : "world";
}

static BkCollideShape block(Box b) {
  BkCollideShape s;
  check(bk_collide_rect((float)b.x, (float)b.y, (float)b.w, (float)b.h, &s), "a rectangle");
  return s;
}

/* ---- the effects' presets, the pictures and the level */

/* Reads the files in presets/, beside this one: 1, or 0 with `why` naming the file (and a broken file's line). */
static int load_presets(BkEmitterConfig presets[EFFECTS], char *why, size_t cap) {
  for (int i = 0; i < EFFECTS; i++) {
    char name[64], path[1100], error[300] = "";
    uint32_t bad_line = 0;
    put(name, sizeof name, "presets/%s.txt", PRESET_NAMES[i]);
    beside(__FILE__, name, path, sizeof path);
    if (bk_emitter_config_load(S(path), &bad_line, &presets[i]) == BK_OK) continue;
    bk_last_error_message((uint8_t *)error, sizeof error - 1);
    put(why, cap, "%s.txt: %s", PRESET_NAMES[i], error);
    return 0;
  }
  return 1;
}

/* The fountain's sheet: four 8 x 8 frames in a row, from a round drop to a flat splash. White, so the particles'
 * colours tint it. */
static BkSurface *make_drops(void) {
  static const int SIZES[4][2] = {{4, 6}, {6, 5}, {7, 3}, {8, 2}};
  BkSurface *s = NULL;
  check(bk_surface_new(4 * DROP, DROP, &s), "the drops");
  for (int i = 0; i < 4; i++) {
    int w = SIZES[i][0], h = SIZES[i][1], x = i * DROP + (DROP - w) / 2, y = (DROP - h) / 2;
    bk_draw_rect(s, x, y, w, h, rgba(255, 255, 255, 255));
    bk_draw_rect(s, x, y + h - 1, w, 1, rgba(200, 200, 200, 255)); /* a darker underside */
  }
  return s;
}

static BkSurface *make_hill_sheet(void) {
  const uint32_t far = rgba(40, 52, 90, 255);
  BkSurface *s = NULL;
  check(bk_surface_new(2 * FRAME, FRAME, &s), "the hills' sheet");
  bk_draw_rect(s, 0, 8, 16, 8, far); /* frame 0: a rounded top */
  bk_draw_rect(s, 3, 4, 10, 4, far);
  bk_draw_rect(s, 6, 2, 4, 2, rgba(58, 72, 112, 255));
  bk_draw_rect(s, 16, 0, 16, 16, far); /* frame 1: plain hill */
  return s;
}

/* A row of hills drawn through a parallax camera; wide enough to fill the view at every zoom. */
static BkTileLayer *make_hills(void) {
  BkTileLayer *layer = NULL;
  uint32_t top = 0, hill = 0;
  check(bk_tile_id(0, 0, 0, 0, &top), "a tile id");
  check(bk_tile_id(1, 0, 0, 0, &hill), "a tile id");
  check(bk_tile_layer_new(60, 8, 32, 32, &layer), "the hills");
  bk_tile_layer_set_offset(layer, v2(-400, 200));
  for (int x = 0; x < 60; x++) {
    int h = 3 + (abs(x % 10 - 5) + abs((x * 7 + 2) % 6 - 3)) / 2;
    bk_tile_layer_fill_rect(layer, (uint32_t)x, (uint32_t)(8 - h + 1), 1, (uint32_t)(h - 1), hill);
    bk_tile_layer_set(layer, (uint32_t)x, (uint32_t)(8 - h), top);
  }
  return layer;
}

static void insert(BkCollideGrid *grid, BkCollideShape shape) {
  uint32_t id;
  check(bk_collide_grid_insert(grid, &shape, 0, &id), "a shape of the level");
}

/* The solid things particles meet: the ground, the fountain's basin, the rocks and the ramp, in a grid. */
static BkCollideGrid *level_shapes(void) {
  BkCollideGrid *grid = NULL;
  BkCollideShape ramp;
  check(bk_collide_grid_new(64, &grid), "the level's grid");
  /* The ground is wider than the world, as snow falls past its edges too. */
  insert(grid, block((Box){-1000, GROUND, WORLD_W + 2000, WORLD_H - GROUND}));
  insert(grid, block(BASIN));
  for (size_t i = 0; i < COUNT(ROCKS); i++) insert(grid, block(ROCKS[i]));
  check(bk_collide_segment(v2(RAMP[0].x, RAMP[0].y), v2(RAMP[1].x, RAMP[1].y), &ramp), "the ramp");
  insert(grid, ramp);
  return grid;
}

/* ---- what is there: a fingerprint and counts */

static uint64_t hash_particles(uint64_t h, const BkParticle *particles, size_t n) {
  for (size_t i = 0; i < n; i++) {
    const BkParticle *q = &particles[i];
    const float values[4] = {q->pos.x, q->pos.y, q->size, q->angle};
    uint32_t words[5];
    memcpy(words, values, sizeof values);
    /* A colour is 0xRRGGBBAA; hashed red first. */
    words[4] = q->color >> 24 | (q->color >> 8 & 0xff00) | (q->color << 8 & 0xff0000) | q->color << 24;
    for (int k = 0; k < 5; k++)
      for (int shift = 0; shift < 32; shift += 8) h = (h ^ (words[k] >> shift & 0xff)) * 0x100000001b3u;
  }
  return h;
}

/* Room for `n` particles, kept from call to call (a set or an emitter gives copies of its particles). */
static BkParticle *particle_room(size_t n) {
  static BkParticle *room = NULL;
  static size_t have = 0;
  if (n > have) {
    free(room);
    have = 2 * n;
    room = malloc(have * sizeof *room);
    if (!room) die("out of memory");
  }
  return room;
}

static uint64_t hash_emitter(uint64_t h, const BkEmitter *e) {
  size_t n = 0;
  bk_emitter_count(e, &n);
  BkParticle *room = particle_room(n + 1);
  check(bk_emitter_particles(e, room, n, &n), "an emitter's particles");
  return hash_particles(h, room, n);
}

static uint64_t hash_set(uint64_t h, const BkParticleSet *set) {
  size_t n = 0;
  bk_particle_set_particle_count(set, &n);
  BkParticle *room = particle_room(n + 1);
  check(bk_particle_set_particles(set, room, n, &n), "a set's particles");
  return hash_particles(h, room, n);
}

/* A hash (64-bit FNV-1a) of every particle's position, size, angle and colour: the same frame gives the same number, in
 * Rust and Python too. */
static uint64_t frame_print(const Play *g) {
  uint64_t h = 0xcbf29ce484222325u;
  h = hash_emitter(h, g->fountain);
  h = hash_emitter(h, g->snow);
  h = hash_set(h, g->glow);
  return hash_set(h, g->smoke);
}

static Counts counts(const Play *g) {
  Counts c = {0};
  size_t all = 0, glows = 0, smokes = 0;
  bk_emitter_count(g->fire, &c.fire);
  bk_emitter_count(g->fountain, &c.fountain);
  bk_emitter_count(g->snow, &c.snow);
  bk_particle_set_particle_count(g->glow, &all);
  bk_particle_set_particle_count(g->smoke, &c.smoke);
  bk_particle_set_len(g->glow, &glows);
  bk_particle_set_len(g->smoke, &smokes);
  c.sparks = all - c.fire, c.one_shots = glows - 1 + smokes;
  return c;
}

static size_t total(const Counts *c) {
  return c->fire + c->fountain + c->snow + c->sparks + c->smoke;
}

static size_t counts_text(const Counts *c, const char *gap, char *buf, size_t cap) {
  return put(buf, cap, "fire %zu%sfountain %zu%ssnow %zu%ssparks %zu%ssmoke %zu%sone-shots %zu", c->fire, gap,
             c->fountain, gap, c->snow, gap, c->sparks, gap, c->smoke, gap, c->one_shots);
}

/* ---- setting up */

static BkVec2 flame_spot(const Play *g) {
  return v2(g->torch.x, g->torch.y - TORCH_H / 2 - 2);
}

static BkEmitter *new_emitter(const BkEmitterConfig *config, uint32_t seed, BkVec2 at) {
  BkEmitter *e = NULL;
  check(bk_emitter_new(config, seed, &e), "an emitter");
  check(bk_emitter_set_position(e, at), "an emitter's place");
  check(bk_emitter_start(e), "starting an emitter");
  return e;
}

/* The snow is made just above the camera's view (it is in world space, so made flakes stay put). */
static void move_snow(Play *g) {
  BkAabb seen;
  BkCollideShape s = {.kind = BK_COLLIDE_RECT, .count = 2};
  BkVec2 middle = {0, 0};
  bk_camera_visible_world(g->cam, &seen);
  s.points[0] = seen.min, s.points[1] = seen.max;
  bk_collide_center(&s, &middle);
  bk_emitter_set_position(g->snow, v2(middle.x, seen.min.y - 20.0));
}

static void free_effects(Play *g) {
  if (!g->fountain) return;
  bk_emitter_free(g->fire);
  bk_emitter_free(g->fountain);
  bk_emitter_free(g->snow);
  bk_particle_set_free(g->glow);
  bk_particle_set_free(g->smoke);
}

/* Everything back to the start, from the same seeds. */
static void reset(Play *g, int replaying) {
  BkCollideShape world = block((Box){0, 0, WORLD_W, WORLD_H});
  BkAabb bounds = {world.points[0], world.points[1]};
  BkEmitterConfig fire = g->presets[FLAME];
  uint32_t id = 0;
  free_effects(g);
  g->ticks = g->hits = 0, g->explosions = 0, g->inputs.count = 0;
  bk_rng_init(&g->rng, SEED);
  g->torch = (P){300, 400};
  g->space = BK_SPACE_LOCAL;
  g->fountain_on = g->snow_on = g->collide_on = 1;
  bk_camera_set_bounds(g->cam, &bounds);
  bk_camera_set_dead_zone(g->cam, v2(160, 100));
  bk_camera_set_follow_speed(g->cam, 5);
  bk_camera_set_zoom(g->cam, 1);
  bk_camera_set_center(g->cam, v2(W / 2.0, WORLD_H / 2));
  g->fountain = new_emitter(&g->presets[FOUNTAIN], SEED + 1, v2(BASIN.x + BASIN.w / 2, BASIN.y - 1));
  g->snow = new_emitter(&g->presets[SNOW], SEED + 2, v2(0, 0));
  check(bk_particle_set_new(SEED + 3, &g->glow), "the glow");
  check(bk_particle_set_new(SEED + 4, &g->smoke), "the smoke");
  fire.space = g->space;
  BkEmitter *flame = new_emitter(&fire, SEED + 5, flame_spot(g));
  check(bk_particle_set_add(g->glow, flame, &id), "the flame"); /* the set keeps its own copy... */
  bk_emitter_free(flame);
  /* ...and this is a view of it, to move every tick. */
  check(bk_particle_set_emitter(g->glow, id, &g->fire) == 1 ? BK_OK : BK_ERR_INVALID, "the flame in its set");
  move_snow(g);
  for (int i = 0; i < 240; i++) /* four seconds of snow, so the sky is not empty at the start */
    bk_emitter_update_grid(g->snow, (float)STEP, g->level);
  if (!replaying) {
    g->replaying = 0;
    say(&g->lines, "particles: seed %d", SEED);
  }
}

/* ---- the fixed step */

static uint32_t action(const BkActions *a, const char *name) {
  uint32_t id = 0;
  check(bk_actions_id(a, S(name), &id), name);
  return id;
}

static int pressed(const Play *g, const char *name) {
  return bk_actions_pressed(g->ctl, action(g->ctl, name)) == 1;
}

/* Two one-shot effects; the palette comes from the seeded BkRng, so a replay picks the same ones. */
static void explode(Play *g, BkVec2 at) {
  /* Sparks from hot to clear. */
  const uint32_t palettes[3][3] = {{rgba(255, 250, 200, 255), rgba(255, 200, 60, 255), rgba(255, 80, 20, 0)},
                                   {rgba(220, 240, 255, 255), rgba(120, 180, 255, 255), rgba(60, 60, 255, 0)},
                                   {rgba(230, 255, 200, 255), rgba(120, 255, 90, 255), rgba(20, 140, 40, 0)}};
  BkEmitterConfig sparks = g->presets[SPARKS];
  uint32_t pick = 0, id;
  bk_rng_below(&g->rng, 3, &pick);
  memcpy(sparks.colors, palettes[pick], sizeof palettes[pick]);
  sparks.color_count = 3;
  check(bk_particle_set_spawn(g->smoke, &g->presets[SMOKE], at, &id), "smoke");
  check(bk_particle_set_spawn(g->glow, &sparks, at, &id), "sparks");
  g->explosions++;
}

static void record(Inputs *inputs, const Held *held) {
  if (inputs->count == inputs->room) {
    inputs->room = inputs->room ? 2 * inputs->room : 1024;
    inputs->ticks = realloc(inputs->ticks, inputs->room * sizeof *inputs->ticks);
    if (!inputs->ticks) die("out of memory");
  }
  inputs->ticks[inputs->count++] = *held;
}

/* The same call on the fountain, the snow and the glow. */
static void update_effects(Play *g) {
  const float dt = (float)STEP;
  if (g->collide_on) {
    uint64_t drops = 0, flakes = 0;
    bk_emitter_update_grid(g->fountain, dt, g->level);
    bk_emitter_update_grid(g->snow, dt, g->level);
    bk_particle_set_update_grid(g->glow, dt, g->level); /* the sparks bounce; the flame's preset has no collision */
    bk_emitter_hits(g->fountain, &drops);
    bk_emitter_hits(g->snow, &flakes);
    g->hits = drops + flakes;
  } else { /* nothing collides */
    bk_emitter_update(g->fountain, dt);
    bk_emitter_update(g->snow, dt);
    bk_particle_set_update(g->glow, dt);
  }
  bk_particle_set_update(g->smoke, dt);
}

/* One fixed step, reading only `held`. */
static void game_tick(Play *g, Held held) {
  record(&g->inputs, &held);
  g->ticks++;
  if (held.local) {
    BkEmitterConfig config;
    g->space = g->space == BK_SPACE_LOCAL ? BK_SPACE_WORLD : BK_SPACE_LOCAL;
    bk_emitter_config(g->fire, &config);
    config.space = g->space;
    bk_emitter_set_config(g->fire, &config); /* live particles keep going; new ones follow the new space */
    say(&g->lines, "flame in %s space", space_name(g->space));
  }
  if (held.fountain) {
    g->fountain_on = !g->fountain_on;
    if (g->fountain_on)
      bk_emitter_start(g->fountain);
    else
      bk_emitter_stop(g->fountain);
    say(&g->lines, "fountain %s", on(g->fountain_on));
  }
  if (held.snow) {
    g->snow_on = !g->snow_on;
    if (g->snow_on)
      bk_emitter_start(g->snow);
    else
      bk_emitter_stop(g->snow);
    say(&g->lines, "snow %s", on(g->snow_on));
  }
  if (held.collide) {
    g->collide_on = !g->collide_on;
    say(&g->lines, "collision %s", on(g->collide_on));
  }
  if (held.zoom) {
    float zoom = 1;
    BkVec2 at = {0, 0};
    bk_camera_zoom(g->cam, &zoom);
    bk_camera_world_to_screen(g->cam, v2(g->torch.x, g->torch.y), &at);
    bk_camera_zoom_about(g->cam, at, (float)clampd(zoom * pow(ZOOM_STEP, held.zoom), ZOOM_MIN, ZOOM_MAX));
  }
  g->torch.x = clampd(g->torch.x + held.x * TORCH_SPEED * STEP, TORCH_W / 2, WORLD_W - TORCH_W / 2);
  g->torch.y = clampd(g->torch.y + held.y * TORCH_SPEED * STEP, 60, GROUND - TORCH_H / 2);
  bk_emitter_set_position(g->fire, flame_spot(g)); /* in local space this carries the live flame along */
  if (held.explode) explode(g, flame_spot(g));
  for (int i = 0; i < held.click_count; i++) explode(g, held.clicks[i]);
  bk_camera_follow(g->cam, v2(g->torch.x, g->torch.y));
  bk_camera_update(g->cam, (float)STEP);
  move_snow(g);
  update_effects(g);
}

/* Reads the preset files again and starts over with them; a broken file is reported and the old presets stay. */
static void reload_presets(Play *g) {
  BkEmitterConfig presets[EFFECTS];
  char why[400];
  if (!load_presets(presets, why, sizeof why)) {
    say(&g->lines, "presets not reloaded: %s", why);
    return;
  }
  memcpy(g->presets, presets, sizeof presets);
  reset(g, 0);
  say(&g->lines, "presets reloaded from presets/");
}

static void start_replay(Play *g) {
  if (g->replaying || !g->inputs.count) return;
  g->goal = frame_print(g);
  Inputs spare = g->playback; /* the two lists change places: what was read is played, the other is filled */
  g->playback = g->inputs, g->inputs = spare;
  reset(g, 1);
  g->replaying = 1;
  say(&g->lines, "replaying %zu ticks from seed %d", g->playback.count, SEED);
}

static void finish_replay(Play *g) {
  uint64_t got = frame_print(g);
  g->replaying = 0;
  say(&g->lines, "replay of %zu ticks: %s (%016llx)", g->playback.count,
      got == g->goal ? "the same frame" : "a DIFFERENT frame", (unsigned long long)got);
}

/* Advances by `dt` seconds of real time in whole 1/60 s ticks. */
static void play_step(void *user, double dt) {
  Play *g = user;
  BkGamepadEvent pad;
  float x = 0, y = 0;
  if (g->pads) {
    bk_gamepads_update(g->pads);
    while (bk_gamepads_poll_event(g->pads, &pad) == 1) bk_actions_handle_pad(g->ctl, &pad);
  }
  bk_actions_update(g->ctl);
  if (pressed(g, "quit")) g->running = 0;
  if (pressed(g, "reset")) reset(g, 0);
  if (pressed(g, "presets")) reload_presets(g);
  if (pressed(g, "replay")) start_replay(g);
  bk_actions_value(g->ctl, action(g->ctl, "move_x"), &x);
  bk_actions_value(g->ctl, action(g->ctl, "move_y"), &y);
  Held live = {.x = x,
               .y = y,
               .explode = pressed(g, "explode"),
               .local = pressed(g, "local"),
               .fountain = pressed(g, "fountain"),
               .snow = pressed(g, "snow"),
               .collide = pressed(g, "collide"),
               .zoom = pressed(g, "zoom_in") - pressed(g, "zoom_out"),
               .click_count = g->click_count};
  memcpy(live.clicks, g->clicks, sizeof live.clicks);
  g->click_count = 0;
  g->acc = fmin(g->acc + dt, 0.25);
  while (g->acc >= STEP - 1e-9) {
    g->acc -= STEP;
    game_tick(g, g->replaying ? g->playback.ticks[g->inputs.count] : live); /* a replay ignores live input */
    live = (Held){.x = x, .y = y}; /* a press or a click counts once, in the first tick */
    if (g->replaying && g->inputs.count == g->playback.count) finish_replay(g);
  }
}

/* ---- drawing (the same calls on a surface or a GPU canvas) */

static void draw_box(const Play *g, const Target *t, Box b, uint32_t c) {
  BkCollideShape s = block(b);
  BkRect r = {0, 0, 0, 0};
  bk_camera_world_rect_to_screen(g->cam, (BkAabb){s.points[0], s.points[1]}, &r);
  fill_rect(t, r.x, r.y, r.w, r.h, c);
}

static void draw_hud(const Play *g, const Target *t) {
  char status[400], last[SAID_LINE];
  float zoom = 1;
  Counts c = counts(g);
  bk_camera_zoom(g->cam, &zoom);
  text(t, g->font,
       "move: arrows/WASD   explode: Space/click   flame space: L   fountain: F   snow: N   collide: C   zoom: = -   "
       "replay: T   reset: R   presets: P",
       12, 6, 13, GOLD);
  size_t n = counts_text(&c, "  ", status, sizeof status);
  n += put(status + n, sizeof status - n, "  total %zu  flame %s  zoom %.2f  collision %s (%llu fountain/snow hits)",
           total(&c), space_name(g->space), zoom, on(g->collide_on), (unsigned long long)g->hits);
  if (g->replaying) put(status + n, sizeof status - n, "  REPLAY %zu/%zu", g->inputs.count, g->playback.count);
  text(t, g->font, status, 12, 25, 13, DIM);
  if (!g->lines.count) return;
  put(last, sizeof last, "%s", g->lines.last[g->lines.count - 1]);
  text(t, g->font, cut(last, 80), 12, HUD + 6, 13, rgba(235, 235, 245, 255));
}

static void play_draw(void *user, const Target *t, BkGpuContext *context) {
  Play *g = user;
  Looks *looks = &g->looks;
  BkParticleStyle drops, square, disc, glow;
  BkVec2 a = {0, 0}, b = {0, 0};
  float zoom = 1;
  if (!looks->made) {
    looks->made = 1;
    check(bk_sprite_sheet_init(&looks->drop_cut, 4 * DROP, DROP, DROP, DROP, 0, 0), "the drops' frames");
    check(bk_sprite_sheet_init(&looks->hill_cut, 2 * FRAME, FRAME, FRAME, FRAME, 0, 0), "the hills' frames");
    looks->drops = new_picture(context, g->drops);
    looks->hills = new_picture(context, g->hill_sheet);
  }
  bk_particle_style_init(&drops);
  drops.sheet = &looks->drop_cut, drops.first = 0, drops.frames = 4;
  bk_particle_style_init(&square);
  square.shape = BK_PARTICLE_SQUARE;
  bk_particle_style_init(&disc);
  disc.shape = BK_PARTICLE_DISC;
  glow = disc, glow.blend = BK_BLEND_ADD;
  reset_clip(t);
  fill(t, rgba(12, 12, 20, 255));
  set_clip(t, VIEWPORT.x, VIEWPORT.y, VIEWPORT.w, VIEWPORT.h);
  fill(t, rgba(24, 30, 58, 255));
  bk_camera_parallax(g->parallax, g->cam, 0.4f, 0.4f);
  draw_tiles(t, g->far, &looks->hills, &looks->hill_cut, g->parallax);
  draw_box(g, t, (Box){0, GROUND, WORLD_W, WORLD_H - GROUND}, GROUND_COLOR);
  draw_box(g, t, BASIN, rgba(90, 90, 110, 255));
  for (size_t i = 0; i < COUNT(ROCKS); i++) draw_box(g, t, ROCKS[i], GROUND_COLOR);
  bk_camera_world_to_screen(g->cam, v2(RAMP[0].x, RAMP[0].y), &a);
  bk_camera_world_to_screen(g->cam, v2(RAMP[1].x, RAMP[1].y), &b);
  bk_camera_zoom(g->cam, &zoom);
  int width = half_up(3.0 * zoom);
  line(t, half_up(a.x), half_up(a.y), half_up(b.x), half_up(b.y), width > 2 ? width : 2, rgba(150, 140, 170, 255));
  draw_emitter(t, g->fountain, &drops, &looks->drops, g->cam);
  draw_particle_set(t, g->smoke, &square, NULL, g->cam);
  draw_box(g, t, (Box){g->torch.x - TORCH_W / 2, g->torch.y - TORCH_H / 2, TORCH_W, TORCH_H}, rgba(120, 80, 50, 255));
  draw_particle_set(t, g->glow, &glow, NULL, g->cam);
  draw_emitter(t, g->snow, &disc, NULL, g->cam);
  reset_clip(t);
  draw_hud(g, t);
}

/* ---- the game, for a window or a script */

static int play_handle(void *user, const BkInputEvent *e) {
  Play *g = user;
  if (e->kind == BK_EV_QUIT) g->running = 0;
  if (e->kind == BK_EV_MOUSEDOWN && e->a == 1 && g->click_count < MAX_CLICKS) {
    int inside = e->b >= 0 && e->b < W && e->c >= HUD && e->c < H;
    if (inside) bk_camera_screen_to_world(g->cam, v2(e->b, e->c), &g->clicks[g->click_count++]);
  }
  bk_actions_handle_event(g->ctl, e);
  return g->running;
}

static int play_running(const void *user) {
  return ((const Play *)user)->running;
}

/* Where everything is, for a script's log; the fingerprint stands for every particle. */
static void play_state(void *user, char *line, size_t cap) {
  const Play *g = user;
  BkVec2 center = {0, 0};
  float zoom = 1;
  Counts c = counts(g);
  bk_camera_center(g->cam, &center);
  bk_camera_zoom(g->cam, &zoom);
  size_t n = put(line, cap, "tick %llu: torch %.3f, %.3f, camera %.3f, %.3f zoom %.4f, ", (unsigned long long)g->ticks,
                 g->torch.x, g->torch.y, center.x, center.y, zoom);
  n += counts_text(&c, " ", line + n, cap - n);
  put(line + n, cap - n, ", flame %s, on [%s%s%s], hits %llu, explosions %d, frame %016llx, running: %s",
      space_name(g->space), g->fountain_on ? "f" : "", g->snow_on ? "s" : "", g->collide_on ? "c" : "",
      (unsigned long long)g->hits, g->explosions, (unsigned long long)frame_print(g), g->running ? "yes" : "no");
}

int main(int argc, char **argv) {
  static Play g;
  Options o = read_options(argc, argv);
  Golden golden = {0};
  char why[400];
  g.running = 1, g.lines.keep = 3;
  if (o.out) {
    golden = golden_new(o.out);
    g.lines.golden = &golden;
  }
  if (!load_presets(g.presets, why, sizeof why)) {
    fprintf(stderr, "%s\n", why);
    return 1;
  }
  check(bk_font_builtin(&g.font), "the built-in font");
  check(bk_actions_new(&g.ctl), "the actions");
  check(bk_actions_load(g.ctl, S(DEFAULTS)), "the default bindings");
  check(bk_camera_new(VIEWPORT, &g.cam), "the camera");
  check(bk_camera_new(VIEWPORT, &g.parallax), "the parallax camera");
  g.drops = make_drops(), g.hill_sheet = make_hill_sheet(), g.far = make_hills(), g.level = level_shapes();
  reset(&g, 0);
  Game game = {.user = &g,
               .handle = play_handle,
               .step = play_step,
               .draw = play_draw,
               .running = play_running,
               .state = play_state};
  if (o.out) {
    char script[1024];
    play_script(&golden, beside(__FILE__, "particles_demo.txt", script, sizeof script), &game, W, H);
    golden_close(&golden);
  } else {
    uint32_t count = 0;
    check(bk_gamepads_new(&g.pads), "the gamepads");
    bk_actions_count(g.ctl, &count);
    printf("actions: ");
    for (uint32_t i = 0; i < count; i++) {
      char name[64] = "";
      size_t n = 0;
      bk_actions_name(g.ctl, i, (uint8_t *)name, sizeof name - 1, &n);
      printf("%s%s", i ? ", " : "", name);
    }
    printf("\n");
    BkWindowOptions options = bk_window_options(W, H);
    Stats stats = run_game(&o, "brightkiln particles", &options, &game);
    Counts c = counts(&g);
    printf("ticks: %llu, explosions: %d, particles: %zu\n", (unsigned long long)g.ticks, g.explosions, total(&c));
    print_summary(&stats);
    bk_gamepads_free(g.pads);
  }
  free_picture(&g.looks.drops);
  free_picture(&g.looks.hills);
  bk_surface_free(g.drops);
  bk_surface_free(g.hill_sheet);
  free_effects(&g);
  free(g.inputs.ticks);
  free(g.playback.ticks);
  bk_tile_layer_free(g.far);
  bk_collide_grid_free(g.level);
  bk_camera_free(g.cam);
  bk_camera_free(g.parallax);
  bk_actions_free(g.ctl);
  bk_font_free(g.font);
  return 0;
}

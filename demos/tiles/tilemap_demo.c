/* Camera and tilemap demo: a scrolling platformer drawn from tile layers through a BkCamera.
 *
 *     cc -O2 -ffp-contract=off -Iinclude demos/tiles/tilemap_demo.c -Ltarget/release -lbrightkiln -lm -o tilemap_demo
 *     ./tilemap_demo         # software window, callback loop
 *     ./tilemap_demo --poll  # game-style polling loop instead
 *     ./tilemap_demo --gpu   # GPU window (built with -DBK_GPU and a library with --features gpu)
 *
 * Walk with the arrows, A/D, the left stick or the d-pad; jump with Space, Z or the bottom face button. Zoom with = and
 * - (or the shoulder buttons, or the mouse wheel): the zoom keeps the point under the mouse where it is. P turns pixel
 * snapping on and off, B shows or hides the backgrounds, F1 (or the pad's View/Back button) the debug view (collision
 * rectangles and chunk edges), and a left click names the tile under the mouse. R resets; Esc quits. --frames N quits
 * after N frames; --log-stalls prints any long pause between frames; --out FOLDER opens no window: it plays
 * tilemap_demo.txt, a script of keys and clicks, and writes pictures and a log.
 *
 * Cracked blocks crumble a moment after you stand on them and grow back a few seconds later (once you are out of the
 * way). Three sets of them: a bridge over a bottomless chasm, stepping stones over spikes, and part of a roof that
 * drops you into a hidden attic. Falling out of the level or touching spikes sends you back to the last checkpoint
 * flag, and every crumbled block grows back. A floating ledge near the start leads up to the platforms and over the
 * rooftops.
 *
 * How it is built: the level is a tile layer loaded from tile text (tilemap_level.txt, beside this file), with
 * flipped and turned tiles: grass underneath platforms (flipped top to bottom), grass on walls (quarter turns), corner
 * tiles mirrored four ways and one sign pointing four ways. A background layer (clouds and bushes) is built in code and
 * drawn faded, and cover layers hide the secret room and the attic until the player is inside, when they fade out and
 * are hidden. The tile set's sheet is drawn by the demo, so no image files are needed; its 16 x 16 frames stretch to
 * fill 32 x 32 cells.
 *
 * The camera follows the player with a dead zone and a follow speed, is kept inside the level's bounds, zooms
 * about the mouse with bk_camera_zoom_about, and shakes when the player lands hard or dies (with a fixed seed, so the
 * same inputs give the same shake). Coins are sprites placed with bk_camera_place, which also says which ones are off
 * screen and can be skipped. Behind the level, a far layer of hills is drawn through a camera from bk_camera_parallax
 * at (0.5, 0.5) and distant clouds are placed through another at (0.25, 0.25), so they scroll slower than the level.
 *
 * The level's solid tiles (crumbling blocks included) are kept in a BkPhysicsWorld as static rectangles by a
 * BkTileCollider, which merges them chunk by chunk. When a block crumbles or grows back the demo changes the cell,
 * calls bk_tile_collider_invalidate and bk_tile_collider_sync_world, and only that chunk's rectangles are replaced.
 * While a block is about to fall it shivers by flipping its tile, which leaves the cell just as solid, so the collider
 * needs no rebuild for that. bk_tile_collider_owns tells whether the floor under the player is the level. The player is
 * a kinematic body moved with move-and-slide, and the game runs on a fixed 1/60 s step.
 *
 * Particles add three one-shot effects, each made with bk_particle_set_spawn and gone by itself
 * once its particles have died: dust puffs up from the player's feet on a landing (more the faster the fall), debris
 * tumbles out of a block as it crumbles and bounces on the tiles below (its config has BK_COLLISION_BOUNCE, and the
 * dust set is updated with the level's world), and a collected coin sparkles. Dust and debris are
 * see-through squares; the sparkle is drawn additive, so it glows. The sets are seeded from the demo's seed and made
 * afresh on a reset, so the same inputs give the same particles. */
#include "../common/demo_common.h"

enum {
  W = 960,
  H = 600,
  HUD = 44,
  LAYER_W = 60,
  LAYER_H = 22,
  CELLS = LAYER_W * LAYER_H,
  MAX_COINS = 13,
  MAX_HITS = 32
};
enum { FRAME = 16, TILE = 32 }; /* tile frames in the sheet are 16 x 16 pixels and stretch to fill the 32 x 32 cells */
#define STEP (1.0 / 60.0)
static const BkRect VIEWPORT = {0, HUD, W, H - HUD};

/* Frame numbers (tile id = frame + 1). */
enum { GRASS, DIRT, BRICK, CORNER, SIGN, BUSH, CLOUD, COVER, CRUMBLE, SPIKES, FLAG, HILL_TOP, HILL };
static const uint32_t SOLID[] = {GRASS, DIRT, BRICK, CORNER, CRUMBLE};

#define DIM rgba(150, 160, 190, 255)
#define GOLD rgba(255, 220, 90, 255)
#define HOT rgba(250, 120, 70, 255)

#define RUN 230.0
#define GRAVITY 1500.0
#define FALL_MAX 900.0
#define JUMP 600.0
#define JUMP_CUT 240.0
#define COYOTE 0.08
#define HARD_LANDING 650.0 /* falling faster than this shakes the camera */
#define DUST_SPEED 300.0   /* landing faster than this puffs up dust */
#define PLAYER_W 20.0
#define PLAYER_H 28.0
#define ZOOM_STEP 1.25
#define ZOOM_MIN 0.5
#define ZOOM_MAX 4.0
enum {
  SHAKE_SEED = 2026,
  FADE = 15,          /* a cover's opacity per tick */
  CHUNK = 16,         /* the collider's chunk size in cells */
  CRUMBLE_TICKS = 21, /* a block stood on falls this many ticks later (0.35 s)... */
  REGROW_TICKS = 180, /* ...and grows back this many ticks after that (3 s), once nothing is in the way */
  SHIVER = 3          /* a crumbling block flips its tile every so many ticks */
};

/* A point or a direction in the demo's own arithmetic (the library's are floats). */
typedef struct {
  double x, y;
} P;

/* A box's corner and size. */
typedef struct {
  double x, y, w, h;
} Box;

static const P START = {80, 590};
static const P COINS[MAX_COINS] = {{160, 365},  {380, 460},  {620, 365}, {900, 270},  {1120, 365},
                                   {1280, 430}, {736, 655},  {976, 560}, {1500, 590}, {1600, 590},
                                   {1700, 590}, {1800, 590}, {1776, 336}};
static const P DISTANT_CLOUDS[] = {{-260, -60}, {-40, 10}, {180, -90}, {420, -20}, {640, -70}, {860, 0}, {1080, -50}};

static const char DEFAULTS[] =
    "axis move_x (deadzone 0.2) = keys left right, keys a d, pad left_x, pads dpad_left dpad_right\n"
    "button jump = key space, key z, pad south\n"
    "button zoom_in = key equals, key kp_plus, pad right_shoulder\n"
    "button zoom_out = key minus, key kp_minus, pad left_shoulder\n"
    "button snap = key p\n"
    "button background = key b\n"
    "button debug = key f1, pad back\n"
    "button reset = key r, pad start\n"
    "button quit = key escape\n";

/* A room hidden by a cover layer until the player is inside; x, y, w and h are its cells. */
typedef struct {
  uint32_t x, y, w, h;
  const char *found;
  BkTileLayer *cover;
} Room;

/* What the level's blocks are doing. Each cell: its crumbling block's tile id (0: none), and the ticks left until the
 * block falls and until it grows back. */
typedef struct {
  uint32_t id;
  int crumbling, gone, falling, growing; /* falling, growing: the ticks left while crumbling, while gone */
} Block;

/* The tile set and sprites made for a kind of target. */
typedef struct {
  int made;
  BkSpriteSheet cut;
  Picture sheet, coin, cloud;
} Looks;

/* Everything but the window: the layers, the cameras, the world, the collider and the player. */
typedef struct {
  BkActions *ctl;
  BkGamepads *pads; /* NULL for a script */
  BkFont *font;
  BkPhysicsWorld *world;
  BkCamera *cam, *parallax; /* the parallax camera is filled in again for each backdrop, every frame */
  BkSurface *sheet, *coin_image, *cloud_image;
  Looks looks;
  Lines lines;
  int running, debug, has_mouse, mouse_x, mouse_y;
  double wheel, acc;
  uint64_t ticks;
  BkTileLayer *level, *bg, *far;
  Room rooms[2];
  BkTileCollider *walls;
  BkParticleSet *dust, *sparkle;
  Block blocks[LAYER_W][LAYER_H];
  uint32_t player;
  P vel, checkpoint;
  int grounded, deaths, score, shown, coin_count;
  double coyote;
  P coins[MAX_COINS];
} Play;

static P pt(double x, double y) {
  return (P){x, y};
}

static BkVec2 v2(double x, double y) {
  return (BkVec2){(float)x, (float)y};
}

static BkVec2 v(P p) {
  return v2(p.x, p.y);
}

static P p(BkVec2 a) {
  return pt(a.x, a.y);
}

static const char *on(int yes) {
  return yes ? "on" : "off";
}

static BkCollideShape block(double x, double y, double w, double h) {
  BkCollideShape s;
  check(bk_collide_rect((float)x, (float)y, (float)w, (float)h, &s), "a rectangle");
  return s;
}

static BkCollideShape box_of(BkAabb a) {
  BkCollideShape s = {.kind = BK_COLLIDE_RECT, .count = 2};
  s.points[0] = a.min, s.points[1] = a.max;
  return s;
}

static Box measure(BkVec2 min, BkVec2 max) {
  P a = p(min), b = p(max);
  return (Box){a.x, a.y, b.x - a.x, b.y - a.y};
}

static int overlaps(const BkCollideShape *a, const BkCollideShape *b) {
  return bk_collide_overlaps(a, b) == 1;
}

/* ---- pictures */

static uint32_t tile(uint32_t frame, int flip_x) {
  uint32_t id = 0;
  check(bk_tile_id(frame, flip_x, 0, 0, &id), "a tile id");
  return id;
}

/* The frame of a tile id, or -1 for an empty cell. */
static int frame_of(uint32_t id) {
  uint32_t frame = 0;
  return bk_tile_frame(id, &frame) == 1 ? (int)frame : -1;
}

static void at(BkSurface *s, int frame, int x, int y, int w, int h, uint32_t c) {
  bk_draw_rect(s, frame % 4 * FRAME + x, frame / 4 * FRAME + y, w, h, c);
}

/* The tile set's image: thirteen 16 x 16 frames in a 4 x 4 grid, drawn here. Each tile is lopsided on purpose, so
 * flipped and turned copies look different. */
static BkSurface *make_sheet(void) {
  static const int PEBBLES[][2] = {{2, 3}, {9, 2}, {5, 9}, {12, 11}, {3, 13}};
  static const int CRACKS[][4] = {{3, 2, 1, 6}, {4, 7, 4, 1}, {8, 7, 1, 5}, {12, 3, 1, 4}, {2, 11, 3, 1}};
  const uint32_t brown = rgba(130, 84, 50, 255), dark = rgba(98, 62, 38, 255), green = rgba(70, 170, 70, 255);
  const uint32_t light = rgba(130, 210, 110, 255), mortar = rgba(80, 80, 92, 255), arrow = rgba(240, 200, 70, 255);
  const uint32_t far = rgba(88, 132, 168, 255), seam = rgba(52, 48, 60, 255), red = rgba(230, 70, 80, 255);
  BkSurface *s = NULL;
  check(bk_surface_new(4 * FRAME, 4 * FRAME, &s), "the tile sheet");
  at(s, GRASS, 0, 0, 16, 16, brown); /* grass on top of dirt */
  at(s, GRASS, 0, 0, 16, 5, green);
  for (int x = 1; x <= 11; x += 5) {
    at(s, GRASS, x, 5, 2, 2, green);
    at(s, GRASS, x + 2, 0, 2, 2, light);
  }
  at(s, DIRT, 0, 0, 16, 16, brown);
  for (size_t i = 0; i < COUNT(PEBBLES); i++) at(s, DIRT, PEBBLES[i][0], PEBBLES[i][1], 2, 2, dark);
  at(s, BRICK, 0, 0, 16, 16, rgba(120, 120, 132, 255));
  at(s, BRICK, 0, 0, 16, 1, mortar);
  at(s, BRICK, 0, 8, 16, 1, mortar);
  at(s, BRICK, 4, 1, 1, 7, mortar);
  at(s, BRICK, 12, 9, 1, 7, mortar);
  at(s, CORNER, 0, 0, 16, 16, brown); /* grass along the top and the left: a top-left corner */
  at(s, CORNER, 0, 0, 16, 5, green);
  at(s, CORNER, 0, 0, 5, 16, green);
  at(s, CORNER, 1, 1, 3, 3, light);
  at(s, SIGN, 7, 9, 2, 7, rgba(110, 80, 50, 255)); /* a sign on a post, its arrow pointing right */
  at(s, SIGN, 2, 3, 9, 4, arrow);
  at(s, SIGN, 11, 1, 2, 8, arrow);
  at(s, SIGN, 13, 3, 2, 4, arrow);
  at(s, BUSH, 2, 8, 12, 8, rgba(50, 120, 60, 255));
  at(s, BUSH, 4, 5, 8, 4, rgba(60, 140, 70, 255));
  at(s, CLOUD, 1, 7, 14, 6, rgba(245, 248, 255, 255));
  at(s, CLOUD, 4, 4, 7, 4, rgba(245, 248, 255, 255));
  at(s, COVER, 0, 0, 16, 16, rgba(70, 66, 80, 255));
  at(s, COVER, 0, 0, 16, 1, seam);
  at(s, COVER, 0, 8, 16, 1, seam);
  at(s, CRUMBLE, 0, 0, 16, 16, rgba(150, 112, 78, 255)); /* a cracked block, lopsided so its flips show as a shiver */
  at(s, CRUMBLE, 0, 0, 16, 2, rgba(180, 140, 100, 255));
  for (size_t i = 0; i < COUNT(CRACKS); i++)
    at(s, CRUMBLE, CRACKS[i][0], CRACKS[i][1], CRACKS[i][2], CRACKS[i][3], rgba(92, 64, 44, 255));
  for (int x = 0; x < 16; x += 4) { /* spikes along the bottom half */
    at(s, SPIKES, x + 1, 12, 2, 4, rgba(200, 200, 214, 255));
    at(s, SPIKES, x + 1, 9, 1, 3, rgba(230, 230, 240, 255));
    at(s, SPIKES, x + 2, 9, 1, 3, rgba(150, 150, 166, 255));
  }
  at(s, FLAG, 2, 1, 2, 15, rgba(90, 70, 50, 255)); /* a pole and a pennant */
  at(s, FLAG, 4, 2, 9, 5, red);
  at(s, FLAG, 4, 7, 5, 2, red);
  at(s, HILL_TOP, 0, 8, 16, 8, far); /* a rounded hill top, then plain hill below it */
  at(s, HILL_TOP, 3, 4, 10, 4, far);
  at(s, HILL_TOP, 6, 2, 4, 2, far);
  at(s, HILL_TOP, 6, 2, 4, 1, rgba(104, 150, 182, 255));
  at(s, HILL, 0, 0, 16, 16, far);
  return s;
}

static BkSurface *make_coin(void) {
  BkSurface *s = NULL;
  check(bk_surface_new(12, 12, &s), "the coin");
  bk_draw_circle(s, 6, 6, 6, rgba(230, 170, 40, 255));
  bk_draw_circle(s, 6, 6, 4, GOLD);
  return s;
}

static BkSurface *make_distant_cloud(void) {
  static const int PUFFS[][3] = {{14, 14, 8}, {28, 10, 10}, {44, 12, 9}, {54, 15, 7}};
  const uint32_t c = rgba(214, 230, 246, 255);
  BkSurface *s = NULL;
  check(bk_surface_new(64, 22, &s), "the cloud");
  for (size_t i = 0; i < COUNT(PUFFS); i++) bk_draw_circle(s, PUFFS[i][0], PUFFS[i][1], PUFFS[i][2], c);
  bk_draw_rect(s, 8, 14, 50, 8, c);
  return s;
}

/* ---- the layers */

/* An empty layer the size of the level. */
static BkTileLayer *layer_like_level(void) {
  BkTileLayer *layer = NULL;
  check(bk_tile_layer_new(LAYER_W, LAYER_H, TILE, TILE, &layer), "a tile layer");
  return layer;
}

/* A layer of clouds and bushes the size of the level, drawn behind it at reduced opacity. */
static BkTileLayer *make_background(void) {
  static const uint32_t CLOUDS[][2] = {{4, 3}, {13, 2}, {21, 5}, {33, 3}, {41, 6}, {50, 2}, {56, 4}};
  static const uint32_t BUSHES[] = {2, 7, 15, 30, 31, 44};
  BkTileLayer *bg = layer_like_level();
  for (size_t i = 0; i < COUNT(CLOUDS); i++) {
    bk_tile_layer_set(bg, CLOUDS[i][0], CLOUDS[i][1], tile(CLOUD, 0));
    bk_tile_layer_set(bg, CLOUDS[i][0] + 1, CLOUDS[i][1], tile(CLOUD, 1)); /* the right half: the left half mirrored */
  }
  for (size_t i = 0; i < COUNT(BUSHES); i++) bk_tile_layer_set(bg, BUSHES[i], 18, tile(BUSH, 0));
  bk_tile_layer_set_opacity(bg, 150);
  return bg;
}

/* The far layer: a row of hills, drawn through a parallax camera at half the level's speed. It starts left of world x 0
 * and runs past the level's width, so the hills fill the view at every zoom (a parallax view covers less of the world).
 */
static BkTileLayer *make_hills(void) {
  BkTileLayer *layer = NULL;
  check(bk_tile_layer_new(64, 10, TILE, TILE, &layer), "the hills");
  bk_tile_layer_set_offset(layer, v2(-512, 192));
  for (int x = 0; x < 64; x++) {
    int h = 4 + (abs(x % 12 - 6) + abs((x * 5 + 3) % 8 - 4)) / 3; /* 4 to 7 cells tall, bumpy */
    bk_tile_layer_fill_rect(layer, (uint32_t)x, (uint32_t)(10 - h + 1), 1, (uint32_t)(h - 1), tile(HILL, 0));
    bk_tile_layer_set(layer, (uint32_t)x, (uint32_t)(10 - h), tile(HILL_TOP, 0));
  }
  return layer;
}

static Room make_room(uint32_t x, uint32_t y, uint32_t w, uint32_t h, const char *found) {
  Room r = {x, y, w, h, found, layer_like_level()};
  check(bk_tile_layer_fill_rect(r.cover, x, y, w, h, tile(COVER, 0)), "a cover");
  return r;
}

/* ---- the particles' effects */

/* What the three effects have in common: `burst` particles at once, then nothing. */
static BkEmitterConfig one_burst(uint32_t shape, double a, double b, uint32_t burst) {
  BkEmitterConfig c;
  check(bk_emitter_config_init(&c), "an effect");
  c.shape = shape, c.shape_a = (float)a, c.shape_b = (float)b;
  c.rate = 0, c.burst = burst, c.duration = 0.02f;
  return c;
}

static BkParticleRange range(double lo, double hi) {
  return (BkParticleRange){(float)lo, (float)hi};
}

/* A puff of dust at the feet: more, and faster, the harder the landing. */
static BkEmitterConfig dust_config(double speed) {
  int burst = 6 + (int)((speed - DUST_SPEED) / 25);
  BkEmitterConfig c = one_burst(BK_SPAWN_RECT, PLAYER_W, 2, burst < 30 ? (uint32_t)burst : 30);
  c.direction = 270, c.spread = 150, c.speed = range(30, 40 + speed / 8);
  c.gravity = v2(0, 260), c.drag = 3, c.life = range(0.3, 0.6);
  c.size_start = range(3, 5), c.size_end = range(1, 2);
  c.colors[0] = rgba(214, 200, 176, 210), c.colors[1] = rgba(170, 156, 136, 0), c.color_count = 2;
  return c;
}

/* Bits of a crumbling block, from anywhere in its cell, falling away and bouncing on whatever is below. */
static BkEmitterConfig debris_config(void) {
  BkEmitterConfig c = one_burst(BK_SPAWN_RECT, TILE, TILE, 14);
  c.direction = 270, c.spread = 120, c.speed = range(40, 140);
  c.gravity = v2(0, 900), c.life = range(0.6, 1.0);
  c.size_start = range(4, 7), c.size_end = range(3, 5);
  c.colors[0] = rgba(180, 140, 100, 255), c.colors[1] = rgba(150, 112, 78, 255), c.colors[2] = rgba(92, 64, 44, 0);
  c.color_count = 3;
  c.collision = BK_COLLISION_BOUNCE, c.restitution = 0.35f, c.friction = 0.4f;
  return c;
}

/* A ring of gold glints where a coin was. */
static BkEmitterConfig sparkle_config(void) {
  BkEmitterConfig c = one_burst(BK_SPAWN_RING, 8, 0, 16);
  c.spread = 360, c.speed = range(20, 60), c.drag = 2, c.life = range(0.3, 0.6);
  c.size_start = range(3, 4), c.size_end = range(1, 1);
  c.colors[0] = rgba(255, 245, 170, 255), c.colors[1] = rgba(255, 200, 60, 0), c.color_count = 2;
  return c;
}

static void spawn(BkParticleSet *set, BkEmitterConfig config, BkVec2 where) {
  uint32_t id;
  check(bk_particle_set_spawn(set, &config, where, &id), "an effect");
}

/* ---- setting up */

static P position(const Play *g) {
  BkVec2 a = {0, 0};
  bk_physics_world_position(g->world, g->player, &a);
  return p(a);
}

static BkCollideShape body(const Play *g) {
  BkCollideShape s = {0};
  bk_physics_world_shape(g->world, g->player, &s);
  return s;
}

/* The player's box (its shape is a rectangle). */
static Box body_box(const Play *g) {
  BkCollideShape s = body(g);
  return measure(s.points[0], s.points[1]);
}

static size_t solids(const Play *g) {
  size_t n = 0;
  bk_tile_collider_rects(g->walls, NULL, 0, &n);
  return n;
}

/* Puts the player's centre at (x, y), standing still. */
static void place(Play *g, double x, double y) {
  check(bk_physics_world_set_position(g->world, g->player, v2(x, y)), "the player's place");
  g->vel = pt(0, 0), g->grounded = 0, g->coyote = 0;
}

static void show_backgrounds(Play *g, int shown) {
  bk_tile_layer_set_visible(g->bg, shown);
  bk_tile_layer_set_visible(g->far, shown);
}

/* Brings the world's rectangles up to date with the level's tiles. */
static void sync_walls(Play *g) {
  check(bk_tile_collider_sync_world(g->walls, g->level, g->world, NULL), "the level's rectangles");
}

/* A crumbled or crumbling block is whole again. */
static void grow_back(Play *g, uint32_t x, uint32_t y) {
  Block *b = &g->blocks[x][y];
  b->crumbling = b->gone = 0;
  bk_tile_layer_set(g->level, x, y, b->id);
  bk_tile_collider_invalidate(g->walls, x, y, 1, 1);
}

static void reset(Play *g) {
  BkAabb bounds;
  BkBodyDef def;
  BkCollideShape shape = block(START.x - PLAYER_W / 2, START.y - PLAYER_H / 2, PLAYER_W, PLAYER_H);
  if (g->walls) bk_tile_collider_free(g->walls);
  if (g->dust) bk_particle_set_free(g->dust), bk_particle_set_free(g->sparkle);
  check(bk_physics_world_clear(g->world), "clearing the world"); /* the old collider's bodies go too */
  for (uint32_t x = 0; x < LAYER_W; x++)
    for (uint32_t y = 0; y < LAYER_H; y++) {
      Block *b = &g->blocks[x][y];
      if (b->id) bk_tile_layer_set(g->level, x, y, b->id);
      b->crumbling = b->gone = 0;
    }
  check(bk_tile_collider_new(g->level, BK_TILE_SOLID_FRAMES, SOLID, COUNT(SOLID), CHUNK, &g->walls), "the collider");
  sync_walls(g);
  check(bk_particle_set_new(SHAKE_SEED, &g->dust), "the dust");           /* dust and debris: see-through squares */
  check(bk_particle_set_new(SHAKE_SEED + 1, &g->sparkle), "the sparkle"); /* coin glints: additive discs */
  check(bk_body_def_defaults(&def, BK_BODY_KINEMATIC, &shape), "the player's body");
  check(bk_physics_world_add(g->world, &def, &g->player), "the player");
  g->vel = pt(0, 0), g->grounded = 0, g->coyote = 0;
  g->checkpoint = START, g->deaths = g->score = g->shown = 0;
  g->coin_count = MAX_COINS;
  memcpy(g->coins, COINS, sizeof COINS);
  check(bk_tile_layer_world_bounds(g->level, &bounds), "the level's bounds");
  check(bk_camera_set_bounds(g->cam, &bounds), "the camera's bounds"); /* the view never leaves the level */
  bk_camera_set_dead_zone(g->cam, v2(120, 80));
  bk_camera_set_follow_speed(g->cam, 6);
  bk_camera_set_shake_seed(g->cam, SHAKE_SEED); /* the same inputs give the same shake */
  bk_camera_stop_shake(g->cam);
  bk_camera_set_zoom(g->cam, 1);
  bk_camera_set_pixel_snap(g->cam, 1);
  bk_camera_set_center(g->cam, v(position(g))); /* on the player, at once */
  for (int i = 0; i < 2; i++) {
    bk_tile_layer_set_opacity(g->rooms[i].cover, 255);
    bk_tile_layer_set_visible(g->rooms[i].cover, 1);
  }
  show_backgrounds(g, 1);
  say(&g->lines, "start: %zu solid rectangles from the level's tiles", solids(g));
}

/* ---- the player */

typedef struct {
  BkSlideResult result;
  BkSlideHit hits[MAX_HITS];
  size_t count;
} Slide;

static Slide slide(Play *g, double dx, double dy) {
  Slide s;
  size_t n = 0;
  check(bk_physics_world_move_and_slide(g->world, g->player, v2(dx, dy), NULL, BK_COLLIDE_ALL_LAYERS, &s.result, s.hits,
                                        MAX_HITS, &n),
        "the slide");
  s.count = n < MAX_HITS ? n : MAX_HITS;
  P at = position(g), d = p(s.result.delta);
  check(bk_physics_world_set_position(g->world, g->player, v2(at.x + d.x, at.y + d.y)), "the player's place");
  return s;
}

/* The cells (from x0 and y0 up to but not x1 and y1) that a world box overlaps, inside the level. */
typedef struct {
  int x0, y0, x1, y1;
} Cells;

static Cells cells_touching(Box b) {
  return (Cells){(int)clampd(floor(b.x / TILE), 0, LAYER_W), (int)clampd(floor(b.y / TILE), 0, LAYER_H),
                 (int)clampd(ceil((b.x + b.w) / TILE), 0, LAYER_W), (int)clampd(ceil((b.y + b.h) / TILE), 0, LAYER_H)};
}

/* Starts the crumbling blocks under the player's feet. */
static void stand(Play *g) {
  Box b = body_box(g);
  BkCollideShape feet = block(b.x + 0.5, b.y + b.h, b.w - 1, 1);
  Cells c = cells_touching(measure(feet.points[0], feet.points[1]));
  for (int y = c.y0; y < c.y1; y++)
    for (int x = c.x0; x < c.x1; x++) {
      Block *k = &g->blocks[x][y];
      if (k->id && !k->crumbling && !k->gone) k->crumbling = 1, k->falling = CRUMBLE_TICKS;
    }
}

static BkCollideShape cell_shape(const Play *g, uint32_t x, uint32_t y) {
  BkAabb r;
  check(bk_tile_layer_cell_rect(g->level, x, y, &r) == 1 ? BK_OK : BK_ERR_INVALID, "a cell of the level");
  return box_of(r);
}

/* Counts down the crumbling and fallen blocks; changed cells are invalidated and synced, once per tick. */
static void crumble(Play *g) {
  int changed = 0;
  BkCollideShape me = body(g);
  for (uint32_t x = 0; x < LAYER_W; x++)
    for (uint32_t y = 0; y < LAYER_H; y++) {
      Block *b = &g->blocks[x][y];
      if (!b->crumbling) continue;
      if (--b->falling > 0) {
        /* a shiver: the tile flips, which changes how it looks but not that it is solid, so no invalidate */
        bk_tile_layer_set(g->level, x, y, tile(CRUMBLE, b->falling / SHIVER % 2 == 1));
        continue;
      }
      BkCollideShape cell = cell_shape(g, x, y);
      BkVec2 middle = {0, 0};
      bk_collide_center(&cell, &middle);
      b->crumbling = 0, b->gone = 1, b->growing = REGROW_TICKS;
      bk_tile_layer_set(g->level, x, y, 0);
      bk_tile_collider_invalidate(g->walls, x, y, 1, 1);
      spawn(g->dust, debris_config(), middle);
      changed = 1;
    }
  for (uint32_t x = 0; x < LAYER_W; x++)
    for (uint32_t y = 0; y < LAYER_H; y++) {
      Block *b = &g->blocks[x][y];
      if (!b->gone) continue;
      if (b->growing > 0) b->growing--;
      BkCollideShape cell = cell_shape(g, x, y);
      if (b->growing > 0 || overlaps(&cell, &me)) continue; /* it waits for the player to move away */
      grow_back(g, x, y);
      changed = 1;
    }
  if (changed) sync_walls(g);
}

/* Back to the last checkpoint, with every crumbled block grown back. */
static void die_and_return(Play *g, const char *why) {
  g->deaths++;
  say(&g->lines, "%s! back to the checkpoint", why);
  for (uint32_t x = 0; x < LAYER_W; x++)
    for (uint32_t y = 0; y < LAYER_H; y++)
      if (g->blocks[x][y].crumbling || g->blocks[x][y].gone) grow_back(g, x, y);
  sync_walls(g);
  place(g, g->checkpoint.x, g->checkpoint.y);
  bk_camera_set_center(g->cam, v(g->checkpoint));
  bk_camera_shake(g->cam, 6, 0.3f, 24);
}

/* Falling out of the level or touching spikes means a respawn; a flag is a checkpoint. */
static void hazards(Play *g) {
  BkCollideShape me = body(g);
  BkAabb bounds;
  bk_tile_layer_world_bounds(g->level, &bounds);
  if (me.points[0].y > bounds.max.y) {
    die_and_return(g, "fell into the chasm");
    return;
  }
  Cells c = cells_touching(body_box(g));
  for (int y = c.y0; y < c.y1; y++)
    for (int x = c.x0; x < c.x1; x++) {
      uint32_t id = 0;
      bk_tile_layer_get(g->level, (uint32_t)x, (uint32_t)y, &id);
      BkCollideShape points = block(x * TILE, y * TILE + TILE / 2.0, TILE, TILE / 2.0);
      if (frame_of(id) == SPIKES && overlaps(&points, &me)) {
        die_and_return(g, "ouch, spikes");
        return;
      }
      P spot = {(x + 0.5) * TILE, START.y};
      if (frame_of(id) == FLAG && (spot.x != g->checkpoint.x || spot.y != g->checkpoint.y)) {
        g->checkpoint = spot;
        say(&g->lines, "checkpoint at cell (%d, %d)", x, y);
      }
    }
}

/* A hard landing: the harder, the bigger the shake. */
static void land(Play *g, double speed) {
  double amplitude = fmin(12, (speed - HARD_LANDING) / 25 + 3);
  bk_camera_shake(g->cam, (float)amplitude, 0.35f, 24);
  say(&g->lines, "thump! landed at %.0f px/s, shake %.1f px", speed, amplitude);
}

static void collect(Play *g) {
  BkCollideShape me = body(g);
  int kept = 0;
  for (int i = 0; i < g->coin_count; i++) {
    BkCollideShape coin;
    check(bk_collide_circle(v(g->coins[i]), 6, &coin), "a coin");
    if (overlaps(&me, &coin))
      spawn(g->sparkle, sparkle_config(), v(g->coins[i]));
    else
      g->coins[kept++] = g->coins[i];
  }
  if (kept == g->coin_count) return;
  g->score += g->coin_count - kept;
  g->coin_count = kept;
  say(&g->lines, "coin! %d of %d", g->score, g->score + kept);
}

/* A cover fades out while the player is in its room, then is hidden; it comes back outside. */
static void fade_covers(Play *g) {
  for (int i = 0; i < 2; i++) {
    Room *r = &g->rooms[i];
    BkCollideShape area = block(r->x * TILE, r->y * TILE, r->w * TILE, r->h * TILE);
    uint8_t opacity = 0;
    bk_tile_layer_opacity(r->cover, &opacity);
    int a = opacity + (bk_collide_contains_point(&area, v(position(g))) == 1 ? -FADE : FADE);
    a = a < 0 ? 0 : a > 255 ? 255 : a;
    bk_tile_layer_set_opacity(r->cover, (uint8_t)a);
    if ((bk_tile_layer_visible(r->cover) == 1) != (a > 0)) {
      bk_tile_layer_set_visible(r->cover, a > 0);
      if (a == 0) say(&g->lines, "%s", r->found);
    }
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

static void game_tick(Play *g, int jump, int cut_jump) {
  float move = 0;
  g->ticks++;
  bk_actions_value(g->ctl, action(g->ctl, "move_x"), &move);
  double vx = move * RUN, vy = g->vel.y;
  g->coyote = g->grounded ? COYOTE : fmax(0, g->coyote - STEP);
  if (jump && g->coyote > 0) vy = -JUMP, g->grounded = 0, g->coyote = 0;
  if (cut_jump && vy < -JUMP_CUT) vy = -JUMP_CUT; /* let go early for a short hop */
  vy = fmin(vy + GRAVITY * STEP, FALL_MAX);
  Slide s = slide(g, 0, vy * STEP);
  if (s.result.on_floor && vy > 0) {
    if (!g->grounded && vy > HARD_LANDING) land(g, vy);
    if (!g->grounded && vy > DUST_SPEED) { /* dust from the player's feet */
      Box b = body_box(g);
      spawn(g->dust, dust_config(vy), v2(b.x + b.w / 2, b.y + b.h));
    }
    g->grounded = 1, vy = 0;
    int on_level = 0; /* standing on the level, not on something else */
    for (size_t i = 0; i < s.count; i++) on_level |= bk_tile_collider_owns(g->walls, s.hits[i].id) == 1;
    if (on_level) stand(g);
  } else {
    g->grounded = 0;
  }
  if (s.result.on_ceiling && vy < 0) vy = 0;
  slide(g, vx * STEP, 0);
  g->vel = pt(vx, vy);
  collect(g);
  crumble(g);
  hazards(g);
  fade_covers(g);
  bk_camera_follow(g->cam, v(position(g)));
  bk_camera_update(g->cam, (float)STEP);
  /* debris bounces on the level's tiles (and the player); dust passes through */
  bk_particle_set_update_world(g->dust, (float)STEP, g->world);
  bk_particle_set_update(g->sparkle, (float)STEP);
}

/* Zooms about the mouse when it is over the view, else about the player. */
static void zoom_by(Play *g, double factor) {
  P anchor = {g->mouse_x, g->mouse_y};
  float zoom = 1;
  if (!g->has_mouse || g->mouse_x < 0 || g->mouse_x >= W || g->mouse_y < HUD || g->mouse_y >= H) {
    BkVec2 a = {0, 0};
    bk_camera_world_to_screen(g->cam, v(position(g)), &a);
    anchor = p(a);
  }
  bk_camera_zoom(g->cam, &zoom);
  double z = clampd(zoom * factor, ZOOM_MIN, ZOOM_MAX);
  bk_camera_zoom_about(g->cam, v(anchor), (float)z);
  say(&g->lines, "zoom %.2f about (%.0f, %.0f)", z, anchor.x, anchor.y);
}

/* Advances by `dt` seconds of real time in whole 1/60 s ticks. */
static void play_step(void *user, double dt) {
  Play *g = user;
  BkGamepadEvent pad;
  if (g->pads) {
    bk_gamepads_update(g->pads);
    while (bk_gamepads_poll_event(g->pads, &pad) == 1) bk_actions_handle_pad(g->ctl, &pad);
  }
  bk_actions_update(g->ctl);
  if (pressed(g, "quit")) g->running = 0;
  if (pressed(g, "debug")) {
    g->debug = !g->debug;
    say(&g->lines, "debug view %s", on(g->debug));
  }
  if (pressed(g, "snap")) {
    int snap = bk_camera_pixel_snap(g->cam) != 1;
    bk_camera_set_pixel_snap(g->cam, snap);
    say(&g->lines, "pixel snap %s", on(snap));
  }
  if (pressed(g, "background")) {
    int shown = bk_tile_layer_visible(g->bg) != 1;
    show_backgrounds(g, shown);
    say(&g->lines, "backgrounds %s", shown ? "shown" : "hidden");
  }
  if (pressed(g, "reset")) reset(g);
  double notches = g->wheel + pressed(g, "zoom_in") - pressed(g, "zoom_out");
  g->wheel = 0;
  if (notches != 0) zoom_by(g, pow(ZOOM_STEP, notches));
  int jump = pressed(g, "jump"), cut_jump = bk_actions_released(g->ctl, action(g->ctl, "jump")) == 1;
  g->acc = fmin(g->acc + dt, 0.25);
  while (g->acc >= STEP - 1e-9) {
    g->acc -= STEP;
    game_tick(g, jump, cut_jump);
    jump = cut_jump = 0; /* an edge counts once, in the first tick */
  }
}

/* Names the tile under a screen point. */
static void inspect(Play *g, int sx, int sy) {
  BkCollideShape view = block(VIEWPORT.x, VIEWPORT.y, VIEWPORT.w, VIEWPORT.h);
  BkVec2 where = {0, 0};
  uint32_t x = 0, y = 0, id = 0;
  if (bk_collide_contains_point(&view, v2(sx, sy)) != 1) return;
  bk_camera_screen_to_world(g->cam, v2(sx, sy), &where);
  if (bk_tile_layer_cell_at(g->level, where, &x, &y) != 1) {
    say(&g->lines, "outside the level");
    return;
  }
  bk_tile_layer_get(g->level, x, y, &id);
  if (frame_of(id) < 0) {
    say(&g->lines, "cell (%u, %u): empty", x, y);
    return;
  }
  int plain = !(id & (BK_TILE_FLIP_X | BK_TILE_FLIP_Y | BK_TILE_DIAG));
  say(&g->lines, "cell (%u, %u): id 0x%x, frame %d, flags %s%s%s%s", x, y, id, frame_of(id),
      id & BK_TILE_FLIP_X ? "x" : "", id & BK_TILE_FLIP_Y ? "y" : "", id & BK_TILE_DIAG ? "d" : "",
      plain ? "none" : "");
}

/* ---- drawing (the same calls on a surface or a GPU canvas) */

/* Draws a picture with its middle at a world point, unless it is off screen; gives whether it was drawn. */
static int sprite(const Target *t, const BkCamera *camera, const Picture *picture, uint32_t w, uint32_t h, P where,
                  double scale_x) {
  BkBlitOptions o, placed;
  float x, y;
  check(bk_blit_options_init(&o), "a sprite");
  o.pivot_x = (float)w / 2, o.pivot_y = (float)h / 2, o.scale_x = (float)scale_x;
  if (bk_camera_place(camera, w, h, v(where), &o, &x, &y, &placed) != 1) return 0;
  blit(t, picture, x, y, &placed);
  return 1;
}

static BkRect on_screen(const Play *g, BkCollideShape box) {
  BkRect r = {0, 0, 0, 0};
  bk_camera_world_rect_to_screen(g->cam, (BkAabb){box.points[0], box.points[1]}, &r);
  return r;
}

static void outline(const Play *g, const Target *t, BkCollideShape box, uint32_t c) {
  BkRect r = on_screen(g, box);
  outline_rect(t, r.x, r.y, r.w, r.h, 1, c);
}

static void draw_debug(const Play *g, const Target *t) {
  static BkAabb rects[CELLS];
  BkAabb seen, bounds;
  BkVec2 a, b, center, zone, target;
  size_t n = 0;
  bk_camera_visible_world(g->cam, &seen);
  bk_tile_layer_world_bounds(g->level, &bounds);
  Box w = measure(bounds.min, bounds.max);
  for (double x = CHUNK * TILE; x < w.w; x += CHUNK * TILE) { /* the chunk edges: rectangles never cross them */
    bk_camera_world_to_screen(g->cam, v2(w.x + x, w.y), &a);
    bk_camera_world_to_screen(g->cam, v2(w.x + x, w.y + w.h), &b);
    line(t, half_up(a.x), half_up(a.y), half_up(b.x), half_up(b.y), 1, DIM);
  }
  check(bk_tile_collider_rects(g->walls, rects, CELLS, &n), "the collider's rectangles");
  BkCollideShape view = box_of(seen);
  for (size_t i = 0; i < n; i++) {
    BkCollideShape r = box_of(rects[i]);
    if (overlaps(&r, &view)) outline(g, t, r, HOT);
  }
  bk_camera_center(g->cam, &center);
  bk_camera_dead_zone(g->cam, &zone);
  P c = p(center), d = p(zone);
  outline(g, t, block(c.x - d.x / 2, c.y - d.y / 2, d.x, d.y), GOLD);
  if (bk_camera_target(g->cam, &target) != 1) target = center;
  bk_camera_world_to_screen(g->cam, target, &a);
  circle(t, (int)a.x, (int)a.y, 3, GOLD);
}

static size_t particle_count(const Play *g) {
  size_t a = 0, b = 0;
  bk_particle_set_particle_count(g->dust, &a);
  bk_particle_set_particle_count(g->sparkle, &b);
  return a + b;
}

static void draw_hud(const Play *g, const Target *t) {
  char status[300], last[SAID_LINE];
  BkAabb seen;
  BkVec2 center;
  float zoom = 1;
  uint32_t x0 = 0, y0 = 0, x1 = 0, y1 = 0;
  bk_camera_visible_world(g->cam, &seen);
  bk_camera_center(g->cam, &center);
  bk_camera_zoom(g->cam, &zoom);
  bk_tile_layer_cells_in(g->level, seen, &x0, &y0, &x1, &y1);
  text(t, g->font,
       "move: arrows/A/D   jump: Space/Z   zoom: = - wheel   snap: P   backgrounds: B   debug: F1   inspect: click   "
       "reset: R",
       12, 6, 13, GOLD);
  put(status, sizeof status,
      "zoom %.2f  snap %s  centre (%.0f, %.0f)  cells %ux%u  coins %d/%d (%d on screen)  deaths %d  particles %zu  %s",
      zoom, on(bk_camera_pixel_snap(g->cam) == 1), center.x, center.y, x1 - x0, y1 - y0, g->score,
      g->score + g->coin_count, g->shown, g->deaths, particle_count(g),
      bk_camera_is_shaking(g->cam) == 1 ? "shaking" : "");
  text(t, g->font, status, 12, 25, 13, DIM);
  if (!g->lines.count) return;
  put(last, sizeof last, "%s", g->lines.last[g->lines.count - 1]);
  text(t, g->font, cut(last, 48), W - 330, 25, 13, rgba(235, 235, 245, 255));
}

static void play_draw(void *user, const Target *t, BkGpuContext *context) {
  Play *g = user;
  Looks *looks = &g->looks;
  BkParticleStyle square, disc;
  if (!looks->made) {
    looks->made = 1;
    check(bk_sprite_sheet_init(&looks->cut, 4 * FRAME, 4 * FRAME, FRAME, FRAME, 0, 0), "the tile sheet");
    looks->sheet = new_picture(context, g->sheet);
    looks->coin = new_picture(context, g->coin_image);
    looks->cloud = new_picture(context, g->cloud_image);
  }
  bk_particle_style_init(&square);
  square.shape = BK_PARTICLE_SQUARE;
  bk_particle_style_init(&disc);
  disc.shape = BK_PARTICLE_DISC, disc.blend = BK_BLEND_ADD;
  reset_clip(t);
  fill(t, rgba(14, 16, 26, 255));
  set_clip(t, VIEWPORT.x, VIEWPORT.y, VIEWPORT.w, VIEWPORT.h); /* what the camera shows stays in its viewport */
  fill(t, rgba(110, 170, 230, 255));
  if (bk_tile_layer_visible(g->far) == 1) {
    bk_camera_parallax(g->parallax, g->cam, 0.25f, 0.25f); /* sprites placed through a parallax camera */
    for (size_t i = 0; i < COUNT(DISTANT_CLOUDS); i++)
      sprite(t, g->parallax, &looks->cloud, 64, 22, DISTANT_CLOUDS[i], 1);
    bk_camera_parallax(g->parallax, g->cam, 0.5f, 0.5f); /* the same camera, filled in again */
    draw_tiles(t, g->far, &looks->sheet, &looks->cut, g->parallax);
  }
  draw_tiles(t, g->bg, &looks->sheet, &looks->cut, g->cam);
  draw_tiles(t, g->level, &looks->sheet, &looks->cut, g->cam);
  draw_particle_set(t, g->dust, &square, NULL, g->cam);
  double seconds = (double)g->ticks * STEP;
  g->shown = 0;
  for (int i = 0; i < g->coin_count; i++) { /* sprites: skipped when off screen */
    double spin = fmax(0.15, fabs(cos(seconds * 3 + g->coins[i].x * 0.01)));
    g->shown += sprite(t, g->cam, &looks->coin, 12, 12, g->coins[i], spin);
  }
  BkRect hero = on_screen(g, body(g));
  fill_rect(t, hero.x, hero.y, hero.w, hero.h, rgba(240, 120, 60, 255));
  outline_rect(t, hero.x, hero.y, hero.w, hero.h, 2, rgba(60, 30, 20, 255));
  draw_particle_set(t, g->sparkle, &disc, NULL, g->cam);
  for (int i = 0; i < 2; i++) draw_tiles(t, g->rooms[i].cover, &looks->sheet, &looks->cut, g->cam);
  if (g->debug) draw_debug(g, t);
  reset_clip(t);
  draw_hud(g, t);
}

/* ---- the game, for a window or a script */

static int play_handle(void *user, const BkInputEvent *e) {
  Play *g = user;
  if (e->kind == BK_EV_QUIT) g->running = 0;
  if (e->kind == BK_EV_MOUSEMOTION || e->kind == BK_EV_MOUSEWHEEL)
    g->has_mouse = 1, g->mouse_x = e->a, g->mouse_y = e->b;
  if (e->kind == BK_EV_MOUSEWHEEL) g->wheel += e->fy;
  if (e->kind == BK_EV_MOUSEDOWN && e->a == 1) inspect(g, e->b, e->c);
  bk_actions_handle_event(g->ctl, e);
  return g->running;
}

static int play_running(const void *user) {
  return ((const Play *)user)->running;
}

/* Where everything is, for a script's log. */
static void play_state(void *user, char *line, size_t cap) {
  const Play *g = user;
  P at = position(g);
  BkVec2 center, origin;
  float zoom = 1;
  uint8_t covers[2] = {0, 0};
  bk_camera_center(g->cam, &center);
  bk_camera_origin(g->cam, &origin);
  bk_camera_zoom(g->cam, &zoom);
  for (int i = 0; i < 2; i++) bk_tile_layer_opacity(g->rooms[i].cover, &covers[i]);
  size_t n = put(line, cap, "tick %llu: player %.3f, %.3f moving %.2f, %.2f %s, camera %.3f, %.3f from %.3f, %.3f ",
                 (unsigned long long)g->ticks, at.x, at.y, g->vel.x, g->vel.y,
                 g->grounded ? "on the ground" : "in the air", center.x, center.y, origin.x, origin.y);
  n += put(line + n, cap - n, "zoom %.4f, coins %d, deaths %d, blocks [", zoom, g->score, g->deaths);
  const char *between = "";
  for (int x = 0; x < LAYER_W; x++)
    for (int y = 0; y < LAYER_H; y++) {
      const Block *b = &g->blocks[x][y];
      if (!b->crumbling && !b->gone) continue;
      n += put(line + n, cap - n, "%s%d,%d:%d", between, x, y, b->crumbling ? b->falling : b->growing);
      between = " ";
    }
  put(line + n, cap - n, "], covers %d, %d, particles %zu, solids %zu, running: %s", covers[0], covers[1],
      particle_count(g), solids(g), g->running ? "yes" : "no");
}

/* The script's own word, `place X Y`: puts the player there, and the camera with it. */
static int play_word(void *user, const char *word, const char *rest) {
  Play *g = user;
  char *end;
  if (strcmp(word, "place") != 0) return 0;
  double x = strtod(rest, &end), y = strtod(end, NULL);
  place(g, x, y);
  bk_camera_set_center(g->cam, v(position(g)));
  return 1;
}

static void open_level(Play *g) {
  char path[1024];
  uint32_t line = 0, w = 0, h = 0;
  float tw = 0, th = 0;
  beside(__FILE__, "tilemap_level.txt", path, sizeof path);
  if (bk_tile_layer_load(S(path), &line, &g->level) != BK_OK) {
    if (line) fprintf(stderr, "tilemap_level.txt, line %u\n", line);
    die("the level");
  }
  bk_tile_layer_size(g->level, &w, &h);
  bk_tile_layer_tile_size(g->level, &tw, &th);
  if (w != LAYER_W || h != LAYER_H || tw != TILE || th != TILE) die("the level is not 60 x 22 cells of 32");
  say(&g->lines, "level: %ux%u cells of %.0f", w, h, tw);
  for (uint32_t x = 0; x < LAYER_W; x++)
    for (uint32_t y = 0; y < LAYER_H; y++) {
      uint32_t id = 0;
      bk_tile_layer_get(g->level, x, y, &id);
      if (frame_of(id) == CRUMBLE) g->blocks[x][y].id = id;
    }
}

int main(int argc, char **argv) {
  static Play g;
  Options o = read_options(argc, argv);
  Golden golden = {0};
  g.running = 1, g.lines.keep = 3;
  if (o.out) {
    golden = golden_new(o.out);
    g.lines.golden = &golden;
  }
  check(bk_font_builtin(&g.font), "the built-in font");
  check(bk_actions_new(&g.ctl), "the actions");
  check(bk_actions_load(g.ctl, S(DEFAULTS)), "the default bindings");
  check(bk_physics_world_new(128, &g.world), "the world");
  check(bk_camera_new(VIEWPORT, &g.cam), "the camera");
  check(bk_camera_new(VIEWPORT, &g.parallax), "the parallax camera");
  g.sheet = make_sheet(), g.coin_image = make_coin(), g.cloud_image = make_distant_cloud();
  open_level(&g);
  g.bg = make_background(), g.far = make_hills();
  g.rooms[0] = make_room(46, 12, 13, 7, "found the secret room");
  g.rooms[1] = make_room(50, 9, 8, 2, "found the hidden attic"); /* under the crumbling part of the roof */
  reset(&g);
  Game game = {.user = &g,
               .handle = play_handle,
               .step = play_step,
               .draw = play_draw,
               .running = play_running,
               .state = play_state,
               .word = play_word};
  if (o.out) {
    char script[1024];
    play_script(&golden, beside(__FILE__, "tilemap_demo.txt", script, sizeof script), &game, W, H);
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
    Stats stats = run_game(&o, "brightkiln tilemap", &options, &game);
    printf("ticks: %llu, coins: %d\n", (unsigned long long)g.ticks, g.score);
    print_summary(&stats);
    bk_gamepads_free(g.pads);
  }
  free_picture(&g.looks.sheet);
  free_picture(&g.looks.coin);
  free_picture(&g.looks.cloud);
  bk_surface_free(g.sheet);
  bk_surface_free(g.coin_image);
  bk_surface_free(g.cloud_image);
  for (int i = 0; i < 2; i++) bk_tile_layer_free(g.rooms[i].cover);
  bk_tile_layer_free(g.level);
  bk_tile_layer_free(g.bg);
  bk_tile_layer_free(g.far);
  bk_tile_collider_free(g.walls);
  bk_particle_set_free(g.dust);
  bk_particle_set_free(g.sparkle);
  bk_camera_free(g.cam);
  bk_camera_free(g.parallax);
  bk_physics_world_free(g.world);
  bk_actions_free(g.ctl);
  bk_font_free(g.font);
  return 0;
}

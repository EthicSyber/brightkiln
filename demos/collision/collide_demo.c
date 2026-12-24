/* Collision and physics demo: a platformer and a top-down room in a BkPhysicsWorld, with a debug view.
 *
 *     cc -O2 -ffp-contract=off -Iinclude demos/collision/collide_demo.c -Ltarget/release -lbrightkiln -lm -o
 * collide_demo
 *     ./collide_demo             # software window, callback loop, platformer
 *     ./collide_demo --poll      # game-style polling loop instead
 *     ./collide_demo --gpu       # GPU window (built with -DBK_GPU and a library with --features gpu)
 *     ./collide_demo --top-down  # start in the top-down room
 *
 * Platformer: walk with the arrows, A/D, the left stick or the d-pad; jump with Space, Z or the bottom face button; the
 * 30 degree slope can be climbed, the 60 degree one cannot; the low block is a ceiling; ride the moving platform.
 * Top-down: move in eight directions and slide along walls, round pillars and angled blocks, and through the corridor.
 * In both: fire a bullet (a swept cast) with X or the left face button; the mouse casts a ray from the player; F1 or
 * the pad's View/Back button turns the debug view on and off; Tab or Menu/Start switches between the two; R resets; Esc
 * quits. --frames N quits after N frames; --log-stalls prints any long pause between frames; --out FOLDER opens no
 * window: it plays collide_demo.txt, a script of keys and clicks, and writes pictures and a log.
 * Physics: B or the right face button drops a crate or a ball (in turn) that falls, bounces and stacks; walk into them
 * to push them, shoot them to knock them about. Collect the coins: they are sensors, which report the player touching
 * them but push nothing.
 *
 * How it is built: the level is static bodies (the moving platform a kinematic one) in a world, and crates and balls
 * are dynamic bodies. The player is a kinematic body moved with move-and-slide, as a character should be, then given
 * the velocity of that move so the world's solver pushes the crates it walks into. Layers keep things apart: the
 * player's slide only sees the level layer, so it walks through crates and coins; coins only notice the player; bullets
 * see the level and crates, not coins or the player.
 *
 * The debug view shows the grid cells in use, every shape's outline (gold while the player touches it), contacts
 * between overlapping level shapes (normal arrow and depth), the world's contacts between bodies (blue arrows), what
 * the player's last move hit (point and normal), the ray and the bullets' hits, and the player's floor, wall and
 * ceiling flags. The game runs on a fixed 1/60 s step, so the same inputs give the same game. */
#include "../common/demo_common.h"

enum { W = 960, H = 600, CELL = 64, MAX_LEVEL = 16, COINS = 5, MAX_DROPPED = 24, MAX_BULLETS = 8, MAX_SPARKS = 64 };
enum { MAX_IDS = 128, MAX_HITS = 32, MAX_FOUND = 256 };

#define STEP (1.0 / 60.0)
#define BG rgba(14, 16, 26, 255)
#define DIM rgba(140, 150, 180, 255)
#define GOLD rgba(255, 220, 90, 255)
#define HOT rgba(250, 120, 70, 255)

/* What each body is, kept as its number of yours (BkBodyDef's user_data). */
enum { SOLID = 1, PLATFORM, ROCK, PLAYER, CRATE, BALL, COIN };
/* Collision layers (one bit each): who meets whom is decided by each body's layer and mask. */
enum { LEVEL = 1, HERO = 2, CRATES = 4, PICKUPS = 8 };
enum { PLATFORMER, TOP_DOWN };
static const char *const MODES[] = {"platformer", "topdown"};

/* Platformer tuning, in pixels and seconds. */
#define RUN 260.0
#define GRAVITY 1500.0
#define FALL_MAX 900.0
#define JUMP 640.0
#define JUMP_CUT 260.0
#define COYOTE 0.08
#define SNAP 8.0
#define WALK 240.0 /* top-down speed */
#define BULLET_SPEED 900.0
#define BULLET_R 4
#define BULLET_LIFE 1.5
#define BULLET_PUSH 260.0 /* the speed a bullet knocks into a crate or ball */
#define DROP_SIZE 14.0
#define TOP_DOWN_DRAG 0.94

static const char DEFAULTS[] =
    "axis move_x (deadzone 0.2) = keys left right, keys a d, pad left_x, pads dpad_left dpad_right\n"
    "axis move_y (deadzone 0.2) = keys up down, keys w s, pad left_y, pads dpad_up dpad_down\n"
    "button jump = key space, key z, pad south\n"
    "button fire = key x, mouse left, pad west\n"
    "button drop = key b, pad east\n"
    "button debug = key f1, pad back\n"
    "button mode = key tab, pad start\n"
    "button reset = key r, pad north\n"
    "button quit = key escape\n";

/* A point or a direction in the demo's own arithmetic (the library's are floats). */
typedef struct {
  double x, y;
} P;

typedef struct {
  P at, velocity;
  double life;
} Bullet;

/* Where a bullet hit, the surface's normal and how long the mark still shows. */
typedef struct {
  P at, normal;
  double life;
} Spark;

/* The actions of a tick, pressed since the last one. */
typedef struct {
  int jump, cut, fire, drop;
} Edges;

/* The player and what its last move touched. */
typedef struct {
  uint32_t id, ground_id; /* ground_id: 0 for none */
  P vel, facing;
  int grounded, on_floor, on_wall, on_ceiling, has_normal;
  double coyote;
  BkVec2 floor_normal;
  BkSlideHit hits[MAX_HITS];
  size_t hit_count;
  uint32_t touching[MAX_HITS];
  size_t touching_count;
} Hero;

/* Everything but the window: the world, the player, bullets and the debug view. */
typedef struct {
  BkActions *ctl;
  BkGamepads *pads; /* NULL for a script */
  BkFont *font;
  BkPhysicsWorld *world;
  Lines lines;
  int running, debug, has_mouse, mode, score;
  P mouse;
  double acc;
  uint64_t ticks;
  uint32_t level[MAX_LEVEL], platform;
  size_t level_count;
  double plat_t;
  P plat_delta;
  Hero player;
  uint32_t coins[COINS], dropped[MAX_DROPPED];
  int coin_count, dropped_count;
  uint32_t drops;
  Bullet bullets[MAX_BULLETS];
  int bullet_count;
  Spark sparks[MAX_SPARKS];
  int spark_count;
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

static uint32_t fill_of(uint64_t kind) {
  switch (kind) {
    case SOLID: return rgba(56, 66, 96, 255);
    case PLATFORM: return rgba(60, 130, 120, 255);
    case ROCK: return rgba(110, 90, 120, 255);
    case PLAYER: return rgba(240, 170, 60, 255);
    case CRATE: return rgba(170, 110, 60, 255);
    case BALL: return rgba(90, 170, 220, 255);
    default: return GOLD;
  }
}

/* ---- shapes */

static BkCollideShape box(double x, double y, double w, double h) {
  BkCollideShape s;
  check(bk_collide_rect((float)x, (float)y, (float)w, (float)h, &s), "a rectangle");
  return s;
}

static BkCollideShape disc(double x, double y, double r) {
  BkCollideShape s;
  check(bk_collide_circle(v2(x, y), (float)r, &s), "a circle");
  return s;
}

static BkCollideShape beam(double x0, double y0, double x1, double y1) {
  BkCollideShape s;
  check(bk_collide_segment(v2(x0, y0), v2(x1, y1), &s), "a segment");
  return s;
}

static BkCollideShape quad(double x0, double y0, double x1, double y1, double x2, double y2, double x3, double y3) {
  BkVec2 points[4] = {v2(x0, y0), v2(x1, y1), v2(x2, y2), v2(x3, y3)};
  BkCollideShape s;
  check(bk_collide_polygon(points, 4, &s), "a polygon");
  return s;
}

static BkCollideShape hexagon(double x, double y, double radius, double degrees) {
  BkCollideShape s;
  check(bk_collide_regular(v2(x, y), (float)radius, 6, (float)degrees, &s), "a regular polygon");
  return s;
}

/* A body of this kind and shape, with the defaults for the rest. */
static BkBodyDef new_body(uint32_t kind, BkCollideShape shape) {
  BkBodyDef def;
  check(bk_body_def_defaults(&def, kind, &shape), "a body's description");
  return def;
}

/* Adds a body of the level: static, or for the moving platform kinematic: it moves by the velocity we give it and
 * carries (and shoves) crates, but nothing pushes it back. */
static void add_level(Play *g, BkCollideShape shape, uint64_t kind) {
  BkBodyDef def = new_body(kind == PLATFORM ? BK_BODY_KINEMATIC : BK_BODY_STATIC, shape);
  def.layer = LEVEL, def.user_data = kind;
  if (g->level_count == MAX_LEVEL) die("the level has more shapes than MAX_LEVEL");
  check(bk_physics_world_add(g->world, &def, &g->level[g->level_count++]), "a body of the level");
}

/* The moving platform comes first. */
static void platformer_level(Play *g) {
  add_level(g, box(180, 330, 110, 18), PLATFORM);
  add_level(g, box(0, 540, 960, 60), SOLID);                         /* ground */
  add_level(g, box(0, 0, 20, 540), SOLID);                           /* left wall */
  add_level(g, box(940, 0, 20, 540), SOLID);                         /* right wall */
  add_level(g, box(60, 430, 140, 18), SOLID);                        /* ledge */
  add_level(g, box(300, 430, 160, 20), SOLID);                       /* low block: a ceiling for whoever is under it */
  add_level(g, quad(560, 540, 733, 440, 813, 440, 813, 540), SOLID); /* 30 degree slope and a plateau */
  add_level(g, quad(850, 540, 908, 440, 940, 440, 940, 540), SOLID); /* 60 degree slope: too steep */
  add_level(g, disc(380, 410, 22), ROCK);                            /* sunk into the low block: a contact with depth */
  add_level(g, hexagon(520, 250, 30, 15), ROCK);
  add_level(g, beam(600, 200, 760, 250), SOLID); /* a beam with no thickness */
}

static void topdown_level(Play *g) {
  BkCollideShape angled;
  check(bk_collide_rotated_rect(v2(480, 300), v2(120, 40), 30, &angled), "a turned rectangle");
  add_level(g, box(600, 150, 60, 60), PLATFORM); /* the moving block */
  add_level(g, box(0, 0, 960, 20), SOLID);
  add_level(g, box(0, 580, 960, 20), SOLID);
  add_level(g, box(0, 20, 20, 560), SOLID); /* the side walls only touch the others: contacts of depth 0 */
  add_level(g, box(940, 20, 20, 560), SOLID);
  add_level(g, disc(250, 180, 34), ROCK);
  add_level(g, disc(330, 420, 26), ROCK);
  add_level(g, angled, SOLID);
  add_level(g, hexagon(270, 430, 40, 0), ROCK); /* sunk into the pillar beside it */
  add_level(g, box(720, 260, 220, 40), SOLID);  /* the corridor: these two walls, 44 px apart */
  add_level(g, box(720, 344, 220, 40), SOLID);
  add_level(g, quad(560, 470, 660, 430, 700, 520, 600, 560), SOLID);
  add_level(g, beam(80, 80, 200, 120), SOLID);
}

/* Where the coins are: in the open, each reachable. */
static const double COIN_PLACES[2][COINS][2] = {
    {{130, 400}, {250, 290}, {690, 410}, {924, 410}, {680, 190}},
    {{150, 300}, {450, 150}, {830, 322}, {450, 500}, {820, 500}},
};

/* ---- the world, a body at a time */

static P position(const Play *g, uint32_t id) {
  BkVec2 at = {0, 0};
  bk_physics_world_position(g->world, id, &at);
  return p(at);
}

static void set_position(Play *g, uint32_t id, P at) {
  check(bk_physics_world_set_position(g->world, id, v(at)), "a body's position");
}

static void set_velocity(Play *g, uint32_t id, double x, double y) {
  check(bk_physics_world_set_velocity(g->world, id, v2(x, y)), "a body's velocity");
}

static BkCollideShape shape_of(const Play *g, uint32_t id) {
  BkCollideShape s = {0};
  bk_physics_world_shape(g->world, id, &s);
  return s;
}

static size_t body_ids(const Play *g, uint32_t ids[MAX_IDS]) {
  size_t n = 0;
  check(bk_physics_world_ids(g->world, ids, MAX_IDS, &n), "the bodies");
  return n < MAX_IDS ? n : MAX_IDS;
}

static size_t body_count(const Play *g) {
  size_t n = 0;
  bk_physics_world_len(g->world, &n);
  return n;
}

static P center(const Play *g) {
  BkCollideShape s = shape_of(g, g->player.id);
  BkVec2 at = {0, 0};
  bk_collide_center(&s, &at);
  return p(at);
}

static void move_player(Play *g, double dx, double dy) {
  P at = position(g, g->player.id);
  set_position(g, g->player.id, pt(at.x + dx, at.y + dy));
}

static void touch(Hero *h, uint32_t id) {
  for (size_t i = 0; i < h->touching_count; i++)
    if (h->touching[i] == id) return;
  if (h->touching_count < MAX_HITS) h->touching[h->touching_count++] = id;
}

static int touched(const Hero *h, uint32_t id) {
  for (size_t i = 0; i < h->touching_count; i++)
    if (h->touching[i] == id) return 1;
  return 0;
}

/* ---- setting up */

static void load(Play *g, int mode) {
  BkCollideShape shape;
  BkBodyDef def;
  g->mode = mode;
  check(bk_physics_world_clear(g->world),
        "clearing the world"); /* ids keep counting up: an old id never names a new body */
  bk_physics_world_set_gravity(g->world, v2(0, mode == PLATFORMER ? 980 : 0)); /* seen from above nothing falls */
  g->level_count = 0;
  if (mode == PLATFORMER)
    platformer_level(g);
  else
    topdown_level(g);
  g->platform = g->level[0], g->plat_t = 0, g->plat_delta = pt(0, 0);
  /* The player is kinematic too: moved by move-and-slide, never by the solver. It is on its own layer and meets
   * everything (crates and coins see it), but its slide asks only for LEVEL, so it walks through crates. */
  shape = mode == PLATFORMER ? box(288, 480, 24, 36) : disc(90, 300, 14);
  def = new_body(BK_BODY_KINEMATIC, shape);
  def.layer = HERO, def.user_data = PLAYER;
  memset(&g->player, 0, sizeof g->player);
  g->player.facing = pt(1, 0);
  check(bk_physics_world_add(g->world, &def, &g->player.id), "the player");
  /* Coins are sensors on their own layer that only notice the player: they report it touching and push nothing. */
  for (int i = 0; i < COINS; i++) {
    shape = disc(COIN_PLACES[mode][i][0], COIN_PLACES[mode][i][1], 10);
    def = new_body(BK_BODY_STATIC, shape);
    def.sensor = 1, def.layer = PICKUPS, def.mask = HERO, def.user_data = COIN;
    check(bk_physics_world_add(g->world, &def, &g->coins[i]), "a coin");
  }
  g->coin_count = COINS, g->score = 0, g->dropped_count = 0, g->drops = 0, g->bullet_count = 0, g->spark_count = 0;
  say(&g->lines, "mode: %s", MODES[mode]);
}

/* ---- the player */

/* One move and slide of the player against the level only, remembering what it hit; the body is moved here, not by the
 * slide. `*first` is where its hits begin among the player's. */
static BkSlideResult slide(Play *g, double dx, double dy, size_t *first) {
  Hero *h = &g->player;
  BkSlideResult r;
  size_t n = 0, room = MAX_HITS - h->hit_count;
  *first = h->hit_count;
  check(bk_physics_world_move_and_slide(g->world, h->id, v2(dx, dy), NULL, LEVEL, &r, h->hits + *first, room, &n),
        "the slide");
  h->hit_count += n < room ? n : room;
  for (size_t i = *first; i < h->hit_count; i++) touch(h, h->hits[i].id);
  move_player(g, r.delta.x, r.delta.y);
  return r;
}

/* What the player would meet of the level, moved by (dx, dy): 1 with `*id` and `*hit`, or 0. */
static int player_cast(const Play *g, double dx, double dy, uint32_t *id, BkCollideCastHit *hit) {
  BkCollideShape s = shape_of(g, g->player.id);
  return bk_physics_world_cast(g->world, &s, v2(dx, dy), g->player.id, LEVEL, id, hit) == 1;
}

/* Moves the player along (dx, dy) until it would touch something, without sliding. */
static void stop_at(Play *g, double dx, double dy) {
  uint32_t id;
  BkCollideCastHit hit;
  if (!player_cast(g, dx, dy, &id, &hit)) {
    move_player(g, dx, dy);
    return;
  }
  double n = length(dx, dy), t = n > 0 ? fmax(0, hit.t - 0.01 / n) : 0;
  move_player(g, dx * t, dy * t);
  touch(&g->player, id);
}

static uint32_t action(const BkActions *a, const char *name) {
  uint32_t id = 0;
  check(bk_actions_id(a, S(name), &id), name);
  return id;
}

static int pressed(const Play *g, const char *name) {
  return bk_actions_pressed(g->ctl, action(g->ctl, name)) == 1;
}

static void tick_platformer(Play *g, int jump, int cut_jump) {
  Hero *h = &g->player;
  float mx = 0;
  size_t first;
  bk_actions_value(g->ctl, action(g->ctl, "move_x"), &mx);
  double vx = mx * RUN, vy = h->vel.y;
  if (vx != 0) h->facing = pt(vx > 0 ? 1 : -1, 0);
  if (h->grounded && h->ground_id == g->platform && (g->plat_delta.x != 0 || g->plat_delta.y != 0))
    slide(g, g->plat_delta.x, g->plat_delta.y, &first); /* ride the platform (a wall in the way stops the ride) */
  h->coyote = h->grounded ? COYOTE : fmax(0, h->coyote - STEP);
  if (jump && h->coyote > 0) {
    vy = -JUMP, h->grounded = 0, h->coyote = 0;
    say(&g->lines, "jump");
  }
  if (cut_jump && vy < -JUMP_CUT) vy = -JUMP_CUT; /* let go early for a short hop */
  int on_floor = 0, ceiling = 0, wall = 0, has_normal = 0;
  BkVec2 normal = {0, 0};
  if (!h->grounded) {
    /* In the air, the fall moves on its own, so on a slope too steep to stand on it slides down the slope. */
    BkVec2 kept = {0, 0};
    vy = fmin(vy + GRAVITY * STEP, FALL_MAX);
    BkSlideResult r = slide(g, 0, vy * STEP, &first);
    bk_collide_clip(h->hits + first, h->hit_count - first, v2(0, vy), &kept);
    vy = kept.y;
    on_floor = r.on_floor != 0, ceiling = r.on_ceiling != 0, wall = r.on_wall != 0;
    has_normal = r.has_floor_normal != 0, normal = r.floor_normal;
    if (on_floor && vy >= 0) {
      h->grounded = 1, vy = 0, h->ground_id = 0;
      for (size_t i = first; i < h->hit_count && !h->ground_id; i++)
        if (h->hits[i].normal.x == normal.x && h->hits[i].normal.y == normal.y) h->ground_id = h->hits[i].id;
    }
    if (ceiling) say(&g->lines, "bumped a ceiling");
  }
  /* The walk: a slide may carry the player up a slope it counts as floor; up anything steeper it stops dead. */
  BkCollideShape before = shape_of(g, h->id);
  BkSlideResult r = slide(g, vx * STEP, 0, &first);
  if (r.delta.y < 0 && !r.on_floor) {
    check(bk_physics_world_set_shape(g->world, h->id, &before), "the player's shape");
    stop_at(g, vx * STEP, 0);
  }
  wall = wall || r.on_wall;
  if (h->grounded) {
    /* Keep to the ground: a cast straight down, so standing on a slope never creeps down it, and walking down one
     * follows it. */
    double floor_cos = cos(45.0 * (DEMO_PI / 180.0)); /* the slide's default floor_max_angle */
    uint32_t id = 0;
    BkCollideCastHit below;
    if (player_cast(g, 0, SNAP, &id, &below) && below.normal.y <= -floor_cos && !below.start_overlap) {
      move_player(g, 0, fmax(0, SNAP * below.t - 0.01));
      on_floor = 1, has_normal = 1, normal = below.normal, h->ground_id = id;
      touch(h, id);
      vy = 0;
    } else {
      h->grounded = 0, on_floor = 0, has_normal = 0; /* walked off an edge */
    }
  }
  h->vel = pt(vx, vy);
  h->on_floor = on_floor, h->on_wall = wall, h->on_ceiling = ceiling, h->has_normal = has_normal,
  h->floor_normal = normal;
}

static void tick_topdown(Play *g) {
  Hero *h = &g->player;
  float x = 0, y = 0;
  size_t first;
  bk_actions_vector(g->ctl, action(g->ctl, "move_x"), action(g->ctl, "move_y"), &x, &y);
  double mx = x, my = y, n = length(mx, my);
  if (n > 0) h->facing = pt(mx / n, my / n);
  if (n > 1) mx = mx / n, my = my / n; /* a diagonal is no faster */
  h->vel = pt(mx * WALK, my * WALK);
  /* Seen from above there is no floor or ceiling: every hit is a wall, whatever its direction. */
  slide(g, mx * WALK * STEP, my * WALK * STEP, &first);
  h->on_floor = h->on_ceiling = h->has_normal = 0;
  h->on_wall = h->hit_count > first;
}

/* ---- the world: crates, balls and coins */

/* The moving platform (or block) goes to and fro on a sine; whoever stands on it is carried in tick_platformer. */
static void move_platform(Play *g) {
  BkCollideShape s = shape_of(g, g->platform), bounds;
  g->plat_t += STEP;
  check(bk_collide_aabb(&s, &bounds), "the platform's box");
  P corner = p(bounds.points[0]), at = position(g, g->platform);
  g->plat_delta = g->mode == PLATFORMER ? pt(180 + 145 * (1 - cos(g->plat_t * 0.9)) - corner.x, 0)
                                        : pt(0, 150 + 100 * (1 - cos(g->plat_t * 1.1)) - corner.y);
  set_position(g, g->platform, pt(at.x + g->plat_delta.x, at.y + g->plat_delta.y));
}

/* Drops a crate or a ball (in turn): from the top above the player, or thrown ahead of it seen from above. */
static void drop_something(Play *g) {
  P at = position(g, g->player.id), face = g->player.facing, velocity = {0, 0};
  int ball = g->drops % 2 == 1;
  size_t in_the_way = 0;
  BkBodyDef def;
  if (g->mode == PLATFORMER)
    at = pt(clampd(at.x, 40, W - 40), 40);
  else
    at = pt(at.x + face.x * 36, at.y + face.y * 36), velocity = pt(face.x * 320, face.y * 320);
  BkCollideShape shape =
      ball ? disc(at.x, at.y, DROP_SIZE) : box(at.x - DROP_SIZE, at.y - DROP_SIZE, 2 * DROP_SIZE, 2 * DROP_SIZE);
  check(bk_physics_world_query_shape(g->world, &shape, 0, LEVEL | CRATES, NULL, 0, &in_the_way), "a look for room");
  if (in_the_way) {
    say(&g->lines, "no room to drop anything there");
    return;
  }
  if (g->dropped_count == MAX_DROPPED) { /* the oldest goes */
    bk_physics_world_remove(g->world, g->dropped[0], NULL);
    memmove(g->dropped, g->dropped + 1, --g->dropped_count * sizeof g->dropped[0]);
  }
  def = new_body(BK_BODY_DYNAMIC, shape);
  def.velocity = v(velocity);
  def.restitution = ball ? 0.6f : 0.2f, def.friction = ball ? 0.2f : 0.6f;
  def.layer = CRATES, def.mask = LEVEL | HERO | CRATES, def.user_data = ball ? BALL : CRATE;
  check(bk_physics_world_add(g->world, &def, &g->dropped[g->dropped_count++]), "a dropped body");
  g->drops++;
  say(&g->lines, "dropped a %s (%d about)", ball ? "ball" : "crate", g->dropped_count);
}

/* The player touched something for the first time: a coin is collected. */
static void collect(Play *g, uint32_t id) {
  uint64_t kind = 0;
  if (bk_physics_world_user_data(g->world, id, &kind) != 1 || kind != COIN) return;
  bk_physics_world_remove(g->world, id, NULL);
  int kept = 0;
  for (int i = 0; i < g->coin_count; i++)
    if (g->coins[i] != id) g->coins[kept++] = g->coins[i];
  g->coin_count = kept;
  g->score++;
  say(&g->lines, "coin! %d of %d", g->score, g->score + g->coin_count);
}

/* One fixed step of the world. The kinematic bodies were already moved to where the game wants them; for the step they
 * go back to where they started and get the velocity of that move, so the solver sees them coming and pushes crates out
 * of their way. Afterwards they are put exactly where the game moved them. */
static void step_world(Play *g, P platform_start, P player_start) {
  const uint32_t bodies[2] = {g->platform, g->player.id};
  const P starts[2] = {platform_start, player_start};
  P ends[2];
  BkContactEvent events[MAX_FOUND];
  size_t n = 0;
  for (int i = 0; i < 2; i++) {
    ends[i] = position(g, bodies[i]);
    set_position(g, bodies[i], starts[i]);
    set_velocity(g, bodies[i], (ends[i].x - starts[i].x) / STEP, (ends[i].y - starts[i].y) / STEP);
  }
  check(bk_physics_world_step_once(g->world), "a step of the world");
  for (int i = 0; i < 2; i++) set_position(g, bodies[i], ends[i]);
  check(bk_physics_world_events(g->world, events, MAX_FOUND, &n), "the contact events");
  for (size_t i = 0; i < n && i < MAX_FOUND; i++) {
    const BkContactEvent *e = &events[i];
    if (e->begin && (e->a == g->player.id || e->b == g->player.id)) collect(g, e->a == g->player.id ? e->b : e->a);
  }
  int kept = 0;
  for (int i = 0; i < g->dropped_count; i++) {
    uint32_t b = g->dropped[i];
    if (position(g, b).y > H + 200) {
      bk_physics_world_remove(g->world, b, NULL); /* pushed out of the level somehow: let it go */
      continue;
    }
    if (g->mode == TOP_DOWN) { /* nothing slows things seen from above, so the demo adds some drag */
      BkVec2 speed = {0, 0};
      bk_physics_world_velocity(g->world, b, &speed);
      double x = speed.x, y = speed.y;
      int moving = x * x + y * y > 1;
      set_velocity(g, b, moving ? x * TOP_DOWN_DRAG : 0, moving ? y * TOP_DOWN_DRAG : 0);
    }
    g->dropped[kept++] = b;
  }
  g->dropped_count = kept;
}

/* ---- bullets: swept casts, so a fast bullet never skips through a thin wall; their mask leaves out coins and the
 * player, so they fly through both */

static void fire(Play *g) {
  if (g->bullet_count == MAX_BULLETS) return;
  P face = g->player.facing;
  double n = length(face.x, face.y);
  P velocity = pt(face.x / n * BULLET_SPEED, face.y / n * BULLET_SPEED);
  g->bullets[g->bullet_count++] = (Bullet){center(g), velocity, BULLET_LIFE};
}

static void tick_bullets(Play *g) {
  int kept = 0;
  for (int i = 0; i < g->bullet_count; i++) {
    Bullet b = g->bullets[i];
    BkCollideShape s = disc(b.at.x, b.at.y, BULLET_R);
    BkCollideCastHit h;
    uint32_t id = 0, kind = 0;
    double dx = b.velocity.x * STEP, dy = b.velocity.y * STEP;
    if (bk_physics_world_cast(g->world, &s, v2(dx, dy), 0, LEVEL | CRATES, &id, &h) == 1) {
      if (g->spark_count < MAX_SPARKS) g->sparks[g->spark_count++] = (Spark){p(h.point), p(h.normal), 0.5};
      if (bk_physics_world_kind(g->world, id, &kind) == 1 && kind == BK_BODY_DYNAMIC) {
        float mass = 0; /* knock it along the bullet's path, the same for light or heavy */
        bk_physics_world_mass(g->world, id, &mass);
        double push = BULLET_PUSH * mass / BULLET_SPEED;
        bk_physics_world_apply_impulse(g->world, id, v2(b.velocity.x * push, b.velocity.y * push));
      }
      say(&g->lines, "bullet hit body %u at t=%.2f", id, h.t);
    } else if (b.life > STEP) {
      g->bullets[kept++] = (Bullet){pt(b.at.x + dx, b.at.y + dy), b.velocity, b.life - STEP};
    }
  }
  g->bullet_count = kept;
}

/* ---- the fixed step */

static void game_tick(Play *g, Edges e) {
  g->ticks++;
  P platform = position(g, g->platform), player = position(g, g->player.id);
  move_platform(g);
  g->player.hit_count = g->player.touching_count = 0;
  if (g->mode == PLATFORMER)
    tick_platformer(g, e.jump, e.cut);
  else
    tick_topdown(g);
  if (e.drop) drop_something(g);
  step_world(g, platform, player);
  if (e.fire) fire(g);
  tick_bullets(g);
  int kept = 0;
  for (int i = 0; i < g->spark_count; i++)
    if (g->sparks[i].life > STEP) {
      g->sparks[kept] = g->sparks[i];
      g->sparks[kept++].life -= STEP;
    }
  g->spark_count = kept;
}

/* Reads this frame's input, then advances by `dt` seconds of real time in whole 1/60 s ticks. */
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
    say(&g->lines, "debug view %s", g->debug ? "on" : "off");
  }
  if (pressed(g, "mode")) load(g, g->mode == PLATFORMER ? TOP_DOWN : PLATFORMER);
  if (pressed(g, "reset")) load(g, g->mode);
  Edges edges = {pressed(g, "jump"), bk_actions_released(g->ctl, action(g->ctl, "jump")) == 1, pressed(g, "fire"),
                 pressed(g, "drop")};
  g->acc = fmin(g->acc + dt, 0.25);
  while (g->acc >= STEP - 1e-9) {
    g->acc -= STEP;
    game_tick(g, edges);
    edges = (Edges){0, 0, 0, 0}; /* an edge counts once, in the first tick */
  }
}

/* ---- drawing (the same calls on a surface or a GPU canvas) */

static void draw_line(const Target *t, P a, P b, double width, uint32_t c) {
  line(t, half_up(a.x), half_up(a.y), half_up(b.x), half_up(b.y), width, c);
}

static void dot(const Target *t, P at, int r, uint32_t c) {
  circle(t, half_up(at.x), half_up(at.y), r, c);
}

/* Draws a shape filled (width 0) or as an outline. */
static void draw_shape(const Target *t, const BkCollideShape *s, uint32_t c, int width) {
  if (s->kind == BK_COLLIDE_RECT) {
    int x = half_up(s->points[0].x), y = half_up(s->points[0].y);
    int w = half_up(s->points[1].x) - x, h = half_up(s->points[1].y) - y;
    if (width)
      outline_rect(t, x, y, w, h, width, c);
    else
      fill_rect(t, x, y, w, h, c);
  } else if (s->kind == BK_COLLIDE_CIRCLE) {
    int x = half_up(s->points[0].x), y = half_up(s->points[0].y), r = (int)(s->radius + 0.5);
    if (width)
      ring(t, x, y, r, width, c);
    else
      circle(t, x, y, r, c);
  } else if (s->kind == BK_COLLIDE_POLYGON) {
    int32_t points[2 * BK_COLLIDE_MAX_POLYGON_POINTS];
    for (uint32_t i = 0; i < s->count; i++)
      points[2 * i] = half_up(s->points[i].x), points[2 * i + 1] = half_up(s->points[i].y);
    if (width)
      outline_polygon(t, points, s->count, width, c);
    else
      polygon(t, points, s->count, c);
  } else {
    draw_line(t, p(s->points[0]), p(s->points[1]), width > 3 ? width : 3, c);
  }
}

static void arrow(const Target *t, uint32_t c, P at, P n, double size) {
  P tip = pt(at.x + n.x * size, at.y + n.y * size);
  P side = pt(-n.y * 4, n.x * 4), back = pt(tip.x - n.x * 6, tip.y - n.y * 6);
  draw_line(t, at, tip, 1, c);
  draw_line(t, tip, pt(back.x + side.x, back.y + side.y), 1, c);
  draw_line(t, tip, pt(back.x - side.x, back.y - side.y), 1, c);
}

/* Each grid cell a body's box reaches, once. */
static void draw_cells(const Play *g, const Target *t) {
  enum { COLS = 40, ROWS = 40, OUT = 10 }; /* cells from 10 left of and above the window on */
  static unsigned char used[COLS][ROWS];
  uint32_t ids[MAX_IDS];
  size_t n = body_ids(g, ids);
  memset(used, 0, sizeof used);
  for (size_t i = 0; i < n; i++) {
    BkCollideShape s = shape_of(g, ids[i]), b;
    if (bk_collide_aabb(&s, &b) != BK_OK) continue;
    int x1 = (int)floor(b.points[1].x / (double)CELL), y1 = (int)floor(b.points[1].y / (double)CELL);
    for (int x = (int)floor(b.points[0].x / (double)CELL); x <= x1; x++)
      for (int y = (int)floor(b.points[0].y / (double)CELL); y <= y1; y++)
        if (x >= -OUT && x < COLS - OUT && y >= -OUT && y < ROWS - OUT) used[x + OUT][y + OUT] = 1;
  }
  for (int x = 0; x < COLS; x++)
    for (int y = 0; y < ROWS; y++)
      if (used[x][y]) outline_rect(t, (x - OUT) * CELL, (y - OUT) * CELL, CELL, CELL, 1, rgba(34, 40, 60, 255));
}

/* Level shapes overlapping each other (the player never does). The world skips pairs of static bodies, so the debug
 * view asks the shapes directly. */
static void draw_level_contacts(const Play *g, const Target *t) {
  for (size_t i = 0; i < g->level_count; i++)
    for (size_t j = i + 1; j < g->level_count; j++) {
      BkCollideShape a = shape_of(g, g->level[i]), b = shape_of(g, g->level[j]);
      BkCollideContact k;
      if (bk_collide_contact(&a, &b, &k) != 1) continue;
      for (uint32_t q = 0; q < k.point_count; q++) {
        dot(t, p(k.points[q]), 3, HOT);
        arrow(t, HOT, p(k.points[q]), p(k.normal), 20);
      }
      if (k.depth > 0) { /* touching shapes (depth 0) just get their arrows */
        char line[64];
        put(line, sizeof line, "%u-%u depth %.1f", g->level[i], g->level[j], k.depth);
        text(t, g->font, line, half_up(k.points[0].x + 6.0), half_up(k.points[0].y - 20.0), 12, HOT);
      }
    }
}

static void draw_debug(const Play *g, const Target *t) {
  static BkBodyContact contacts[MAX_FOUND];
  const Hero *h = &g->player;
  const uint32_t green = rgba(120, 230, 140, 255), violet = rgba(200, 120, 240, 255);
  uint32_t ids[MAX_IDS];
  size_t n = body_ids(g, ids), found = 0;
  char line[300], normal[60] = "-";
  for (size_t i = 0; i < n; i++) {
    BkCollideShape s = shape_of(g, ids[i]);
    int hot = touched(h, ids[i]);
    draw_shape(t, &s, hot ? GOLD : rgba(150, 160, 200, 255), hot ? 2 : 1);
  }
  /* what the world's last step found touching (crates, balls, the player) */
  check(bk_physics_world_contacts(g->world, contacts, MAX_FOUND, &found), "the contacts");
  for (size_t i = 0; i < found && i < MAX_FOUND; i++)
    for (uint32_t q = 0; !contacts[i].sensor && q < contacts[i].contact.point_count; q++)
      arrow(t, rgba(110, 190, 255, 255), p(contacts[i].contact.points[q]), p(contacts[i].contact.normal), 16);
  draw_level_contacts(g, t);
  for (size_t i = 0; i < h->hit_count; i++) {
    dot(t, p(h->hits[i].point), 3, green);
    arrow(t, green, p(h->hits[i].point), p(h->hits[i].normal), 22);
  }
  P from = center(g);
  if (g->has_mouse) { /* the mouse ray */
    uint32_t id;
    BkCollideRayHit hit;
    if (bk_physics_world_raycast(g->world, v(from), v(g->mouse), 0, LEVEL | CRATES, &id, &hit) == 1) {
      draw_line(t, from, p(hit.point), 1, violet);
      dot(t, p(hit.point), 4, violet);
      arrow(t, violet, p(hit.point), p(hit.normal), 20);
    } else {
      draw_line(t, from, g->mouse, 1, rgba(110, 80, 140, 255));
    }
  }
  size_t at = put(line, sizeof line, "player (%.1f, %.1f)   ", from.x, from.y);
  if (h->has_normal) put(normal, sizeof normal, "(%.2f, %.2f)", h->floor_normal.x + 0.0, h->floor_normal.y + 0.0);
  if (g->mode == PLATFORMER)
    at += put(line + at, sizeof line - at, "floor %d  wall %d  ceiling %d  floor normal %s", h->on_floor, h->on_wall,
              h->on_ceiling, normal);
  else
    at += put(line + at, sizeof line - at, "wall %d  (seen from above every hit is a wall)", h->on_wall);
  put(line + at, sizeof line - at, "   bodies %zu   hits %zu", body_count(g), h->hit_count);
  text(t, g->font, line, 28, 46, 13, DIM);
}

static void play_draw(void *user, const Target *t, BkGpuContext *context) {
  Play *g = user;
  uint32_t ids[MAX_IDS];
  size_t n = body_ids(g, ids);
  char shown[200];
  (void)context;
  fill(t, BG);
  if (g->debug) draw_cells(g, t);
  for (size_t i = 0; i < n; i++) {
    BkCollideShape s = shape_of(g, ids[i]);
    uint64_t kind = 0;
    bk_physics_world_user_data(g->world, ids[i], &kind);
    draw_shape(t, &s, fill_of(kind), 0);
  }
  for (int i = 0; i < g->bullet_count; i++) dot(t, g->bullets[i].at, BULLET_R, rgba(255, 250, 220, 255));
  for (int i = 0; i < g->spark_count; i++) {
    const Spark *s = &g->sparks[i];
    uint32_t c = rgba(255, 200, 90, (uint32_t)(255 * fmin(1, s->life * 2)));
    ring(t, half_up(s->at.x), half_up(s->at.y), 6, 2, c);
    draw_line(t, s->at, pt(s->at.x + s->normal.x * 18, s->at.y + s->normal.y * 18), 2, c);
  }
  if (g->debug) draw_debug(g, t);
  put(shown, sizeof shown, "%s   fire: X/click   drop: B   ray: mouse   debug: F1   switch: Tab   reset: R",
      g->mode == PLATFORMER ? "platformer   move   jump: Space/Z/A" : "top-down   move");
  text(t, g->font, shown, 28, 26, 14, GOLD);
  put(shown, sizeof shown, "coins %d/%d", g->score, g->score + g->coin_count);
  text(t, g->font, shown, W - 120, 26, 14, GOLD);
  for (int i = 0; i < g->lines.count; i++) {
    put(shown, sizeof shown, "%s", g->lines.last[i]);
    text(t, g->font, cut(shown, 60), W - 330, 64 + i * 16, 13, rgba(190, 200, 230, 255));
  }
}

/* ---- the game, for a window or a script */

static int play_handle(void *user, const BkInputEvent *e) {
  Play *g = user;
  if (e->kind == BK_EV_QUIT) g->running = 0;
  if (e->kind == BK_EV_MOUSEMOTION) g->mouse = pt(e->a, e->b), g->has_mouse = 1;
  bk_actions_handle_event(g->ctl, e);
  return g->running;
}

static int play_running(const void *user) {
  return ((const Play *)user)->running;
}

/* Where everything is, for a script's log. */
static void play_state(void *user, char *line, size_t cap) {
  const Play *g = user;
  const Hero *h = &g->player;
  P at = position(g, h->id);
  size_t n = put(line, cap, "tick %llu %s: player %.3f, %.3f moving %.2f, %.2f touching [%s%s%s] hits %zu, coins %d, ",
                 (unsigned long long)g->ticks, MODES[g->mode], at.x, at.y, h->vel.x, h->vel.y, h->on_floor ? "f" : "",
                 h->on_wall ? "w" : "", h->on_ceiling ? "c" : "", h->hit_count, g->score);
  n += put(line + n, cap - n, "bodies %zu, dropped [", body_count(g));
  for (int i = 0; i < g->dropped_count; i++) {
    P b = position(g, g->dropped[i]);
    n += put(line + n, cap - n, "%s%.2f,%.2f", i ? " " : "", b.x, b.y);
  }
  put(line + n, cap - n, "], running: %s", g->running ? "yes" : "no");
}

int main(int argc, char **argv) {
  static Play g;
  Options o = read_options(argc, argv);
  g = (Play){.running = 1, .debug = 1, .lines = {.keep = 3}};
  check(bk_font_builtin(&g.font), "the built-in font");
  check(bk_actions_new(&g.ctl), "the actions");
  check(bk_actions_load(g.ctl, S(DEFAULTS)), "the default bindings");
  check(bk_physics_world_new(CELL, &g.world), "the world");
  Game game = {.user = &g,
               .handle = play_handle,
               .step = play_step,
               .draw = play_draw,
               .running = play_running,
               .state = play_state};
  if (o.out) {
    Golden golden = golden_new(o.out);
    char script[1024];
    g.lines.golden = &golden;
    load(&g, PLATFORMER);
    play_script(&golden, beside(__FILE__, "collide_demo.txt", script, sizeof script), &game, W, H);
    golden_close(&golden);
  } else {
    uint32_t count = 0;
    check(bk_gamepads_new(&g.pads), "the gamepads");
    load(&g, has_option(&o, "--top-down") ? TOP_DOWN : PLATFORMER);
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
    Stats stats = run_game(&o, "brightkiln collide", &options, &game);
    printf("mode at the end: %s, ticks: %llu\n", MODES[g.mode], (unsigned long long)g.ticks);
    print_summary(&stats);
    bk_gamepads_free(g.pads);
  }
  bk_physics_world_free(g.world);
  bk_actions_free(g.ctl);
  bk_font_free(g.font);
  return 0;
}

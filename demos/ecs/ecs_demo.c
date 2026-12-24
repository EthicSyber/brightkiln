/* ECS demo: a small arena game whose every object is an entity in a BkEcsWorld.
 *
 *     cc -O2 -ffp-contract=off -Iinclude demos/ecs/ecs_demo.c -Ltarget/release -lbrightkiln -lm -o ecs_demo
 *     ./ecs_demo         # software window, callback loop
 *     ./ecs_demo --poll  # game-style polling loop instead
 *     ./ecs_demo --gpu   # GPU window (built with -DBK_GPU and a library with --features gpu)
 *
 * Fly the ship with the arrows, WASD or the left stick; Space, X or the bottom face button fires. Collect the coins and
 * shoot the drones (three hits each). A drone carries a spinning ring of two pods: destroying it normally takes the
 * ring and pods with it, but while C (or the left face button) is held the pods are set free and keep turning where
 * they were. F5 saves the world as text, F9 loads it back, R (or the top face button) starts again, Esc quits. --save
 * PATH picks the save file (default: ecs_demo_world.txt in the temp directory); --frames N quits after N frames;
 * --log-stalls prints any long pause; --out FOLDER opens no window: it plays ecs_demo.txt, a script of keys, and writes
 * pictures, a log and the world it saved.
 *
 * How it is built (see the tutorial's chapter on entities and systems):
 *
 * - Everything is an entity: the walls, the ship, the drones with their ring and pods (a three-level hierarchy, each
 *   with a Transform2D relative to its parent), coins, bullets, explosions, and one "game" entity holding the Score. So
 *   the world text holds the whole game: saving and loading needs nothing else. The game keeps no entity ids of its
 *   own; it finds things with queries.
 * - The demo's own components (bk_ecs_register): Ship, Health (with an enum team), Patrol, Bullet, Lifetime, Flash,
 *   Pickup, Wall (a colour) and Score; and one event, Collected.
 * - One BkEcsSchedule runs every 1/60 s tick: steer, patrol and fire (input to Velocity; bullets spawned through
 *   Commands), the built-in velocity system (bullets and the rings' spin), the physics sync (bodies from the Collider
 *   components; contacts come back as Contact events), transform propagation, then hits (bullets against drones,
 *   Contact events for coins and bumps), deaths (Commands: an explosion entity, then a recursive or keep-children
 *   destroy), lifetime, flash (a changed query on Health), sparkle (an added query on Pickup gives each new coin an
 *   emitter), score (reads Collected), waves (new coins and drones through Commands), the animation sync, cleanup
 *   (AnimFinished destroys the finished explosions), the emitter sync and the camera sync (the ship's CameraFollow).
 * - A system is a function of the world and its BkEcsSystemCtx; what a system needs from outside the world (the keys
 *   held, the lines to say) comes with its user pointer, the game itself.
 * - Drawing: walls as rectangles, the particles, then bk_ecs_draw_sprites with bk_ecs_sprite_draws through the camera,
 *   on a surface or a GPU canvas. The sprite sheets are drawn in code. */
#include "../common/demo_common.h"

enum {
  W = 960,
  H = 600,
  HUD = 40,
  SHIP_HP = 5,
  DRONE_HP = 3,
  DRONES = 4,
  COINS = 6,
  MAX_ENTITIES = 512,
  MAX_EVENTS = 256
};
enum { FIRE_EVERY = 9 }; /* ticks between two shots */
static const BkRect VIEWPORT = {0, HUD, W, H - HUD};
#define STEP (1.0 / 60.0)
#define ARENA_W 1400.0
#define ARENA_H 900.0
#define WALL_WIDTH 24.0
#define START_X (ARENA_W / 2)
#define START_Y (ARENA_H - 120)
#define SHIP_SPEED 230.0
#define BULLET_SPEED 560.0
#define BULLET_LIFE 0.9

enum { LEVEL = 1, HERO = 2, DRONE = 4, PICKUPS = 8 }; /* collision layers */
enum {
  SHIP_IMAGE = 1,
  DRONE_IMAGE,
  POD_IMAGE,
  COIN_IMAGE,
  BULLET_IMAGE,
  BOOM_IMAGE,
  IMAGES = BOOM_IMAGE
}; /* image keys */

typedef struct {
  double x, y;
} P;

static const P WAYPOINTS[] = {{300, 220}, {1100, 200}, {1150, 700}, {700, 450}, {250, 680}, {700, 160}};
static const P COIN_SPOTS[] = {{180, 120},  {420, 420}, {900, 120}, {1250, 300},
                               {1240, 800}, {620, 780}, {900, 560}, {160, 820}};

/* The walls, x, y, width and height: four around the arena, three inside. */
static const double WALLS[7][4] = {{0, 0, ARENA_W, WALL_WIDTH}, {0, ARENA_H - WALL_WIDTH, ARENA_W, WALL_WIDTH},
                                   {0, 0, WALL_WIDTH, ARENA_H}, {ARENA_W - WALL_WIDTH, 0, WALL_WIDTH, ARENA_H},
                                   {560, 330, 280, 40},         {300, 520, 40, 200},
                                   {1000, 420, 40, 220}};

static const char DEFAULTS[] =
    "axis move_x (deadzone 0.2) = keys left right, keys a d, pad left_x, pads dpad_left dpad_right\n"
    "axis move_y (deadzone 0.2) = keys up down, keys w s, pad left_y, pads dpad_up dpad_down\n"
    "button fire = key space, key x, pad south\n"
    "button detach = key c, pad west\n"
    "button save = key f5\n"
    "button load = key f9\n"
    "button reset = key r, pad north\n"
    "button quit = key escape\n";

static const char SPARKLE[] =
    "brightkiln particles 1\nrate 6\nlife 0.4 0.8\nspeed 10 30\nspread 360\nsize_start 3\nsize_end 1\n"
    "colors fff8b4ff ffd23c00\n";
static const char BOOM_SPARKS[] =
    "brightkiln particles 1\nrate 0\nburst 50\nduration 0.05\nlife 0.3 0.7\nspeed 60 240\nspread 360\ndrag 2\n"
    "size_start 3 5\nsize_end 1\ncolors fffac8ff ffc83cff ff501400\n";

/* ---- components: the built-in ones' fields used here, and the demo's own */

enum { NAME = BK_ECS_C_NAME, TRANSFORM = BK_ECS_C_TRANSFORM2D, VELOCITY = BK_ECS_C_VELOCITY, SPRITE = BK_ECS_C_SPRITE };
enum { ANIM = BK_ECS_C_SPRITE_ANIM, COLLIDER = BK_ECS_C_COLLIDER, EMITTER = BK_ECS_C_EMITTER };
enum { NAME_NAME = 0, TRANSFORM_POS = 0, VELOCITY_LINEAR = 0, VELOCITY_ANGULAR = 1, EMITTER_PRESET = 0 };
enum {
  SPRITE_IMAGE = 0,
  SPRITE_PIVOT = 2,
  SPRITE_TINT = 3,
  SPRITE_Z = 6,
  ANIM_CLIP = 0,
  ANIM_TIME = 1,
  ANIM_SPEED = 2
};
enum { COLLIDER_SHAPE, COLLIDER_SIZE, COLLIDER_KIND = 3, COLLIDER_RESTITUTION = 6 };
enum { COLLIDER_LAYER = 9, COLLIDER_MASK, COLLIDER_SENSOR };
enum { CONTACT_A, CONTACT_B, CONTACT_BEGIN };

enum { PLAYER, ENEMY }; /* Health's teams */
enum { SHIP_FACING, SHIP_COOLDOWN };
enum { HEALTH_HP, HEALTH_TEAM };
enum { PATROL_LEG, PATROL_SPEED }; /* the waypoint a drone flies to, and its speed */
enum { SCORE_POINTS, SCORE_COINS, SCORE_WAVE, SCORE_KILLS };
enum { COLLECTED_ENTITY, COLLECTED_VALUE };

/* The ids of the demo's own components, and of its event; Bullet, Lifetime, Flash, Pickup and Wall have one field. */
typedef struct {
  uint32_t ship, health, patrol, bullet, lifetime, flash, pickup, wall, score, collected;
} Ids;

/* What the player holds down. */
typedef struct {
  double x, y;
  int fire, detach;
} Held;

/* The syncs, and what they drive. */
typedef struct {
  BkPhysicsWorld *physics;
  BkParticleSet *particles;
  BkCamera *camera;
  BkEcsPhysicsSync *physics_sync;
  BkEcsAnimSync *anim_sync;
  BkEcsEmitterSync *emitter_sync;
  BkEcsCameraSync *camera_sync;
  BkEcsSchedule *schedule;
} Syncs;

/* A picture and how it is cut into frames (if it is). */
typedef struct {
  BkSurface *surface;
  BkSpriteSheet sheet;
  int is_cut;
  Picture made; /* for the kind of target drawn on */
} Sheet;

/* Everything but the window: the world, its schedule and syncs, the input. */
typedef struct {
  BkActions *ctl;
  BkGamepads *pads; /* NULL for a script */
  BkFont *font;
  char save_path[1024];
  Lines lines;
  int running, made_pictures;
  double acc;
  uint64_t ticks;
  Held held;
  BkEcsWorld *world;
  Ids ids;
  Syncs syncs;
  Sheet sheets[IMAGES];
} Play;

/* ---- values of fields */

static BkEcsValue number(double f) {
  return (BkEcsValue){.kind = BK_ECS_FIELD_F32, .f = (float)f};
}

static BkEcsValue whole(int i) {
  return (BkEcsValue){.kind = BK_ECS_FIELD_I32, .i = i};
}

static BkEcsValue bits(uint32_t u) {
  return (BkEcsValue){.kind = BK_ECS_FIELD_U32, .u = u};
}

static BkEcsValue yes(void) {
  return (BkEcsValue){.kind = BK_ECS_FIELD_BOOL, .i = 1};
}

static BkEcsValue option(uint32_t u) {
  return (BkEcsValue){.kind = BK_ECS_FIELD_ENUM, .u = u};
}

static BkEcsValue pair(double x, double y) {
  return (BkEcsValue){.kind = BK_ECS_FIELD_VEC2, .v = {(float)x, (float)y}};
}

static BkEcsValue color(uint32_t c) {
  return (BkEcsValue){.kind = BK_ECS_FIELD_COLOR, .color = c};
}

static BkEcsValue words(const char *s) {
  return (BkEcsValue){.kind = BK_ECS_FIELD_TEXT, .text = s, .text_len = strlen(s)};
}

static BkEcsValue entity_value(uint64_t e) {
  return (BkEcsValue){.kind = BK_ECS_FIELD_ENTITY, .entity = e};
}

/* ---- making entities: at once in the world, or through a system's commands */

/* A new entity in the making; `commands` is NULL to make it at once. */
typedef struct {
  BkEcsWorld *world;
  BkEcsCommands *commands;
  uint64_t entity;
} Maker;

static void add(const Maker *m, uint32_t component) {
  check(m->commands                                         ? bk_ecs_cmd_add_id(m->commands, m->entity, component)
        : bk_ecs_add_id(m->world, m->entity, component) < 0 ? BK_ERR_INVALID
                                                            : BK_OK,
        "adding a component");
}

/* Sets a field of a component, adding the component if the entity has not got it. */
static void with(const Maker *m, uint32_t component, uint32_t field, BkEcsValue value) {
  add(m, component);
  check(m->commands ? bk_ecs_cmd_set_field(m->commands, m->entity, component, field, &value)
                    : bk_ecs_set_field(m->world, m->entity, component, field, &value),
        "setting a field");
}

static Maker make(BkEcsWorld *world, BkEcsCommands *commands, const char *name) {
  Maker m = {world, commands, 0};
  check(commands ? bk_ecs_cmd_spawn(commands, &m.entity) : bk_ecs_spawn(world, &m.entity), "an entity");
  with(&m, NAME, NAME_NAME, words(name));
  return m;
}

static void with_place(const Maker *m, double x, double y) {
  with(m, TRANSFORM, TRANSFORM_POS, pair(x, y));
}

static void with_sprite(const Maker *m, uint32_t image, double pivot, int z) {
  with(m, SPRITE, SPRITE_IMAGE, bits(image));
  with(m, SPRITE, SPRITE_PIVOT, pair(pivot, pivot));
  with(m, SPRITE, SPRITE_Z, whole(z));
}

static void with_circle(const Maker *m, double radius, uint32_t kind, uint32_t layer) {
  with(m, COLLIDER, COLLIDER_SHAPE, option(BK_ECS_COLLIDER_CIRCLE));
  with(m, COLLIDER, COLLIDER_SIZE, pair(radius, 0));
  with(m, COLLIDER, COLLIDER_KIND, option(kind));
  with(m, COLLIDER, COLLIDER_LAYER, bits(layer));
}

/* ---- reading and changing the world */

typedef struct {
  uint64_t at[MAX_ENTITIES];
  size_t count;
} Entities;

static Entities find(const BkEcsWorld *w, const BkEcsQuery *query) {
  Entities e;
  check(bk_ecs_query(w, query, e.at, MAX_ENTITIES, &e.count), "a query");
  if (e.count > MAX_ENTITIES) die("more entities than MAX_ENTITIES");
  return e;
}

/* The entities with a component. */
static Entities all_with(const BkEcsWorld *w, uint32_t component) {
  BkEcsQuery query = {.with = &component, .with_count = 1};
  return find(w, &query);
}

static BkEcsValue get(const BkEcsWorld *w, uint64_t entity, uint32_t component, uint32_t field) {
  BkEcsValue v = {0};
  bk_ecs_get_field(w, entity, component, field, &v);
  return v;
}

static void set(BkEcsWorld *w, uint64_t entity, uint32_t component, uint32_t field, BkEcsValue value) {
  check(bk_ecs_set_field(w, entity, component, field, &value), "setting a field");
}

static int has(const BkEcsWorld *w, uint64_t entity, uint32_t component) {
  return bk_ecs_has_id(w, entity, component) == 1;
}

/* An entity's own place, and where it shows (under its parents). */
static P own_place(const BkEcsWorld *w, uint64_t entity) {
  BkEcsTransform t = {{0, 0}, 0, {1, 1}};
  bk_ecs_get_transform(w, entity, &t);
  return (P){t.pos.x, t.pos.y};
}

static P place(const BkEcsWorld *w, uint64_t entity) {
  BkEcsTransform t = {{0, 0}, 0, {1, 1}};
  bk_ecs_get_global_transform(w, entity, &t);
  return (P){t.pos.x, t.pos.y};
}

static void put_at(BkEcsWorld *w, uint64_t entity, double x, double y, double angle) {
  const BkEcsTransform t = {{(float)x, (float)y}, (float)angle, {1, 1}};
  check(bk_ecs_set_transform(w, entity, &t), "a place");
}

static int score_of(const Play *g, uint32_t field) {
  Entities games = all_with(g->world, g->ids.score);
  return games.count ? get(g->world, games.at[0], g->ids.score, field).i : 0;
}

static void set_score(BkEcsWorld *w, const Ids *ids, uint32_t field, int value) {
  Entities games = all_with(w, ids->score);
  if (games.count) set(w, games.at[0], ids->score, field, whole(value));
}

static size_t entity_count(const Play *g) {
  size_t n = 0;
  bk_ecs_len(g->world, &n);
  return n;
}

/* ---- the systems: each gets the game, the world and the step's context */

static BkEcsCommands *commands_of(BkEcsSystemCtx *ctx) {
  BkEcsCommands *commands = NULL;
  check(bk_ecs_ctx_commands(ctx, &commands), "a system's commands");
  return commands;
}

/* The tick of the system's last run (0 on its first). */
static uint64_t last_run_of(BkEcsSystemCtx *ctx) {
  uint64_t last = 0;
  bk_ecs_ctx_ticks(ctx, &last, NULL);
  return last;
}

/* The new events of a kind, by their numbers. */
typedef struct {
  uint64_t at[MAX_EVENTS];
  size_t count;
} Events;

static Events read_events(BkEcsSystemCtx *ctx, uint32_t kind) {
  Events e;
  check(bk_ecs_ctx_read_events(ctx, kind, e.at, MAX_EVENTS, &e.count), "a system's events");
  if (e.count > MAX_EVENTS) die("more events than MAX_EVENTS");
  return e;
}

static BkEcsValue event_field(const BkEcsWorld *w, uint32_t kind, uint64_t event, uint32_t field) {
  BkEcsValue v = {0};
  check(bk_ecs_event_value(w, kind, event, field, &v), "an event's field");
  return v;
}

static void steer(void *user, BkEcsWorld *w, BkEcsSystemCtx *ctx) {
  const Play *g = user;
  Held h = g->held;
  double n = length(h.x, h.y);
  int moving = n > 0.01;
  BkEcsValue speed = moving ? pair(h.x / n * SHIP_SPEED, h.y / n * SHIP_SPEED) : pair(0, 0);
  Entities ships = all_with(w, g->ids.ship);
  (void)ctx;
  for (size_t i = 0; i < ships.count; i++) {
    uint64_t e = ships.at[i];
    if (moving) {
      P at = own_place(w, e);
      set(w, e, g->ids.ship, SHIP_FACING, pair(h.x / n, h.y / n));
      put_at(w, e, at.x, at.y, atan2(h.y, h.x) * (180 / DEMO_PI));
    }
    /* Only when it differs: a write sets the body's velocity, which it otherwise keeps from what it bumped into. */
    BkVec2 now = get(w, e, VELOCITY, VELOCITY_LINEAR).v;
    double sx = moving ? h.x / n * SHIP_SPEED : 0, sy = moving ? h.y / n * SHIP_SPEED : 0;
    if (now.x != sx || now.y != sy) set(w, e, VELOCITY, VELOCITY_LINEAR, speed);
    set(w, e, ANIM, ANIM_SPEED, number(moving));
  }
}

static void patrol(void *user, BkEcsWorld *w, BkEcsSystemCtx *ctx) {
  const Play *g = user;
  Entities drones = all_with(w, g->ids.patrol);
  (void)ctx;
  for (size_t i = 0; i < drones.count; i++) {
    uint64_t e = drones.at[i];
    int leg = get(w, e, g->ids.patrol, PATROL_LEG).i;
    double speed = get(w, e, g->ids.patrol, PATROL_SPEED).f;
    P target = WAYPOINTS[(size_t)leg % COUNT(WAYPOINTS)], at = own_place(w, e);
    double dx = target.x - at.x, dy = target.y - at.y, d = length(dx, dy);
    if (d < 24)
      set(w, e, g->ids.patrol, PATROL_LEG, whole(leg + 1));
    else
      set(w, e, VELOCITY, VELOCITY_LINEAR, pair(dx / d * speed, dy / d * speed));
  }
}

static void fire(void *user, BkEcsWorld *w, BkEcsSystemCtx *ctx) {
  const Play *g = user;
  Entities ships = all_with(w, g->ids.ship);
  for (size_t i = 0; i < ships.count; i++) {
    uint64_t e = ships.at[i];
    int cooldown = get(w, e, g->ids.ship, SHIP_COOLDOWN).i;
    if (cooldown > 0) {
      set(w, e, g->ids.ship, SHIP_COOLDOWN, whole(cooldown - 1));
    } else if (g->held.fire) {
      BkVec2 facing = get(w, e, g->ids.ship, SHIP_FACING).v;
      double fx = facing.x, fy = facing.y;
      P at = own_place(w, e);
      set(w, e, g->ids.ship, SHIP_COOLDOWN, whole(FIRE_EVERY));
      Maker b = make(w, commands_of(ctx), "bullet");
      with_place(&b, at.x + fx * 16, at.y + fy * 16);
      with(&b, VELOCITY, VELOCITY_LINEAR, pair(fx * BULLET_SPEED, fy * BULLET_SPEED));
      with_sprite(&b, BULLET_IMAGE, 3, 2);
      with(&b, g->ids.bullet, 0, whole(1)); /* its damage */
      with(&b, g->ids.lifetime, 0, number(BULLET_LIFE));
    }
  }
}

/* The ship touched something: a coin is collected (once), a drone hurts. */
static void ship_touched(const Play *g, BkEcsWorld *w, BkEcsCommands *commands, uint64_t ship, uint64_t other,
                         Entities *taken) {
  int is_new = has(w, other, g->ids.pickup);
  for (size_t i = 0; i < taken->count; i++) is_new = is_new && taken->at[i] != other;
  if (is_new && taken->count < MAX_ENTITIES) {
    const BkEcsValue values[2] = {entity_value(other), whole(get(w, other, g->ids.pickup, 0).i)};
    taken->at[taken->count++] = other;
    check(bk_ecs_cmd_send_event(commands, g->ids.collected, values, 2), "an event");
    bk_ecs_cmd_destroy(commands, other);
  } else if (has(w, other, g->ids.patrol)) {
    set(w, ship, g->ids.health, HEALTH_HP, whole(get(w, ship, g->ids.health, HEALTH_HP).i - 1));
  }
}

static void hits(void *user, BkEcsWorld *w, BkEcsSystemCtx *ctx) {
  const Play *g = user;
  BkEcsCommands *commands = commands_of(ctx);
  Entities drones = all_with(w, g->ids.patrol), bullets = all_with(w, g->ids.bullet), taken;
  taken.count = 0;
  for (size_t i = 0; i < bullets.count; i++) {
    uint64_t b = bullets.at[i];
    P at = place(w, b);
    if (!(WALL_WIDTH < at.x && at.x < ARENA_W - WALL_WIDTH && WALL_WIDTH < at.y && at.y < ARENA_H - WALL_WIDTH)) {
      bk_ecs_cmd_destroy(commands, b);
      continue;
    }
    for (size_t k = 0; k < drones.count; k++) {
      P d = place(w, drones.at[k]);
      if (length(at.x - d.x, at.y - d.y) >= 16) continue;
      int hp = get(w, drones.at[k], g->ids.health, HEALTH_HP).i;
      set(w, drones.at[k], g->ids.health, HEALTH_HP, whole(hp - get(w, b, g->ids.bullet, 0).i));
      bk_ecs_cmd_destroy(commands, b);
      break;
    }
  }
  Events contacts = read_events(ctx, BK_ECS_EV_CONTACT);
  for (size_t i = 0; i < contacts.count; i++) {
    uint64_t pairs[2] = {event_field(w, BK_ECS_EV_CONTACT, contacts.at[i], CONTACT_A).entity,
                         event_field(w, BK_ECS_EV_CONTACT, contacts.at[i], CONTACT_B).entity};
    if (!event_field(w, BK_ECS_EV_CONTACT, contacts.at[i], CONTACT_BEGIN).i) continue;
    for (int k = 0; k < 2; k++) {
      uint64_t me = pairs[k], other = pairs[1 - k];
      if (bk_ecs_alive(w, me) == 1 && bk_ecs_alive(w, other) == 1 && has(w, me, g->ids.ship))
        ship_touched(g, w, commands, me, other, &taken);
    }
  }
}

static void deaths(void *user, BkEcsWorld *w, BkEcsSystemCtx *ctx) {
  const Play *g = user;
  const Ids *ids = &g->ids;
  BkEcsCommands *commands = commands_of(ctx);
  Entities all = all_with(w, ids->health);
  for (size_t i = 0; i < all.count; i++) {
    uint64_t e = all.at[i];
    if (get(w, e, ids->health, HEALTH_HP).i > 0) continue;
    if (get(w, e, ids->health, HEALTH_TEAM).u == PLAYER) {
      set(w, e, ids->health, HEALTH_HP, whole(SHIP_HP));
      put_at(w, e, START_X, START_Y, -90);
      set(w, e, ids->ship, SHIP_FACING, pair(0, -1));
      set_score(w, ids, SCORE_POINTS, score_of(g, SCORE_POINTS) / 2);
      continue;
    }
    P at = place(w, e);
    Maker boom = make(w, commands, "boom");
    with_place(&boom, at.x, at.y);
    with_sprite(&boom, BOOM_IMAGE, 16, 4);
    with(&boom, ANIM, ANIM_CLIP, words("boom"));
    with(&boom, EMITTER, EMITTER_PRESET, words("boom"));
    if (g->held.detach)
      bk_ecs_cmd_destroy_keep_children(commands, e); /* the ring (and its pods) become a root where they were */
    else
      bk_ecs_cmd_destroy(commands, e); /* recursive: the ring and pods go too */
    set_score(w, ids, SCORE_KILLS, score_of(g, SCORE_KILLS) + 1);
  }
}

static void lifetime(void *user, BkEcsWorld *w, BkEcsSystemCtx *ctx) {
  const Play *g = user;
  Entities all = all_with(w, g->ids.lifetime);
  float dt = 0;
  bk_ecs_ctx_dt(ctx, &dt);
  for (size_t i = 0; i < all.count; i++) {
    double left = (double)get(w, all.at[i], g->ids.lifetime, 0).f - (double)dt;
    if (left <= 0)
      bk_ecs_cmd_destroy(commands_of(ctx), all.at[i]);
    else
      set(w, all.at[i], g->ids.lifetime, 0, number(left));
  }
}

static void flash(void *user, BkEcsWorld *w, BkEcsSystemCtx *ctx) {
  const Play *g = user;
  uint64_t last = last_run_of(ctx);
  if (last) { /* on a schedule's first run everything counts as changed */
    const uint32_t both[2] = {g->ids.health, SPRITE};
    const BkEcsSince since = {g->ids.health, last};
    BkEcsQuery query = {.with = both, .with_count = 2, .changed = &since, .changed_count = 1};
    Entities hurt = find(w, &query);
    for (size_t i = 0; i < hurt.count; i++) {
      Maker m = {w, NULL, hurt.at[i]};
      with(&m, g->ids.flash, 0, whole(8));
      set(w, hurt.at[i], SPRITE, SPRITE_TINT, color(rgba(255, 90, 90, 255)));
    }
  }
  Entities red = all_with(w, g->ids.flash);
  for (size_t i = 0; i < red.count; i++) {
    int left = get(w, red.at[i], g->ids.flash, 0).i - 1;
    if (left > 0) {
      set(w, red.at[i], g->ids.flash, 0, whole(left));
    } else {
      bk_ecs_remove_id(w, red.at[i], g->ids.flash);
      set(w, red.at[i], SPRITE, SPRITE_TINT, color(rgba(255, 255, 255, 255)));
    }
  }
}

static void sparkle(void *user, BkEcsWorld *w, BkEcsSystemCtx *ctx) {
  const Play *g = user;
  const uint32_t emitter = EMITTER;
  const BkEcsSince since = {g->ids.pickup, last_run_of(ctx)};
  BkEcsQuery query = {.with = &g->ids.pickup,
                      .with_count = 1,
                      .without = &emitter,
                      .without_count = 1,
                      .added = &since,
                      .added_count = 1};
  Entities coins = find(w, &query);
  for (size_t i = 0; i < coins.count; i++) {
    Maker m = {w, NULL, coins.at[i]};
    with(&m, EMITTER, EMITTER_PRESET, words("sparkle"));
  }
}

static void score(void *user, BkEcsWorld *w, BkEcsSystemCtx *ctx) {
  const Play *g = user;
  Events taken = read_events(ctx, g->ids.collected);
  for (size_t i = 0; i < taken.count; i++) {
    int value = event_field(w, g->ids.collected, taken.at[i], COLLECTED_VALUE).i;
    set_score(w, &g->ids, SCORE_POINTS, score_of(g, SCORE_POINTS) + value);
    set_score(w, &g->ids, SCORE_COINS, score_of(g, SCORE_COINS) + 1);
  }
}

/* Drone `i` of a wave with its ring of two pods. */
static void spawn_drone(const Play *g, BkEcsWorld *w, BkEcsCommands *commands, int i, int wave) {
  char name[32];
  int first = i * 2 + wave;
  P at = WAYPOINTS[(size_t)first % COUNT(WAYPOINTS)];
  put(name, sizeof name, "drone%d", i + 1);
  Maker d = make(w, commands, name);
  with_place(&d, at.x, at.y);
  add(&d, VELOCITY);
  with_circle(&d, 13, BK_BODY_DYNAMIC, DRONE);
  with(&d, COLLIDER, COLLIDER_MASK, bits(LEVEL | HERO | DRONE));
  with(&d, COLLIDER, COLLIDER_RESTITUTION, number(0.5));
  with_sprite(&d, DRONE_IMAGE, 14, 2);
  with(&d, g->ids.health, HEALTH_HP, whole(DRONE_HP));
  with(&d, g->ids.health, HEALTH_TEAM, option(ENEMY));
  with(&d, g->ids.patrol, PATROL_LEG, whole(first + 1));
  with(&d, g->ids.patrol, PATROL_SPEED, number(70 + 15 * i + 10 * wave));
  Maker ring = make(w, commands, "ring");
  add(&ring, TRANSFORM);
  with(&ring, VELOCITY, VELOCITY_ANGULAR, number(i % 2 == 0 ? 120 : -120));
  bk_ecs_cmd_set_parent(commands, ring.entity, d.entity, SIZE_MAX);
  for (int side = -1; side <= 1; side += 2) {
    Maker pod = make(w, commands, "pod");
    with_place(&pod, 22 * side, 0);
    with_sprite(&pod, POD_IMAGE, 5, 2);
    bk_ecs_cmd_set_parent(commands, pod.entity, ring.entity, SIZE_MAX);
  }
}

static void waves(void *user, BkEcsWorld *w, BkEcsSystemCtx *ctx) {
  Play *g = user;
  BkEcsCommands *commands = commands_of(ctx);
  int collected = score_of(g, SCORE_COINS), wave = score_of(g, SCORE_WAVE) + 1;
  for (int i = 0; i < COINS && !all_with(w, g->ids.pickup).count; i++) { /* (the commands work after this system) */
    char name[32];
    P at = COIN_SPOTS[(size_t)(i + collected) % COUNT(COIN_SPOTS)];
    put(name, sizeof name, "coin%d", i + 1);
    Maker c = make(w, commands, name);
    with_place(&c, at.x, at.y);
    with_circle(&c, 9, BK_BODY_STATIC, PICKUPS);
    with(&c, COLLIDER, COLLIDER_SENSOR, yes());
    with(&c, COLLIDER, COLLIDER_MASK, bits(HERO));
    with_sprite(&c, COIN_IMAGE, 8, 1);
    with(&c, ANIM, ANIM_CLIP, words("spin"));
    with(&c, ANIM, ANIM_TIME, number(0.03 * i));
    with(&c, g->ids.pickup, 0, whole(10)); /* its value */
  }
  if (all_with(w, g->ids.patrol).count) return;
  set_score(w, &g->ids, SCORE_WAVE, wave);
  for (int i = 0; i < DRONES; i++) spawn_drone(g, w, commands, i, wave);
  say(&g->lines, "wave %d", wave);
}

static void cleanup(void *user, BkEcsWorld *w, BkEcsSystemCtx *ctx) {
  Events finished = read_events(ctx, BK_ECS_EV_ANIM_FINISHED);
  (void)user;
  for (size_t i = 0; i < finished.count; i++) {
    uint64_t e = event_field(w, BK_ECS_EV_ANIM_FINISHED, finished.at[i], 0).entity;
    if (bk_ecs_alive(w, e) == 1 && has(w, e, EMITTER)) bk_ecs_cmd_destroy(commands_of(ctx), e); /* the explosions */
  }
}

/* ---- setting up */

static void free_syncs(Syncs *s) {
  if (!s->schedule) return;
  bk_ecs_schedule_free(s->schedule);
  bk_ecs_physics_sync_free(s->physics_sync);
  bk_ecs_anim_sync_free(s->anim_sync);
  bk_ecs_emitter_sync_free(s->emitter_sync);
  bk_ecs_camera_sync_free(s->camera_sync);
  bk_particle_set_free(s->particles);
  bk_physics_world_free(s->physics);
  bk_camera_free(s->camera);
}

static void add_clip(BkEcsAnimSync *sync, const char *name, uint32_t frames, double seconds, uint32_t playback) {
  const uint32_t numbers[4] = {0, 1, 2, 3};
  const double each[4] = {seconds, seconds, seconds, seconds};
  BkAnimation *clip = NULL;
  check(bk_animation_new(numbers, each, frames, playback, &clip), "a clip");
  check(bk_ecs_anim_sync_add_clip(sync, S(name), clip), "adding a clip");
  bk_animation_free(clip);
}

static void add_preset(BkEcsEmitterSync *sync, const char *name, const char *text_in) {
  BkEmitterConfig config;
  uint32_t bad_line = 0;
  check(bk_emitter_config_from_text(S(text_in), &bad_line, &config), "a preset");
  check(bk_ecs_emitter_sync_add_preset(sync, S(name), &config), "adding a preset");
}

/* A fresh physics world, particle set, camera, syncs and schedule (on start, reset and load). */
static void build_syncs(Play *g) {
  Syncs *s = &g->syncs;
  const BkAabb arena = {{0, 0}, {(float)ARENA_W, (float)ARENA_H}};
  BkEcsSystem velocity, physics, transforms, animation, emitters, camera;
  free_syncs(s);
  check(bk_physics_world_new(64, &s->physics), "the physics world");
  bk_physics_world_set_gravity(s->physics, (BkVec2){0, 0});
  check(bk_particle_set_new(2030, &s->particles), "the particles");
  check(bk_camera_new(VIEWPORT, &s->camera), "the camera");
  bk_camera_set_bounds(s->camera, &arena);
  check(bk_ecs_physics_sync_new(s->physics, &s->physics_sync), "the physics sync");
  check(bk_ecs_anim_sync_new(&s->anim_sync), "the animation sync");
  add_clip(s->anim_sync, "ship", 2, 0.15, BK_ANIM_LOOP);
  add_clip(s->anim_sync, "spin", 4, 0.12, BK_ANIM_LOOP);
  add_clip(s->anim_sync, "boom", 4, 0.08, BK_ANIM_ONCE);
  check(bk_ecs_emitter_sync_new(s->particles, &s->emitter_sync), "the emitter sync");
  add_preset(s->emitter_sync, "sparkle", SPARKLE);
  add_preset(s->emitter_sync, "boom", BOOM_SPARKS);
  check(bk_ecs_camera_sync_new(s->camera, &s->camera_sync), "the camera sync");
  check(bk_ecs_velocity_system(&velocity), "the velocity system");
  check(bk_ecs_physics_sync_system(s->physics_sync, &physics), "the physics system");
  check(bk_ecs_propagate_system(&transforms), "the transforms' system");
  check(bk_ecs_anim_sync_system(s->anim_sync, &animation), "the animation system");
  check(bk_ecs_emitter_sync_system(s->emitter_sync, &emitters), "the emitters' system");
  check(bk_ecs_camera_sync_system(s->camera_sync, &camera), "the camera's system");
  const struct {
    const char *name;
    BkEcsSystem system;
  } steps[] = {{"steer", {g, steer, NULL}},
               {"patrol", {g, patrol, NULL}},
               {"fire", {g, fire, NULL}},
               {"velocity", velocity},
               {"physics", physics},
               {"transforms", transforms},
               {"hits", {g, hits, NULL}},
               {"deaths", {g, deaths, NULL}},
               {"lifetime", {g, lifetime, NULL}},
               {"flash", {g, flash, NULL}},
               {"sparkle", {g, sparkle, NULL}},
               {"score", {g, score, NULL}},
               {"waves", {g, waves, NULL}},
               {"animation", animation},
               {"cleanup", {g, cleanup, NULL}},
               {"emitters", emitters},
               {"camera", camera}};
  check(bk_ecs_schedule_new(&s->schedule), "the schedule");
  for (size_t i = 0; i < COUNT(steps); i++)
    check(bk_ecs_schedule_add(s->schedule, S(steps[i].name), &steps[i].system), steps[i].name);
}

/* Starts again: the walls, the ship and the game entity; the first wave comes on the first tick. */
static void reset(Play *g) {
  BkEcsWorld *w = g->world;
  bk_ecs_clear(w);
  for (int i = 0; i < 7; i++) {
    const double *r = WALLS[i];
    char name[32];
    put(name, sizeof name, "wall%d", i + 1);
    Maker wall = make(w, NULL, name);
    with_place(&wall, r[0] + r[2] / 2, r[1] + r[3] / 2);
    with(&wall, COLLIDER, COLLIDER_SIZE, pair(r[2], r[3]));
    with(&wall, COLLIDER, COLLIDER_LAYER, bits(LEVEL));
    with(&wall, g->ids.wall, 0, color(i < 4 ? rgba(56, 66, 96, 255) : rgba(70, 110, 120, 255)));
  }
  Maker ship = make(w, NULL, "ship");
  put_at(w, ship.entity, START_X, START_Y, -90); /* facing up */
  add(&ship, VELOCITY);
  with_circle(&ship, 11, BK_BODY_DYNAMIC, HERO);
  with(&ship, COLLIDER, COLLIDER_RESTITUTION, number(0.3));
  with_sprite(&ship, SHIP_IMAGE, 12, 3);
  with(&ship, ANIM, ANIM_CLIP, words("ship"));
  add(&ship, BK_ECS_C_CAMERA_FOLLOW);
  with(&ship, g->ids.ship, SHIP_FACING, pair(0, -1));
  with(&ship, g->ids.health, HEALTH_HP, whole(SHIP_HP));
  with(&ship, g->ids.health, HEALTH_TEAM, option(PLAYER));
  Maker game = make(w, NULL, "game");
  add(&game, g->ids.score);
  bk_ecs_propagate_transforms(w); /* global transforms before the first tick (a frame may be drawn before it) */
  build_syncs(g);
  bk_camera_set_center(g->syncs.camera, (BkVec2){(float)START_X, (float)START_Y});
  say(&g->lines, "new game");
}

static uint64_t ship_of(const Play *g) {
  Entities ships = all_with(g->world, g->ids.ship);
  return ships.count ? ships.at[0] : 0;
}

static void save_world(Play *g) {
  check(bk_ecs_world_save(g->world, S(g->save_path)), "saving the world");
  say(&g->lines, "saved %zu entities", entity_count(g));
}

/* Loads the save file into an emptied world, with fresh syncs (they make the bodies and emitters again). */
static void load_world(Play *g) {
  size_t count = 0;
  uint32_t bad_line = 0;
  FILE *f = fopen(g->save_path, "rb");
  if (!f) {
    say(&g->lines, "nothing saved yet");
    return;
  }
  fclose(f);
  bk_ecs_clear(g->world);
  check(bk_ecs_world_load(g->world, S(g->save_path), NULL, 0, &count, &bad_line), "loading the world");
  bk_ecs_propagate_transforms(g->world);
  build_syncs(g);
  P at = own_place(g->world, ship_of(g));
  bk_camera_set_center(g->syncs.camera, (BkVec2){(float)at.x, (float)at.y});
  say(&g->lines, "loaded %zu entities", entity_count(g));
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

static int play_handle(void *user, const BkInputEvent *e) {
  Play *g = user;
  if (e->kind == BK_EV_QUIT) g->running = 0;
  bk_actions_handle_event(g->ctl, e);
  return g->running;
}

/* Reads this frame's input, then advances by `dt` seconds of real time in whole 1/60 s ticks. */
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
  if (pressed(g, "reset")) reset(g);
  if (pressed(g, "save")) save_world(g);
  if (pressed(g, "load")) load_world(g);
  bk_actions_value(g->ctl, action(g->ctl, "move_x"), &x);
  bk_actions_value(g->ctl, action(g->ctl, "move_y"), &y);
  g->held = (Held){x, y, bk_actions_down(g->ctl, action(g->ctl, "fire")) == 1,
                   bk_actions_down(g->ctl, action(g->ctl, "detach")) == 1};
  g->acc = fmin(g->acc + dt, 0.25);
  while (g->acc >= STEP - 1e-9) {
    g->acc -= STEP;
    g->ticks++;
    check(bk_ecs_schedule_run(g->syncs.schedule, g->world, (float)STEP), "a tick");
  }
}

/* ---- the pictures and drawing (the same calls on a surface or a GPU canvas) */

static BkSurface *new_sheet(Play *g, uint32_t image, int w, int h, int frame) {
  Sheet *s = &g->sheets[image - 1];
  check(bk_surface_new((uint32_t)w, (uint32_t)h, &s->surface), "a picture");
  s->is_cut = frame > 0;
  if (frame)
    check(bk_sprite_sheet_init(&s->sheet, (uint32_t)w, (uint32_t)h, (uint32_t)frame, (uint32_t)frame, 0, 0), "a sheet");
  return s->surface;
}

/* The sprite pictures, drawn in code. */
static void make_sheets(Play *g) {
  static const int COIN_WIDTHS[4] = {7, 5, 2, 5};
  BkSurface *ship = new_sheet(g, SHIP_IMAGE, 48, 24, 24), *drone = new_sheet(g, DRONE_IMAGE, 28, 28, 0);
  BkSurface *pod = new_sheet(g, POD_IMAGE, 10, 10, 0), *coin = new_sheet(g, COIN_IMAGE, 64, 16, 16);
  BkSurface *bullet = new_sheet(g, BULLET_IMAGE, 6, 6, 0), *boom = new_sheet(g, BOOM_IMAGE, 128, 32, 32);
  for (int f = 0; f < 2; f++) {
    int x = f * 24;
    const int32_t hull[] = {x + 22, 12, x + 3, 3, x + 7, 12, x + 3, 21};
    bk_draw_polygon(ship, hull, 4, rgba(240, 170, 60, 255));
    bk_draw_rect(ship, x + 12, 10, 5, 4, rgba(255, 240, 200, 255));
    if (f) bk_draw_rect(ship, x, 10, 4, 4, rgba(255, 110, 50, 255)); /* the thrust frame */
  }
  bk_draw_circle(drone, 14, 14, 12, rgba(200, 80, 110, 255));
  bk_draw_circle(drone, 14, 14, 5, rgba(40, 20, 30, 255));
  bk_draw_rect(pod, 1, 1, 8, 8, rgba(120, 200, 230, 255));
  for (int f = 0; f < 4; f++) {
    int half = COIN_WIDTHS[f];
    bk_draw_rect(coin, f * 16 + 8 - half, 1, 2 * half, 14, rgba(255, 210, 70, 255));
    bk_draw_rect(coin, f * 16 + 8 - half / 2, 3, half / 2 > 1 ? half / 2 : 1, 4, rgba(255, 245, 180, 255));
  }
  bk_surface_fill(bullet, rgba(255, 255, 200, 255));
  for (uint32_t f = 0; f < 4; f++)
    bk_draw_circle(boom, (int)f * 32 + 16, 16, 6 + 3 * (int)f, rgba(255, 200 - 40 * f, 80, 255 - 50 * f));
}

static void draw_box(const Play *g, const Target *t, double x, double y, double w, double h, uint32_t c) {
  BkCollideShape s;
  BkRect r = {0, 0, 0, 0};
  check(bk_collide_rect((float)x, (float)y, (float)w, (float)h, &s), "a rectangle");
  bk_camera_world_rect_to_screen(g->syncs.camera, (BkAabb){s.points[0], s.points[1]}, &r);
  fill_rect(t, r.x, r.y, r.w, r.h, c);
}

static void draw_sprites(const Play *g, const Target *t) {
  static BkEcsSpriteDraw draws[MAX_ENTITIES];
  size_t n = 0;
  check(bk_ecs_sprite_draws(g->world, draws, MAX_ENTITIES, &n), "the sprites");
  if (n > MAX_ENTITIES) n = MAX_ENTITIES;
#if defined(BK_GPU)
  if (t->canvas) {
    BkEcsGpuSpriteImage images[IMAGES];
    for (uint32_t i = 0; i < IMAGES; i++)
      images[i] =
          (BkEcsGpuSpriteImage){i + 1, g->sheets[i].made.image, g->sheets[i].is_cut ? &g->sheets[i].sheet : NULL};
    check(bk_ecs_draw_sprites_gpu(t->canvas, draws, n, g->syncs.camera, images, IMAGES), "drawing the sprites");
    return;
  }
#endif
  BkEcsSpriteImage images[IMAGES];
  for (uint32_t i = 0; i < IMAGES; i++)
    images[i] = (BkEcsSpriteImage){i + 1, g->sheets[i].surface, g->sheets[i].is_cut ? &g->sheets[i].sheet : NULL};
  check(bk_ecs_draw_sprites(t->surface, draws, n, g->syncs.camera, images, IMAGES), "drawing the sprites");
}

static void play_draw(void *user, const Target *t, BkGpuContext *context) {
  Play *g = user;
  const uint32_t light = rgba(235, 235, 245, 255);
  BkParticleStyle glow;
  char line[SAID_LINE];
  for (int i = 0; i < IMAGES && !g->made_pictures; i++) g->sheets[i].made = new_picture(context, g->sheets[i].surface);
  g->made_pictures = 1;
  reset_clip(t);
  fill(t, rgba(12, 14, 22, 255));
  set_clip(t, VIEWPORT.x, VIEWPORT.y, VIEWPORT.w, VIEWPORT.h);
  draw_box(g, t, 0, 0, ARENA_W, ARENA_H, rgba(26, 30, 44, 255));
  Entities walls = all_with(g->world, g->ids.wall);
  for (size_t i = 0; i < walls.count; i++) {
    P at = place(g->world, walls.at[i]);
    BkVec2 size = get(g->world, walls.at[i], COLLIDER, COLLIDER_SIZE).v;
    double w = size.x, h = size.y;
    draw_box(g, t, at.x - w / 2, at.y - h / 2, w, h, get(g->world, walls.at[i], g->ids.wall, 0).color);
  }
  bk_particle_style_init(&glow);
  glow.shape = BK_PARTICLE_DISC, glow.blend = BK_BLEND_ADD;
  draw_particle_set(t, g->syncs.particles, &glow, NULL, g->syncs.camera);
  draw_sprites(g, t);
  reset_clip(t);
  put(line, sizeof line, "score %d   coins %d   wave %d   kills %d   hp %d   entities %zu", score_of(g, SCORE_POINTS),
      score_of(g, SCORE_COINS), score_of(g, SCORE_WAVE), score_of(g, SCORE_KILLS),
      get(g->world, ship_of(g), g->ids.health, HEALTH_HP).i, entity_count(g));
  text(t, g->font, line, 12, 4, 15, light);
  text(t, g->font, "move: arrows/WASD   fire: Space   hold C: free the pods   F5 save   F9 load   R reset", 12, 22, 12,
       rgba(140, 150, 180, 255));
  if (!g->lines.count) return;
  put(line, sizeof line, "%s", g->lines.last[g->lines.count - 1]);
  text(t, g->font, cut(line, 40), W - 260, 4, 13, light);
}

/* ---- the game, for a window or a script */

static int play_running(const void *user) {
  return ((const Play *)user)->running;
}

/* Where everything is, for a script's log; the number at its end stands for the whole world's text. */
static void play_state(void *user, char *line, size_t cap) {
  const Play *g = user;
  BkEcsTransform ship = {{0, 0}, 0, {1, 1}};
  BkVec2 center = {0, 0};
  size_t len = 0, sprites = 0, particles = 0;
  uint64_t h = 0xcbf29ce484222325u; /* 64-bit FNV-1a */
  bk_ecs_world_to_text(g->world, NULL, 0, &len);
  uint8_t *world = malloc(len + 1);
  if (!world) die("out of memory");
  check(bk_ecs_world_to_text(g->world, world, len + 1, &len), "the world's text");
  for (size_t i = 0; i < len; i++) h = (h ^ world[i]) * 0x100000001b3u;
  free(world);
  bk_ecs_get_transform(g->world, ship_of(g), &ship);
  bk_camera_center(g->syncs.camera, &center);
  bk_ecs_sprite_draws(g->world, NULL, 0, &sprites);
  bk_particle_set_particle_count(g->syncs.particles, &particles);
  size_t n =
      put(line, cap, "tick %llu: ship %.3f, %.3f at %.2f, camera %.3f, %.3f, score %d, coins %d, wave %d, kills %d, ",
          (unsigned long long)g->ticks, ship.pos.x, ship.pos.y, ship.angle, center.x, center.y,
          score_of(g, SCORE_POINTS), score_of(g, SCORE_COINS), score_of(g, SCORE_WAVE), score_of(g, SCORE_KILLS));
  Entities all = all_with(g->world, g->ids.health);
  n += put(line + n, cap - n, "health");
  for (size_t i = 0; i < all.count; i++)
    n += put(line + n, cap - n, " %d", get(g->world, all.at[i], g->ids.health, HEALTH_HP).i);
  put(line + n, cap - n, ", entities %zu, sprites %zu, particles %zu, world %016llx, running: %s", entity_count(g),
      sprites, particles, (unsigned long long)h, g->running ? "yes" : "no");
}

static uint32_t component(Play *g, const char *name, const BkEcsFieldDef *fields, size_t n) {
  uint32_t id = 0;
  check(bk_ecs_register(g->world, S(name), fields, n, &id), name);
  return id;
}

#define FIELD(name, kind) \
  { S(name), kind, NULL, 0 }

static void register_components(Play *g) {
  static const char TEAMS[] = "player\ndrone";
  const BkEcsFieldDef ship[] = {FIELD("facing", BK_ECS_FIELD_VEC2), FIELD("cooldown", BK_ECS_FIELD_I32)};
  const BkEcsFieldDef health[] = {FIELD("hp", BK_ECS_FIELD_I32), {S("team"), BK_ECS_FIELD_ENUM, S(TEAMS)}};
  const BkEcsFieldDef route[] = {FIELD("leg", BK_ECS_FIELD_I32), FIELD("speed", BK_ECS_FIELD_F32)};
  const BkEcsFieldDef damage = FIELD("damage", BK_ECS_FIELD_I32), seconds = FIELD("left", BK_ECS_FIELD_F32);
  const BkEcsFieldDef ticks = FIELD("left", BK_ECS_FIELD_I32), value = FIELD("value", BK_ECS_FIELD_I32);
  const BkEcsFieldDef paint = FIELD("color", BK_ECS_FIELD_COLOR);
  const BkEcsFieldDef points[] = {FIELD("points", BK_ECS_FIELD_I32), FIELD("coins", BK_ECS_FIELD_I32),
                                  FIELD("wave", BK_ECS_FIELD_I32), FIELD("kills", BK_ECS_FIELD_I32)};
  const BkEcsFieldDef collected[] = {FIELD("entity", BK_ECS_FIELD_ENTITY), FIELD("value", BK_ECS_FIELD_I32)};
  g->ids.ship = component(g, "Ship", ship, COUNT(ship));
  g->ids.health = component(g, "Health", health, COUNT(health));
  g->ids.patrol = component(g, "Patrol", route, COUNT(route));
  g->ids.bullet = component(g, "Bullet", &damage, 1);
  g->ids.lifetime = component(g, "Lifetime", &seconds, 1);
  g->ids.flash = component(g, "Flash", &ticks, 1);
  g->ids.pickup = component(g, "Pickup", &value, 1);
  g->ids.wall = component(g, "Wall", &paint, 1);
  g->ids.score = component(g, "Score", points, COUNT(points));
  check(bk_ecs_register_event(g->world, S("Collected"), collected, 2, &g->ids.collected), "the Collected event");
}

static void print_names(const Play *g) {
  uint32_t count = 0;
  size_t systems = 0, n = 0;
  char name[64] = "";
  bk_actions_count(g->ctl, &count);
  printf("actions: ");
  for (uint32_t i = 0; i < count; i++) {
    bk_actions_name(g->ctl, i, (uint8_t *)name, sizeof name - 1, &n);
    printf("%s%.*s", i ? ", " : "", (int)n, name);
  }
  bk_ecs_schedule_len(g->syncs.schedule, &systems);
  printf("\nsystems: ");
  for (size_t i = 0; i < systems; i++) {
    bk_ecs_schedule_name(g->syncs.schedule, i, (uint8_t *)name, sizeof name - 1, &n);
    printf("%s%.*s", i ? ", " : "", (int)n, name);
  }
  printf("\nsave file: %s\n", g->save_path);
}

int main(int argc, char **argv) {
  static Play g;
  Options o = read_options(argc, argv);
  Golden golden = {0};
  g.running = 1, g.lines.keep = 3;
  if (o.out) {
    golden = golden_new(o.out);
    golden_path(&golden, "world.txt", g.save_path, sizeof g.save_path);
    g.lines.golden = &golden;
  } else {
    const char *folder = getenv("TMPDIR"), *path = option_value(&o, "--save");
    if (path)
      put(g.save_path, sizeof g.save_path, "%s", path);
    else
      put(g.save_path, sizeof g.save_path, "%s/ecs_demo_world.txt", folder ? folder : "/tmp");
  }
  check(bk_font_builtin(&g.font), "the built-in font");
  check(bk_actions_new(&g.ctl), "the actions");
  check(bk_actions_load(g.ctl, S(DEFAULTS)), "the default bindings");
  check(bk_ecs_world_new(&g.world), "the world");
  register_components(&g);
  make_sheets(&g);
  reset(&g);
  Game game = {.user = &g,
               .handle = play_handle,
               .step = play_step,
               .draw = play_draw,
               .running = play_running,
               .state = play_state};
  if (o.out) {
    char script[1024];
    play_script(&golden, beside(__FILE__, "ecs_demo.txt", script, sizeof script), &game, W, H);
    golden_close(&golden);
  } else {
    check(bk_gamepads_new(&g.pads), "the gamepads");
    print_names(&g);
    BkWindowOptions options = bk_window_options(W, H);
    Stats stats = run_game(&o, "brightkiln ECS", &options, &game);
    printf("entities: %zu, score: %d, wave: %d, ticks: %llu\n", entity_count(&g), score_of(&g, SCORE_POINTS),
           score_of(&g, SCORE_WAVE), (unsigned long long)g.ticks);
    print_summary(&stats);
    bk_gamepads_free(g.pads);
  }
  free_syncs(&g.syncs);
  for (int i = 0; i < IMAGES; i++) {
    free_picture(&g.sheets[i].made);
    bk_surface_free(g.sheets[i].surface);
  }
  bk_ecs_world_free(g.world);
  bk_actions_free(g.ctl);
  bk_font_free(g.font);
  return 0;
}

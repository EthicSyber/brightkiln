/* Editor demo: a small level editor over a BkEcsWorld, built from the tool panels of bk_ui_*.
 *
 *     cc -O2 -ffp-contract=off -Iinclude demos/ui/editor_demo.c -Ltarget/release -lbrightkiln -lm -o editor_demo
 *     ./editor_demo         # software window, callback loop
 *     ./editor_demo --poll  # game-style polling loop instead
 *     ./editor_demo --gpu   # GPU window (built with -DBK_GPU and a library with --features gpu)
 *     ./editor_demo --view  # with the second view window open from the start
 *
 * The level is a world: three group entities (Lights, Props, Enemies), each the parent of its objects. A dock holds
 * five panels: an outliner (the world's hierarchy), the game (a viewport showing the level), an objects table (sortable
 * by a click on a header), notes (a text area with undo and the clipboard) and the properties of the selected entity
 * (an entity inspector, inside an immediate-style panel). Pick an entity in the tree, the table or the game (a click on
 * it); the selection follows everywhere. The arrows, WASD or the left stick move the selected entity while the game has
 * the focus (or nothing does): moving a group moves its objects. N or the bottom face button picks the next object,
 * Delete removes the selection (a group with everything in it). F5 saves the world as text and F9 loads it back (--save
 * PATH picks the file; default: editor_demo_world.txt in the temp directory). Drag tab headers to rearrange the panels
 * (onto a stack, beside one, or out into a floating window); F2 (or the top face button) switches between the two
 * built-in layouts, F3 (or the left face button) floats the notes. F6 opens a second window, "view 2": the level alone,
 * zoomed in on the selection (the mouse wheel zooms, a click there picks); F6 again or its close button closes it. Tab
 * moves the focus through the panels; Esc goes back to the game, and quits from there. --frames N quits after N frames;
 * --log-stalls prints any long pause; --out FOLDER opens no window: it plays editor_demo.txt, a script of keys, clicks
 * and window sizes, and writes pictures, a log and the world it saved.
 *
 * How it is built (see the tutorial's UI chapter and its chapter on entities and systems):
 *
 * - The window's surface follows its size (BK_SURFACE_FOLLOW) in screen pixels: fit_window gives the UI the surface's
 *   size as its viewport and the window's scale factor as its scale, once after opening and on every BK_EV_RESIZED, so
 *   the dock reflows when the window is resized and is sharp on a high-DPI screen. The cursor is the UI's
 *   (bk_ui_cursor: resize arrows over split bars, a text bar in the notes, ...) or a hand over an object in the game,
 *   applied to the window every frame.
 * - The second view is a second window of the same kind (a GPU one shares the main window's GPU context). It shows the
 *   same Game: draw_view paints the level into it at its own size, handle_view takes its events (its keys go to the
 *   same actions, so the arrows move the selection from either window). With the callback loop it joins the main
 *   window's run through its set_on_frame call; with polling, the loop polls and flips it too. The game asks for it
 *   (view_wanted) and the App around it opens or closes it.
 * - The root holds a column: the dock (bk_ui_add_dock, filling the window) over a status line. The panels are named
 *   dock panels (bk_ui_add_dock_panel); their arrangement comes from layout text (bk_ui_set_dock_layout_text), which is
 *   also what F2 switches between, so a saved layout is just a string.
 * - Objects are entities with a Name, a Transform2D (relative to their group) and a Look component of the demo's own
 *   (shape, size, colour, visible); enemies also have a Bob. Where an object shows is its GlobalTransform2D, which
 *   bk_ecs_propagate_transforms works out every tick.
 * - The UI's sources read the world while they lay out; everything is on one thread, so nothing needs a lock of its
 * own.
 * - The outliner is bk_ecs_outliner_source: rows keyed by entity, so the selection survives edits. The table is a small
 *   BkUiRowSource over a query (every entity with a Look), also keyed by entity; a BK_UI_EVENT_SORTED event re-sorts
 *   its rows. bk_ui_view_invalidate refreshes them after an edit.
 * - The properties panel is immediate style: properties describes it as code every frame (bk_ui_imm_begin_tabs and
 *   bk_ui_imm_begin_tab pages, a bk_ui_imm_begin_split and a bk_ui_imm_begin_scroll log); the dock stays retained
 *   around it. The "Entity" page holds a property inspector (bk_ui_add_inspector, a retained widget added inside the
 *   immediate column, so it stays) over a BkEcsInspector: it shows every component of the selected entity, edits change
 *   the world (and so the scene), and bk_ui_inspector_refresh reads it again when it changes elsewhere.
 * - When the selection changes, the inspector jumps out of sight (opacity 0 and an offset, zero-duration animations
 *   that land on the next bk_ui_step) and its BK_UI_EVENT_ANIM_DONE event starts the slide and fade back in.
 * - The game is drawn into a render target the size of the viewport, as in ui_demo.c.
 * - Input goes to the UI first (bk_ui_handle_event); what it does not consume goes to the actions. Everything runs on a
 *   fixed 1/60 s step (bk_ui_step included). */
#include "../common/demo_common.h"

enum { W = 1100, H = 700, VIEW_W = 640, VIEW_H = 420 }; /* VIEW: the second view window's first size */
enum {
  GROUPS = 3,
  ROWS = 8,
  MAX_ENTITIES = 64,
  MAX_CLICKS = 8,
  NAME_CAP = 100,
  MAX_SHOTS = 8,
  LOG = 40,
  LOG_SHOWN = 12
};
#define STEP (1.0 / 60.0)
#define WORLD_W 480.0
#define WORLD_H 320.0
#define ZOOM_MIN 1.0
#define ZOOM_MAX 6.0
#define BG rgba(14, 16, 24, 255)
#define GRID rgba(44, 52, 72, 255)

static const char DEFAULTS[] =
    "axis move_x (deadzone 0.2) = keys left right, keys a d, pad left_x\n"
    "axis move_y (deadzone 0.2) = keys up down, keys w s, pad left_y\n"
    "button next = key n, pad south\n"
    "button layout = key f2, pad north\n"
    "button float = key f3, pad west\n"
    "button delete = key delete\n"
    "button save = key f5\n"
    "button load = key f9\n"
    "button quit = key escape\n"
    "button view = key f6\n";

static const char *const LAYOUTS[2] = {
    "brightkiln dock 1\n"
    "split horizontal\n"
    "  1 tabs *outliner\n"
    "  3 split vertical\n"
    "    2 tabs *game\n"
    "    1 tabs *objects notes\n"
    "  2 tabs *props\n",
    "brightkiln dock 1\n"
    "split horizontal\n"
    "  1 tabs *outliner objects notes\n"
    "  4 tabs *game\n"
    "float 700 60 320 380\n"
    "  tabs *props\n"};

enum { NAME, GROUP, X, Y, COLUMNS, UNSORTED = -1 };
static const char *const COLUMN_NAMES[COLUMNS] = {"Name", "Group", "X", "Y"};

enum { LIGHTS, PROPS, ENEMIES };
static const char *const GROUP_NAMES[GROUPS] = {"Lights", "Props", "Enemies"};

/* The level's objects: name, group, place and size. */
static const struct {
  const char *name;
  int group;
  float x, y, size;
} OBJECTS[ROWS] = {{"sun", LIGHTS, 60, 50, 16},      {"lamp", LIGHTS, 380, 70, 10},   {"crate", PROPS, 140, 230, 14},
                   {"barrel", PROPS, 200, 250, 11},  {"rock", PROPS, 330, 240, 18},   {"bat", ENEMIES, 260, 110, 9},
                   {"slime", ENEMIES, 100, 150, 12}, {"ghost", ENEMIES, 410, 180, 13}};

typedef struct {
  double x, y;
} P;

/* A target's scale and offset. */
typedef struct {
  double k, x, y;
} Fit;

/* How an object shows: the fields of the demo's Look component, in order. */
enum { ROUND, BOX };
enum { LOOK_SHAPE, LOOK_SIZE, LOOK_COLOR, LOOK_VISIBLE, LOOK_FIELDS };
typedef struct {
  uint32_t shape, color;
  double size;
  int visible;
} Look;

/* A list of entities. */
typedef struct {
  uint64_t at[MAX_ENTITIES];
  size_t count;
} Entities;

typedef struct {
  uint32_t dock, status, tree, scene, view, table, notes_panel, notes, props;
} Parts;

/* The lines the game said last. */
typedef struct {
  char lines[LOG][SAID_LINE];
  int count;
} Log;

/* Everything but the window: the editor's UI, the actions and the world. */
typedef struct {
  BkActions *ctl;
  BkUi *ui;
  Parts parts;
  BkEcsWorld *world;
  uint32_t look, bob; /* the demo's components */
  BkEcsInspector *source;
  int sort_column, sort_up;
  char save_path[1024];
  Lines lines;
  Log log;
  int running, click_count, layout, view_wanted, has_mouse, mouse_x, mouse_y, has_view_mouse, view_mouse_x,
      view_mouse_y;
  int32_t paused, grid_on;
  BkVec2 clicks[MAX_CLICKS];
  double acc, bob_speed, base_scale, view_zoom;
  uint64_t ticks, selected;   /* selected: an entity, 0 for none */
  uint32_t inspector, hiding; /* the inspector (made by `properties`) and the jump before its slide-in */
  char counts[300];           /* the World page's line of counts, once made */
  int scene_w, scene_h, view_w, view_h;
  Target scene; /* the render target, made for the kind of window at its first frame and again for a new size */
  Target shots[MAX_SHOTS]; /* a script's pictures of the second view */
  char shot_names[MAX_SHOTS][64];
  int shot_count;
} Play;

/* Says a line, and keeps it for the World page. */
#define SAY(g, ...) (say(&(g)->lines, __VA_ARGS__), keep_line(g))

static void keep_line(Play *g) {
  Log *l = &g->log;
  if (l->count == LOG) memmove(l->lines, l->lines + 1, sizeof l->lines - sizeof l->lines[0]), l->count--;
  strcpy(l->lines[l->count++], g->lines.last[g->lines.count - 1]);
}

/* ---- reading the world */

/* Every object: the entities with a Look. */
static Entities objects(const Play *g) {
  Entities e;
  BkEcsQuery query = {.with = &g->look, .with_count = 1};
  check(bk_ecs_query(g->world, &query, e.at, MAX_ENTITIES, &e.count), "the objects");
  if (e.count > MAX_ENTITIES) e.count = MAX_ENTITIES;
  return e;
}

static Entities roots(const Play *g) {
  Entities e;
  check(bk_ecs_roots(g->world, e.at, MAX_ENTITIES, &e.count), "the groups");
  if (e.count > MAX_ENTITIES) e.count = MAX_ENTITIES;
  return e;
}

static Entities descendants(const Play *g, uint64_t entity) {
  Entities e;
  check(bk_ecs_descendants(g->world, entity, e.at, MAX_ENTITIES, &e.count), "a group's objects");
  if (e.count > MAX_ENTITIES) e.count = MAX_ENTITIES;
  return e;
}

static size_t entity_count(const Play *g) {
  size_t n = 0;
  bk_ecs_len(g->world, &n);
  return n;
}

static const char *name_of(const Play *g, uint64_t entity, char buf[NAME_CAP]) {
  size_t n = 0;
  *buf = 0;
  if (entity && bk_ecs_get_name(g->world, entity, (uint8_t *)buf, NAME_CAP - 1, &n) == 1)
    buf[n < NAME_CAP - 1 ? n : NAME_CAP - 1] = 0;
  return buf;
}

static uint64_t parent_of(const Play *g, uint64_t entity) {
  uint64_t parent = 0;
  bk_ecs_parent(g->world, entity, &parent);
  return parent;
}

static P place(const Play *g, uint64_t entity) {
  BkEcsTransform t = {{0, 0}, 0, {1, 1}};
  bk_ecs_get_global_transform(g->world, entity, &t);
  return (P){t.pos.x, t.pos.y};
}

static double number_field(const Play *g, uint64_t entity, uint32_t component, uint32_t field) {
  BkEcsValue v = {0};
  bk_ecs_get_field(g->world, entity, component, field, &v);
  return v.f;
}

static Look look_of(const Play *g, uint64_t entity) {
  BkEcsValue shape = {0}, color = {0}, visible = {0};
  bk_ecs_get_field(g->world, entity, g->look, LOOK_SHAPE, &shape);
  bk_ecs_get_field(g->world, entity, g->look, LOOK_COLOR, &color);
  bk_ecs_get_field(g->world, entity, g->look, LOOK_VISIBLE, &visible);
  return (Look){shape.u, color.color, number_field(g, entity, g->look, LOOK_SIZE), visible.i != 0};
}

/* Whether object `a` comes before `b` in the table's order going up. */
static int comes_before(const Play *g, uint64_t a, uint64_t b) {
  char one[NAME_CAP], two[NAME_CAP];
  double order;
  if (g->sort_column == NAME || g->sort_column == GROUP) {
    int by_group = g->sort_column == GROUP;
    order = strcmp(name_of(g, by_group ? parent_of(g, a) : a, one), name_of(g, by_group ? parent_of(g, b) : b, two));
  } else {
    P p = place(g, a), q = place(g, b);
    order = g->sort_column == X ? p.x - q.x : p.y - q.y;
  }
  return order != 0 ? order < 0 : a < b;
}

static Entities sorted_objects(const Play *g) {
  Entities e = objects(g);
  for (size_t i = 1; g->sort_column != UNSORTED && i < e.count; i++) { /* an insertion sort: there are a few objects */
    uint64_t one = e.at[i];
    size_t k = i;
    while (k && comes_before(g, one, e.at[k - 1]) == g->sort_up) e.at[k] = e.at[k - 1], k--;
    e.at[k] = one;
  }
  return e;
}

/* The table: every object in the game's sort order, one cell per column. */
static size_t table_count(void *user, int32_t has_parent, uint64_t parent) {
  (void)parent;
  return has_parent ? 0 : objects(user).count;
}

static void table_row(void *user, int32_t has_parent, uint64_t parent, size_t index, BkUiRow *row) {
  const Play *g = user;
  Entities all = sorted_objects(g);
  char cell[NAME_CAP];
  (void)has_parent, (void)parent;
  if (index >= all.count) return;
  P at = place(g, all.at[index]);
  bk_ui_row_set_key(row, all.at[index]);
  bk_ui_row_add_cell(row, S(name_of(g, all.at[index], cell)));
  bk_ui_row_add_cell(row, S(name_of(g, parent_of(g, all.at[index]), cell)));
  put(cell, sizeof cell, "%.0f", at.x);
  bk_ui_row_add_cell(row, S(cell));
  put(cell, sizeof cell, "%.0f", at.y);
  bk_ui_row_add_cell(row, S(cell));
}

/* The world's scale and offset inside a render target of this size (letterboxed). */
static Fit fit(int w, int h) {
  double k = fmin(w / WORLD_W, h / WORLD_H);
  return (Fit){k, (w - WORLD_W * k) / 2, (h - WORLD_H * k) / 2};
}

/* ---- building the editor */

static const BkUiSize FILL = {BK_UI_SIZE_FILL, 1}, FIT = {BK_UI_SIZE_FIT, 0};

static void fill_place(BkUi *u, uint32_t id) {
  check(bk_ui_set_size(u, id, FILL, FILL), "a widget's size");
}

static void build(Play *g) {
  BkUi *u = g->ui;
  Parts *w = &g->parts;
  BkSurface *blank = NULL;
  BkUiRowSource tree_rows, table_rows = {.user = g, .count = table_count, .row = table_row};
  uint32_t bad_line = 0;
  uint32_t column = MADE(bk_ui_add_column, u, BK_UI_ROOT);
  fill_place(u, column);
  w->dock = MADE(bk_ui_add_dock, u, column);
  fill_place(u, w->dock);
  w->status = MADE(bk_ui_add_label, u, column, S(""));
  bk_ui_set_margin(u, w->status, (BkUiEdges){8, 4, 8, 4});

  uint32_t outliner = MADE(bk_ui_add_dock_panel, u, w->dock, S("outliner"), S("Outliner"));
  uint32_t game = MADE(bk_ui_add_dock_panel, u, w->dock, S("game"), S("Game"));
  uint32_t object_panel = MADE(bk_ui_add_dock_panel, u, w->dock, S("objects"), S("Objects"));
  w->notes_panel = MADE(bk_ui_add_dock_panel, u, w->dock, S("notes"), S("Notes"));
  w->props = MADE(bk_ui_add_dock_panel, u, w->dock, S("props"), S("Properties"));
  check(bk_ui_set_dock_layout_text(u, w->dock, S(LAYOUTS[0]), &bad_line), "the layout");

  w->tree = MADE(bk_ui_add_tree, u, outliner);
  fill_place(u, w->tree);
  check(bk_ecs_outliner_source(g->world, &tree_rows), "the outliner");
  check(bk_ui_set_view_source(u, w->tree, &tree_rows), "the tree's rows");

  check(bk_surface_new(1, 1, &blank), "an image");
  w->scene = MADE(bk_ui_register_image, u, blank);
  bk_surface_free(blank);
  w->view = MADE(bk_ui_add_viewport, u, game, w->scene);
  fill_place(u, w->view);

  w->table = MADE(bk_ui_add_table, u, object_panel);
  fill_place(u, w->table);
  for (int i = 0; i < COLUMNS; i++) {
    size_t index = 0;
    BkUiSize width = i ? (BkUiSize){BK_UI_SIZE_FIXED, 70} : FIT;
    check(bk_ui_add_table_column(u, w->table, S(COLUMN_NAMES[i]), width, &index), "a column");
  }
  check(bk_ui_set_view_source(u, w->table, &table_rows), "the table's rows");

  w->notes = MADE(bk_ui_add_text_area, u, w->notes_panel,
                  S("Level 1 notes\n- the ghost guards the lamp\n- move the crate?\n"));
  fill_place(u, w->notes);
  bk_ui_set_wrap(u, w->notes, 1);
}

/* ---- the selection and changes to the world */

/* The selected entity, while it is alive (else 0). */
static uint64_t current(const Play *g) {
  return g->selected && bk_ecs_alive(g->world, g->selected) == 1 ? g->selected : 0;
}

/* Selects an entity everywhere: the tree, the table and the properties follow. */
static void select_entity(Play *g, uint64_t entity) {
  BkUi *u = g->ui;
  const Parts *w = &g->parts;
  char name[NAME_CAP];
  int is_object = bk_ecs_has_id(g->world, entity, g->look) == 1;
  g->selected = entity;
  bk_ui_set_selection(u, w->tree, &entity, 1);
  bk_ui_set_view_cursor(u, w->tree, entity);
  bk_ui_scroll_to_row(u, w->tree, entity);
  bk_ui_set_selection(u, w->table, &entity, is_object ? 1 : 0);
  if (is_object) {
    bk_ui_set_view_cursor(u, w->table, entity);
    bk_ui_scroll_to_row(u, w->table, entity);
  }
  bk_ecs_inspector_set_entity(g->source, entity);
  if (g->inspector) {
    const float unseen[4] = {0}, aside[4] = {-24};
    bk_ui_inspector_refresh(u, g->inspector);
    /* Jump out of sight (zero durations land on the next step); its "done" event starts the slide back in. */
    bk_ui_animate(u, g->inspector, BK_UI_ANIM_OPACITY, unseen, 0, 0, BK_UI_EASE_OUT_QUAD, &g->hiding);
    bk_ui_animate(u, g->inspector, BK_UI_ANIM_OFFSET, aside, 0, 0, BK_UI_EASE_OUT_QUAD, NULL);
  }
  SAY(g, "selected %s", name_of(g, entity, name));
}

/* The world changed: the views and the inspector read it again. */
static void edited(Play *g) {
  bk_ecs_propagate_transforms(g->world);
  bk_ui_view_invalidate(g->ui, g->parts.tree);
  bk_ui_view_invalidate(g->ui, g->parts.table);
  if (g->inspector) bk_ui_inspector_refresh(g->ui, g->inspector);
}

/* A new world (new level, or loaded): transforms, views and the selection start again. */
static void world_changed(Play *g) {
  bk_ecs_propagate_transforms(g->world);
  Entities groups = roots(g);
  for (size_t i = 0; i < groups.count; i++) bk_ui_set_expanded(g->ui, g->parts.tree, groups.at[i], 1);
  g->selected = 0, *g->counts = 0;
  edited(g);
  Entities all = objects(g);
  if (all.count) select_entity(g, all.at[0]);
}

static void set_field(Play *g, uint64_t entity, uint32_t component, uint32_t field, BkEcsValue value) {
  check(bk_ecs_set_field(g->world, entity, component, field, &value), "a component's field");
}

static uint64_t spawn(Play *g, const char *name, float x, float y) {
  const BkEcsTransform t = {{x, y}, 0, {1, 1}};
  uint64_t entity = 0;
  check(bk_ecs_spawn(g->world, &entity), "an entity");
  check(bk_ecs_set_name(g->world, entity, S(name)), "a name");
  check(bk_ecs_set_transform(g->world, entity, &t), "a place");
  return entity;
}

/* Fills the emptied world with the level: a group entity per group, its objects as children. */
static void new_level(Play *g) {
  const uint32_t colors[GROUPS] = {rgba(250, 220, 120, 255), rgba(170, 130, 90, 255), rgba(220, 90, 110, 255)};
  uint64_t groups[GROUPS];
  bk_ecs_clear(g->world);
  for (int i = 0; i < GROUPS; i++) groups[i] = spawn(g, GROUP_NAMES[i], 0, 0);
  for (int i = 0; i < ROWS; i++) {
    int group = OBJECTS[i].group;
    uint64_t e = spawn(g, OBJECTS[i].name, OBJECTS[i].x, OBJECTS[i].y);
    bk_ecs_add_id(g->world, e, g->look);
    set_field(g, e, g->look, LOOK_SHAPE, (BkEcsValue){.kind = BK_ECS_FIELD_ENUM, .u = group == PROPS ? BOX : ROUND});
    set_field(g, e, g->look, LOOK_SIZE, (BkEcsValue){.kind = BK_ECS_FIELD_F32, .f = OBJECTS[i].size});
    set_field(g, e, g->look, LOOK_COLOR, (BkEcsValue){.kind = BK_ECS_FIELD_COLOR, .color = colors[group]});
    set_field(g, e, g->look, LOOK_VISIBLE, (BkEcsValue){.kind = BK_ECS_FIELD_BOOL, .i = 1});
    if (group == ENEMIES) {
      bk_ecs_add_id(g->world, e, g->bob);
      set_field(g, e, g->bob, 0, (BkEcsValue){.kind = BK_ECS_FIELD_F32, .f = 2});
      set_field(g, e, g->bob, 1, (BkEcsValue){.kind = BK_ECS_FIELD_F32, .f = 6});
    }
    check(bk_ecs_set_parent(g->world, e, groups[group], SIZE_MAX), "a parent");
  }
  world_changed(g);
}

/* Where an object shows: its global position, bobbing up and down with a Bob. */
static P position(const Play *g, uint64_t entity) {
  P at = place(g, entity);
  if (bk_ecs_has_id(g->world, entity, g->bob) == 1) {
    double speed = number_field(g, entity, g->bob, 0), height = number_field(g, entity, g->bob, 1);
    at.y +=
        sin((double)g->ticks * STEP * speed * g->bob_speed + (uint32_t)entity) * height; /* (each at its own moment) */
  }
  return at;
}

static void delete_selected(Play *g) {
  uint64_t entity = current(g), next = 0;
  char name[NAME_CAP];
  if (!entity) return;
  /* The next object after it and everything under it, in entity order. */
  uint32_t last = (uint32_t)entity;
  Entities under = descendants(g, entity), all = objects(g);
  for (size_t i = 0; i < under.count; i++)
    if ((uint32_t)under.at[i] > last) last = (uint32_t)under.at[i];
  for (size_t i = 0; i < all.count; i++)
    if ((uint32_t)all.at[i] > last && (!next || (uint32_t)all.at[i] < (uint32_t)next)) next = all.at[i];
  name_of(g, entity, name);
  bk_ecs_destroy(g->world, entity); /* recursive: a group takes its objects with it */
  g->selected = 0;
  bk_ecs_inspector_set_entity(g->source, 0);
  edited(g);
  SAY(g, "deleted %s", name);
  all = objects(g);
  if (all.count) select_entity(g, next ? next : all.at[0]);
}

static void save_world(Play *g) {
  check(bk_ecs_world_save(g->world, S(g->save_path)), "saving the world");
  SAY(g, "saved %zu entities", entity_count(g));
}

static void load_world(Play *g) {
  size_t count = 0;
  uint32_t bad_line = 0;
  FILE *f = fopen(g->save_path, "rb");
  if (!f) {
    SAY(g, "nothing saved yet");
    return;
  }
  fclose(f);
  bk_ecs_clear(g->world);
  check(bk_ecs_world_load(g->world, S(g->save_path), NULL, 0, &count, &bad_line), "loading the world");
  world_changed(g);
  SAY(g, "loaded %zu entities", entity_count(g));
}

/* ---- finding what is under a point */

/* The visible object nearest to a point of a target drawn with this fit, if one is under it (else 0). */
static uint64_t entity_at(const Play *g, double x, double y, Fit f) {
  double wx = (x - f.x) / f.k, wy = (y - f.y) / f.k, best = 0;
  uint64_t found = 0;
  Entities all = objects(g);
  for (size_t i = 0; i < all.count; i++) {
    Look look = look_of(g, all.at[i]);
    P at = position(g, all.at[i]);
    double d = length(at.x - wx, at.y - wy);
    if (look.visible && d <= look.size + 4 && (!found || d < best)) best = d, found = all.at[i];
  }
  return found;
}

/* The second view's scale and offset for a target of this size: zoomed in, centred on the selection (on the level's
 * middle when nothing is selected). */
static Fit view_fit(const Play *g, int w, int h) {
  double k = fmin(w / WORLD_W, h / WORLD_H) * g->view_zoom;
  uint64_t entity = current(g);
  P c = {WORLD_W / 2, WORLD_H / 2};
  if (entity) c = position(g, entity);
  return (Fit){k, w / 2.0 - c.x * k, h / 2.0 - c.y * k};
}

/* ---- the properties, in the immediate style */

/* Makes the widget of the last call fill its place, the first time; gives whether it is new. */
static int fill_new(Play *g, uint32_t id) {
  int is_new = bk_ui_imm_created(g->ui) == 1;
  if (is_new) fill_place(g->ui, id);
  return is_new;
}

/* How many objects show in each group. */
static void count_visible(Play *g) {
  Entities groups = roots(g);
  char name[NAME_CAP];
  size_t n = 0;
  *g->counts = 0;
  for (size_t i = 0; i < groups.count; i++) {
    Entities under = descendants(g, groups.at[i]);
    int visible = 0;
    for (size_t k = 0; k < under.count; k++)
      visible += bk_ecs_has_id(g->world, under.at[k], g->look) == 1 && look_of(g, under.at[k]).visible;
    n += put(g->counts + n, sizeof g->counts - n, "%s%s: %d", i ? "   " : "", name_of(g, groups.at[i], name), visible);
  }
}

static void world_page(Play *g, int shown) {
  BkUi *u = g->ui;
  const BkUiEdges edges = {8, 8, 8, 8};
  float speed = (float)g->bob_speed;
  fill_new(g, MADE(bk_ui_imm_begin_split, u, BK_UI_VERTICAL));
  uint32_t column = MADE(bk_ui_imm_begin_column, u);
  int is_new = bk_ui_imm_created(u) == 1;
  bk_ui_imm_pane_weight(u, 1);
  if (is_new) bk_ui_set_padding(u, column, &edges), bk_ui_set_gap(u, column, 6);
  bk_ui_imm_checkbox(u, S("Pause the level"), &g->paused);
  bk_ui_imm_checkbox(u, S("Show the grid"), &g->grid_on);
  MADE(bk_ui_imm_begin_row, u);
  MADE(bk_ui_imm_label, u, S("Bob speed"));
  bk_ui_imm_slider(u, 0, 3, &speed);
  g->bob_speed = speed;
  bk_ui_imm_end_scope(u);
  MADE(bk_ui_imm_begin_row, u);
  if (bk_ui_imm_button(u, S("Save")) == 1) save_world(g);
  if (bk_ui_imm_button(u, S("Load")) == 1) load_world(g);
  bk_ui_imm_end_scope(u);
  if (bk_ui_imm_button(u, S("Reset the level")) == 1) {
    new_level(g);
    SAY(g, "level reset");
  }
  bk_ui_imm_end_scope(u);
  MADE(bk_ui_imm_begin_scroll, u);
  bk_ui_imm_pane_weight(u, 2);
  /* Counting is the "expensive" update: done only while the page shows (the label is still called when hidden, with the
   * last text, so it stays). */
  if (shown || !*g->counts) count_visible(g);
  MADE(bk_ui_imm_label, u, S(g->counts));
  int first = g->log.count > LOG_SHOWN ? g->log.count - LOG_SHOWN : 0;
  for (int i = first; i < g->log.count; i++) {
    char id[16];
    put(id, sizeof id, "log%d", i - first);
    bk_ui_imm_id(u, S(id));
    MADE(bk_ui_imm_label, u, S(g->log.lines[i]));
  }
  bk_ui_imm_end_scope(u);
  bk_ui_imm_end_scope(u);
}

/* Describes the properties panel from the selection; runs every frame (after input, before drawing). */
static void properties(Play *g) {
  BkUi *u = g->ui;
  const BkUiEdges edges = {6, 6, 6, 6};
  check(bk_ui_imm_begin(u, g->parts.props), "the properties");
  fill_new(g, MADE(bk_ui_imm_begin_tabs, u));
  bk_ui_imm_begin_tab(u, S("Entity"));
  uint32_t column = MADE(bk_ui_imm_begin_column, u);
  if (fill_new(g, column)) {
    BkUiPropertySource source;
    bk_ui_set_padding(u, column, &edges);
    /* A retained widget inside an immediate scope: the scope keeps what it did not make. */
    g->inspector = MADE(bk_ui_add_inspector, u, column);
    fill_place(u, g->inspector);
    bk_ui_set_inspector_name_width(u, g->inspector, 130);
    check(bk_ecs_inspector_source(g->source, &source), "the inspector's source");
    check(bk_ui_set_inspector_source(u, g->inspector, &source), "the inspector");
  }
  if (!current(g)) MADE(bk_ui_imm_label, u, S("Nothing selected"));
  bk_ui_imm_end_scope(u);
  bk_ui_imm_end_scope(u);
  world_page(g, bk_ui_imm_begin_tab(u, S("World")) == 1);
  bk_ui_imm_end_scope(u);
  bk_ui_imm_end_scope(u);
  check(bk_ui_imm_end(u), "the end of the properties");
}

/* ---- frames */

static uint32_t focused(const Play *g) {
  uint32_t id = 0;
  return bk_ui_focused(g->ui, &id) == 1 ? id : 0;
}

/* Whether a panel widget (not the game's viewport) has the focus. */
static int in_panel(const Play *g) {
  uint32_t f = focused(g);
  return f && f != g->parts.view;
}

static uint32_t action(const BkActions *a, const char *name) {
  uint32_t id = 0;
  check(bk_actions_id(a, S(name), &id), name);
  return id;
}

static int pressed(const Play *g, const char *name) {
  return bk_actions_pressed(g->ctl, action(g->ctl, name)) == 1;
}

static void on_ui(Play *g, const BkUiEvent *e) {
  const Parts *w = &g->parts;
  uint64_t first = 0;
  size_t n = 0;
  if (e->kind == BK_UI_EVENT_CHANGED && (e->widget == w->tree || e->widget == w->table)) {
    bk_ui_selection(g->ui, e->widget, &first, 1, &n);
    if (n && first != g->selected) select_entity(g, first);
  } else if (e->kind == BK_UI_EVENT_SORTED && e->widget == w->table) {
    size_t column = (size_t)e->data;
    g->sort_column = (int)column, g->sort_up = e->ascending != 0;
    bk_ui_set_sort_indicator(g->ui, w->table, &column, g->sort_up);
    bk_ui_view_invalidate(g->ui, w->table);
    SAY(g, "sorted by %s (%s)", COLUMN_NAMES[column], g->sort_up ? "up" : "down");
  } else if (e->kind == BK_UI_EVENT_EDITED && e->widget == g->inspector) {
    char name[NAME_CAP];
    edited(g);
    SAY(g, "%s edited", name_of(g, current(g), name));
  } else if (e->kind == BK_UI_EVENT_ANIM_DONE && g->hiding && e->data == g->hiding) {
    const float seen[4] = {1}, home[4] = {0};
    g->hiding = 0;
    bk_ui_animate(g->ui, e->widget, BK_UI_ANIM_OPACITY, seen, 0.25f, 0, BK_UI_EASE_LINEAR, NULL);
    bk_ui_animate(g->ui, e->widget, BK_UI_ANIM_OFFSET, home, 0.25f, 0, BK_UI_EASE_OUT_QUAD,
                  NULL); /* fast, then settling */
  } else if (e->kind == BK_UI_EVENT_DOCKED) {
    SAY(g, "panels rearranged");
  } else if (e->kind == BK_UI_EVENT_BACK && e->widget != w->view) {
    bk_ui_focus(g->ui, w->view);
  }
}

static void game_tick(Play *g, double held_x, double held_y) {
  uint64_t entity = current(g);
  BkEcsTransform t;
  bk_ui_step(g->ui, (float)STEP);
  if (!g->paused) g->ticks++;
  if (!entity || (held_x == 0 && held_y == 0) || bk_ecs_get_transform(g->world, entity, &t) != 1) return;
  t.pos.x = (float)clampd(t.pos.x + held_x * 2, -WORLD_W, WORLD_W);
  t.pos.y = (float)clampd(t.pos.y + held_y * 2, -WORLD_H, WORLD_H);
  bk_ecs_set_transform(g->world, entity, &t);
  bk_ecs_propagate_transforms(g->world);
  bk_ui_view_invalidate(g->ui, g->parts.table);
  bk_ui_inspector_refresh(g->ui, g->inspector);
}

static void select_next(Play *g) {
  Entities all = objects(g);
  uint64_t entity = current(g);
  size_t next = 0;
  for (size_t i = 0; i < all.count; i++)
    if (all.at[i] == entity) next = (i + 1) % all.count;
  if (all.count) select_entity(g, all.at[next]);
}

static void switch_layout(Play *g) {
  uint32_t bad_line = 0;
  g->layout = !g->layout;
  check(bk_ui_set_dock_layout_text(g->ui, g->parts.dock, S(LAYOUTS[g->layout]), &bad_line), "the layout");
  SAY(g, "layout %d", g->layout + 1);
}

static void float_notes(Play *g) {
  const BkUiDockTarget target = {.kind = BK_UI_DOCK_FLOAT, .rect = {420, 300, 360, 240}};
  check(bk_ui_dock_move(g->ui, g->parts.notes_panel, &target), "floating the notes");
  SAY(g, "notes float");
}

/* The commands' keys; the ones about the selection only while no panel has the focus. */
static void read_commands(Play *g, int panel) {
  if (pressed(g, "next") && !panel) select_next(g);
  if (pressed(g, "delete") && !panel) delete_selected(g);
  if (pressed(g, "save")) save_world(g);
  if (pressed(g, "load")) load_world(g);
  if (pressed(g, "layout")) switch_layout(g);
  if (pressed(g, "float")) float_notes(g);
  if (pressed(g, "view")) {
    g->view_wanted = !g->view_wanted;
    SAY(g, "%s", g->view_wanted ? "view 2 open" : "view 2 closed");
  }
  if (pressed(g, "quit") && !panel) {
    SAY(g, "quit pressed");
    g->running = 0;
  }
}

/* Reads this frame's input, then advances by `dt` seconds of real time in whole 1/60 s ticks. */
static void play_step(void *user, double dt) {
  Play *g = user;
  BkUiEvent e;
  float x = 0, y = 0;
  size_t lines = 0;
  char status[400], name[NAME_CAP];
  bk_actions_update(g->ctl);
  int panel = in_panel(g);
  read_commands(g, panel);
  while (bk_ui_poll(g->ui, &e) == 1) on_ui(g, &e);
  for (int i = 0; i < g->click_count; i++) { /* a click in the game selects the nearest object under it */
    uint64_t hit = entity_at(g, g->clicks[i].x, g->clicks[i].y, fit(g->scene_w, g->scene_h));
    if (hit) select_entity(g, hit);
  }
  g->click_count = 0;
  if (!panel) {
    bk_actions_value(g->ctl, action(g->ctl, "move_x"), &x);
    bk_actions_value(g->ctl, action(g->ctl, "move_y"), &y);
  }
  g->acc = fmin(g->acc + dt, 0.25);
  while (g->acc >= STEP - 1e-9) {
    g->acc -= STEP;
    game_tick(g, x, y);
  }
  properties(g); /* after input and the ticks, before drawing */
  bk_ui_text_line_count(g->ui, g->parts.notes, &lines);
  put(status, sizeof status,
      "%s selected   notes: %zu lines   F2: layout   F3: float the notes   F6: view 2   N: next   Del: delete   "
      "F5/F9: save/load   Esc: back / quit",
      current(g) ? name_of(g, current(g), name) : "nothing", lines);
  bk_ui_set_text(g->ui, g->parts.status, S(status));
}

/* Fits the UI to a following surface on a window with scale factor `scale`. */
static void fit_window(Play *g, int w, int h, double scale) {
  bk_ui_set_viewport(g->ui, (uint32_t)w, (uint32_t)h);
  g->base_scale = scale;
  check(bk_ui_set_scale(g->ui, (float)scale), "the scale");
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
  /* Where the pointer is, unless a widget took it (a panel or floating window over the game, say). */
  if (e->kind == BK_EV_MOUSEMOTION) g->has_mouse = !used, g->mouse_x = e->a, g->mouse_y = e->b;
  if (e->kind == BK_EV_MOUSEDOWN) g->has_mouse = !used, g->mouse_x = e->b, g->mouse_y = e->c;
  if (e->kind == BK_EV_MOUSELEAVE) g->has_mouse = 0;
  if (!used || e->kind == BK_EV_KEYUP || e->kind == BK_EV_MOUSEUP) bk_actions_handle_event(g->ctl, e);
  if (e->kind == BK_EV_MOUSEDOWN && e->a == 1 && !used && g->click_count < MAX_CLICKS) {
    BkVec2 *at = &g->clicks[g->click_count]; /* where in the render target, in its pixels */
    if (bk_ui_viewport_point(g->ui, g->parts.view, e->b, e->c, &at->x, &at->y) == 1) g->click_count++;
  }
  return g->running;
}

/* The main window's cursor shape now: the UI's, or a hand over an object in the game's viewport. */
static uint32_t play_cursor(const void *user) {
  const Play *g = user;
  uint32_t shape = 0;
  float x, y;
  bk_ui_cursor(g->ui, &shape);
  if (shape == BK_CURSOR_ARROW && g->has_mouse &&
      bk_ui_viewport_point(g->ui, g->parts.view, g->mouse_x, g->mouse_y, &x, &y) == 1 &&
      entity_at(g, x, y, fit(g->scene_w, g->scene_h)))
    return BK_CURSOR_HAND;
  return shape;
}

/* ---- the second view */

/* An event of the second view's window. Gives 0 when that window should close (its close button). */
static int handle_view(Play *g, const BkInputEvent *e) {
  if (e->kind == BK_EV_QUIT) {
    g->view_wanted = g->has_view_mouse = 0;
    SAY(g, "view 2 closed (its close button)");
    return 0;
  }
  if (e->kind == BK_EV_MOUSEMOTION) g->has_view_mouse = 1, g->view_mouse_x = e->a, g->view_mouse_y = e->b;
  if (e->kind == BK_EV_MOUSELEAVE) g->has_view_mouse = 0;
  if (e->kind == BK_EV_MOUSEDOWN && e->a == 1) {
    g->has_view_mouse = 1, g->view_mouse_x = e->b, g->view_mouse_y = e->c;
    uint64_t hit = entity_at(g, e->b, e->c, view_fit(g, g->view_w, g->view_h));
    if (hit) select_entity(g, hit);
  }
  if (e->kind == BK_EV_MOUSEWHEEL && e->fy != 0)
    g->view_zoom = clampd(g->view_zoom * (e->fy > 0 ? 1.25 : 0.8), ZOOM_MIN, ZOOM_MAX);
  if (e->kind == BK_EV_KEYDOWN || e->kind == BK_EV_KEYUP)
    bk_actions_handle_event(g->ctl, e); /* the same actions: the arrows move the selection from here too */
  return 1;
}

/* The second view's cursor shape now: a hand over an object, else the arrow. */
static uint32_t view_cursor(const Play *g) {
  int over = g->has_view_mouse && entity_at(g, g->view_mouse_x, g->view_mouse_y, view_fit(g, g->view_w, g->view_h));
  return over ? BK_CURSOR_HAND : BK_CURSOR_ARROW;
}

/* ---- drawing */

/* Keeps the registered image the size of the viewport's rectangle. */
static void fit_target(Play *g) {
  BkUiRect r = {0, 0, 1, 1};
  BkSurface *blank = NULL;
  bk_ui_layout(g->ui);
  if (bk_ui_rect(g->ui, g->parts.view, &r) != 1) r.w = r.h = 1;
  int w = r.w > 1 ? r.w : 1, h = r.h > 1 ? r.h : 1;
  if (w == g->scene_w && h == g->scene_h) return;
  g->scene_w = w, g->scene_h = h;
  free_target(&g->scene);
  check(bk_surface_new((uint32_t)w, (uint32_t)h, &blank), "a render target");
  check(bk_ui_update_image(g->ui, g->parts.scene, blank), "the scene's size");
  bk_surface_free(blank);
}

static int px(double offset, double k, double v) {
  return (int)(offset + v * k);
}

/* Draws the level on a target of either kind (the calls are the same), placed by a fit. */
static void paint(const Play *g, const Target *t, Fit f) {
  double k = f.k;
  int w, h;
  target_size(t, &w, &h);
  fill_rect(t, 0, 0, w, h, BG);
  fill_rect(t, (int)f.x, (int)f.y, (int)(WORLD_W * k), (int)(WORLD_H * k), rgba(34, 40, 56, 255));
  for (int x = 0; g->grid_on && x <= (int)WORLD_W; x += 40)
    line(t, px(f.x, k, x), px(f.y, k, 0), px(f.x, k, x), px(f.y, k, WORLD_H), 1, GRID);
  for (int y = 0; g->grid_on && y <= (int)WORLD_H; y += 40)
    line(t, px(f.x, k, 0), px(f.y, k, y), px(f.x, k, WORLD_W), px(f.y, k, y), 1, GRID);
  Entities all = objects(g);
  for (size_t i = 0; i < all.count; i++) {
    Look look = look_of(g, all.at[i]);
    P at = position(g, all.at[i]);
    int x = px(f.x, k, at.x), y = px(f.y, k, at.y), r = look.size * k >= 2 ? (int)(look.size * k) : 2;
    if (!look.visible) continue;
    if (look.shape == BOX)
      fill_rect(t, x - r, y - r, 2 * r, 2 * r, look.color);
    else
      circle(t, x, y, r, look.color);
    if (all.at[i] == g->selected) ring(t, x, y, r + (4 * k >= 3 ? (int)(4 * k) : 3), 2, rgba(255, 255, 255, 200));
  }
}

/* Draws a frame: the level into its render target, then the UI. */
static void play_draw(void *user, const Target *t, BkGpuContext *context) {
  Play *g = user;
  int w, h;
  fit_target(g);
  target_size(t, &w, &h);
  fill_rect(t, 0, 0, w, h, BG);
  if (!g->scene.surface && !g->scene.canvas)
    g->scene = new_offscreen(context, (uint32_t)g->scene_w, (uint32_t)g->scene_h);
  paint(g, &g->scene, fit(g->scene_w, g->scene_h));
  show_scene(g->ui, g->parts.scene, &g->scene);
  draw_ui(g->ui, t);
}

/* Draws the second view: the level alone at the target's size. */
static void draw_view(Play *g, const Target *t) {
  target_size(t, &g->view_w, &g->view_h);
  paint(g, t, view_fit(g, g->view_w, g->view_h));
}

/* ---- the game for a script */

static int play_running(const void *user) {
  return ((const Play *)user)->running;
}

/* Where everything is, for a script's log. */
static void play_state(void *user, char *line, size_t cap) {
  const Play *g = user;
  const struct {
    const char *name;
    int on;
  } flags[] = {{"paused", g->paused}, {"grid", g->grid_on}, {"view", g->view_wanted}};
  Entities all = sorted_objects(g);
  char name[NAME_CAP], on[64] = "";
  size_t at = 0, floats = 0, lines = 0;
  for (size_t i = 0; i < COUNT(flags); i++)
    if (flags[i].on) at += put(on + at, sizeof on - at, "%s%s", at ? " " : "", flags[i].name);
  bk_ui_dock_floats(g->ui, g->parts.dock, NULL, 0, &floats);
  bk_ui_text_line_count(g->ui, g->parts.notes, &lines);
  size_t n = put(line, cap, "tick %llu: %zu entities, selected %s, by %s %s: ", (unsigned long long)g->ticks,
                 entity_count(g), current(g) ? name_of(g, current(g), name) : "nothing",
                 g->sort_column == UNSORTED ? "the start" : COLUMN_NAMES[g->sort_column], g->sort_up ? "up" : "down");
  for (size_t i = 0; i < all.count; i++) {
    Look look = look_of(g, all.at[i]);
    P p = place(g, all.at[i]);
    n += put(line + n, cap - n, "%s%s %.1f,%.1f %s %.1f%s", i ? "; " : "", name_of(g, all.at[i], name), p.x, p.y,
             look.shape == BOX ? "box" : "round", look.size, look.visible ? "" : " hidden");
  }
  n += put(line + n, cap - n, ". on [%s], bob %.2f, layout %d with %zu floating, notes %zu lines, zoom %.3f, ", on,
           g->bob_speed, g->layout + 1, floats, lines, g->view_zoom);
  put(line + n, cap - n, "focus %u, scene %dx%d, running: %s", focused(g), g->scene_w, g->scene_h,
      g->running ? "yes" : "no");
}

/* The script's own word, `view`: `view click X Y`, `view move X Y`, `view wheel N` and `view close` are events of the
 * second view's window, and `view shot NAME W H` is its picture at that size (`shots` keeps it). */
static int play_word(void *user, const char *word, const char *rest) {
  Play *g = user;
  char what[16] = "", name[64] = "";
  int x = 0, y = 0;
  BkInputEvent e;
  if (strcmp(word, "view") != 0 || sscanf(rest, "%15s", what) != 1) return 0;
  if (strcmp(what, "shot") == 0 && sscanf(rest, "%*s %63s %d %d", name, &x, &y) == 3 && g->shot_count < MAX_SHOTS) {
    strcpy(g->shot_names[g->shot_count], name);
    g->shots[g->shot_count] = new_offscreen(NULL, (uint32_t)x, (uint32_t)y);
    draw_view(g, &g->shots[g->shot_count++]);
    return 1;
  }
  sscanf(rest, "%*s %d %d", &x, &y);
  if (strcmp(what, "close") == 0) {
    e = new_event(BK_EV_QUIT, 0, 0, 0, 0);
  } else if (strcmp(what, "wheel") == 0) {
    e = new_event(BK_EV_MOUSEWHEEL, 0, 0, 0, 0);
    e.fy = (float)x;
  } else if (strcmp(what, "click") == 0) {
    e = new_event(BK_EV_MOUSEDOWN, 1, x, y, 0);
  } else if (strcmp(what, "move") == 0) {
    e = new_event(BK_EV_MOUSEMOTION, x, y, 0, 0);
  } else {
    return 0;
  }
  handle_view(g, &e);
  if (strcmp(what, "move") == 0)
    SAY(g, "view 2's cursor: %s", view_cursor(g) == BK_CURSOR_HAND ? "a hand" : "an arrow");
  return 1;
}

static void play_open(Play *g) {
  static const char SHAPES[] = "round\nbox";
  const BkEcsFieldDef look[LOOK_FIELDS] = {{S("shape"), BK_ECS_FIELD_ENUM, S(SHAPES)},
                                           {S("size"), BK_ECS_FIELD_F32, NULL, 0},
                                           {S("color"), BK_ECS_FIELD_COLOR, NULL, 0},
                                           {S("visible"), BK_ECS_FIELD_BOOL, NULL, 0}};
  const BkEcsFieldDef bob[] = {{S("speed"), BK_ECS_FIELD_F32, NULL, 0}, {S("height"), BK_ECS_FIELD_F32, NULL, 0}};
  g->running = 1, g->lines.keep = 1, g->sort_column = UNSORTED, g->sort_up = 1, g->grid_on = 1;
  g->bob_speed = g->base_scale = 1, g->view_zoom = 2, g->view_w = VIEW_W, g->view_h = VIEW_H;
  check(bk_actions_new(&g->ctl), "the actions");
  check(bk_actions_load(g->ctl, S(DEFAULTS)), "the default bindings");
  check(bk_ecs_world_new(&g->world), "the world");
  check(bk_ecs_register(g->world, S("Look"), look, COUNT(look), &g->look), "the Look component");
  check(bk_ecs_register(g->world, S("Bob"), bob, COUNT(bob), &g->bob), "the Bob component");
  check(bk_ecs_inspector_new(g->world, 0, &g->source), "the inspector's source");
  check(bk_ui_new(W, H, &g->ui), "the user interface");
  build(g);
  properties(g);
  new_level(g);
  fit_target(g);
}

static void play_close(Play *g) {
  for (int i = 0; i < g->shot_count; i++) free_target(&g->shots[i]);
  free_target(&g->scene);
  bk_ui_free(g->ui);
  bk_ecs_inspector_free(g->source);
  bk_ecs_world_free(g->world);
  bk_actions_free(g->ctl);
}

/* ---- the windows */

/* The game in its window, with the second view's beside it while that is open. */
typedef struct {
  Play game;
  Stats stats;
  BkGamepads *pads;
  long frames;
  int poll;
  Win view; /* no window: closed */
  uint32_t view_id;
} App;

static int view_is_open(const App *app) {
  return app->view.display || app->view.gpu;
}

static void view_frame(App *app) {
  Target t = win_target(&app->view);
  draw_view(&app->game, &t);
  ON_WIN(&app->view, set_cursor, view_cursor(&app->game));
}

static int32_t view_on_frame(void *user, BkDisplay *d) {
  (void)d;
  view_frame(user);
  return 1;
}

#if defined(BK_GPU)
static int32_t view_on_gpu_frame(void *user, BkGpuWindow *d) {
  (void)d;
  view_frame(user);
  return 1;
}
#endif

static void open_view(App *app, const Win *win) {
  static const char title[] = "brightkiln editor: view 2";
  BkWindowOptions o = bk_window_options(VIEW_W, VIEW_H);
  o.surface = BK_SURFACE_FOLLOW;
#if defined(BK_GPU)
  if (win->gpu) { /* shares the main window's GPU context; with polling it must not wait for vsync a second time */
    o.vsync = app->poll ? BK_VSYNC_IMMEDIATE : BK_VSYNC_FIFO;
    check(bk_gpu_window_open_shared(&o, S(title), win->context, &app->view.gpu), "opening the second view");
    if (!app->poll) bk_gpu_window_set_on_frame(app->view.gpu, &(BkGpuFrameFn){.user = app, .frame = view_on_gpu_frame});
    app->view_id = bk_gpu_window_id(app->view.gpu);
  }
#endif
  if (win->display) {
    check(bk_display_open_ex(&o, S(title), &app->view.display), "opening the second view");
    if (!app->poll) /* joins the running loop */
      bk_display_set_on_frame(app->view.display, &(BkDisplayFrameFn){.user = app, .frame = view_on_frame});
    app->view_id = bk_display_window_id(app->view.display);
  }
  printf("view window opened (id %u)\n", app->view_id);
}

static void close_view(App *app) {
  if (!view_is_open(app)) return;
#if defined(BK_GPU)
  if (app->view.gpu) bk_gpu_window_close(app->view.gpu);
#endif
  if (app->view.display) bk_display_close(app->view.display);
  app->view = (Win){NULL, NULL, NULL};
  puts("view window closed");
}

/* Opens or closes the second view's window as the game asks. */
static void sync_view(App *app, const Win *win) {
  if (app->game.view_wanted && !view_is_open(app)) open_view(app, win);
  if (!app->game.view_wanted) close_view(app);
}

static void on_opened(void *user, Win *win) {
  App *app = user;
  Target t = win_target(win);
  double scale = 1;
  int w, h;
  target_size(&t, &w, &h);
  ON_WIN(win, scale_factor, &scale);
  fit_window(&app->game, w, h, scale);
  sync_view(app, win);
}

static int on_event(void *user, const BkInputEvent *e, Win *win) {
  App *app = user;
  (void)win;
  if (view_is_open(app) && e->window == app->view_id) {
    if (!handle_view(&app->game, e)) close_view(app);
    return app->game.running;
  }
  return play_handle(&app->game, e);
}

static int on_frame(void *user, Win *win) {
  App *app = user;
  BkGamepadEvent pad;
  bk_gamepads_update(app->pads);
  while (bk_gamepads_poll_event(app->pads, &pad) == 1) bk_actions_handle_pad(app->game.ctl, &pad);
  play_step(&app->game, tick(&app->stats));
  sync_view(app, win);
  ON_WIN(win, set_cursor, play_cursor(&app->game)); /* after input: the cursor for where the pointer is now */
  Target t = win_target(win);
  play_draw(&app->game, &t, win->context);
  return app->game.running && (app->frames < 0 || app->stats.frames < app->frames);
}

/* The polling loop's second window: its events, then its frame. */
static int on_flipped(void *user) {
  App *app = user;
  BkInputEvent e;
  while (view_is_open(app) && ON_WIN(&app->view, poll, &e) == 1)
    if (!handle_view(&app->game, &e)) close_view(app);
  if (view_is_open(app)) {
    view_frame(app);
#if defined(BK_GPU)
    if (app->view.gpu) check(bk_gpu_window_flip(app->view.gpu), "showing the second view");
#endif
    if (app->view.display) check(bk_display_flip(app->view.display), "showing the second view");
  }
  return 1;
}

static void on_finished(void *user) {
  close_view(user);
}

static void print_names(const Play *g) {
  uint32_t count = 0, panels[8];
  size_t n = 0, panel_count = 0;
  char name[64] = "";
  bk_actions_count(g->ctl, &count);
  printf("actions: ");
  for (uint32_t i = 0; i < count; i++) {
    bk_actions_name(g->ctl, i, (uint8_t *)name, sizeof name - 1, &n);
    printf("%s%.*s", i ? ", " : "", (int)n, name);
  }
  bk_ui_dock_panels(g->ui, g->parts.dock, panels, COUNT(panels), &panel_count);
  printf("\npanels: ");
  for (size_t i = 0; i < panel_count && i < COUNT(panels); i++) {
    bk_ui_dock_panel_name(g->ui, panels[i], (uint8_t *)name, sizeof name - 1, &n);
    printf("%s%.*s", i ? ", " : "", (int)n, name);
  }
  printf("\nsave file: %s\n", g->save_path);
}

int main(int argc, char **argv) {
  static App app;
  Play *g = &app.game;
  Options o = read_options(argc, argv);
  char name[NAME_CAP];
  if (o.out) {
    Golden golden = golden_new(o.out);
    char script[1024];
    Game game = {.user = g,
                 .handle = play_handle,
                 .step = play_step,
                 .draw = play_draw,
                 .running = play_running,
                 .state = play_state,
                 .word = play_word,
                 .draw_every_frame = 1}; /* (a click on the World page's buttons is answered until the next draw) */
    golden_path(&golden, "world.txt", g->save_path, sizeof g->save_path);
    g->lines.golden = &golden;
    play_open(g);
    play_script(&golden, beside(__FILE__, "editor_demo.txt", script, sizeof script), &game, W, H);
    for (int i = 0; i < g->shot_count; i++) golden_shot_target(&golden, g->shot_names[i], &g->shots[i]);
    golden_close(&golden);
    play_close(g);
    return 0;
  }
  const char *folder = getenv("TMPDIR"), *path = option_value(&o, "--save");
  if (!folder) folder = "/tmp";
  if (path)
    put(g->save_path, sizeof g->save_path, "%s", path);
  else
    put(g->save_path, sizeof g->save_path, "%s/editor_demo_world.txt", folder);
  play_open(g);
  print_names(g);
  g->view_wanted = has_option(&o, "--view");
  app.stats = new_stats(o.log_stalls, W, H), app.frames = o.frames, app.poll = o.poll;
  check(bk_gamepads_new(&app.pads), "the gamepads");
  BkWindowOptions options = bk_window_options(W, H);
  options.surface = BK_SURFACE_FOLLOW;
  Demo demo = {on_event, on_frame, on_opened, on_flipped, &app, on_finished};
  run_demo(&o, "brightkiln editor", &options, &demo);
  printf("entities: %zu, objects: %zu, selected: %s, layout: %d\n", entity_count(g), objects(g).count,
         current(g) ? name_of(g, current(g), name) : "None", g->layout + 1);
  bk_gamepads_free(app.pads);
  play_close(g);
  print_summary(&app.stats);
  return 0;
}

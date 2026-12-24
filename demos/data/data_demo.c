/* Data demo: a level-data browser over the data calls (bk_data_*), built from the user interface's views.
 *
 *     cc -O2 -ffp-contract=off -Iinclude demos/data/data_demo.c -Ltarget/release -lbrightkiln -lm -o data_demo
 *     ./data_demo         # software window, callback loop
 *     ./data_demo --poll  # game-style polling loop instead
 *     ./data_demo --gpu   # GPU window (built with -DBK_GPU and a library with --features gpu)
 *
 * A level is kept in three files of three formats, which the demo writes into its folder when it starts (--dir PATH;
 * default: brightkiln_data_demo in the temp directory): the entities as JSON, the tile grid as CSV and the settings as
 * XML. Browse them one at a time: a tree on the left shows the document (every node, as read), the middle shows the
 * level drawn from all three, and the inspector on the right shows the selected node (its kind, its path, the line and
 * column it was read from) and edits its value or its attributes; the level redraws at once.
 *
 * Keys (and the buttons on top do the same):
 *
 * - Page Up / Page Down (or the shoulder buttons): the previous / next document (entities, tiles, settings, world
 *   save).
 * - F1 (or the top face button): write every document in every format (JSON, XML, CSV and the binary form), with each
 *   file's size, read it back and compare (bk_data_same); a format that cannot hold a document says why.
 * - F2 (or the left face button): stream a large generated file: write it record by record (bk_data_writer_new_lines),
 *   then read it back 64 KiB at a time (a BkDataReader, events), with a progress bar; the file is never all in memory.
 *   --records N sets its size (default 100 000 records).
 * - F3: show the next broken file: where its error is (line and column, and the path for a value of the wrong kind),
 *   with the line and a mark under the column.
 * - F4 (or the bottom face button): make an entity world from the level (a "Bat" prefab and instances of it), save it
 *   inside a save document as JSON, load it back into a new world and compare; the save then shows as a document.
 * - F5 writes the edited documents back to their files, F9 starts again from freshly written files.
 * - Tab moves the focus through the panels; Esc goes back, and quits from the level view. --frames N quits after N
 *   frames; --log-stalls prints any long pause; --out FOLDER opens no window: it plays data_demo.txt, a script of keys
 *   and clicks, and writes pictures, a log and the level's files as they end up (in FOLDER/level).
 *
 * How it is built (see the tutorial's chapter on data formats):
 *
 * - bk_data_load reads each file into a tree of nodes; bk_data_node_* and bk_data_element_* read kinds, values, keys,
 *   element names and attributes and the position each node came from, and bk_data_set and bk_data_element_set_attr
 *   edit it.
 * - The tree view's rows come from a BkUiRowSource keyed by document and node id, so the selection survives edits and
 *   each document keeps the nodes that were opened in it; the inspector's properties come from a BkUiPropertySource
 *   over the selected node. Both are structs of callbacks over the game, which must not call the same BkUi back.
 * - The drawing reads the documents through a small mapping layer written here, since C has none: it fills structs
 *   (Level, Entity, Settings, read in place from the XML element, with an enum and an element's own text), and it says
 *   as the library does where a value of the wrong kind is; and the tile grid is read from the nodes.
 * - Writing to other formats uses bk_data_write and reading back bk_data_parse; an error has a line, a column and a
 *   path (bk_data_error_position and its like).
 * - Streaming advances a slice per 1/60 s tick, so the demo keeps drawing while it works.
 * - The world save puts the world (bk_ecs_world_to_data) into a bigger document and reads it back with
 *   bk_ecs_world_load_data.
 * - The window's surface follows its size (BK_SURFACE_FOLLOW); fit_window gives the UI the surface's size and the
 *   window's scale factor. The level is drawn into a render target the size of the viewport, as in editor_demo.c. */
#include "../common/demo_common.h"

enum { W = 1200, H = 720, TILE = 20, COLS = 24, ROWS = 14 };
#define STEP (1.0 / 60.0)
#define WORLD_W ((double)(COLS * TILE))
#define WORLD_H ((double)(ROWS * TILE))

/* The documents: their files, and their buttons' titles. The last one is there once the world was saved. */
enum { ENTITIES_FILE, TILES_FILE, SETTINGS_FILE, SAVE_FILE, FILES };
static const char *const FILE_NAMES[FILES] = {"entities.json", "tiles.csv", "settings.xml", "save.json"};
static const char *const STEMS[FILES] = {"entities", "tiles", "settings", "save"};
static const char *const TITLES[FILES] = {"Entities", "Tiles", "Settings", "World save"};
static const uint32_t FILE_FORMATS[FILES] = {BK_DATA_JSON, BK_DATA_CSV, BK_DATA_XML, BK_DATA_JSON};
/* The formats to write in, by their BK_DATA_* numbers' order in a line: how it names each, and its files' extension. */
static const uint32_t FORMATS[4] = {BK_DATA_JSON, BK_DATA_XML, BK_DATA_CSV, BK_DATA_BINARY};
static const char *const FORMAT_NAMES[4] = {"json", "xml", "csv", "binary"};
static const char *const EXTENSIONS[4] = {"json", "xml", "csv", "bkdt"};

/* What the buttons on top (and the keys) do. */
enum { DO_FORMATS, DO_STREAM, DO_BAD, DO_WORLD, DO_WRITE, DO_RESET, BUTTONS };
static const char *const BUTTON_ACTIONS[BUTTONS] = {"formats", "stream", "bad", "world", "write", "reset"};
static const char *const BUTTON_TITLES[BUTTONS] = {"F1 Formats", "F2 Stream", "F3 Bad file",
                                                   "F4 World",   "F5 Write",  "F9 Reset"};

enum { STREAM_CHUNK = 65536 }; /* bytes fed to the reader per tick */
enum { STREAM_WRITE = 1000 };  /* records written per tick */
static const char *const STREAM_KINDS[5] = {"bat", "coin", "chest", "door", "player"};

static const char DEFAULTS[] =
    "button prev_file = key pageup, pad left_shoulder\n"
    "button next_file = key pagedown, pad right_shoulder\n"
    "button formats = key f1, pad north\n"
    "button stream = key f2, pad west\n"
    "button bad = key f3\n"
    "button world = key f4, pad south\n"
    "button write = key f5\n"
    "button reset = key f9\n"
    "button quit = key escape\n";

/* ---- the level's data, as structs (read from the documents through the mapping layer below) */

enum { TEXT_CAP = 512, PATH_CAP = 1024, MAX_ENTITIES = 64, GRID_W = 64, GRID_H = 64 };

typedef struct {
  char name[128], kind[32];
  double x, y;
  int hp;
} Entity;

typedef struct {
  char name[128];
  Entity entities[MAX_ENTITIES];
  int count;
} Level;

typedef struct {
  char title[128], difficulty[16], track[128];
  double gravity, x, y, volume;
} Settings;

/* The tiles, row by row; a cell that is no whole number is -1. */
typedef struct {
  int rows, widths[GRID_H], cells[GRID_H][GRID_W];
} Grid;

/* What is wrong with a file or a value: where (line 0: nowhere), the path of a mapped value, and what. */
typedef struct {
  int is_set;
  uint32_t line, column;
  char path[128], message[256];
} Problem;

/* ---- the files the demo writes */

static const struct {
  const char *name, *kind;
  int x, y, hp;
  const char *tag;
} ENTITIES[] = {{"hero", "player", 50, 220, 100, "start"}, {"bat 1", "bat", 150, 80, 20, NULL},
                {"bat 2", "bat", 250, 60, 20, NULL},       {"bat 3", "bat", 330, 100, 35, "boss"},
                {"coin 1", "coin", 110, 190, 0, NULL},     {"coin 2", "coin", 130, 190, 0, NULL},
                {"coin 3", "coin", 290, 150, 0, "hidden"}, {"coin 4", "coin", 400, 210, 0, NULL},
                {"chest", "chest", 210, 230, 0, "locked"}, {"door", "door", 440, 220, 0, "exit"}};

/* entities.json: the level's name, spawn point and entities; `broken` gives bat 3 a word for its hp. */
static size_t level_json(char *out, size_t cap, int broken) {
  size_t n = put(out, cap, "{\n  \"name\": \"Crystal Cavern\",\n  \"spawn\": [50, 220],\n  \"entities\": [\n");
  for (size_t i = 0; i < COUNT(ENTITIES); i++) {
    const char *quote = ENTITIES[i].tag ? "\"" : "", *tag = ENTITIES[i].tag ? ENTITIES[i].tag : "";
    char hp[16];
    if (broken && ENTITIES[i].hp == 35)
      put(hp, sizeof hp, "\"lots\"");
    else
      put(hp, sizeof hp, "%d", ENTITIES[i].hp);
    n += put(out + n, cap - n,
             "    {\"name\": \"%s\", \"kind\": \"%s\", \"pos\": [%d, %d], \"hp\": %s, \"tags\": [%s%s%s]}%s\n",
             ENTITIES[i].name, ENTITIES[i].kind, ENTITIES[i].x, ENTITIES[i].y, hp, quote, tag, quote,
             i + 1 < COUNT(ENTITIES) ? "," : "");
  }
  return n + put(out + n, cap - n, "  ]\n}\n");
}

/* The tile at (x, y): 0 empty, 1 rock, 2 grass, 3 water, 4 crystal. */
static int tile_at(int x, int y) {
  int pool = 12 <= x && x <= 15;
  if (y == 0 || y == ROWS - 1 || x == 0 || x == COLS - 1) return 1;
  if (y == ROWS - 3 && !pool) return 2;
  if (y > ROWS - 3) return pool ? 3 : 1;
  if ((y == 6 && 6 <= x && x <= 9) || (y == 8 && 16 <= x && x <= 19)) return 1;
  return (x * 7 + y * 3) % 23 == 0 && y < ROWS - 3 ? 4 : 0;
}

static size_t tiles_csv(char *out, size_t cap) {
  size_t n = 0;
  for (int y = 0; y < ROWS; y++)
    for (int x = 0; x < COLS; x++) n += put(out + n, cap - n, "%d%s", tile_at(x, y), x + 1 < COLS ? "," : "\n");
  return n;
}

static const char SETTINGS_XML[] =
    "<?xml version=\"1.0\" encoding=\"UTF-8\"?>\n"
    "<!-- Level settings: read in place by data.from_data(Settings, element) -->\n"
    "<settings version=\"1\">\n"
    "  <title>Crystal Cavern</title>\n"
    "  <gravity>980</gravity>\n"
    "  <spawn x=\"50\" y=\"220\"/>\n"
    "  <music volume=\"0.8\">cave_theme</music>\n"
    "  <difficulty>normal</difficulty>\n"
    "</settings>\n";

/* The broken files; the last one's text is level_json's. */
enum { BAD_FILES = 4 };
static const struct {
  const char *name, *text;
  uint32_t format;
} BAD[BAD_FILES] = {
    {"missing_comma.json", "{\n  \"name\": \"Broken\",\n  \"spawn\": [0, 0]\n  \"entities\": []\n}\n", BK_DATA_JSON},
    {"mismatched.xml", "<settings version=\"1\">\n  <title>Broken</title>\n  <gravity>980</weight>\n</settings>\n",
     BK_DATA_XML},
    {"unclosed_quote.csv", "1,1,1\n1,\"0,1\n1,1,1\n", BK_DATA_CSV},
    {"bad_hp.json", NULL, BK_DATA_JSON}};

static void write_file(const char *path, const void *bytes, size_t len) {
  FILE *f = fopen(path, "wb");
  if (!f || fwrite(bytes, 1, len, f) != len || fclose(f) != 0) {
    fprintf(stderr, "could not write %s: %s\n", path, strerror(errno));
    exit(1);
  }
}

static void make_folder(const char *path) {
  if (mkdir(path, 0777) == 0 || errno == EEXIST) return;
  fprintf(stderr, "could not make %s: %s\n", path, strerror(errno));
  exit(1);
}

/* ---- the streaming job, and the game */

enum { WRITING, READING, DONE };

typedef struct {
  int is_there, phase;
  BkDataWriter *writer;
  BkDataReader *reader;
  FILE *file;
  long written, records, alive, bytes, size;
  long long hp;
  int depth;
  char key[32]; /* the last key seen at the top of a record */
  double progress;
} Stream;

typedef struct {
  uint32_t file_buttons[FILES], action_buttons[BUTTONS], tree, scene, view, inspector, log[4], status;
} Parts;

/* Everything but the window: the browser's UI, the actions and the documents. */
typedef struct {
  char folder[PATH_CAP - 64];
  long records;
  BkActions *ctl;
  BkGamepads *pads; /* NULL for a script */
  BkUi *ui;
  Parts parts;
  BkFont *font;
  Lines lines;
  int running;
  double acc;
  unsigned long ticks;
  BkDataDoc *docs[FILES];
  int index, bad_shown;    /* the document browsed, unless a broken file is shown */
  uint32_t selected;       /* a node, 0 for none */
  int edits, dirty[FILES]; /* the files whose documents were edited */
  /* The level read from the documents, and why it cannot be drawn (a mapping error after an edit). */
  Level level;
  Settings settings;
  Grid grid;
  Problem problem;
  Stream stream;
  int streamed, bad, errors_shown; /* bad: the broken file shown, or shown last (-1: none yet) */
  Problem bad_problem;
  char bad_line[TEXT_CAP];
  Target scene; /* the level's render target, the viewport's size */
  int scene_w, scene_h;
  double base_scale;
} Play;

static const char *file_path(const Play *g, const char *name, char *buf) {
  put(buf, PATH_CAP, "%s/%s", g->folder, name);
  return buf;
}

/* ---- errors */

/* The error of the last data call. */
static Problem last_problem(void) {
  Problem p = {.is_set = 1};
  size_t n = 0;
  bk_data_error_position(&p.line, &p.column, NULL);
  bk_data_error_path((uint8_t *)p.path, sizeof p.path - 1, &n);
  p.path[n < sizeof p.path ? n : sizeof p.path - 1] = 0;
  bk_data_error_text((uint8_t *)p.message, sizeof p.message - 1, &n);
  p.message[n < sizeof p.message ? n : sizeof p.message - 1] = 0;
  return p;
}

static const char *problem_text(const Problem *p, char *buf, size_t cap) {
  size_t n = 0;
  buf[0] = 0;
  if (p->line) n = put(buf, cap, "line %u, column %u: ", p->line, p->column);
  put(buf + n, cap - n, "%s%s%s", p->path, p->path[0] ? ": " : "", p->message);
  return buf;
}

/* ---- nodes */

/* A node's BK_DATA_K_*, or -1 when it is not there (any more). */
static int kind_of(const BkDataDoc *d, uint32_t node) {
  uint32_t kind = 0;
  return d && node && bk_data_node_kind(d, node, &kind) == BK_OK ? (int)kind : -1;
}

static const char *kind_name(int kind) {
  static const char *const NAMES[] = {"null",  "bool",   "int",     "float",   "bignum", "string",      "bytes",
                                      "array", "object", "element", "comment", "cdata",  "instruction", "doctype"};
  return kind >= 0 && kind < (int)COUNT(NAMES) ? NAMES[kind] : "none";
}

static int has_children(int kind) {
  return kind == BK_DATA_K_ARRAY || kind == BK_DATA_K_OBJECT || kind == BK_DATA_K_ELEMENT;
}

static uint32_t root_of(const BkDataDoc *d) {
  uint32_t root = 0;
  if (d) bk_data_root(d, &root);
  return root;
}

/* How many items, entries or children a node has. */
static size_t length_of(const BkDataDoc *d, uint32_t node) {
  size_t n = 0;
  return has_children(kind_of(d, node)) && bk_data_node_len(d, node, &n) == BK_OK ? n : 0;
}

static uint32_t child_of(const BkDataDoc *d, uint32_t node, size_t i) {
  uint32_t child = 0;
  return i < length_of(d, node) && bk_data_node_child(d, node, i, &child) == BK_OK ? child : 0;
}

/* The entry of an object with this key, 0 for none. */
static uint32_t entry_of(const BkDataDoc *d, uint32_t object, const char *key) {
  uint32_t child = 0;
  return kind_of(d, object) == BK_DATA_K_OBJECT && bk_data_object_find(d, object, S(key), &child) == 1 ? child : 0;
}

/* Ends a text that a call wrote into a buffer: `n` is its whole length. */
static void end_text(char *buf, size_t cap, int32_t status, size_t n) {
  buf[status < 0 ? 0 : n < cap ? n : cap - 1] = 0;
}

/* The texts of nodes, cut at TEXT_CAP. */
static const char *node_text(const BkDataDoc *d, uint32_t node, char *buf) {
  size_t n = 0;
  int32_t status = bk_data_node_text(d, node, (uint8_t *)buf, TEXT_CAP - 1, &n);
  end_text(buf, TEXT_CAP, status, n);
  return buf;
}

static const char *element_name(const BkDataDoc *d, uint32_t node, char *buf) {
  size_t n = 0;
  int32_t status = bk_data_node_name(d, node, (uint8_t *)buf, TEXT_CAP - 1, &n);
  end_text(buf, TEXT_CAP, status, n);
  return buf;
}

static const char *key_at(const BkDataDoc *d, uint32_t object, size_t i, char *buf) {
  size_t n = 0;
  int32_t status = bk_data_node_key(d, object, i, (uint8_t *)buf, TEXT_CAP - 1, &n);
  end_text(buf, TEXT_CAP, status, n);
  return buf;
}

static size_t attr_count(const BkDataDoc *d, uint32_t element) {
  size_t n = 0;
  return kind_of(d, element) == BK_DATA_K_ELEMENT && bk_data_element_attr_count(d, element, &n) == BK_OK ? n : 0;
}

/* Attribute `i`'s name and value. */
static void attr_at(const BkDataDoc *d, uint32_t element, size_t i, char *name, char *value) {
  size_t n = 0;
  int32_t status = bk_data_element_attr_name(d, element, i, (uint8_t *)name, TEXT_CAP - 1, &n);
  end_text(name, TEXT_CAP, status, n);
  status = bk_data_element_attr_value(d, element, i, (uint8_t *)value, TEXT_CAP - 1, &n);
  end_text(value, TEXT_CAP, status, n);
}

static BkDataPos pos_of(const BkDataDoc *d, uint32_t node) {
  BkDataPos pos = {0, 0, 0};
  bk_data_node_pos(d, node, &pos);
  return pos;
}

/* ---- nodes as text */

static size_t characters(const char *text) {
  size_t n = 0;
  for (; *text; text++) n += ((unsigned char)*text & 0xc0) != 0x80;
  return n;
}

/* A text's first `n` characters on one line, with dots where it was cut (`buf` holds TEXT_CAP). */
static const char *clip(const char *text_in, size_t n, char *buf) {
  size_t len = put(buf, TEXT_CAP - 4, "%s", text_in);
  for (char *p = buf; *p; p++)
    if (*p == '\n') *p = ' ';
  if (characters(text_in) > n) {
    cut(buf, n - 3);
    len = strlen(buf);
    put(buf + len, 4, "...");
  }
  return buf;
}

/* A float's shortest text that reads back the same, with a point. */
static void float_text(char *buf, size_t cap, double f) {
  for (int digits = 1; digits <= 17; digits++) {
    put(buf, cap, "%.*g", digits, f);
    if (strtod(buf, NULL) == f) break;
  }
  if (!strpbrk(buf, ".en")) put(buf + strlen(buf), cap - strlen(buf), ".0");
}

/* A node's value in short, into `buf` (TEXT_CAP). */
static const char *value_text(const BkDataDoc *d, uint32_t node, char *buf) {
  char text_buf[TEXT_CAP], short_text[TEXT_CAP];
  BkDataValue v = {0};
  int kind = kind_of(d, node);
  uint32_t name;
  size_t n;
  bk_data_node_get(d, node, &v);
  switch (kind) {
    case BK_DATA_K_ARRAY: put(buf, TEXT_CAP, "[%zu]", length_of(d, node)); break;
    case BK_DATA_K_OBJECT:
      n = put(buf, TEXT_CAP, "{%zu}", length_of(d, node));
      name = entry_of(d, node, "name"); /* an object's name, when it has one, says which it is */
      if (kind_of(d, name) == BK_DATA_K_STRING)
        put(buf + n, TEXT_CAP - n, " \"%s\"", clip(node_text(d, name, text_buf), 24, short_text));
      break;
    case BK_DATA_K_ELEMENT:
      n = put(buf, TEXT_CAP, "<%s", element_name(d, node, text_buf));
      for (size_t i = 0; i < attr_count(d, node); i++) {
        char attr[TEXT_CAP];
        attr_at(d, node, i, attr, text_buf);
        n += put(buf + n, TEXT_CAP - n, " %s=\"%s\"", attr, clip(text_buf, 16, short_text));
      }
      put(buf + n, TEXT_CAP - n, ">");
      break;
    case BK_DATA_K_STRING: put(buf, TEXT_CAP, "\"%s\"", clip(node_text(d, node, text_buf), 40, short_text)); break;
    case BK_DATA_K_COMMENT: {
      char *start = text_buf + strspn(node_text(d, node, text_buf), " \n\t"), *end = start + strlen(start);
      while (end > start && strchr(" \n\t", end[-1])) *--end = 0;
      put(buf, TEXT_CAP, "<!-- %s -->", clip(start, 30, short_text));
      break;
    }
    case BK_DATA_K_BOOL: put(buf, TEXT_CAP, "%s", v.b ? "true" : "false"); break;
    case BK_DATA_K_INT: put(buf, TEXT_CAP, "%lld", (long long)v.i); break;
    case BK_DATA_K_FLOAT: float_text(buf, TEXT_CAP, v.f); break;
    case BK_DATA_K_BIGNUM: node_text(d, node, buf); break;
    default: put(buf, TEXT_CAP, "%s", kind_name(kind)); break;
  }
  return buf;
}

/* Where `node` is in its document, as a path: entities[3].hp, [1].music. */
static const char *node_path(const BkDataDoc *d, uint32_t node, char *buf) {
  uint32_t parent = 0;
  buf[0] = 0;
  while (bk_data_node_parent(d, node, &parent) == BK_OK && parent) {
    char step[TEXT_CAP + 8], name[TEXT_CAP], rest[TEXT_CAP];
    size_t i = 0;
    int kind = kind_of(d, parent);
    while (child_of(d, parent, i) != node) i++;
    if (kind == BK_DATA_K_OBJECT)
      put(step, sizeof step, ".%s", key_at(d, parent, i, name));
    else if (kind != BK_DATA_K_ELEMENT)
      put(step, sizeof step, "[%zu]", i);
    else if (kind_of(d, node) == BK_DATA_K_ELEMENT)
      put(step, sizeof step, ".%s", element_name(d, node, name));
    else
      put(step, sizeof step, ".#%s", kind_name(kind_of(d, node)));
    put(rest, sizeof rest, "%s", buf);
    put(buf, TEXT_CAP, "%s%s", step, rest);
    node = parent;
  }
  if (!buf[0]) put(buf, TEXT_CAP, "(root)");
  if (buf[0] == '.') memmove(buf, buf + 1, strlen(buf));
  return buf;
}

/* ---- the mapping layer: a document's values as the level's structs. Each call gives 0 once something was wrong, with
 * the first thing that was in `problem`. */

typedef struct {
  const BkDataDoc *doc;
  Problem *problem;
} Reader;

/* A field's value: a node, or a text (an XML attribute's, or that of an element that holds nothing else). */
typedef struct {
  int is_there, is_text;
  uint32_t node;
  char text[TEXT_CAP], path[128];
  BkDataPos pos;
} Field;

#if defined(__GNUC__)
__attribute__((format(printf, 4, 5)))
#endif
static int
wrong(const Reader *r, BkDataPos pos, const char *path, const char *format, ...) {
  Problem *p = r->problem;
  va_list args;
  if (p->is_set) return 0;
  p->is_set = 1, p->line = pos.line, p->column = pos.column;
  put(p->path, sizeof p->path, "%s", path);
  va_start(args, format);
  vsnprintf(p->message, sizeof p->message, format, args);
  va_end(args);
  return 0;
}

/* "expected a number, found a string", or the text itself where the value is one. */
static int expected(const Reader *r, const Field *f, const char *what) {
  char quoted_text[TEXT_CAP + 64];
  const char *kind = kind_name(kind_of(r->doc, f->node));
  if (f->is_text)
    return wrong(r, f->pos, f->path, "expected %s, found %s", what, quoted(quoted_text, sizeof quoted_text, f->text));
  if (strcmp(kind, "null") == 0) return wrong(r, f->pos, f->path, "expected %s, found null", what);
  return wrong(r, f->pos, f->path, "expected %s, found %s %s", what, strchr("aeiou", kind[0]) ? "an" : "a", kind);
}

/* Whether an element holds text only: no attributes and no elements. */
static int text_only(const BkDataDoc *d, uint32_t element) {
  if (attr_count(d, element)) return 0;
  for (size_t i = 0; i < length_of(d, element); i++)
    if (kind_of(d, child_of(d, element, i)) == BK_DATA_K_ELEMENT) return 0;
  return 1;
}

/* An element's own text. */
static void own_text(const BkDataDoc *d, uint32_t element, Field *f) {
  size_t n = 0;
  int32_t status = bk_data_element_text(d, element, (uint8_t *)f->text, sizeof f->text - 1, &n);
  end_text(f->text, sizeof f->text, status, n);
  f->is_text = 1, f->pos = pos_of(d, element);
}

/* The field `key` of an object, or of an element: its attribute or its child element of that name. */
static Field field(const Reader *r, uint32_t parent, const char *path, const char *key) {
  const BkDataDoc *d = r->doc;
  Field f = {0};
  size_t n = 0;
  put(f.path, sizeof f.path, "%s%s%s", path, path[0] ? "." : "", key);
  if (kind_of(d, parent) == BK_DATA_K_OBJECT) {
    f.node = entry_of(d, parent, key);
    f.is_there = f.node != 0, f.pos = pos_of(d, f.node);
    return f;
  }
  if (bk_data_element_attr(d, parent, S(key), (uint8_t *)f.text, sizeof f.text - 1, &n) == 1) {
    end_text(f.text, sizeof f.text, 1, n);
    f.is_there = f.is_text = 1;
    bk_data_element_attr_pos(d, parent, S(key), &f.pos);
    return f;
  }
  for (size_t i = 0; i < length_of(d, parent) && !f.is_there; i++) {
    uint32_t child = child_of(d, parent, i);
    char name[TEXT_CAP];
    if (kind_of(d, child) != BK_DATA_K_ELEMENT || strcmp(element_name(d, child, name), key) != 0) continue;
    f.is_there = 1, f.node = child, f.pos = pos_of(d, child);
    if (text_only(d, child)) own_text(d, child, &f);
  }
  return f;
}

/* Item `i` of an array. */
static Field item(const Reader *r, uint32_t array, const char *path, size_t i) {
  Field f = {.is_there = 1, .node = child_of(r->doc, array, i)};
  put(f.path, sizeof f.path, "%s[%zu]", path, i);
  f.pos = pos_of(r->doc, f.node);
  return f;
}

/* Reports a field that must be there and is not. */
static int need(const Reader *r, uint32_t parent, const char *path, const char *key, const Field *f) {
  return f->is_there ? 1 : wrong(r, pos_of(r->doc, parent), path, "missing field \"%s\"", key);
}

static int to_text(const Reader *r, const Field *f, char *out, size_t cap) {
  char buf[TEXT_CAP];
  if (!f->is_text && kind_of(r->doc, f->node) != BK_DATA_K_STRING) return expected(r, f, "a string");
  put(out, cap, "%s", f->is_text ? f->text : node_text(r->doc, f->node, buf));
  return 1;
}

static int to_number(const Reader *r, const Field *f, double *out) {
  int kind = kind_of(r->doc, f->node);
  BkDataValue v = {0};
  char *end = NULL;
  if (f->is_text) {
    *out = strtod(f->text, &end);
    while (end && *end && strchr(" \n\t", *end)) end++;
    return end != f->text && !*end ? 1 : expected(r, f, "a number");
  }
  if (kind != BK_DATA_K_INT && kind != BK_DATA_K_FLOAT) return expected(r, f, "a number");
  check(bk_data_node_get(r->doc, f->node, &v), "a number");
  *out = kind == BK_DATA_K_INT ? (double)v.i : v.f;
  return 1;
}

static int to_int(const Reader *r, const Field *f, int *out) {
  BkDataValue v = {0};
  char *end = NULL;
  if (f->is_text) {
    v.i = strtoll(f->text, &end, 10);
    if (end == f->text || *end) return expected(r, f, "an integer");
  } else if (kind_of(r->doc, f->node) != BK_DATA_K_INT) {
    return expected(r, f, "an integer");
  } else {
    check(bk_data_node_get(r->doc, f->node, &v), "an integer");
  }
  if (v.i < INT32_MIN || v.i > INT32_MAX)
    return wrong(r, f->pos, f->path, "%lld is out of range for i32", (long long)v.i);
  *out = (int)v.i;
  return 1;
}

/* A point: [x, y], or an object or element with x and y. */
static int to_point(const Reader *r, const Field *f, double *x, double *y) {
  int kind = kind_of(r->doc, f->node);
  size_t n = length_of(r->doc, f->node);
  Field fx, fy;
  if (f->is_text || !has_children(kind)) return expected(r, f, "a vec2 ([x, y])");
  if (kind == BK_DATA_K_ARRAY) {
    if (n != 2) return wrong(r, f->pos, f->path, "expected an array of 2 items, found %zu", n);
    fx = item(r, f->node, f->path, 0), fy = item(r, f->node, f->path, 1);
  } else {
    fx = field(r, f->node, f->path, "x"), fy = field(r, f->node, f->path, "y");
    if (!need(r, f->node, f->path, "x", &fx) || !need(r, f->node, f->path, "y", &fy)) return 0;
  }
  return to_number(r, &fx, x) && to_number(r, &fy, y);
}

static int read_entity(const Reader *r, const Field *f, Entity *e) {
  if (kind_of(r->doc, f->node) != BK_DATA_K_OBJECT) return expected(r, f, "an object");
  Field name = field(r, f->node, f->path, "name"), kind = field(r, f->node, f->path, "kind");
  Field pos = field(r, f->node, f->path, "pos"), hp = field(r, f->node, f->path, "hp");
  e->hp = 0;
  return need(r, f->node, f->path, "name", &name) && to_text(r, &name, e->name, sizeof e->name) &&
         need(r, f->node, f->path, "kind", &kind) && to_text(r, &kind, e->kind, sizeof e->kind) &&
         need(r, f->node, f->path, "pos", &pos) && to_point(r, &pos, &e->x, &e->y) &&
         (!hp.is_there || to_int(r, &hp, &e->hp));
}

/* Reads a level from its document; leaves `out` alone when something is wrong. */
static int read_level(const BkDataDoc *d, Level *out, Problem *problem) {
  static Level level;
  const Reader r = {d, problem};
  uint32_t root = root_of(d);
  double x, y;
  Field whole = {.is_there = 1, .node = root, .pos = pos_of(d, root)};
  if (kind_of(d, root) != BK_DATA_K_OBJECT) return expected(&r, &whole, "an object");
  Field name = field(&r, root, "", "name"), spawn = field(&r, root, "", "spawn"), all = field(&r, root, "", "entities");
  if (!need(&r, root, "", "name", &name) || !to_text(&r, &name, level.name, sizeof level.name)) return 0;
  if (!need(&r, root, "", "spawn", &spawn) || !to_point(&r, &spawn, &x, &y)) return 0;
  if (!need(&r, root, "", "entities", &all)) return 0;
  if (kind_of(d, all.node) != BK_DATA_K_ARRAY) return expected(&r, &all, "an array");
  level.count = 0;
  for (size_t i = 0; i < length_of(d, all.node) && i < MAX_ENTITIES; i++) {
    Field f = item(&r, all.node, all.path, i);
    if (!read_entity(&r, &f, &level.entities[level.count++])) return 0;
  }
  *out = level;
  return 1;
}

/* Reads the settings in place from their XML element. */
static int read_settings(const BkDataDoc *d, uint32_t element, Settings *out, Problem *problem) {
  static const char *const LEVELS[3] = {"easy", "normal", "hard"};
  const Reader r = {d, problem};
  Settings s = {.difficulty = "normal"};
  int version = 0, known = 0;
  char difficulty[TEXT_CAP] = "normal", quoted_text[TEXT_CAP + 64];
  Field f = field(&r, element, "", "version"), title = field(&r, element, "", "title");
  Field gravity = field(&r, element, "", "gravity"), spawn = field(&r, element, "", "spawn");
  Field music = field(&r, element, "", "music"), hard = field(&r, element, "", "difficulty");
  if (!need(&r, element, "", "version", &f) || !to_int(&r, &f, &version)) return 0;
  if (!need(&r, element, "", "title", &title) || !to_text(&r, &title, s.title, sizeof s.title)) return 0;
  if (!need(&r, element, "", "gravity", &gravity) || !to_number(&r, &gravity, &s.gravity)) return 0;
  if (!need(&r, element, "", "spawn", &spawn) || !to_point(&r, &spawn, &s.x, &s.y)) return 0;
  if (!need(&r, element, "", "music", &music)) return 0;
  Field volume = field(&r, music.node, "music", "volume");
  if (!need(&r, music.node, "music", "volume", &volume) || !to_number(&r, &volume, &s.volume)) return 0;
  own_text(d, music.node, &music);
  put(s.track, sizeof s.track, "%s", music.text);
  if (hard.is_there && !to_text(&r, &hard, difficulty, sizeof difficulty)) return 0;
  for (int i = 0; i < 3; i++) known |= strcmp(difficulty, LEVELS[i]) == 0;
  if (!known)
    return wrong(&r, hard.pos, hard.path, "%s is not one of: easy, normal, hard",
                 quoted(quoted_text, sizeof quoted_text, difficulty));
  put(s.difficulty, sizeof s.difficulty, "%s", difficulty);
  *out = s;
  return 1;
}

static void read_grid(const BkDataDoc *d, Grid *grid) {
  uint32_t root = root_of(d);
  grid->rows = (int)length_of(d, root);
  if (grid->rows > GRID_H) grid->rows = GRID_H;
  for (int y = 0; y < grid->rows; y++) {
    uint32_t row = child_of(d, root, (size_t)y);
    size_t n = length_of(d, row);
    grid->widths[y] = n < GRID_W ? (int)n : GRID_W;
    for (int x = 0; x < grid->widths[y]; x++) {
      uint32_t cell = child_of(d, row, (size_t)x);
      BkDataValue v = {0};
      bk_data_node_get(d, cell, &v);
      grid->cells[y][x] = kind_of(d, cell) == BK_DATA_K_INT && v.i >= 0 && v.i <= 4 ? (int)v.i : -1;
    }
  }
}

/* ---- the documents */

/* The browsed document (NULL in the broken-file view or before the world is saved). */
static const BkDataDoc *browsed(const Play *g) {
  return g->bad_shown ? NULL : g->docs[g->index];
}

/* The selected node, 0 for none. */
static uint32_t selected_node(const Play *g) {
  return kind_of(browsed(g), g->selected) < 0 ? 0 : g->selected;
}

/* A node's key in the tree: the document's index and the node's id. */
static uint64_t key_of(const Play *g, uint32_t node) {
  return (uint64_t)g->index << 32 | node;
}

/* The node with `key` in the browsed document; 0 for a key the view kept from another document or from a removed node.
 */
static uint32_t node_of(const Play *g, uint64_t key) {
  if (key >> 32 != (uint64_t)g->index || kind_of(browsed(g), (uint32_t)key) < 0) return 0;
  return (uint32_t)key;
}

/* How to read a file: CSV cells typed, XML indentation dropped. */
static BkDataOptions read_options_of(void) {
  BkDataOptions o;
  check(bk_data_options_default(&o), "the options");
  o.csv.infer = 1, o.xml_whitespace = 0;
  return o;
}

/* How to write one: JSON and XML indented. */
static BkDataOptions write_options_of(uint32_t format) {
  BkDataOptions o;
  check(bk_data_options_default(&o), "the options");
  if (format == BK_DATA_JSON || format == BK_DATA_XML) o.indent = 2;
  return o;
}

static BkDataDoc *load_doc(const char *path, uint32_t format) {
  BkDataOptions o = read_options_of();
  BkDataDoc *d = NULL;
  check(bk_data_load(format, S(path), &o, &d), path);
  return d;
}

/* The tree's and the inspector's rows are read again. */
static void refresh_properties(Play *g) {
  check(bk_ui_inspector_refresh(g->ui, g->parts.inspector), "the inspector");
}

static void select_node(Play *g, uint32_t node) {
  uint64_t key = key_of(g, node);
  g->selected = node;
  check(bk_ui_set_selection(g->ui, g->parts.tree, &key, 1), "the selection");
  check(bk_ui_scroll_to_row(g->ui, g->parts.tree, key), "showing the selection");
  refresh_properties(g);
}

/* The settings' root element, after the comment. */
static uint32_t root_element(const BkDataDoc *d) {
  for (size_t i = 0; i < length_of(d, root_of(d)); i++)
    if (kind_of(d, child_of(d, root_of(d), i)) == BK_DATA_K_ELEMENT) return child_of(d, root_of(d), i);
  return 0;
}

static void open_node(Play *g, uint32_t node) {
  if (node) check(bk_ui_set_expanded(g->ui, g->parts.tree, key_of(g, node), 1), "opening a node");
}

/* Browses document `index` of the files. */
static void show(Play *g, int index) {
  g->bad_shown = 0, g->index = index % FILES, g->selected = 0;
  const BkDataDoc *d = browsed(g);
  check(bk_ui_view_invalidate(g->ui, g->parts.tree), "the tree");
  check(bk_ui_set_selection(g->ui, g->parts.tree, NULL, 0), "the selection");
  if (d) {
    uint32_t root = root_of(d), first = kind_of(d, root) == BK_DATA_K_ELEMENT ? 0 : child_of(d, root, 0);
    open_node(g, root);
    if (g->index == SETTINGS_FILE) open_node(g, first = root_element(d));
    if (g->index == SAVE_FILE) open_node(g, entry_of(d, root, "world"));
    select_node(g, first ? first : root);
  }
  refresh_properties(g);
}

/* Reads the documents into the level's structs for drawing; a mapping error is shown instead. */
static void remap(Play *g) {
  g->problem = (Problem){0};
  uint32_t element = root_element(g->docs[SETTINGS_FILE]);
  if (!read_level(g->docs[ENTITIES_FILE], &g->level, &g->problem)) return;
  if (element && !read_settings(g->docs[SETTINGS_FILE], element, &g->settings, &g->problem)) return;
  read_grid(g->docs[TILES_FILE], &g->grid);
}

/* Writes the level's three files and the broken ones into the folder. */
static void write_files(const Play *g) {
  static char text_buf[8192];
  char path[PATH_CAP], name[64];
  make_folder(g->folder);
  make_folder(file_path(g, "bad", path));
  write_file(file_path(g, FILE_NAMES[ENTITIES_FILE], path), text_buf, level_json(text_buf, sizeof text_buf, 0));
  write_file(file_path(g, FILE_NAMES[TILES_FILE], path), text_buf, tiles_csv(text_buf, sizeof text_buf));
  write_file(file_path(g, FILE_NAMES[SETTINGS_FILE], path), S(SETTINGS_XML));
  level_json(text_buf, sizeof text_buf, 1);
  for (int i = 0; i < BAD_FILES; i++) {
    put(name, sizeof name, "bad/%s", BAD[i].name);
    write_file(file_path(g, name, path), S(BAD[i].text ? BAD[i].text : text_buf));
  }
}

/* Starts again: fresh files, read back, no edits. */
static void reset(Play *g) {
  char path[PATH_CAP];
  write_files(g);
  for (int i = 0; i < SAVE_FILE; i++) {
    bk_data_doc_free(g->docs[i]);
    g->docs[i] = load_doc(file_path(g, FILE_NAMES[i], path), FILE_FORMATS[i]);
  }
  g->edits = 0;
  memset(g->dirty, 0, sizeof g->dirty);
  remap(g);
  show(g, g->bad_shown ? 0 : g->index);
  say(&g->lines, "the level's files written and read back");
}

/* After an edit: the tree, the inspector and the level again. */
static void edited(Play *g) {
  char path[TEXT_CAP], why[TEXT_CAP];
  check(bk_ui_view_invalidate(g->ui, g->parts.tree), "the tree");
  refresh_properties(g);
  remap(g);
  node_path(browsed(g), selected_node(g), path);
  if (g->problem.is_set)
    say(&g->lines, "%s: %.150s edited (%s)", FILE_NAMES[g->index], path, problem_text(&g->problem, why, 200));
  else
    say(&g->lines, "%s: %s edited", FILE_NAMES[g->index], path);
}

/* The files in the order of their names. */
static const int BY_NAME[FILES] = {ENTITIES_FILE, SAVE_FILE, SETTINGS_FILE, TILES_FILE};

/* Saves the edited documents to their files. */
static void write_back(Play *g) {
  int written = 0;
  for (int k = 0; k < FILES; k++) {
    int i = BY_NAME[k];
    char path[PATH_CAP];
    BkDataOptions o = write_options_of(FILE_FORMATS[i]);
    if (!g->dirty[i]) continue;
    check(bk_data_save(g->docs[i], root_of(g->docs[i]), FILE_FORMATS[i], S(file_path(g, FILE_NAMES[i], path)), &o),
          path);
    say(&g->lines, "wrote %s", FILE_NAMES[i]);
    g->dirty[i] = 0, written = 1;
  }
  if (!written) say(&g->lines, "nothing edited");
}

/* A document in a format, read back and compared. */
static void try_format(Play *g, int file, int format) {
  const BkDataDoc *d = g->docs[file];
  BkDataOptions o = write_options_of(FORMATS[format]), how = read_options_of();
  BkDataDoc *back = NULL;
  size_t len = 0, cap = 1 << 16;
  uint8_t *bytes = malloc(cap);
  char name[64], path[PATH_CAP], why[TEXT_CAP];
  int32_t status = bytes ? bk_data_write(d, root_of(d), FORMATS[format], &o, bytes, cap, &len) : BK_ERR_INVALID;
  if (status == BK_OK && len > cap) {
    free(bytes);
    bytes = malloc(cap = len);
    status = bytes ? bk_data_write(d, root_of(d), FORMATS[format], &o, bytes, cap, &len) : BK_ERR_INVALID;
  }
  if (!bytes) die("out of memory");
  if (status < 0) {
    Problem p = last_problem();
    say(&g->lines, "%s as %s: %s", STEMS[file], FORMAT_NAMES[format], problem_text(&p, why, 300));
    free(bytes);
    return;
  }
  put(name, sizeof name, "out/%s.%s", STEMS[file], EXTENSIONS[format]);
  write_file(file_path(g, name, path), bytes, len);
  check(bk_data_parse(FORMATS[format], bytes, len, &how, &back), "reading a document back");
  int same = bk_data_same(back, root_of(back), d, root_of(d)) == 1;
  say(&g->lines, "%s: %zu bytes, %s", name + strlen("out/"), len, same ? "round trip ok" : "reads back different");
  bk_data_doc_free(back);
  free(bytes);
}

/* Every document in every format: sizes, and whether it reads back the same. */
static void formats(Play *g) {
  char path[PATH_CAP];
  make_folder(file_path(g, "out", path));
  for (int i = 0; i < FILES; i++)
    for (int k = 0; k < 4 && g->docs[i]; k++) try_format(g, i, k);
}

/* ---- streaming */

static void start_stream(Play *g) {
  char path[PATH_CAP];
  if (g->stream.is_there && g->stream.phase != DONE) {
    say(&g->lines, "already streaming");
    return;
  }
  g->stream = (Stream){.is_there = 1, .phase = WRITING};
  check(bk_data_writer_new_lines(S(file_path(g, "big.jsonl", path)), NULL, &g->stream.writer), path);
  say(&g->lines, "streaming %ld records through big.jsonl", g->records);
}

static void write_event(BkDataWriter *w, BkDataEvent e) {
  if (e.text) e.text_len = strlen(e.text);
  check(bk_data_writer_write(w, &e), "writing a record");
}

static void write_int(BkDataWriter *w, const char *key, long i) {
  if (key) write_event(w, (BkDataEvent){.kind = BK_DATA_EV_KEY, .text = key});
  write_event(w, (BkDataEvent){.kind = BK_DATA_EV_INT, .i = i});
}

/* Record `i` of the streamed file. */
static void write_record(BkDataWriter *w, long i) {
  write_event(w, (BkDataEvent){.kind = BK_DATA_EV_START_OBJECT});
  write_int(w, "id", i);
  write_event(w, (BkDataEvent){.kind = BK_DATA_EV_KEY, .text = "kind"});
  write_event(w, (BkDataEvent){.kind = BK_DATA_EV_STRING, .text = STREAM_KINDS[i % 5]});
  write_event(w, (BkDataEvent){.kind = BK_DATA_EV_KEY, .text = "pos"});
  write_event(w, (BkDataEvent){.kind = BK_DATA_EV_START_ARRAY});
  write_int(w, NULL, i % (COLS * TILE));
  write_int(w, NULL, i * 7 % (ROWS * TILE));
  write_event(w, (BkDataEvent){.kind = BK_DATA_EV_END_ARRAY});
  write_int(w, "hp", i * 7919 % 100);
  write_event(w, (BkDataEvent){.kind = BK_DATA_EV_KEY, .text = "alive"});
  write_event(w, (BkDataEvent){.kind = BK_DATA_EV_BOOL, .b = i % 3 != 0});
  write_event(w, (BkDataEvent){.kind = BK_DATA_EV_END_OBJECT});
}

/* One event of a record: counts it, and adds up its hp. */
static void take_event(Stream *s, const BkDataEvent *e) {
  size_t n = 0;
  int32_t status;
  switch (e->kind) {
    case BK_DATA_EV_START_OBJECT:
    case BK_DATA_EV_START_ARRAY: s->depth++; break;
    case BK_DATA_EV_END_OBJECT:
    case BK_DATA_EV_END_ARRAY: s->records += --s->depth == 0; break;
    case BK_DATA_EV_KEY:
      s->key[0] = 0;
      if (s->depth != 1) break;
      status = bk_data_reader_text(s->reader, (uint8_t *)s->key, sizeof s->key - 1, &n);
      end_text(s->key, sizeof s->key, status, n);
      break;
    case BK_DATA_EV_INT:
      if (s->depth == 1 && strcmp(s->key, "hp") == 0) s->hp += e->i;
      break;
    case BK_DATA_EV_BOOL:
      if (s->depth == 1 && strcmp(s->key, "alive") == 0) s->alive += e->b;
      break;
    default: break;
  }
}

static void stream_write(Play *g) {
  Stream *s = &g->stream;
  long end = s->written + STREAM_WRITE < g->records ? s->written + STREAM_WRITE : g->records;
  char path[PATH_CAP];
  BkDataOptions o;
  for (; s->written < end; s->written++) write_record(s->writer, s->written);
  s->progress = 0.5 * (double)end / (double)(g->records > 1 ? g->records : 1);
  if (end < g->records) return;
  check(bk_data_writer_finish(s->writer), "finishing the file");
  bk_data_writer_free(s->writer);
  s->writer = NULL;
  s->file = fopen(file_path(g, "big.jsonl", path), "rb");
  if (!s->file) die(path);
  fseek(s->file, 0, SEEK_END);
  s->size = ftell(s->file);
  rewind(s->file);
  check(bk_data_options_default(&o), "the options");
  o.multiple = 1;
  check(bk_data_reader_new(BK_DATA_JSON, &o, &s->reader), "the reader");
  s->phase = READING;
}

static void stream_read(Play *g) {
  static uint8_t chunk[STREAM_CHUNK];
  Stream *s = &g->stream;
  BkDataEvent e;
  int32_t step;
  size_t n = fread(chunk, 1, sizeof chunk, s->file);
  if (n)
    check(bk_data_reader_feed(s->reader, chunk, n), "feeding the reader");
  else
    check(bk_data_reader_finish(s->reader), "the file's end");
  s->bytes += (long)n;
  /* Every event the input so far holds; stops when more is needed. */
  while ((step = bk_data_reader_next(s->reader, &e)) == BK_DATA_EVENT) take_event(s, &e);
  check(step, "reading the records");
  s->progress = 0.5 + 0.5 * (double)s->bytes / (double)(s->size > 1 ? s->size : 1);
  if (n) return;
  bk_data_reader_free(s->reader);
  fclose(s->file);
  s->reader = NULL, s->file = NULL, s->phase = DONE, s->progress = 1;
  g->streamed++;
  say(&g->lines, "streamed %ld records (%ld bytes): hp total %lld, alive %ld", s->records, s->size, s->hp, s->alive);
}

/* One slice of the streaming job: a batch of records written, or one chunk read. */
static void stream_tick(Play *g) {
  if (!g->stream.is_there) return;
  if (g->stream.phase == WRITING)
    stream_write(g);
  else if (g->stream.phase == READING)
    stream_read(g);
}

/* ---- broken files */

/* Shows the next broken file's error. */
static void show_bad(Play *g) {
  static Level level;
  BkDataOptions how = read_options_of();
  BkDataDoc *d = NULL;
  Problem p = {0};
  char name[64], path[PATH_CAP], why[TEXT_CAP] = "None";
  size_t len = 0;
  g->bad = (g->bad + 1) % BAD_FILES;
  put(name, sizeof name, "bad/%s", BAD[g->bad].name);
  file_path(g, name, path);
  if (bk_data_load(BAD[g->bad].format, S(path), &how, &d) < 0)
    p = last_problem();
  else
    read_level(d, &level, &p);
  bk_data_doc_free(d);
  /* The line the error is on. */
  char *whole = read_file(path, &len), *at = whole;
  for (uint32_t line_number = 1; line_number < p.line && strchr(at, '\n'); line_number++) at = strchr(at, '\n') + 1;
  put(g->bad_line, sizeof g->bad_line, "%.*s", p.line ? (int)strcspn(at, "\n") : 0, at);
  free(whole);
  g->bad_problem = p, g->bad_shown = 1, g->selected = 0;
  g->errors_shown++;
  check(bk_ui_view_invalidate(g->ui, g->parts.tree), "the tree");
  refresh_properties(g);
  say(&g->lines, "%s: %s", name, p.is_set ? problem_text(&p, why, 300) : why);
}

/* ---- the world save */

enum { STATS_HP, STATS_KIND };

/* An empty entity world with the component `Stats` (hp and kind). */
static BkEcsWorld *new_world(uint32_t *stats) {
  const BkEcsFieldDef fields[2] = {{S("hp"), BK_ECS_FIELD_I32, NULL, 0}, {S("kind"), BK_ECS_FIELD_TEXT, NULL, 0}};
  BkEcsWorld *w = NULL;
  check(bk_ecs_world_new(&w), "the entity world");
  check(bk_ecs_register(w, S("Stats"), fields, 2, stats), "the Stats component");
  return w;
}

static void set_text(BkEcsWorld *w, uint64_t e, uint32_t component, uint32_t field_index, const char *s) {
  const BkEcsValue v = {.kind = BK_ECS_FIELD_TEXT, .text = s, .text_len = strlen(s)};
  check(bk_ecs_set_field(w, e, component, field_index, &v), "a text field");
}

static void set_stats(BkEcsWorld *w, uint64_t e, uint32_t stats, int hp, const char *kind) {
  const BkEcsValue v = {.kind = BK_ECS_FIELD_I32, .i = hp};
  check(bk_ecs_add_id(w, e, stats), "adding Stats");
  check(bk_ecs_set_field(w, e, stats, STATS_HP, &v), "an entity's hp");
  set_text(w, e, stats, STATS_KIND, kind);
}

static void name_and_place(BkEcsWorld *w, uint64_t e, const char *name, double x, double y) {
  const BkEcsTransform t = {{(float)x, (float)y}, 0, {1, 1}};
  check(bk_ecs_add_id(w, e, BK_ECS_C_NAME), "adding a name");
  set_text(w, e, BK_ECS_C_NAME, 0, name);
  check(bk_ecs_set_transform(w, e, &t), "a place");
}

/* The level's entities in a world, the bats from a prefab: the first of them, with 20 hp and its wings. Gives the bats.
 */
static int fill_world(BkEcsWorld *w, uint32_t stats, const Level *level) {
  int bats = 0;
  for (int i = 0; i < level->count; i++) {
    const Entity *ent = &level->entities[i];
    int is_bat = strcmp(ent->kind, "bat") == 0;
    uint64_t e = 0, wing = 0;
    if (is_bat && bats)
      check(bk_ecs_prefab_instantiate(w, S("Bat"), 0, &e), "a bat from the prefab");
    else
      check(bk_ecs_spawn(w, &e), "an entity");
    name_and_place(w, e, ent->name, ent->x, ent->y);
    if (is_bat && !bats) {
      check(bk_ecs_spawn(w, &wing), "the wings");
      name_and_place(w, wing, "wings", 0, -4);
      check(bk_ecs_set_parent(w, wing, e, SIZE_MAX), "the wings' parent");
      set_stats(w, e, stats, 20, "bat");
      check(bk_ecs_prefab_define(w, S("Bat"), e), "the prefab");
    }
    set_stats(w, e, stats, ent->hp, ent->kind);
    bats += is_bat;
  }
  return bats;
}

/* The world as text (to free). */
static char *world_text(const BkEcsWorld *w) {
  size_t len = 0;
  bk_ecs_world_to_text(w, NULL, 0, &len);
  char *text_buf = malloc(len + 1);
  if (!text_buf) die("out of memory");
  check(bk_ecs_world_to_text(w, (uint8_t *)text_buf, len, &len), "the world's text");
  text_buf[len] = 0;
  return text_buf;
}

static void add_value(BkDataDoc *d, const char *key, BkDataValue v) {
  if (v.text) v.text_len = strlen(v.text);
  check(bk_data_add(d, root_of(d), S(key), &v, NULL), key);
}

/* An entity world from the level, saved inside a save document and loaded back. */
static void world_save(Play *g) {
  const BkDataValue object = {.kind = BK_DATA_K_OBJECT};
  const BkDataMapOptions strict = {.unknown_fields = BK_DATA_UNKNOWN_ERROR};
  BkDataOptions o = write_options_of(BK_DATA_JSON);
  BkDataDoc *save = NULL;
  uint32_t stats = 0, node = 0;
  size_t count = 0;
  char path[PATH_CAP];
  if (g->problem.is_set) {
    say(&g->lines, "the level has an error; fix it first");
    return;
  }
  BkEcsWorld *world = new_world(&stats);
  int bats = fill_world(world, stats, &g->level);
  check(bk_data_doc_new(&save), "the save document");
  check(bk_data_set(save, root_of(save), &object), "the save document");
  add_value(save, "level", (BkDataValue){.kind = BK_DATA_K_STRING, .text = g->level.name});
  add_value(save, "ticks", (BkDataValue){.kind = BK_DATA_K_INT, .i = (int64_t)g->ticks});
  add_value(save, "entities", (BkDataValue){.kind = BK_DATA_K_INT, .i = g->level.count});
  check(bk_ecs_world_to_data(world, BK_DATA_JSON, 0, save, root_of(save), S("world"), &node), "the world as data");
  check(bk_data_save(save, root_of(save), BK_DATA_JSON, S(file_path(g, FILE_NAMES[SAVE_FILE], path)), &o), path);
  bk_data_doc_free(save);
  bk_data_doc_free(g->docs[SAVE_FILE]);
  g->docs[SAVE_FILE] = load_doc(path, BK_DATA_JSON);
  BkEcsWorld *back = new_world(&stats);
  node = entry_of(g->docs[SAVE_FILE], root_of(g->docs[SAVE_FILE]), "world");
  check(bk_ecs_world_load_data(back, g->docs[SAVE_FILE], node, &strict, NULL, 0, &count), "loading the world back");
  char *before = world_text(world), *after = world_text(back);
  bk_ecs_len(back, &count);
  say(&g->lines, "world saved in save.json: %zu entities, %d bats from the prefab; loaded back %s", count, bats,
      strcmp(before, after) == 0 ? "the same" : "DIFFERENT");
  free(before);
  free(after);
  bk_ecs_world_free(world);
  bk_ecs_world_free(back);
  show(g, SAVE_FILE);
}

/* ---- the tree view's rows: the browsed document's nodes (one top row, its root) */

static size_t tree_count(void *user, int32_t has_parent, uint64_t parent) {
  const Play *g = user;
  return has_parent ? length_of(browsed(g), node_of(g, parent)) : browsed(g) != NULL;
}

static void tree_row(void *user, int32_t has_parent, uint64_t parent, size_t index, BkUiRow *row) {
  const Play *g = user;
  const BkDataDoc *d = browsed(g);
  uint32_t above = has_parent ? node_of(g, parent) : 0, node = has_parent ? child_of(d, above, index) : root_of(d);
  char value[TEXT_CAP], key[TEXT_CAP], line_text[2 * TEXT_CAP + 32];
  if (!node) return;
  value_text(d, node, value);
  if (!has_parent)
    put(line_text, sizeof line_text, "%s: %s", FILE_NAMES[g->index], value);
  else if (kind_of(d, above) == BK_DATA_K_OBJECT)
    put(line_text, sizeof line_text, "%s: %s", key_at(d, above, index, key), value);
  else
    put(line_text, sizeof line_text, "%s", value);
  bk_ui_row_set_key(row, key_of(g, node));
  bk_ui_row_add_cell(row, S(line_text));
  bk_ui_row_set_has_children(row, length_of(d, node) > 0);
}

static int32_t tree_parent(void *user, uint64_t key, uint64_t *parent) {
  const Play *g = user;
  uint32_t node = node_of(g, key), above = 0;
  if (!node || bk_data_node_parent(browsed(g), node, &above) != BK_OK || !above) return 0;
  *parent = key_of(g, above);
  return 1;
}

/* ---- the inspector's properties: the selected node's kind, path and position (read only), then its value (a scalar's)
 * or its attributes (an element's), which edit the document */

enum { KEY_KIND = 1, KEY_PATH, KEY_POS, KEY_SIZE, KEY_VALUE, KEY_NAME, KEY_ATTR = 100 };

static size_t props_count(void *user) {
  const Play *g = user;
  uint32_t node = selected_node(g);
  if (!node) return 0;
  return kind_of(browsed(g), node) == BK_DATA_K_ELEMENT ? 5 + attr_count(browsed(g), node) : 4;
}

static void text_property(BkUiProperty *p, uint64_t key, const char *name, const char *value, int read_only) {
  bk_ui_property_set_key(p, key);
  bk_ui_property_set_name(p, S(name));
  bk_ui_property_text(p, S(value));
  bk_ui_property_set_read_only(p, read_only);
}

/* The property with the node's value. */
static void value_property(const BkDataDoc *d, uint32_t node, BkUiProperty *p) {
  int kind = kind_of(d, node);
  char value[TEXT_CAP];
  BkDataValue v = {0};
  bk_data_node_get(d, node, &v);
  if (kind == BK_DATA_K_ARRAY || kind == BK_DATA_K_OBJECT) {
    put(value, sizeof value, "%zu", length_of(d, node));
    text_property(p, KEY_SIZE, kind == BK_DATA_K_OBJECT ? "entries" : "items", value, 1);
    return;
  }
  if (kind == BK_DATA_K_STRING || kind == BK_DATA_K_COMMENT || kind == BK_DATA_K_CDATA)
    node_text(d, node, value);
  else
    value_text(d, node, value);
  text_property(p, KEY_VALUE, "value", value, kind != BK_DATA_K_STRING);
  if (kind != BK_DATA_K_BOOL && kind != BK_DATA_K_INT && kind != BK_DATA_K_FLOAT) return;
  bk_ui_property_set_read_only(p, 0);
  if (kind == BK_DATA_K_BOOL)
    bk_ui_property_bool(p, v.b);
  else if (kind == BK_DATA_K_INT)
    bk_ui_property_number(p, (float)v.i, -INFINITY, INFINITY, 1);
  else
    bk_ui_property_number(p, (float)v.f, -INFINITY, INFINITY, 0);
}

static void props_property(void *user, size_t index, BkUiProperty *p) {
  const Play *g = user;
  const BkDataDoc *d = browsed(g);
  uint32_t node = selected_node(g);
  char name[TEXT_CAP], value[TEXT_CAP];
  if (index == 0) {
    text_property(p, KEY_KIND, "kind", kind_name(kind_of(d, node)), 1);
  } else if (index == 1) {
    text_property(p, KEY_PATH, "path", node_path(d, node, value), 1);
  } else if (index == 2) {
    BkDataPos pos = pos_of(d, node);
    put(value, sizeof value, pos.line ? "line %u, column %u" : "edited since", pos.line, pos.column);
    text_property(p, KEY_POS, "read from", value, 1);
  } else if (kind_of(d, node) != BK_DATA_K_ELEMENT) {
    value_property(d, node, p);
  } else if (index == 3) {
    text_property(p, KEY_NAME, "name", element_name(d, node, value), 1);
  } else if (index == 4) {
    bk_ui_property_set_key(p, KEY_ATTR - 1);
    bk_ui_property_set_name(p, S("attributes"));
    bk_ui_property_group(p);
  } else {
    attr_at(d, node, index - 5, name, value);
    text_property(p, KEY_ATTR + index - 5, name, value, 0);
    bk_ui_property_set_depth(p, 1);
  }
}

/* An inspector's edit of the selected node: whether the document took it. */
static int32_t props_set(void *user, uint64_t key, const BkUiPropValue *value) {
  Play *g = user;
  uint32_t node = selected_node(g);
  BkDataDoc *d = g->docs[g->index];
  int kind = kind_of(browsed(g), node), done = 0;
  if (!node) return 0;
  if (key >= KEY_ATTR && key - KEY_ATTR < attr_count(d, node) && value->kind == BK_UI_PROP_TEXT) {
    char name[TEXT_CAP], old[TEXT_CAP];
    attr_at(d, node, (size_t)(key - KEY_ATTR), name, old);
    done = bk_data_element_set_attr(d, node, S(name), value->text, value->text_len) == BK_OK;
  } else if (key == KEY_VALUE) {
    BkDataValue v = {.kind = (uint32_t)kind};
    v.b = value->index != 0, v.i = llround((double)value->number), v.f = (double)value->number;
    if (value->kind == BK_UI_PROP_TEXT) v.text = value->text, v.text_len = value->text_len;
    done = bk_data_set(d, node, &v) == BK_OK;
  }
  if (done) g->edits++, g->dirty[g->index] = 1;
  return done;
}

/* ---- building the browser */

static void fill_place(BkUi *u, uint32_t widget, double width) {
  const BkUiSize fill_size = {.kind = BK_UI_SIZE_FILL, .value = 1},
                 fixed = {.kind = BK_UI_SIZE_FIXED, .value = (float)width};
  check(bk_ui_set_size(u, widget, width > 0 ? fixed : fill_size, fill_size), "a size");
}

static void build(Play *g) {
  BkUi *u = g->ui;
  Parts *p = &g->parts;
  const BkUiEdges margin = {8, 1, 8, 1};
  const BkUiRowSource rows = {.user = g, .count = tree_count, .row = tree_row, .parent = tree_parent};
  const BkUiPropertySource props = {.user = g, .count = props_count, .property = props_property, .set = props_set};
  BkSurface *blank = NULL;
  uint32_t column = MADE(bk_ui_add_column, u, BK_UI_ROOT);
  fill_place(u, column, 0);
  uint32_t top = MADE(bk_ui_add_row, u, column);
  for (int i = 0; i < FILES; i++) p->file_buttons[i] = MADE(bk_ui_add_button, u, top, S(TITLES[i]));
  MADE(bk_ui_add_label, u, top, S("  "));
  for (int i = 0; i < BUTTONS; i++) p->action_buttons[i] = MADE(bk_ui_add_button, u, top, S(BUTTON_TITLES[i]));
  uint32_t body = MADE(bk_ui_add_row, u, column);
  fill_place(u, body, 0);
  p->tree = MADE(bk_ui_add_tree, u, body);
  fill_place(u, p->tree, 340);
  check(bk_surface_new(1, 1, &blank), "a blank picture");
  p->scene = MADE(bk_ui_register_image, u, blank);
  bk_surface_free(blank);
  p->view = MADE(bk_ui_add_viewport, u, body, p->scene);
  fill_place(u, p->view, 0);
  p->inspector = MADE(bk_ui_add_inspector, u, body);
  fill_place(u, p->inspector, 330);
  check(bk_ui_set_inspector_name_width(u, p->inspector, 110), "the names' width");
  for (int i = 0; i < 4; i++) {
    p->log[i] = MADE(bk_ui_add_label, u, column, S(""));
    check(bk_ui_set_margin(u, p->log[i], margin), "a margin");
  }
  p->status = MADE(bk_ui_add_label, u, column, S(""));
  check(bk_ui_set_margin(u, p->status, margin), "a margin");
  check(bk_ui_set_view_source(u, p->tree, &rows), "the tree");
  check(bk_ui_set_inspector_source(u, p->inspector, &props), "the inspector");
}

/* ---- frames */

/* Fits the UI to a following surface on a window with scale factor `scale`. */
static void fit_window(Play *g, int w, int h, double scale) {
  bk_ui_set_viewport(g->ui, (uint32_t)w, (uint32_t)h);
  g->base_scale = scale;
  check(bk_ui_set_scale(g->ui, (float)scale), "the scale");
}

/* Keeps the registered render target the size of the viewport's rectangle. */
static void fit_target(Play *g) {
  BkUiRect r = {0, 0, 1, 1};
  BkSurface *blank = NULL;
  bk_ui_layout(g->ui);
  bk_ui_rect(g->ui, g->parts.view, &r);
  int w = r.w > 1 ? r.w : 1, h = r.h > 1 ? r.h : 1;
  if (w == g->scene_w && h == g->scene_h) return;
  g->scene_w = w, g->scene_h = h;
  free_target(&g->scene);
  check(bk_surface_new((uint32_t)w, (uint32_t)h, &blank), "a blank picture");
  check(bk_ui_update_image(g->ui, g->parts.scene, blank), "the level's picture");
  bk_surface_free(blank);
}

static int play_handle(void *user, const BkInputEvent *e) {
  Play *g = user;
  if (e->kind == BK_EV_QUIT) {
    say(&g->lines, "close requested (the window's close button)");
    return g->running = 0;
  }
  if (e->kind == BK_EV_RESIZED) fit_window(g, e->a, e->b, e->fx > 0 ? e->fx : g->base_scale);
  int used = bk_ui_handle_event(g->ui, e) == 1;
  if (!used || e->kind == BK_EV_KEYUP || e->kind == BK_EV_MOUSEUP) bk_actions_handle_event(g->ctl, e);
  return g->running; /* (releases always reach the actions) */
}

static int pressed(const Play *g, const char *name) {
  uint32_t id = 0;
  check(bk_actions_id(g->ctl, S(name), &id), name);
  return bk_actions_pressed(g->ctl, id) == 1;
}

/* Whether a panel widget (not the level's viewport) has the focus. */
static int in_panel(const Play *g) {
  uint32_t focus = 0;
  return bk_ui_focused(g->ui, &focus) == 1 && focus != g->parts.view;
}

static void on_ui(Play *g, const BkUiEvent *e) {
  if (e->kind == BK_UI_EVENT_CHANGED && e->widget == g->parts.tree) {
    uint64_t key = 0;
    size_t n = 0;
    check(bk_ui_selection(g->ui, g->parts.tree, &key, 1, &n), "the selection");
    if (!n || (uint32_t)key == g->selected) return;
    g->selected = (uint32_t)key;
    refresh_properties(g);
  } else if (e->kind == BK_UI_EVENT_EDITED && e->widget == g->parts.inspector) {
    edited(g);
  } else if (e->kind == BK_UI_EVENT_BACK && e->widget != g->parts.view) {
    check(bk_ui_focus(g->ui, g->parts.view), "the focus");
  }
}

static void update_labels(const Play *g) {
  char line_text[TEXT_CAP];
  for (int i = 0; i < 4; i++) {
    int k = i - (4 - g->lines.count);
    clip(k < 0 ? "" : g->lines.last[k], 150, line_text);
    check(bk_ui_set_text(g->ui, g->parts.log[i], S(line_text)), "a line");
  }
  put(line_text, sizeof line_text,
      "%s   edits: %d   PgUp/PgDn: document   F1: formats   F2: stream   F3: broken file   "
      "F4: world save   F5: write   F9: reset   Esc: back / quit",
      g->bad_shown ? "broken files" : FILE_NAMES[g->index], g->edits);
  check(bk_ui_set_text(g->ui, g->parts.status, S(line_text)), "the status");
}

/* Reads this frame's input, then advances by `dt` seconds of real time in whole 1/60 s ticks. */
static void play_step(void *user, double dt) {
  static void (*const DO[BUTTONS])(Play *) = {formats, start_stream, show_bad, world_save, write_back, reset};
  Play *g = user;
  BkGamepadEvent pad;
  BkUiEvent e;
  int wanted[BUTTONS];
  if (g->pads) {
    bk_gamepads_update(g->pads);
    while (bk_gamepads_poll_event(g->pads, &pad) == 1) bk_actions_handle_pad(g->ctl, &pad);
  }
  bk_actions_update(g->ctl);
  for (int i = 0; i < BUTTONS; i++)
    wanted[i] = pressed(g, BUTTON_ACTIONS[i]) || bk_ui_clicked(g->ui, g->parts.action_buttons[i]) == 1;
  for (int i = 0; i < FILES; i++)
    if (bk_ui_clicked(g->ui, g->parts.file_buttons[i]) == 1) show(g, i);
  /* (From a broken file, both go back to the document browsed before.) */
  if (pressed(g, "prev_file")) show(g, g->bad_shown ? g->index : g->index + FILES - 1);
  if (pressed(g, "next_file")) show(g, g->bad_shown ? g->index : g->index + 1);
  for (int i = 0; i < BUTTONS; i++)
    if (wanted[i]) DO[i](g);
  if (pressed(g, "quit") && !in_panel(g)) {
    if (g->bad_shown) {
      show(g, g->index);
    } else {
      say(&g->lines, "quit pressed");
      g->running = 0;
    }
  }
  while (bk_ui_poll(g->ui, &e) == 1) on_ui(g, &e);
  g->acc = fmin(g->acc + dt, 0.25);
  while (g->acc >= STEP - 1e-9) {
    g->acc -= STEP;
    check(bk_ui_step(g->ui, (float)STEP), "a step of the UI");
    g->ticks++;
    stream_tick(g);
  }
  update_labels(g);
}

/* ---- drawing */

/* A target's scale and offset. */
typedef struct {
  double k, x, y;
} Fit;

/* The level's scale and offset inside a render target (letterboxed, room for text above). */
static Fit fit(int w, int h) {
  double k = fmax(fmin(w / WORLD_W, (h - 70) / WORLD_H), 0.1);
  return (Fit){k, (w - WORLD_W * k) / 2, 40 + (h - 70 - WORLD_H * k) / 2};
}

static int at_x(Fit f, double x) {
  return (int)(f.x + x * f.k);
}

static int at_y(Fit f, double y) {
  return (int)(f.y + y * f.k);
}

static void paint_entity(const Target *t, Fit f, const Entity *e) {
  static const struct {
    const char *kind;
    uint32_t color; /* 0xRRGGBBAA */
    int size, is_square;
  } LOOKS[] = {{"player", 0xf0c850ff, 9, 0}, {"bat", 0xd25068ff, 9, 0},  {"coin", 0xfade3cff, 6, 0},
               {"chest", 0xa4703cff, 6, 1},  {"door", 0x78c8e0ff, 6, 1}, {"", 0xc8c8c8ff, 6, 0}};
  size_t look = 0;
  while (look + 1 < COUNT(LOOKS) && strcmp(LOOKS[look].kind, e->kind) != 0) look++;
  int x = at_x(f, e->x), y = at_y(f, e->y), r = (int)(LOOKS[look].size * f.k);
  if (r < 2) r = 2;
  if (LOOKS[look].is_square)
    fill_rect(t, x - r, y - r, 2 * r, 2 * r, LOOKS[look].color);
  else
    circle(t, x, y, r, LOOKS[look].color);
  if (!e->hp) return;
  int full = (int)(e->hp / 100.0 * 2 * r);
  fill_rect(t, x - r, y - r - 5, full > 1 ? full : 1, 3, rgba(60, 220, 90, 255));
}

static void paint_level(const Play *g, const Target *t, Fit f) {
  static const uint32_t TILE_COLORS[5] = {0, 0x5a5c70ff, 0x468c4cff, 0x325cacff, 0xb070ceff};
  const Settings *s = &g->settings;
  const uint32_t white = rgba(255, 255, 255, 255);
  char line_text[TEXT_CAP], path[TEXT_CAP];
  int number = -1, x = at_x(f, s->x), y = at_y(f, s->y);
  fill_rect(t, (int)f.x, (int)f.y, (int)(WORLD_W * f.k), (int)(WORLD_H * f.k), rgba(26, 30, 44, 255));
  for (int row = 0; row < g->grid.rows; row++)
    for (int column = 0; column < g->grid.widths[row]; column++) {
      int tile = g->grid.cells[row][column], x0 = at_x(f, column * TILE), y0 = at_y(f, row * TILE);
      if (tile <= 0) continue;
      fill_rect(t, x0, y0, at_x(f, (column + 1) * TILE) - x0, at_y(f, (row + 1) * TILE) - y0, TILE_COLORS[tile]);
    }
  line(t, x - 6, y, x + 6, y, 2, white);
  line(t, x, y - 6, x, y + 6, 2, white);
  put(line_text, sizeof line_text, "%s   gravity %.0f   %s   music %s at %.0f%%", s->title, s->gravity, s->difficulty,
      s->track, s->volume * 100);
  text(t, g->font, line_text, 12, 10, 16, rgba(230, 232, 240, 255));
  for (int i = 0; i < g->level.count; i++) paint_entity(t, f, &g->level.entities[i]);
  /* A ring around the entity the selected node belongs to. */
  if (g->index != ENTITIES_FILE || !selected_node(g)) return;
  node_path(browsed(g), selected_node(g), path);
  if (sscanf(path, "entities[%d]", &number) != 1 || number >= g->level.count) return;
  const Entity *e = &g->level.entities[number];
  int r = (int)(14 * f.k);
  ring(t, at_x(f, e->x), at_y(f, e->y), r > 4 ? r : 4, 2, rgba(255, 255, 255, 200));
}

/* Copies `count` characters of a text from its character `from` on. */
static const char *part_of(const char *from_text, size_t from, size_t count, char *buf) {
  while (*from_text && from) {
    from_text++;
    if (((unsigned char)*from_text & 0xc0) != 0x80) from--;
  }
  put(buf, TEXT_CAP, "%s", from_text);
  return cut(buf, count);
}

static void paint_bad(const Play *g, const Target *t, int w) {
  const uint32_t amber = rgba(250, 200, 120, 255), light = rgba(230, 232, 240, 255);
  const Problem *p = &g->bad_problem;
  char line_text[TEXT_CAP], part[TEXT_CAP];
  int y = 72;
  put(line_text, sizeof line_text, "bad/%s", BAD[g->bad].name);
  text(t, g->font, line_text, 16, 16, 16, light);
  if (!p->is_set) {
    text(t, g->font, "no error (?)", 16, 44, 16, light);
    return;
  }
  put(line_text, sizeof line_text, "line %u, column %u%s%s", p->line, p->column, p->path[0] ? ", at " : "", p->path);
  text(t, g->font, line_text, 16, 44, 16, amber);
  for (size_t i = 0; i < characters(p->message); i += 70, y += 22)
    text(t, g->font, part_of(p->message, i, 70, part), 16, y, 16, rgba(250, 120, 120, 255));
  y += 14;
  fill_rect(t, 8, y - 6, w - 16, 58, rgba(26, 30, 44, 255));
  /* A window of the line around the column, so a long line still shows where the error is. */
  size_t column = p->column ? p->column - 1 : 0, start = column > 30 ? column - 30 : 0;
  put(line_text, sizeof line_text, "%s%s%s", start ? "..." : "", part_of(g->bad_line, start, 60, part),
      characters(g->bad_line) > start + 60 ? "..." : "");
  text(t, g->font, line_text, 16, y, 16, light);
  int32_t before = 0, height = 0;
  part_of(line_text, 0, column - start + (start ? 3 : 0), part);
  check(bk_font_measure(g->font, S(part), 16, &before, &height), "a text's width");
  text(t, g->font, "\xe2\x86\x91", 16 + before - 4, y + 22, 16, amber); /* an arrow up */
}

static void paint_stream(const Play *g, const Target *t, int w, int h) {
  const Stream *s = &g->stream;
  char what[128];
  int y = h - 24;
  if (!s->is_there) return;
  fill_rect(t, 12, y, w - 24, 14, rgba(40, 44, 60, 255));
  fill_rect(t, 12, y, (int)((w - 24) * s->progress), 14, rgba(90, 170, 250, 255));
  if (s->phase == WRITING)
    put(what, sizeof what, "writing %ld of %ld records", s->written, g->records);
  else if (s->phase == READING)
    put(what, sizeof what, "reading: %ld records, %ld of %ld bytes", s->records, s->bytes, s->size);
  else
    put(what, sizeof what, "streamed %ld records: hp total %lld, alive %ld", s->records, s->hp, s->alive);
  text(t, g->font, what, 12, y - 22, 16, rgba(140, 146, 170, 255));
}

/* Draws the level (or the broken file's error) on a target of its own. */
static void paint(const Play *g, const Target *t) {
  char why[TEXT_CAP], short_text[TEXT_CAP];
  int w, h;
  target_size(t, &w, &h);
  fill_rect(t, 0, 0, w, h, rgba(14, 16, 24, 255));
  if (g->bad_shown) {
    paint_bad(g, t, w);
  } else {
    paint_level(g, t, fit(w, h));
    if (g->problem.is_set)
      text(t, g->font, clip(problem_text(&g->problem, why, sizeof why), 90, short_text), 12, h - 26, 16,
           rgba(250, 120, 120, 255));
  }
  paint_stream(g, t, w, h);
}

/* Draws a frame: the level into its render target, then the UI. */
static void play_draw(void *user, const Target *t, BkGpuContext *context) {
  Play *g = user;
  int w, h;
  fit_target(g);
  target_size(t, &w, &h);
  fill_rect(t, 0, 0, w, h, rgba(14, 16, 24, 255));
  if (!g->scene.surface && !g->scene.canvas)
    g->scene = new_offscreen(context, (uint32_t)g->scene_w, (uint32_t)g->scene_h);
  paint(g, &g->scene);
  show_scene(g->ui, g->parts.scene, &g->scene);
  draw_ui(g->ui, t);
}

/* ---- the game, for a window or a script */

static void play_opened(void *user, const Target *t, BkGpuContext *context, double scale) {
  int w, h;
  (void)context;
  target_size(t, &w, &h);
  fit_window(user, w, h, scale);
}

/* The mouse cursor the UI asks for. */
static uint32_t play_cursor(const void *user) {
  uint32_t shape = 0;
  bk_ui_cursor(((const Play *)user)->ui, &shape);
  return shape;
}

static int play_running(const void *user) {
  return ((const Play *)user)->running;
}

static size_t summary(const Play *g, char *buf, size_t cap) {
  return put(buf, cap, "file: %s, edits: %d, streamed: %d, errors shown: %d",
             g->bad_shown ? "bad" : FILE_NAMES[g->index], g->edits, g->streamed, g->errors_shown);
}

/* What is shown and what was done, for a script's log. */
static void play_state(void *user, char *out, size_t cap) {
  static const char *const PHASES[3] = {"write", "read", "done"};
  const Play *g = user;
  const Stream *s = &g->stream;
  uint32_t node = selected_node(g);
  char path[TEXT_CAP], why[TEXT_CAP];
  size_t rows = 0, n = put(out, cap, "tick %lu: ", g->ticks);
  int dirty = 0;
  n += summary(g, out + n, cap - n);
  if (node)
    n += put(out + n, cap - n, ", selected: %s at %s", kind_name(kind_of(browsed(g), node)),
             node_path(browsed(g), node, path));
  else
    n += put(out + n, cap - n, ", selected: none");
  bk_ui_layout(g->ui);
  bk_ui_view_row_count(g->ui, g->parts.tree, &rows);
  n += put(out + n, cap - n, ", rows %zu, to write:", rows);
  for (int i = 0; i < FILES; i++)
    if (g->dirty[BY_NAME[i]]) n += put(out + n, cap - n, " %s", FILE_NAMES[BY_NAME[i]]), dirty = 1;
  n += put(out + n, cap - n, "%s, problem: %s, stream: ", dirty ? "" : " none",
           g->problem.is_set ? problem_text(&g->problem, why, sizeof why) : "none");
  if (s->is_there)
    n += put(out + n, cap - n, "%s %ld written, %ld read, %ld of %ld bytes", PHASES[s->phase], s->written, s->records,
             s->bytes, s->size);
  else
    n += put(out + n, cap - n, "none");
  put(out + n, cap - n, ", running: %s", g->running ? "yes" : "no");
}

static void play_open(Play *g) {
  g->running = 1, g->lines.keep = 4, g->base_scale = 1, g->bad = -1;
  check(bk_font_builtin(&g->font), "the built-in font");
  check(bk_actions_new(&g->ctl), "the actions");
  check(bk_actions_load(g->ctl, S(DEFAULTS)), "the default bindings");
  check(bk_ui_new(W, H, &g->ui), "the user interface");
  build(g);
  reset(g);
  fit_target(g);
}

static void play_close(Play *g) {
  free_target(&g->scene);
  bk_ui_free(g->ui); /* (before the documents its sources read) */
  for (int i = 0; i < FILES; i++) bk_data_doc_free(g->docs[i]);
  bk_data_writer_free(g->stream.writer);
  bk_data_reader_free(g->stream.reader);
  if (g->stream.file) fclose(g->stream.file);
  bk_actions_free(g->ctl);
  bk_gamepads_free(g->pads);
  bk_font_free(g->font);
}

int main(int argc, char **argv) {
  static Play g;
  Options o = read_options(argc, argv);
  Game game = {.user = &g,
               .handle = play_handle,
               .step = play_step,
               .draw = play_draw,
               .running = play_running,
               .state = play_state,
               .opened = play_opened,
               .cursor = play_cursor};
  if (o.out) {
    Golden golden = golden_new(o.out);
    char script[1024];
    golden_path(&golden, "level", g.folder, sizeof g.folder);
    g.records = 3000, g.lines.golden = &golden;
    play_open(&g);
    play_script(&golden, beside(__FILE__, "data_demo.txt", script, sizeof script), &game, W, H);
    play_close(&g);
    golden_close(&golden);
    return 0;
  }
  const char *folder = option_value(&o, "--dir"), *temporary = getenv("TMPDIR"),
             *records = option_value(&o, "--records");
  uint32_t count = 0;
  char result[256];
  if (folder)
    put(g.folder, sizeof g.folder, "%s", folder);
  else
    put(g.folder, sizeof g.folder, "%s/brightkiln_data_demo", temporary ? temporary : "/tmp");
  g.records = records ? atol(records) : 100000;
  play_open(&g);
  check(bk_gamepads_new(&g.pads), "the gamepads");
  bk_actions_count(g.ctl, &count);
  printf("actions: ");
  for (uint32_t i = 0; i < count; i++) {
    char name[64];
    size_t n = 0;
    bk_actions_name(g.ctl, i, (uint8_t *)name, sizeof name, &n);
    printf("%s%.*s", i ? ", " : "", (int)n, name);
  }
  printf("\nfiles: %s, %s, %s in %s\n", FILE_NAMES[0], FILE_NAMES[1], FILE_NAMES[2], g.folder);
  BkWindowOptions options = bk_window_options(W, H);
  options.surface = BK_SURFACE_FOLLOW;
  Stats stats = run_game(&o, "brightkiln data", &options, &game);
  summary(&g, result, sizeof result);
  printf("%s\n", result);
  play_close(&g);
  print_summary(&stats);
  return 0;
}

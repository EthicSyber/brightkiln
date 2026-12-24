"""Data demo: a level-data browser over `brightkiln.data`, built from brightkiln.ui's views.

    python3 demos/data/data_demo.py              # software window, callback loop
    python3 demos/data/data_demo.py --poll       # game-style polling loop instead
    python3 demos/data/data_demo.py --gpu        # GPU window (either loop)

A level is kept in three files of three formats, which the demo writes into its folder when it starts (`--dir PATH`;
default: brightkiln_data_demo in the temp directory): the entities as JSON, the tile grid as CSV and the settings as
XML. Browse them one at a time: a tree on the left shows the document (every node, as read), the middle shows the level
drawn from all three, and the inspector on the right shows the selected node (its kind, its path, the line and column
it was read from) and edits its value or its attributes; the level redraws at once.

Keys (and the buttons on top do the same):

- Page Up / Page Down (or the shoulder buttons): the previous / next document (entities, tiles, settings, world save).
- F1 (or the top face button): write every document in every format (JSON, XML, CSV and the binary form), with each
  file's size, read it back and compare (`Document.same`); a format that cannot hold a document says why.
- F2 (or the left face button): stream a large generated file: write it record by record (`data.Writer`, JSON Lines),
  then read it back 64 KiB at a time (`data.Reader`, events), with a progress bar; the file is never all in memory.
  `--records N` sets its size (default 100 000 records).
- F3: show the next broken file: where its error is (line and column, and the path for a value of the wrong kind),
  with the line and a mark under the column.
- F4 (or the bottom face button): make an entity world from the level (a "Bat" prefab and instances of it), save it
  inside a save document as JSON, load it back into a new world and compare; the save then shows as a document.
- F5 writes the edited documents back to their files, F9 starts again from freshly written files.
- Tab moves the focus through the panels; Esc goes back, and quits from the level view. `--frames N` quits after N
  frames; `--log-stalls` prints any long pause; `--out FOLDER` opens no window: it plays data_demo.txt, a script of keys
  and clicks, and writes pictures, a log and the level's files as they end up (in FOLDER/level).

How it is built (see the tutorial's chapter on data formats):

- `data.Document.load` reads each file into a tree of nodes; `Node` reads kinds, values, keys, element names and
  attributes and the position each node came from, and `Node.set` / `Node.set_attr` edit it.
- The tree view's rows come from a `ui.RowSource` keyed by document and node id, so the selection survives edits and
  each document keeps the nodes that were opened in it; the inspector's properties come from a `ui.PropertySource` over
  the selected node.
- The drawing reads the documents through the mapping layer: `data.from_data` gives dataclasses (`Level`, `Entity`,
  `Settings`, read in place from the XML element, with an `Enum` and a `#text` field) and the tile grid comes from
  `Node.to_python`.
- Writing to other formats uses `Document.dumps` and reading back `Document.parse`; errors are `data.DataError` with
  line, column and path.
- Streaming advances a slice per 1/60 s tick, so the demo keeps drawing while it works (and the tests drive it with
  `step`).
- The world save embeds the world (`World.to_node`) in a bigger document and reads it back with `World.load_data`.
- The window's surface follows its size (`follow=True`); `fit_window` gives the UI the surface's size and the window's
  scale factor. The level is drawn into a render target the size of the viewport, as in editor_demo.py.
"""
import enum
import math
import os
import sys
import tempfile
from dataclasses import dataclass, field

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [os.path.join(HERE, "..", "..", "python"), os.path.join(HERE, "..", "common")]
import brightkiln as bk
import demo_common as demo
from brightkiln import actions
from brightkiln import data
from brightkiln import ecs
from brightkiln import gamepad as gp
from brightkiln import gpu
from brightkiln import ui

W, H = 1200, 720
STEP = 1 / 60
TILE, COLS, ROWS = 20, 24, 14
WORLD_W, WORLD_H = COLS * TILE, ROWS * TILE
BG, FLOOR, TEXT, DIM = (14, 16, 24), (26, 30, 44), (230, 232, 240), (140, 146, 170)
TILE_COLORS = {1: (90, 92, 112), 2: (70, 140, 76), 3: (50, 92, 172), 4: (176, 112, 206)}
KIND_COLORS = {"player": (240, 200, 80), "bat": (210, 80, 104), "coin": (250, 222, 60), "chest": (164, 112, 60),
               "door": (120, 200, 224)}
FILES = ("entities.json", "tiles.csv", "settings.xml", "save.json")
TITLES = ("Entities", "Tiles", "Settings", "World save")
FORMATS = ("json", "xml", "csv", "binary")
EXT = {"json": "json", "xml": "xml", "csv": "csv", "binary": "bkdt"}
READ = {"csv": {"infer": True}, "xml": {"xml_whitespace": False}}  # CSV cells typed; XML indentation dropped
WRITE = {"json": {"pretty": True}, "xml": {"pretty": True}, "csv": {}, "binary": {}}
STREAM_CHUNK = 65536  # bytes fed to the reader per tick
STREAM_WRITE = 1000  # records written per tick
STREAM_KINDS = ("bat", "coin", "chest", "door", "player")
BAD_FILES = ("missing_comma.json", "mismatched.xml", "unclosed_quote.csv", "bad_hp.json")

DEFAULTS = """\
button prev_file = key pageup, pad left_shoulder
button next_file = key pagedown, pad right_shoulder
button formats = key f1, pad north
button stream = key f2, pad west
button bad = key f3
button world = key f4, pad south
button write = key f5
button reset = key f9
button quit = key escape
"""


# ---- the level's data, as classes (read from the documents through the mapping layer)


@dataclass
class Entity:
    name: str
    kind: str
    pos: data.Vec2
    hp: int = 0
    tags: list[str] = field(default_factory=list)


@dataclass
class Level:
    name: str
    spawn: data.Vec2
    entities: list[Entity]


class Difficulty(enum.Enum):
    EASY = "easy"
    NORMAL = "normal"
    HARD = "hard"


@dataclass
class Music:
    volume: float
    track: str = field(default="", metadata={"data": "#text"})


@dataclass
class Settings:
    version: int
    title: str
    gravity: float
    spawn: data.Vec2
    music: Music
    difficulty: Difficulty = Difficulty.NORMAL


# ---- the files the demo writes

ENTITIES = [("hero", "player", 50, 220, 100, ["start"]), ("bat 1", "bat", 150, 80, 20, []),
            ("bat 2", "bat", 250, 60, 20, []), ("bat 3", "bat", 330, 100, 35, ["boss"]),
            ("coin 1", "coin", 110, 190, 0, []), ("coin 2", "coin", 130, 190, 0, []),
            ("coin 3", "coin", 290, 150, 0, ["hidden"]), ("coin 4", "coin", 400, 210, 0, []),
            ("chest", "chest", 210, 230, 0, ["locked"]), ("door", "door", 440, 220, 0, ["exit"])]


def level_json():
    """entities.json: the level's name, spawn point and entities."""
    lines = ['{', '  "name": "Crystal Cavern",', '  "spawn": [50, 220],', '  "entities": [']
    for i, (name, kind, x, y, hp, tags) in enumerate(ENTITIES):
        tag_text = ", ".join(f'"{t}"' for t in tags)
        comma = "," if i + 1 < len(ENTITIES) else ""
        lines.append(f'    {{"name": "{name}", "kind": "{kind}", "pos": [{x}, {y}], "hp": {hp}, '
                     f'"tags": [{tag_text}]}}{comma}')
    lines += ['  ]', '}', '']
    return "\n".join(lines)


def tile_grid():
    """The tile ids, row by row: 0 empty, 1 rock, 2 grass, 3 water, 4 crystal."""
    rows = []
    for y in range(ROWS):
        row = []
        for x in range(COLS):
            t = 0
            if y in (0, ROWS - 1) or x in (0, COLS - 1):
                t = 1
            elif y == ROWS - 3 and not 12 <= x <= 15:
                t = 2
            elif y > ROWS - 3:
                t = 3 if 12 <= x <= 15 else 1
            elif y == 6 and 6 <= x <= 9 or y == 8 and 16 <= x <= 19:
                t = 1
            elif (x * 7 + y * 3) % 23 == 0 and y < ROWS - 3:
                t = 4
            row.append(t)
        rows.append(row)
    return rows


def tiles_csv():
    return "".join(",".join(str(t) for t in row) + "\n" for row in tile_grid())


SETTINGS_XML = """<?xml version="1.0" encoding="UTF-8"?>
<!-- Level settings: read in place by data.from_data(Settings, element) -->
<settings version="1">
  <title>Crystal Cavern</title>
  <gravity>980</gravity>
  <spawn x="50" y="220"/>
  <music volume="0.8">cave_theme</music>
  <difficulty>normal</difficulty>
</settings>
"""

BAD = {
    "missing_comma.json": '{\n  "name": "Broken",\n  "spawn": [0, 0]\n  "entities": []\n}\n',
    "mismatched.xml": '<settings version="1">\n  <title>Broken</title>\n  <gravity>980</weight>\n</settings>\n',
    "unclosed_quote.csv": '1,1,1\n1,"0,1\n1,1,1\n',
    "bad_hp.json": level_json().replace('"hp": 35', '"hp": "lots"'),
}


def record(i):
    """Record `i` of the streamed file."""
    return {"id": i, "kind": STREAM_KINDS[i % 5], "pos": [i % WORLD_W, (i * 7) % WORLD_H], "hp": (i * 7919) % 100,
            "alive": i % 3 != 0}


def label(node, key=None):
    """A tree row's text for `node`: its key (an object entry's) and a short form of its value."""
    k = node.kind
    if k in ("array", "object"):
        n = len(node)
        v = f"[{n}]" if k == "array" else f"{{{n}}}"
        name = node.get("name") if k == "object" else None
        if name is not None and name.kind == "string":  # an object's name, when it has one, says which it is
            v += f' "{clip(name.value, 24)}"'
    elif k == "element":
        attrs = "".join(f' {a}="{clip(b, 16)}"' for a, b in node.attrs.items())
        v = f"<{node.name}{attrs}>"
    elif k == "string":
        v = '"' + clip(node.value, 40) + '"'
    elif k == "comment":
        v = f"<!-- {clip(node.text.strip(), 30)} -->"
    elif k == "bool":
        v = "true" if node.value else "false"
    elif k == "null":
        v = "null"
    elif k in ("int", "float", "bignum"):
        v = str(node.value)
    else:
        v = k
    return f"{key}: {v}" if key is not None else v


def clip(text, n):
    text = str(text).replace("\n", " ")
    return text if len(text) <= n else text[: n - 3] + "..."


def node_path(node):
    """Where `node` is in its document, as a path: entities[3].hp, [1].music."""
    steps = []
    while True:
        p = node.parent
        if p is None:
            break
        i = next(j for j in range(len(p)) if p[j].id == node.id)
        if p.kind == "object":
            steps.append("." + p.key_at(i))
        elif p.kind == "element":
            steps.append(f".{node.name}" if node.kind == "element" else f".#{node.kind}")
        else:
            steps.append(f"[{i}]")
        node = p
    path = "".join(reversed(steps))
    return path[1:] if path.startswith(".") else path or "(root)"


class Tree(ui.RowSource):
    """The tree view's rows: the browsed document's nodes, keyed by the document's index and the node's id (one top row,
    its root)."""

    def __init__(self, game):
        self.game = game

    def key_of(self, node_id):
        return self.game.index << 32 | node_id

    def node(self, key):
        """The node with `key` in the browsed document, or None (none browsed, or a key the view kept from another
        document or from a removed node)."""
        doc = self.game.doc
        if doc is None or key >> 32 != self.game.index:
            return None
        try:
            n = doc.node(key & 0xffffffff)
            n.kind  # noqa: B018 - raises if it was removed
            return n
        except ValueError:
            return None

    def count(self, parent):
        doc = self.game.doc
        if doc is None:
            return 0
        if parent is None:
            return 1
        n = self.node(parent)
        return 0 if n is None or n.kind not in ("array", "object", "element") else len(n)

    def key(self, parent, index):
        doc = self.game.doc
        return self.key_of(doc.root.id if parent is None else self.node(parent)[index].id)

    def row(self, parent, index, row):
        doc = self.game.doc
        if parent is None:
            n, k = doc.root, None
        else:
            p = self.node(parent)
            n = p[index]
            k = p.key_at(index) if p.kind == "object" else None
        row.key = self.key_of(n.id)
        row.cell(label(n, k) if parent is not None else f"{FILES[self.game.index]}: {label(n)}")
        row.has_children = n.kind in ("array", "object", "element") and len(n) > 0

    def parent(self, key):
        n = self.node(key)
        p = None if n is None else n.parent
        return None if p is None else self.key_of(p.id)

    def find(self, parent, key):
        doc = self.game.doc
        if doc is None:
            return None
        if parent is None:
            return 0 if key == self.key_of(doc.root.id) else None
        p = self.node(parent)
        if p is None or p.kind not in ("array", "object", "element"):
            return None
        return next((i for i in range(len(p)) if self.key_of(p[i].id) == key), None)


KEY_KIND, KEY_PATH, KEY_POS, KEY_SIZE, KEY_VALUE, KEY_NAME, KEY_ATTR = 1, 2, 3, 4, 5, 6, 100


class Props(ui.PropertySource):
    """The inspector's properties: the selected node's kind, path and position (read only), then its value (a
    scalar's) or its attributes (an element's), which edit the document."""

    def __init__(self, game):
        self.game = game
        self.rows = []

    def build(self):
        """Work out the rows for the selected node (called outside the Ui calls)."""
        n = self.game.node()
        rows = []
        if n is not None:
            p = n.pos
            read_from = f"line {p.line}, column {p.column}" if p.line else "edited since"
            rows += [ui.Property(KEY_KIND, "kind", ui.PropValue.text(n.kind), read_only=True),
                     ui.Property(KEY_PATH, "path", ui.PropValue.text(node_path(n)), read_only=True),
                     ui.Property(KEY_POS, "read from", ui.PropValue.text(read_from), read_only=True)]
            k = n.kind
            if k in ("array", "object"):
                rows.append(ui.Property(KEY_SIZE, "entries" if k == "object" else "items",
                                        ui.PropValue.text(str(len(n))), read_only=True))
            elif k == "element":
                rows.append(ui.Property(KEY_NAME, "name", ui.PropValue.text(n.name), read_only=True))
                rows.append(ui.Property(KEY_ATTR - 1, "attributes", ui.PropValue.group()))
                for i, (a, v) in enumerate(n.attrs.items()):
                    rows.append(ui.Property(KEY_ATTR + i, a, ui.PropValue.text(v), depth=1))
            elif k == "bool":
                rows.append(ui.Property(KEY_VALUE, "value", ui.PropValue.bool(n.value)))
            elif k == "int":
                rows.append(ui.Property(KEY_VALUE, "value", ui.PropValue.number(n.value, step=1.0)))
            elif k == "float":
                rows.append(ui.Property(KEY_VALUE, "value", ui.PropValue.number(n.value)))
            elif k in ("string", "comment", "cdata"):
                rows.append(ui.Property(KEY_VALUE, "value", ui.PropValue.text(str(n.value)), read_only=k != "string"))
            else:
                rows.append(ui.Property(KEY_VALUE, "value", ui.PropValue.text(str(n.value)), read_only=True))
        self.rows = rows

    def count(self):
        return len(self.rows)

    def property(self, index):
        return self.rows[index]

    def set(self, key, value):
        return self.game.edit(key, value.value)


class Game:
    """Everything but the window: the browser's UI, the actions and the documents. Tests drive it with made-up
    events, virtual pads and `step`."""

    def __init__(self, folder=None, records=100_000):
        self.folder = folder or os.path.join(tempfile.gettempdir(), "brightkiln_data_demo")
        self.records = records
        self.ctl = actions.Actions(DEFAULTS)
        self.ui = u = ui.Ui(W, H)
        self.font = bk.Font.builtin()
        self.running, self.log, self.said, self.acc, self.ticks = True, [], [], 0.0, 0
        self.docs = dict.fromkeys(FILES)
        self.index, self.mode, self.selected = 0, "browse", None
        self.level = self.settings = self.grid = None
        self.problem = None  # why the level cannot be drawn (a mapping error after an edit)
        self.edits, self.dirty, self.results = 0, set(), []
        self.stream = None  # the streaming job's state, while one runs (and its last results after)
        self.streamed, self.bad_index, self.bad, self.errors_shown = 0, -1, None, 0
        self.world_report = None
        self.scene = self.gpu_scene = self.scene_size = None
        self.base_scale = 1.0

        main = u.add_column(u.root)
        u.set_size(main, ui.Size.fill(), ui.Size.fill())
        top = u.add_row(main)
        self.file_buttons = [u.add_button(top, t) for t in TITLES]
        u.add_label(top, "  ")
        self.action_buttons = {}
        for name, text in (("formats", "F1 Formats"), ("stream", "F2 Stream"), ("bad", "F3 Bad file"),
                           ("world", "F4 World"), ("write", "F5 Write"), ("reset", "F9 Reset")):
            self.action_buttons[name] = u.add_button(top, text)
        body = u.add_row(main)
        u.set_size(body, ui.Size.fill(), ui.Size.fill())
        self.tree = u.add_tree(body)
        u.set_size(self.tree, ui.Size.fixed(340), ui.Size.fill())
        self.scene_img = u.register_image(bk.Surface((1, 1)))
        self.view = u.add_viewport(body, self.scene_img)
        u.set_size(self.view, ui.Size.fill(), ui.Size.fill())
        self.insp = u.add_inspector(body)
        u.set_size(self.insp, ui.Size.fixed(330), ui.Size.fill())
        u.set_inspector_name_width(self.insp, 110)
        self.log_labels = [u.add_label(main, "") for _ in range(4)]
        self.status = u.add_label(main, "")
        for w in self.log_labels + [self.status]:
            u.set_margin(w, (8, 1))
        self.rows, self.props = Tree(self), Props(self)
        u.set_view_source(self.tree, self.rows)
        u.set_inspector_source(self.insp, self.props)
        self.reset()
        self.fit_target()

    # ---- the documents

    def path(self, name):
        return os.path.join(self.folder, name)

    @property
    def doc(self):
        """The browsed document (None in the broken-file view or before the world is saved)."""
        return self.docs[FILES[self.index]] if self.mode == "browse" else None

    def write_files(self):
        """Write the level's three files and the broken ones into the folder."""
        os.makedirs(os.path.join(self.folder, "bad"), exist_ok=True)
        for name, text in (("entities.json", level_json()), ("tiles.csv", tiles_csv()),
                           ("settings.xml", SETTINGS_XML)):
            with open(self.path(name), "w", encoding="utf-8", newline="") as f:
                f.write(text)
        for name, text in BAD.items():
            with open(os.path.join(self.folder, "bad", name), "w", encoding="utf-8", newline="") as f:
                f.write(text)

    def reset(self):
        """Start again: fresh files, read back, no edits."""
        self.write_files()
        for name in FILES[:3]:
            old = self.docs[name]
            if old is not None:
                old.close()
            fmt = name.rsplit(".", 1)[1]
            self.docs[name] = data.Document.load(self.path(name), fmt, **READ.get(fmt, {}))
        self.edits, self.dirty = 0, set()
        self.remap()
        self.show(self.index if self.mode == "browse" else 0)
        self.say("the level's files written and read back")

    def remap(self):
        """Read the documents into the level's classes for drawing; a mapping error is shown instead."""
        self.problem = None
        try:
            self.level = data.from_data(Level, self.docs["entities.json"])
            root = self.docs["settings.xml"].root
            element = next(n for n in root if n.kind == "element")
            self.settings = data.from_data(Settings, element)
            self.grid = self.docs["tiles.csv"].to_python()
        except (data.DataError, StopIteration) as e:
            self.problem = str(e)

    def node(self):
        """The selected node, or None."""
        d = self.doc
        if d is None or self.selected is None:
            return None
        try:
            n = d.node(self.selected)
            n.kind  # noqa: B018 - raises if it was removed
            return n
        except ValueError:
            return None

    def show(self, index):
        """Browse document `index` of FILES."""
        self.mode, self.index = "browse", index % len(FILES)
        d = self.doc
        u = self.ui
        u.view_invalidate(self.tree)
        u.set_selection(self.tree, [])
        self.selected = None
        if d is not None:
            u.set_expanded(self.tree, self.rows.key_of(d.root.id), True)
            first = d.root[0] if len(d.root) and d.root.kind in ("array", "object") else d.root
            if FILES[self.index] == "settings.xml":
                first = next((n for n in d.root if n.kind == "element"), first)
                u.set_expanded(self.tree, self.rows.key_of(first.id), True)
            if FILES[self.index] == "save.json" and d.root.get("world") is not None:
                u.set_expanded(self.tree, self.rows.key_of(d.root["world"].id), True)
            self.select(first.id)
        self.refresh_props()

    def select(self, node_id):
        self.selected = node_id
        self.ui.set_selection(self.tree, [self.rows.key_of(node_id)])
        self.ui.scroll_to_row(self.tree, self.rows.key_of(node_id))
        self.refresh_props()

    def refresh_props(self):
        self.props.build()
        self.ui.inspector_refresh(self.insp)

    def edit(self, key, value):
        """An inspector edit of the selected node (called by the inspector): True if the document took it."""
        n = self.node()
        if n is None:
            return False
        try:
            if key == KEY_VALUE:
                k = n.kind
                if k == "int":
                    if not math.isfinite(value):
                        return False
                    value = int(round(value))
                n.set(value)
            elif key >= KEY_ATTR:
                n.set_attr(list(n.attrs)[key - KEY_ATTR], value)
            else:
                return False
        except (ValueError, TypeError):
            return False
        self.edits += 1
        self.dirty.add(FILES[self.index])
        return True

    def edited(self):
        """After an edit: the tree, the inspector and the level again."""
        self.ui.view_invalidate(self.tree)
        self.refresh_props()
        self.remap()
        n = self.node()
        self.say(f"{FILES[self.index]}: {node_path(n)} edited" + (f" ({self.problem})" if self.problem else ""))

    def write_back(self):
        """Save the edited documents to their files."""
        if not self.dirty:
            self.say("nothing edited")
            return
        for name in sorted(self.dirty):
            fmt = name.rsplit(".", 1)[1]
            self.docs[name].save(self.path(name), fmt, **WRITE[fmt])
            self.say(f"wrote {name}")
        self.dirty = set()

    def formats(self):
        """Every document in every format: sizes, and whether it reads back the same."""
        out = os.path.join(self.folder, "out")
        os.makedirs(out, exist_ok=True)
        self.results = []
        for name in FILES:
            d = self.docs[name]
            if d is None:
                continue
            stem = name.rsplit(".", 1)[0]
            for fmt in FORMATS:
                try:
                    written = d.dumps(fmt, **WRITE[fmt])
                except data.DataError as e:
                    self.results.append((name, fmt, None, str(e)))
                    self.say(f"{stem} as {fmt}: {e}")
                    continue
                raw = written.encode("utf-8") if isinstance(written, str) else written
                with open(os.path.join(out, f"{stem}.{EXT[fmt]}"), "wb") as f:
                    f.write(raw)
                with data.Document.parse(raw, fmt, **READ.get(fmt, {})) as back:
                    same = back.same(d)
                status = "round trip ok" if same else "reads back different"
                self.results.append((name, fmt, len(raw), status))
                self.say(f"{stem}.{EXT[fmt]}: {len(raw)} bytes, {status}")

    # ---- streaming

    def start_stream(self):
        if self.stream is not None and self.stream["phase"] != "done":
            self.say("already streaming")
            return
        path = self.path("big.jsonl")
        self.stream = {"phase": "write", "path": path, "writer": data.Writer("json", path, lines=True), "i": 0,
                       "progress": 0.0, "records": 0, "hp": 0, "alive": 0, "bytes": 0, "size": 0, "max_feed": 0,
                       "depth": 0, "key": None, "file": None, "reader": None}
        self.say(f"streaming {self.records} records through big.jsonl")

    def stream_tick(self):
        """One slice of the streaming job: a batch of records written, or one chunk read."""
        s = self.stream
        if s["phase"] == "write":
            w, end = s["writer"], min(s["i"] + STREAM_WRITE, self.records)
            for i in range(s["i"], end):
                w.value(record(i))
            s["i"] = end
            s["progress"] = 0.5 * end / max(self.records, 1)
            if end == self.records:
                w.finish()
                w.close()
                s["writer"] = None
                s["size"] = os.path.getsize(s["path"])
                s["file"] = open(s["path"], "rb")
                s["reader"] = data.Reader("json", multiple=True)
                s["phase"] = "read"
            return
        if s["phase"] != "read":
            return
        r, chunk = s["reader"], s["file"].read(STREAM_CHUNK)
        if chunk:
            r.feed(chunk)
            s["bytes"] += len(chunk)
            s["max_feed"] = max(s["max_feed"], len(chunk))
        else:
            r.finish()
        for ev in r:  # every event the input so far holds; stops when more is needed
            k = ev.kind
            if k in ("start_object", "start_array"):
                s["depth"] += 1
            elif k in ("end_object", "end_array"):
                s["depth"] -= 1
                if s["depth"] == 0:
                    s["records"] += 1
            elif k == "key":
                s["key"] = ev.value if s["depth"] == 1 else None
            elif s["depth"] == 1:
                if s["key"] == "hp":
                    s["hp"] += ev.value
                elif s["key"] == "alive" and ev.value:
                    s["alive"] += 1
        s["progress"] = 0.5 + 0.5 * s["bytes"] / max(s["size"], 1)
        if not chunk:
            r.close()
            s["file"].close()
            s["reader"] = s["file"] = None
            s["phase"], s["progress"] = "done", 1.0
            self.streamed += 1
            self.say(f"streamed {s['records']} records ({s['size']} bytes): hp total {s['hp']}, "
                     f"alive {s['alive']}")

    def stop_stream(self):
        s = self.stream
        if s is None:
            return
        for k in ("writer", "reader", "file"):
            if s.get(k) is not None:
                s[k].close()
                s[k] = None

    # ---- broken files

    def next_bad(self):
        """Show the next broken file's error."""
        self.bad_index = (self.bad_index + 1) % len(BAD_FILES)
        name = BAD_FILES[self.bad_index]
        path = os.path.join(self.folder, "bad", name)
        fmt = name.rsplit(".", 1)[1]
        err = None
        try:
            with data.Document.load(path, fmt, **READ.get(fmt, {})) as d:
                data.from_data(Level, d)
        except data.DataError as e:
            err = e
        with open(path, encoding="utf-8") as f:
            lines = f.read().split("\n")
        line = lines[err.line - 1] if err is not None and 0 < err.line <= len(lines) else ""
        self.bad = (name, err, line)
        self.mode = "bad"
        self.selected = None
        self.ui.view_invalidate(self.tree)
        self.refresh_props()
        self.errors_shown += 1
        self.say(f"bad/{name}: {err}")

    # ---- the world save

    def world_save(self):
        """An entity world from the level (bats from a prefab), saved inside a save document and loaded back."""
        if self.level is None or self.problem:
            self.say("the level has an error; fix it first")
            return
        world, stats = self.make_world()
        bats = [e for e in self.level.entities if e.kind == "bat"]
        template = None
        for ent in self.level.entities:
            if ent.kind == "bat" and template is not None:
                e = world.instantiate("Bat")
                world.add(e, ecs.Name, name=ent.name)
            else:
                e = world.spawn()
                world.add(e, ecs.Name, name=ent.name)
            world.set_transform(e, ecs.Transform(tuple(ent.pos)))
            world.add(e, stats, hp=ent.hp, kind=ent.kind)
            if ent.kind == "bat" and template is None:
                wing = world.spawn()
                world.add(wing, ecs.Name, name="wings")
                world.set_transform(wing, ecs.Transform((0.0, -4.0)))
                world.set_parent(wing, e)
                world.add(e, stats, hp=20, kind="bat")
                world.define_prefab("Bat", e)
                world.add(e, stats, hp=ent.hp, kind=ent.kind)
                template = e
        save = data.Document({"level": self.level.name, "ticks": self.ticks, "entities": len(self.level.entities)})
        world.to_node(save.root, "world")
        path = self.path("save.json")
        save.save(path, "json", pretty=True)
        save.close()
        text = world.to_text()
        world.close()
        old = self.docs["save.json"]
        if old is not None:
            old.close()
        loaded = self.docs["save.json"] = data.Document.load(path, "json")
        back, _ = self.make_world()
        back.load_data(loaded.root["world"], strict=True)
        same = back.to_text() == text
        self.world_report = (len(back), len(bats), back.prefab_names(), same)
        back.close()
        self.say(f"world saved in save.json: {self.world_report[0]} entities, {len(bats)} bats from the prefab; "
                 f"loaded back {'the same' if same else 'DIFFERENT'}")
        self.show(FILES.index("save.json"))

    @staticmethod
    def make_world():
        w = ecs.World()
        return w, w.register("Stats", [("hp", "i32"), ("kind", "text")])

    # ---- frames

    def close(self):
        self.stop_stream()
        for d in self.docs.values():
            if d is not None:
                d.close()
        self.ctl.close()
        self.ui.close()

    def say(self, line):
        print(line, flush=True)
        self.log.append(line)
        del self.log[:-40]
        self.said.append(line)

    def in_panel(self):
        """Whether a panel widget (not the level's viewport) has the focus."""
        f = self.ui.focused
        return f is not None and f != self.view

    def handle(self, e):
        """A window event: to the UI first, then (if the UI did not consume it) to the actions. Returns False to
        stop."""
        if e.type == bk.QUIT:
            self.say("close requested (the window's close button)")
            self.running = False
            return False
        if e.type == bk.VIDEORESIZE:
            self.fit_window(e.size, e.scale or self.base_scale)
        used = self.ui.handle_event(e)
        if not used or e.type in (bk.KEYUP, bk.MOUSEBUTTONUP):  # releases always reach the actions
            self.ctl.handle(e)
        return self.running

    def step(self, dt, pads=None):
        """Read this frame's input, then advance by `dt` seconds of real time in whole 1/60 s ticks."""
        for e in pads.update() if pads else ():
            self.ctl.handle(e)
        self.ctl.update()
        c, u = self.ctl, self.ui
        wanted = {n for n in ("prev_file", "next_file", "formats", "stream", "bad", "world", "write", "reset")
                  if c.pressed(n)}
        wanted |= {n for n, b in self.action_buttons.items() if u.clicked(b)}
        for i, b in enumerate(self.file_buttons):
            if u.clicked(b):
                self.show(i)
        if "prev_file" in wanted:
            self.show(self.index - 1 if self.mode == "browse" else self.index)
        if "next_file" in wanted:
            self.show(self.index + 1 if self.mode == "browse" else self.index)
        if "formats" in wanted:
            self.formats()
        if "stream" in wanted:
            self.start_stream()
        if "bad" in wanted:
            self.next_bad()
        if "world" in wanted:
            self.world_save()
        if "write" in wanted:
            self.write_back()
        if "reset" in wanted:
            self.reset()
        if c.pressed("quit") and not self.in_panel():
            if self.mode == "bad":
                self.show(self.index)
            else:
                self.say("quit pressed")
                self.running = False
        while (ev := u.poll()) is not None:
            self.on_ui(ev)
        self.acc = min(self.acc + dt, 0.25)
        while self.acc >= STEP - 1e-9:
            self.acc -= STEP
            self.tick()
        self.update_labels()

    def tick(self):
        self.ui.step(STEP)
        self.ticks += 1
        if self.stream is not None and self.stream["phase"] != "done":
            self.stream_tick()

    def on_ui(self, ev):
        u, w, kind = self.ui, ev.widget, ev.kind
        if kind == "changed" and w == self.tree:
            keys = [k & 0xffffffff for k in u.selection(w)]
            if keys and keys[0] != self.selected:
                self.selected = keys[0]
                self.refresh_props()
        elif kind == "edited" and w == self.insp:
            self.edited()
        elif kind == "back" and w != self.view:
            u.focus(self.view)

    def update_labels(self):
        u = self.ui
        for lbl, line in zip(self.log_labels, ([""] * 4 + self.log)[-4:]):
            u.set_text(lbl, clip(line, 150))
        where = FILES[self.index] if self.mode == "browse" else "broken files"
        u.set_text(self.status, f"{where}   edits: {self.edits}   PgUp/PgDn: document   F1: formats   F2: stream   "
                                f"F3: broken file   F4: world save   F5: write   F9: reset   Esc: back / quit")

    def fit_window(self, size, scale):
        """Fit the UI to a following surface of `size` pixels on a window with scale factor `scale`."""
        self.ui.viewport = size
        self.ui.scale = self.base_scale = scale

    def summary(self):
        return (f"file: {FILES[self.index] if self.mode == 'browse' else 'bad'}, edits: {self.edits}, "
                f"streamed: {self.streamed}, errors shown: {self.errors_shown}")

    def state(self):
        """What is shown and what was done, for a script's log."""
        n = self.node()
        self.ui.layout()
        shown = "none" if n is None else f"{n.kind} at {node_path(n)}"
        s = self.stream
        stream = "none" if s is None else (f"{s['phase']} {s['i']} written, {s['records']} read, "
                                           f"{s['bytes']} of {s['size']} bytes")
        return (f"tick {self.ticks}: {self.summary()}, selected: {shown}, rows {self.ui.view_row_count(self.tree)}, "
                f"to write: {' '.join(sorted(self.dirty)) or 'none'}, problem: {self.problem or 'none'}, stream: {stream}, "
                f"running: {'yes' if self.running else 'no'}")

    # ---- drawing

    def fit_target(self):
        """Keep the registered render target the size of the viewport's rectangle. Returns that size."""
        self.ui.layout()
        r = self.ui.rect(self.view)
        w, h = (r[2], r[3]) if r else (1, 1)
        size = (max(w, 1), max(h, 1))
        if size != self.scene_size:
            self.scene_size = size
            self.scene = bk.Surface(size)
            self.gpu_scene = None
            self.ui.update_image(self.scene_img, self.scene)
        return size

    @staticmethod
    def fit(w, h):
        """The level's scale and offset inside a w x h render target (letterboxed, room for text above)."""
        k = min(w / WORLD_W, (h - 70) / WORLD_H)
        k = max(k, 0.1)
        return k, (w - WORLD_W * k) / 2, 40 + (h - 70 - WORLD_H * k) / 2

    def paint_scene(self, target, w, h):
        """Draw the level (or the broken file's error) on a Surface or a gpu.Canvas of w x h pixels."""
        bk.draw.rect(target, BG, (0, 0, w, h))
        f = self.font
        if self.mode == "bad":
            self.paint_bad(target, w, h)
        else:
            k, ox, oy = self.fit(w, h)

            def at(x, y):
                return (int(ox + x * k), int(oy + y * k))

            bk.draw.rect(target, FLOOR, (int(ox), int(oy), int(WORLD_W * k), int(WORLD_H * k)))
            for y, row in enumerate(self.grid or ()):
                for x, t in enumerate(row):
                    c = TILE_COLORS.get(t) if isinstance(t, int) and not isinstance(t, bool) else None
                    if c:
                        x0, y0 = at(x * TILE, y * TILE)
                        x1, y1 = at((x + 1) * TILE, (y + 1) * TILE)
                        bk.draw.rect(target, c, (x0, y0, x1 - x0, y1 - y0))
            s = self.settings
            if s is not None:
                sx, sy = at(*s.spawn)
                bk.draw.line(target, (255, 255, 255), (sx - 6, sy), (sx + 6, sy), 2)
                bk.draw.line(target, (255, 255, 255), (sx, sy - 6), (sx, sy + 6), 2)
                f.draw(target, f"{s.title}   gravity {s.gravity:.0f}   {s.difficulty.value}   music "
                               f"{s.music.track} at {s.music.volume * 100:.0f}%", (12, 10), 16, TEXT)
            for e in self.level.entities if self.level else ():
                c = KIND_COLORS.get(e.kind, (200, 200, 200))
                p = at(*e.pos)
                r = max(2, int((9 if e.kind in ("player", "bat") else 6) * k))
                if e.kind in ("chest", "door"):
                    bk.draw.rect(target, c, (p[0] - r, p[1] - r, 2 * r, 2 * r))
                else:
                    bk.draw.circle(target, c, p, r)
                if e.hp:
                    bk.draw.rect(target, (60, 220, 90), (p[0] - r, p[1] - r - 5, max(1, int(e.hp / 100 * 2 * r)), 3))
            sel = self.node()
            if self.level and sel is not None and FILES[self.index] == "entities.json":
                path = node_path(sel)
                if path.startswith("entities["):
                    i = int(path[9:path.index("]")])
                    if i < len(self.level.entities):
                        p = at(*self.level.entities[i].pos)
                        bk.draw.circle(target, (255, 255, 255, 200), p, max(4, int(14 * k)), 2)
            if self.problem:
                f.draw(target, clip(self.problem, 90), (12, h - 26), 16, (250, 120, 120))
        self.paint_stream(target, w, h)

    def paint_bad(self, target, w, h):
        f = self.font
        name, err, line = self.bad
        f.draw(target, f"bad/{name}", (16, 16), 16, TEXT)
        if err is None:
            f.draw(target, "no error (?)", (16, 44), 16, TEXT)
            return
        where = f"line {err.line}, column {err.column}" + (f", at {err.path}" if err.path else "")
        f.draw(target, where, (16, 44), 16, (250, 200, 120))
        y = 72
        for part in (err.message[i:i + 70] for i in range(0, len(err.message), 70)):
            f.draw(target, part, (16, y), 16, (250, 120, 120))
            y += 22
        y += 14
        bk.draw.rect(target, FLOOR, (8, y - 6, w - 16, 58))
        # A window of the line around the column, so a long line still shows where the error is.
        col = max(err.column - 1, 0)
        start = max(0, col - 30)
        shown = ("..." if start else "") + line[start:start + 60] + ("..." if len(line) > start + 60 else "")
        f.draw(target, shown, (16, y), 16, TEXT)
        x = 16 + f.size(shown[: col - start + (3 if start else 0)], 16)[0]
        f.draw(target, "\u2191", (x - 4, y + 22), 16, (250, 200, 120))

    def paint_stream(self, target, w, h):
        s = self.stream
        if s is None:
            return
        f = self.font
        y = h - 24
        bk.draw.rect(target, (40, 44, 60), (12, y, w - 24, 14))
        bk.draw.rect(target, (90, 170, 250), (12, y, int((w - 24) * s["progress"]), 14))
        what = {"write": f"writing {s['i']} of {self.records} records",
                "read": f"reading: {s['records']} records, {s['bytes']} of {s['size']} bytes",
                "done": f"streamed {s['records']} records: hp total {s['hp']}, alive {s['alive']}"}[s["phase"]]
        f.draw(target, what, (12, y - 22), 16, DIM)

    def draw(self, target):
        """Draw a frame on a Surface (software) or a gpu.Canvas (GPU): the level into its render target, then the
        UI."""
        u = self.ui
        w, h = self.fit_target()
        bk.draw.rect(target, BG, (0, 0, *target.get_size()))
        if isinstance(target, bk.Surface):
            self.paint_scene(self.scene, w, h)
            u.update_image(self.scene_img, self.scene)
            u.draw(target)
        else:
            ctx = target.context
            if self.gpu_scene is None or self.gpu_scene.context is not ctx:
                self.gpu_scene = gpu.Canvas((w, h), ctx)
            self.paint_scene(self.gpu_scene, w, h)
            u.set_gpu_image(self.scene_img, self.gpu_scene.to_image())
            u.draw_canvas(target)


def main():
    argv = sys.argv[1:]
    opts, use_gpu = demo.Options(argv), "--gpu" in argv
    if opts.out:
        golden = demo.Golden(opts.out)
        game = Game(golden.path("level"), 3000)
        demo.play(golden, demo.read_text(demo.beside(__file__, "data_demo.txt")), game, (W, H))
        game.close()
        golden.close()
        return
    stats = demo.Stats(opts.log_stalls)
    pads = gp.Gamepads()
    records = int(argv[argv.index("--records") + 1]) if "--records" in argv else 100_000
    game = Game(argv[argv.index("--dir") + 1] if "--dir" in argv else None, records)
    print(f"actions: {', '.join(game.ctl.names())}", flush=True)
    print(f"files: {', '.join(FILES[:3])} in {game.folder}", flush=True)
    win = None

    def frame(target):
        game.step(stats.tick(), pads)
        game.said.clear()
        win.set_cursor(game.ui.cursor())
        game.draw(target)
        return game.running and (opts.frames is None or stats.frames < opts.frames)

    def loop(events, flip, target, run, fps):
        print("loop:", "polling" if opts.poll else "callbacks (run)", flush=True)
        if opts.poll:
            running, pace = True, (None if use_gpu else bk.Clock())
            while running:
                for e in events():
                    running = game.handle(e) and running
                running = frame(target()) and running
                flip()
                if pace:
                    pace.tick(60)
        else:
            run(frame, game.handle, fps=fps)
        print("main loop finished", flush=True)

    if use_gpu:
        with bk.gpu.Window((W, H), "brightkiln data (GPU)", follow=True) as win:
            game.fit_window(win.canvas.get_size(), win.get_scale())
            loop(win.events, win.flip, lambda: win.canvas, win.run, 0 if opts.fps is None else opts.fps)
    else:
        bk.display.set_mode((W, H), "brightkiln data", follow=True)
        win = bk.display
        game.fit_window(bk.display.get_surface().get_size(), bk.display.get_scale())
        loop(bk.event.get, bk.display.flip, bk.display.get_surface, bk.display.run, 60 if opts.fps is None else opts.fps)
        bk.display.quit()
    print("window closed", flush=True)
    print(game.summary(), flush=True)
    game.close()
    pads.close()
    print(stats.summary())


if __name__ == "__main__":
    main()

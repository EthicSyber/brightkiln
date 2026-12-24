//! Data demo: a level-data browser over `brightkiln::data`, built from brightkiln::ui's views.
//!
//!     cargo run --release --example data_demo                          # software window, callback loop
//!     cargo run --release --example data_demo -- --poll                # game-style polling loop instead
//!     cargo run --release --features gpu --example data_demo -- --gpu  # GPU window (either loop)
//!
//! A level is kept in three files of three formats, which the demo writes into its folder when it starts (`--dir PATH`;
//! default: brightkiln_data_demo in the temp directory): the entities as JSON, the tile grid as CSV and the settings as
//! XML. Browse them one at a time: a tree on the left shows the document (every node, as read), the middle shows the level
//! drawn from all three, and the inspector on the right shows the selected node (its kind, its path, the line and column
//! it was read from) and edits its value or its attributes; the level redraws at once.
//!
//! Keys (and the buttons on top do the same):
//!
//! - Page Up / Page Down (or the shoulder buttons): the previous / next document (entities, tiles, settings, world save).
//! - F1 (or the top face button): write every document in every format (JSON, XML, CSV and the binary form), with each
//!   file's size, read it back and compare (`Document::same`); a format that cannot hold a document says why.
//! - F2 (or the left face button): stream a large generated file: write it record by record (`JsonWriter::lines`), then
//!   read it back 64 KiB at a time ([`JsonReader`], events), with a progress bar; the file is never all in memory.
//!   `--records N` sets its size (default 100 000 records).
//! - F3: show the next broken file: where its error is (line and column, and the path for a value of the wrong kind),
//!   with the line and a mark under the column.
//! - F4 (or the bottom face button): make an entity world from the level (a "Bat" prefab and instances of it), save it
//!   inside a save document as JSON, load it back into a new world and compare; the save then shows as a document.
//! - F5 writes the edited documents back to their files, F9 starts again from freshly written files.
//! - Tab moves the focus through the panels; Esc goes back, and quits from the level view. `--frames N` quits after N
//!   frames; `--log-stalls` prints any long pause; `--out FOLDER` opens no window: it plays data_demo.txt, a script of keys
//!   and clicks, and writes pictures, a log and the level's files as they end up (in FOLDER/level).
//!
//! How it is built (see the tutorial's chapter on data formats):
//!
//! - `Document::load_json`, `load_csv` and `load_xml` read each file into a tree of nodes; [`Node`] reads kinds, values,
//!   keys, element names and attributes and the position each node came from, and `Document::set` and `set_attr` edit it.
//! - The tree view's rows come from a [`RowSource`] keyed by document and node id, so the selection survives edits and
//!   each document keeps the nodes that were opened in it; the inspector's properties come from a [`PropertySource`] over
//!   the selected node. The `Ui` owns both, so the documents are shared with them ([`Files`] in an `Arc<Mutex<...>>`), and
//!   the lock is never held across a call of the `Ui`.
//! - The drawing reads the documents through the mapping layer: `Document::map` gives structs (`Level`, `Entity`,
//!   `Settings`, read in place from the XML element, with an enum and a `#text` field; `bk_data_struct!` and
//!   `bk_data_enum!` say how), and the tile grid is read from the nodes.
//! - Writing to other formats uses `Document::to_json` and its like and reading back `Document::read_json` and its like;
//!   errors are [`DataError`]s with line, column and path.
//! - Streaming advances a slice per 1/60 s tick, so the demo keeps drawing while it works.
//! - The world save puts the world (`World::to_data`) into a bigger document and reads it back with `World::load_data`.
//! - The window's surface follows its size (`BK_SURFACE_FOLLOW`); `fit_window` gives the UI the surface's size and the
//!   window's scale factor. The level is drawn into a render target the size of the viewport, as in editor_demo.rs.

#[path = "../common/demo_common.rs"]
mod demo_common;

use brightkiln::actions::Actions;
use brightkiln::collide::Vec2;
use brightkiln::data::{CsvOptions, DataError, Document, Event, Format, JsonReader, JsonWriter, Kind, MapOptions};
use brightkiln::data::{Node, NodeId, ReadOptions, Step, Value, WriteOptions, XmlOptions};
use brightkiln::ecs::{Name, Transform2D, World};
use brightkiln::gamepad::Gamepads;
use brightkiln::ui::{Edges, ImageId, PropValue, Property, PropertySource, RowSource, Size, Ui, UiEvent, UiEventKind};
use brightkiln::ui::{ViewRow, WidgetId};
use brightkiln::{bk_component, bk_data_enum, bk_data_struct, Color, CursorShape, Font, InputEvent, Surface};
use brightkiln::{WindowOptions, BK_EV_KEYUP, BK_EV_MOUSEUP, BK_EV_QUIT, BK_EV_RESIZED, BK_SURFACE_FOLLOW};
use demo_common::{
    beside, draw_ui, finish, play, rect, rgb, rgba, run_game, show_scene, Golden, Lines, Offscreen, Options, Result,
    Target,
};
use std::collections::BTreeSet;
use std::fs::File;
use std::io::{BufWriter, Read};
use std::path::PathBuf;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

const W: u32 = 1200;
const H: u32 = 720;
const STEP: f64 = 1.0 / 60.0;
const TILE: i32 = 20;
const COLS: i32 = 24;
const ROWS: i32 = 14;
const WORLD_W: f64 = (COLS * TILE) as f64;
const WORLD_H: f64 = (ROWS * TILE) as f64;
const BG: Color = rgb(14, 16, 24);
const FLOOR: Color = rgb(26, 30, 44);
const TEXT: Color = rgb(230, 232, 240);
const DIM: Color = rgb(140, 146, 170);
const RED: Color = rgb(250, 120, 120);
const AMBER: Color = rgb(250, 200, 120);
/// The documents: their files, and their buttons' titles. The last one is there once the world was saved.
const FILES: [&str; 4] = ["entities.json", "tiles.csv", "settings.xml", "save.json"];
const TITLES: [&str; 4] = ["Entities", "Tiles", "Settings", "World save"];
const ENTITIES_FILE: usize = 0;
const TILES_FILE: usize = 1;
const SETTINGS_FILE: usize = 2;
const SAVE_FILE: usize = 3;
/// The formats to write in: how a line names each, and its files' extension.
const FORMATS: [(Format, &str, &str); 4] = [
    (Format::Json, "json", "json"),
    (Format::Xml, "xml", "xml"),
    (Format::Csv, "csv", "csv"),
    (Format::Binary, "binary", "bkdt"),
];
/// The buttons that do what a key does: the action's name and the button's text.
const BUTTONS: [(&str, &str); 6] = [
    ("formats", "F1 Formats"),
    ("stream", "F2 Stream"),
    ("bad", "F3 Bad file"),
    ("world", "F4 World"),
    ("write", "F5 Write"),
    ("reset", "F9 Reset"),
];
/// Bytes fed to the reader per tick.
const STREAM_CHUNK: usize = 65536;
/// Records written per tick.
const STREAM_WRITE: u64 = 1000;
const STREAM_KINDS: [&str; 5] = ["bat", "coin", "chest", "door", "player"];

const DEFAULTS: &str = "\
button prev_file = key pageup, pad left_shoulder
button next_file = key pagedown, pad right_shoulder
button formats = key f1, pad north
button stream = key f2, pad west
button bad = key f3
button world = key f4, pad south
button write = key f5
button reset = key f9
button quit = key escape
";

// ---- the level's data, as structs (read from the documents through the mapping layer)

#[derive(Clone)]
struct Entity {
    name: String,
    kind: String,
    pos: Vec2,
    hp: i32,
    #[allow(dead_code)] // (part of the format; the drawing has no use for it)
    tags: Vec<String>,
}
bk_data_struct!(Entity { name, kind, pos, hp = 0, tags = Vec::new() });

struct Level {
    name: String,
    #[allow(dead_code)]
    spawn: Vec2,
    entities: Vec<Entity>,
}
bk_data_struct!(Level { name, spawn, entities });

#[derive(Clone, Copy)]
enum Difficulty {
    Easy,
    Normal,
    Hard,
}
bk_data_enum!(Difficulty { Easy as "easy", Normal as "normal", Hard as "hard" });

struct Music {
    volume: f64,
    track: String,
}
bk_data_struct!(Music { volume, track as "#text" = String::new() });

struct Settings {
    #[allow(dead_code)]
    version: i32,
    title: String,
    gravity: f64,
    spawn: Vec2,
    music: Music,
    difficulty: Difficulty,
}
bk_data_struct!(Settings { version, title, gravity, spawn, music, difficulty = Difficulty::Normal });

bk_component! {
    /// The entity world's own component.
    #[derive(Clone, Debug, Default, PartialEq)]
    struct Stats { hp: i32, kind: String }
}

// ---- the files the demo writes

type EntityRow = (&'static str, &'static str, i32, i32, i32, Option<&'static str>);

const ENTITIES: [EntityRow; 10] = [
    ("hero", "player", 50, 220, 100, Some("start")),
    ("bat 1", "bat", 150, 80, 20, None),
    ("bat 2", "bat", 250, 60, 20, None),
    ("bat 3", "bat", 330, 100, 35, Some("boss")),
    ("coin 1", "coin", 110, 190, 0, None),
    ("coin 2", "coin", 130, 190, 0, None),
    ("coin 3", "coin", 290, 150, 0, Some("hidden")),
    ("coin 4", "coin", 400, 210, 0, None),
    ("chest", "chest", 210, 230, 0, Some("locked")),
    ("door", "door", 440, 220, 0, Some("exit")),
];

/// entities.json: the level's name, spawn point and entities.
fn level_json() -> String {
    let rows = ENTITIES.iter().map(|(name, kind, x, y, hp, tag)| {
        let tags = tag.map_or(String::new(), |t| format!("\"{t}\""));
        format!(
            "    {{\"name\": \"{name}\", \"kind\": \"{kind}\", \"pos\": [{x}, {y}], \"hp\": {hp}, \"tags\": [{tags}]}}"
        )
    });
    let rows = rows.collect::<Vec<_>>().join(",\n");
    format!("{{\n  \"name\": \"Crystal Cavern\",\n  \"spawn\": [50, 220],\n  \"entities\": [\n{rows}\n  ]\n}}\n")
}

/// The tile at (x, y): 0 empty, 1 rock, 2 grass, 3 water, 4 crystal.
fn tile_at(x: i32, y: i32) -> i32 {
    let pool = (12..=15).contains(&x);
    if y == 0 || y == ROWS - 1 || x == 0 || x == COLS - 1 {
        1
    } else if y == ROWS - 3 && !pool {
        2
    } else if y > ROWS - 3 {
        if pool {
            3
        } else {
            1
        }
    } else if y == 6 && (6..=9).contains(&x) || y == 8 && (16..=19).contains(&x) {
        1
    } else if (x * 7 + y * 3) % 23 == 0 && y < ROWS - 3 {
        4
    } else {
        0
    }
}

fn tiles_csv() -> String {
    let row = |y| (0..COLS).map(|x| tile_at(x, y).to_string()).collect::<Vec<_>>().join(",") + "\n";
    (0..ROWS).map(row).collect()
}

const SETTINGS_XML: &str = r#"<?xml version="1.0" encoding="UTF-8"?>
<!-- Level settings: read in place by data.from_data(Settings, element) -->
<settings version="1">
  <title>Crystal Cavern</title>
  <gravity>980</gravity>
  <spawn x="50" y="220"/>
  <music volume="0.8">cave_theme</music>
  <difficulty>normal</difficulty>
</settings>
"#;

const BAD_FILES: [&str; 4] = ["missing_comma.json", "mismatched.xml", "unclosed_quote.csv", "bad_hp.json"];

/// The broken files' texts, in the order of BAD_FILES.
fn bad_texts() -> [String; 4] {
    [
        "{\n  \"name\": \"Broken\",\n  \"spawn\": [0, 0]\n  \"entities\": []\n}\n".to_string(),
        "<settings version=\"1\">\n  <title>Broken</title>\n  <gravity>980</weight>\n</settings>\n".to_string(),
        "1,1,1\n1,\"0,1\n1,1,1\n".to_string(),
        level_json().replace("\"hp\": 35", "\"hp\": \"lots\""),
    ]
}

/// Record `i` of the streamed file.
fn record(i: u64) -> Value {
    let i = i as i64;
    let pos = vec![Value::Int(i % i64::from(COLS * TILE)), Value::Int(i * 7 % i64::from(ROWS * TILE))];
    Value::Object(vec![
        ("id".to_string(), Value::Int(i)),
        ("kind".to_string(), Value::String(STREAM_KINDS[i as usize % 5].to_string())),
        ("pos".to_string(), Value::Array(pos)),
        ("hp".to_string(), Value::Int(i * 7919 % 100)),
        ("alive".to_string(), Value::Bool(i % 3 != 0)),
    ])
}

// ---- reading and writing in any format

/// How to read a file: CSV cells typed, XML indentation dropped.
fn read_options() -> ReadOptions {
    ReadOptions {
        csv: CsvOptions { infer: true, ..CsvOptions::default() },
        xml: XmlOptions { whitespace: false, ..XmlOptions::default() },
        ..ReadOptions::default()
    }
}

/// The format of a file's name.
fn format_of(name: &str) -> Format {
    match name.rsplit('.').next() {
        Some("xml") => Format::Xml,
        Some("csv") => Format::Csv,
        _ => Format::Json,
    }
}

fn read_bytes(format: Format, bytes: &[u8]) -> std::result::Result<Document, DataError> {
    match format {
        Format::Xml => Document::read_xml(bytes, &read_options()),
        Format::Csv => Document::read_csv(bytes, &read_options()),
        Format::Binary => Document::read_binary(bytes, &read_options()),
        _ => Document::read_json(bytes, &read_options()),
    }
}

fn load(path: &PathBuf, format: Format) -> std::result::Result<Document, DataError> {
    match format {
        Format::Xml => Document::load_xml(path, &read_options()),
        Format::Csv => Document::load_csv(path, &read_options()),
        Format::Binary => Document::load_binary(path, &read_options()),
        _ => Document::load_json(path, &read_options()),
    }
}

fn to_bytes(doc: &Document, format: Format) -> std::result::Result<Vec<u8>, DataError> {
    let (root, pretty) = (doc.root(), WriteOptions::pretty());
    match format {
        Format::Xml => doc.to_xml(root, &pretty).map(String::into_bytes),
        Format::Csv => doc.to_csv(root, &WriteOptions::default()).map(String::into_bytes),
        Format::Binary => doc.to_binary(root, &WriteOptions::default()),
        _ => doc.to_json(root, &pretty).map(String::into_bytes),
    }
}

// ---- nodes as text

/// A text's first `n` characters on one line, with dots where it was cut.
fn clip(text: &str, n: usize) -> String {
    let text = text.replace('\n', " ");
    if text.chars().count() <= n {
        text
    } else {
        text.chars().take(n - 3).collect::<String>() + "..."
    }
}

fn has_children(kind: Kind) -> bool {
    matches!(kind, Kind::Array | Kind::Object | Kind::Element)
}

/// A tree row's text for `node`: its key (an object entry's) and a short form of its value.
fn label(node: Node, key: Option<&str>) -> String {
    let text = node.text().unwrap_or("");
    let value = match node.kind() {
        Kind::Array => format!("[{}]", node.len()),
        Kind::Object => match node.get("name").filter(|n| n.kind() == Kind::String) {
            // an object's name, when it has one, says which it is
            Some(name) => format!("{{{}}} \"{}\"", node.len(), clip(name.text().unwrap_or(""), 24)),
            None => format!("{{{}}}", node.len()),
        },
        Kind::Element => {
            let attrs: String = node.attrs().map(|(a, b)| format!(" {a}=\"{}\"", clip(b, 16))).collect();
            format!("<{}{attrs}>", node.name().unwrap_or(""))
        }
        Kind::String => format!("\"{}\"", clip(text, 40)),
        Kind::Comment => format!("<!-- {} -->", clip(text.trim(), 30)),
        Kind::Null => "null".to_string(),
        Kind::Bool | Kind::Int | Kind::Float | Kind::BigNum => scalar_text(node),
        kind => kind.name().to_string(),
    };
    key.map_or(value.clone(), |k| format!("{k}: {value}"))
}

/// A number's or a flag's text.
fn scalar_text(node: Node) -> String {
    match node.to_value() {
        Value::Bool(b) => b.to_string(),
        Value::Int(i) => i.to_string(),
        Value::Float(f) => format!("{f:?}"),
        Value::BigNum(t) => t,
        _ => String::new(),
    }
}

/// Where `node` is in its document, as a path: entities[3].hp, [1].music.
fn node_path(mut node: Node) -> String {
    let mut steps = Vec::new();
    while let Some(parent) = node.parent() {
        let i = (0..parent.len()).find(|&i| parent.at(i).is_some_and(|c| c.id() == node.id())).unwrap_or(0);
        steps.push(match (parent.kind(), node.kind()) {
            (Kind::Object, _) => format!(".{}", parent.key_at(i).unwrap_or("")),
            (Kind::Element, Kind::Element) => format!(".{}", node.name().unwrap_or("")),
            (Kind::Element, kind) => format!(".#{}", kind.name()),
            _ => format!("[{i}]"),
        });
        node = parent;
    }
    let path: String = steps.into_iter().rev().collect();
    if path.is_empty() {
        "(root)".to_string()
    } else {
        path.strip_prefix('.').unwrap_or(&path).to_string()
    }
}

// ---- the documents, shared with the tree's and the inspector's sources

#[derive(Default)]
struct Files {
    docs: [Option<Document>; 4],
    /// The document browsed, unless a broken file is shown.
    index: usize,
    bad_shown: bool,
    selected: Option<NodeId>,
    /// The inspector's rows for the selected node.
    rows: Vec<Property>,
    edits: u32,
    /// The files whose documents were edited.
    dirty: BTreeSet<&'static str>,
}

type Shared = Arc<Mutex<Files>>;

fn lock(files: &Shared) -> MutexGuard<'_, Files> {
    files.lock().unwrap_or_else(PoisonError::into_inner)
}

const KEY_KIND: u64 = 1;
const KEY_PATH: u64 = 2;
const KEY_POS: u64 = 3;
const KEY_SIZE: u64 = 4;
const KEY_VALUE: u64 = 5;
const KEY_NAME: u64 = 6;
const KEY_ATTR: u64 = 100;

impl Files {
    /// The browsed document (none in the broken-file view or before the world is saved).
    fn doc(&self) -> Option<&Document> {
        if self.bad_shown {
            None
        } else {
            self.docs[self.index].as_ref()
        }
    }

    /// The selected node.
    fn node(&self) -> Option<Node<'_>> {
        self.doc()?.node(self.selected?)
    }

    /// A node's key in the tree: the document's index and the node's id.
    fn key_of(&self, id: NodeId) -> u64 {
        (self.index as u64) << 32 | u64::from(id.get())
    }

    /// The node with `key` in the browsed document; none for a key the view kept from another document or from a removed
    /// node.
    fn node_of(&self, key: u64) -> Option<Node<'_>> {
        if key >> 32 != self.index as u64 {
            return None;
        }
        self.doc()?.node(NodeId::from_raw(key as u32)?)
    }

    /// Works out the inspector's rows for the selected node: its kind, path and position (read only), then its value (a
    /// scalar's) or its attributes (an element's), which edit the document.
    fn build_rows(&mut self) {
        let mut rows = Vec::new();
        let mut add = |key, name: &str, value, read_only| {
            let mut row = Property::new(key, name, value);
            row.read_only = read_only;
            rows.push(row);
        };
        if let Some(n) = self.node() {
            let text = |t: &str| PropValue::Text(t.to_string());
            let number = |v: f64, step| PropValue::number(v as f32, f32::NEG_INFINITY, f32::INFINITY, step);
            let pos = n.pos();
            let read_from = if pos.line > 0 {
                format!("line {}, column {}", pos.line, pos.column)
            } else {
                "edited since".to_string()
            };
            add(KEY_KIND, "kind", text(n.kind().name()), true);
            add(KEY_PATH, "path", text(&node_path(n)), true);
            add(KEY_POS, "read from", text(&read_from), true);
            match n.to_value() {
                Value::Array(_) => add(KEY_SIZE, "items", text(&n.len().to_string()), true),
                Value::Object(_) => add(KEY_SIZE, "entries", text(&n.len().to_string()), true),
                Value::Element { name, attrs, .. } => {
                    add(KEY_NAME, "name", text(&name), true);
                    add(KEY_ATTR - 1, "attributes", PropValue::Group, false);
                    for (key, (a, v)) in (KEY_ATTR..).zip(&attrs) {
                        add(key, a, text(v), false);
                    }
                }
                Value::Bool(b) => add(KEY_VALUE, "value", PropValue::Bool(b), false),
                Value::Int(i) => add(KEY_VALUE, "value", number(i as f64, 1.0), false),
                Value::Float(f) => add(KEY_VALUE, "value", number(f, 0.0), false),
                Value::String(s) => add(KEY_VALUE, "value", text(&s), false),
                Value::Comment(s) | Value::CData(s) => add(KEY_VALUE, "value", text(&s), true),
                _ => add(KEY_VALUE, "value", text(&label(n, None)), true),
            }
        }
        for row in &mut rows {
            row.depth = u8::from(row.key >= KEY_ATTR);
        }
        self.rows = rows;
    }

    /// An inspector's edit of the selected node: whether the document took it.
    fn edit(&mut self, key: u64, value: &PropValue) -> bool {
        let Some(n) = self.node() else { return false };
        let (id, kind) = (n.id(), n.kind());
        let attr = key.checked_sub(KEY_ATTR).and_then(|i| n.attrs().nth(i as usize)).map(|(a, _)| a.to_string());
        let index = self.index;
        let Some(doc) = &mut self.docs[index] else { return false };
        let new = match value {
            PropValue::Bool(b) => Value::Bool(*b),
            PropValue::Number { value, .. } if kind == Kind::Int => Value::Int(value.round() as i64),
            PropValue::Number { value, .. } => Value::Float(f64::from(*value)),
            PropValue::Text(t) => Value::String(t.clone()),
            _ => return false,
        };
        let done = match (attr, &new) {
            (Some(attr), Value::String(t)) => doc.set_attr(id, &attr, t),
            (None, _) if key == KEY_VALUE => doc.set(id, new),
            _ => return false,
        };
        if done.is_ok() {
            self.edits += 1;
            self.dirty.insert(FILES[index]);
        }
        done.is_ok()
    }
}

/// The tree view's rows: the browsed document's nodes (one top row, its root).
struct Tree(Shared);

impl RowSource for Tree {
    fn count(&mut self, parent: Option<u64>) -> usize {
        let files = lock(&self.0);
        match parent {
            None => usize::from(files.doc().is_some()),
            Some(key) => files.node_of(key).filter(|n| has_children(n.kind())).map_or(0, |n| n.len()),
        }
    }

    fn row(&mut self, parent: Option<u64>, index: usize, row: &mut ViewRow) {
        let files = lock(&self.0);
        let above = parent.and_then(|key| files.node_of(key));
        let node = match above {
            Some(p) => p.at(index),
            None => files.doc().and_then(|d| d.node(d.root())),
        };
        let Some(n) = node else { return };
        row.key = files.key_of(n.id());
        let key = above.filter(|p| p.kind() == Kind::Object).and_then(|p| p.key_at(index));
        row.cell(&if parent.is_some() { label(n, key) } else { format!("{}: {}", FILES[files.index], label(n, None)) });
        row.has_children = has_children(n.kind()) && !n.is_empty();
    }

    fn parent(&mut self, key: u64) -> Option<u64> {
        let files = lock(&self.0);
        let parent = files.node_of(key)?.parent()?;
        Some(files.key_of(parent.id()))
    }
}

/// The inspector's properties: the rows worked out for the selected node.
struct Props(Shared);

impl PropertySource for Props {
    fn count(&self) -> usize {
        lock(&self.0).rows.len()
    }

    fn property(&self, index: usize, out: &mut Property) {
        if let Some(row) = lock(&self.0).rows.get(index) {
            out.clone_from(row);
        }
    }

    fn set(&mut self, key: u64, value: &PropValue) -> bool {
        lock(&self.0).edit(key, value)
    }
}

// ---- the streaming job

/// Where the streaming is: first written, then read.
enum Phase {
    Write(JsonWriter<BufWriter<File>>),
    Read(File, JsonReader),
    Done,
}

struct Stream {
    phase: Phase,
    written: u64,
    progress: f64,
    records: u64,
    hp: i64,
    alive: u64,
    bytes: u64,
    size: u64,
    depth: u32,
    /// The last key seen at the top of a record.
    key: String,
}

impl Stream {
    /// One event of a record: counts it, and adds up its hp.
    fn take(&mut self, event: &Event) {
        match event {
            Event::StartObject | Event::StartArray => self.depth += 1,
            Event::EndObject | Event::EndArray => {
                self.depth -= 1;
                self.records += u64::from(self.depth == 0);
            }
            Event::Key(key) => self.key = if self.depth == 1 { key.clone() } else { String::new() },
            Event::Int(hp) if self.depth == 1 && self.key == "hp" => self.hp += hp,
            Event::Bool(true) if self.depth == 1 && self.key == "alive" => self.alive += 1,
            _ => {}
        }
    }
}

// ---- building the browser

struct Parts {
    file_buttons: Vec<WidgetId>,
    action_buttons: Vec<WidgetId>,
    tree: WidgetId,
    scene: ImageId,
    view: WidgetId,
    inspector: WidgetId,
    log: Vec<WidgetId>,
    status: WidgetId,
}

fn build(u: &mut Ui, files: &Shared) -> Result<Parts> {
    let fill = Size::Fill(1.0);
    let main = u.add_column(u.root())?;
    u.set_size(main, fill, fill)?;
    let top = u.add_row(main)?;
    let file_buttons = TITLES.iter().map(|t| u.add_button(top, t)).collect::<std::result::Result<_, _>>()?;
    u.add_label(top, "  ")?;
    let action_buttons = BUTTONS.iter().map(|(_, t)| u.add_button(top, t)).collect::<std::result::Result<_, _>>()?;
    let body = u.add_row(main)?;
    u.set_size(body, fill, fill)?;
    let tree = u.add_tree(body)?;
    u.set_size(tree, Size::Fixed(340.0), fill)?;
    let scene = u.register_image(&Surface::new(1, 1))?;
    let view = u.add_viewport(body, scene)?;
    u.set_size(view, fill, fill)?;
    let inspector = u.add_inspector(body)?;
    u.set_size(inspector, Size::Fixed(330.0), fill)?;
    u.set_inspector_name_width(inspector, 110.0)?;
    let log: Vec<WidgetId> = (0..4).map(|_| u.add_label(main, "")).collect::<std::result::Result<_, _>>()?;
    let status = u.add_label(main, "")?;
    for &w in log.iter().chain([&status]) {
        u.set_margin(w, Edges::xy(8.0, 1.0))?;
    }
    u.set_view_source(tree, Box::new(Tree(files.clone())))?;
    u.set_inspector_source(inspector, Some(Box::new(Props(files.clone()))))?;
    Ok(Parts { file_buttons, action_buttons, tree, scene, view, inspector, log, status })
}

/// A broken file: its name, its error and the line the error is on.
struct Bad {
    name: &'static str,
    error: Option<DataError>,
    line: String,
}

/// Everything but the window: the browser's UI, the actions and the documents.
struct Game {
    folder: PathBuf,
    records: u64,
    ctl: Actions,
    pads: Option<Gamepads>,
    ui: Ui,
    parts: Parts,
    font: Font,
    lines: Lines,
    running: bool,
    acc: f64,
    ticks: u64,
    files: Shared,
    // the level read from the documents, and why it cannot be drawn (a mapping error after an edit)
    level: Option<Level>,
    settings: Option<Settings>,
    /// The tiles, row by row; a cell that is no whole number is -1.
    grid: Vec<Vec<i64>>,
    problem: Option<String>,
    /// The streaming job, while one runs, and its results after.
    stream: Option<Stream>,
    streamed: u32,
    /// The next broken file to show, and the one shown last.
    next_bad: usize,
    bad: Option<Bad>,
    errors_shown: u32,
    scene: Option<Offscreen>,
    scene_size: (u32, u32),
    base_scale: f64,
}

/// A target's scale and offset.
#[derive(Clone, Copy)]
struct Fit {
    k: f64,
    x: f64,
    y: f64,
}

impl Fit {
    fn at(&self, x: f64, y: f64) -> (i32, i32) {
        ((self.x + x * self.k) as i32, (self.y + y * self.k) as i32)
    }
}

/// The level's scale and offset inside a render target (letterboxed, room for text above).
fn fit((w, h): (u32, u32)) -> Fit {
    let (w, h) = (f64::from(w), f64::from(h));
    let k = (w / WORLD_W).min((h - 70.0) / WORLD_H).max(0.1);
    Fit { k, x: (w - WORLD_W * k) / 2.0, y: 40.0 + (h - 70.0 - WORLD_H * k) / 2.0 }
}

impl Game {
    fn new(folder: PathBuf, records: u64, pads: Option<Gamepads>) -> Result<Game> {
        let mut ctl = Actions::new();
        ctl.load(DEFAULTS)?;
        let files = Shared::default();
        let mut ui = Ui::new(W, H);
        let parts = build(&mut ui, &files)?;
        let mut game = Game {
            folder,
            records,
            ctl,
            pads,
            ui,
            parts,
            font: Font::builtin(),
            lines: Lines::default(),
            running: true,
            acc: 0.0,
            ticks: 0,
            files,
            level: None,
            settings: None,
            grid: Vec::new(),
            problem: None,
            stream: None,
            streamed: 0,
            next_bad: 0,
            bad: None,
            errors_shown: 0,
            scene: None,
            scene_size: (0, 0),
            base_scale: 1.0,
        };
        game.reset()?;
        game.fit_target()?;
        Ok(game)
    }

    fn say(&mut self, line: impl Into<String>) {
        self.lines.say(line, 4);
    }

    // ---- the documents

    /// Writes the level's three files and the broken ones into the folder.
    fn write_files(&self) -> Result<()> {
        std::fs::create_dir_all(self.folder.join("bad"))?;
        for (name, text) in FILES.iter().zip([level_json(), tiles_csv(), SETTINGS_XML.to_string()]) {
            std::fs::write(self.folder.join(name), text)?;
        }
        for (name, text) in BAD_FILES.iter().zip(bad_texts()) {
            std::fs::write(self.folder.join("bad").join(name), text)?;
        }
        Ok(())
    }

    /// Starts again: fresh files, read back, no edits.
    fn reset(&mut self) -> Result<()> {
        self.write_files()?;
        let mut files = lock(&self.files);
        for (doc, name) in files.docs.iter_mut().zip(&FILES[..SAVE_FILE]) {
            *doc = Some(load(&self.folder.join(name), format_of(name))?);
        }
        files.edits = 0;
        files.dirty.clear();
        let index = if files.bad_shown { 0 } else { files.index };
        drop(files);
        self.remap();
        self.show(index)?;
        self.say("the level's files written and read back");
        Ok(())
    }

    /// Reads the documents into the level's structs for drawing; a mapping error is shown instead.
    fn remap(&mut self) {
        self.problem = self.read_level().err().map(|e| e.to_string());
    }

    fn read_level(&mut self) -> std::result::Result<(), DataError> {
        let (files, how) = (lock(&self.files), MapOptions::default());
        let doc = |i: usize| files.docs[i].as_ref().ok_or(DataError::new(Default::default(), "a document is missing"));
        let (entities, settings, tiles) = (doc(ENTITIES_FILE)?, doc(SETTINGS_FILE)?, doc(TILES_FILE)?);
        self.level = Some(entities.map(entities.root(), &how)?);
        if let Some(element) = settings.xml_element() {
            self.settings = Some(settings.map(element, &how)?);
        }
        let rows = tiles.node(tiles.root()).into_iter().flat_map(|root| root.items());
        self.grid = rows.map(|row| row.items().map(|c| c.as_i64().unwrap_or(-1)).collect()).collect();
        Ok(())
    }

    /// Browses document `index` of FILES.
    fn show(&mut self, index: usize) -> Result<()> {
        let mut files = lock(&self.files);
        files.bad_shown = false;
        files.index = index % FILES.len();
        files.selected = None;
        // the nodes to open, and the one to select
        let (mut open, mut first) = (Vec::new(), None);
        if let Some(root) = files.doc().and_then(|d| d.node(d.root())) {
            open.push(files.key_of(root.id()));
            let listed = matches!(root.kind(), Kind::Array | Kind::Object);
            let mut start = root.at(0).filter(|_| listed).unwrap_or(root);
            if files.index == SETTINGS_FILE {
                start = root.items().find(|n| n.kind() == Kind::Element).unwrap_or(start);
                open.push(files.key_of(start.id()));
            }
            if let Some(world) = root.get("world").filter(|_| files.index == SAVE_FILE) {
                open.push(files.key_of(world.id()));
            }
            first = Some(start.id());
        }
        drop(files);
        let tree = self.parts.tree;
        self.ui.view_invalidate(tree)?;
        self.ui.set_selection(tree, &[])?;
        for key in open {
            self.ui.set_expanded(tree, key, true)?;
        }
        if let Some(id) = first {
            self.select(id)?;
        }
        self.refresh_props()
    }

    fn select(&mut self, id: NodeId) -> Result<()> {
        let mut files = lock(&self.files);
        files.selected = Some(id);
        let key = files.key_of(id);
        drop(files);
        self.ui.set_selection(self.parts.tree, &[key])?;
        self.ui.scroll_to_row(self.parts.tree, key)?;
        self.refresh_props()
    }

    fn refresh_props(&mut self) -> Result<()> {
        lock(&self.files).build_rows();
        Ok(self.ui.inspector_refresh(self.parts.inspector)?)
    }

    /// After an edit: the tree, the inspector and the level again.
    fn edited(&mut self) -> Result<()> {
        self.ui.view_invalidate(self.parts.tree)?;
        self.refresh_props()?;
        self.remap();
        let files = lock(&self.files);
        let line = format!("{}: {} edited", FILES[files.index], files.node().map_or(String::new(), node_path));
        drop(files);
        let problem = self.problem.as_ref().map_or(String::new(), |p| format!(" ({p})"));
        self.say(line + &problem);
        Ok(())
    }

    /// Saves the edited documents to their files.
    fn write_back(&mut self) -> Result<()> {
        let dirty = std::mem::take(&mut lock(&self.files).dirty);
        if dirty.is_empty() {
            self.say("nothing edited");
        }
        for name in dirty {
            let i = FILES.iter().position(|f| *f == name).unwrap_or(0);
            let bytes = lock(&self.files).docs[i].as_ref().map(|d| to_bytes(d, format_of(name))).transpose()?;
            std::fs::write(self.folder.join(name), bytes.unwrap_or_default())?;
            self.say(format!("wrote {name}"));
        }
        Ok(())
    }

    /// Every document in every format: sizes, and whether it reads back the same.
    fn formats(&mut self) -> Result<()> {
        let out = self.folder.join("out");
        std::fs::create_dir_all(&out)?;
        let mut lines = Vec::new();
        let files = lock(&self.files);
        for (doc, name) in files.docs.iter().zip(FILES) {
            let (Some(doc), Some((stem, _))) = (doc, name.rsplit_once('.')) else { continue };
            for (format, title, extension) in FORMATS {
                let bytes = match to_bytes(doc, format) {
                    Ok(bytes) => bytes,
                    Err(e) => {
                        lines.push(format!("{stem} as {title}: {e}"));
                        continue;
                    }
                };
                std::fs::write(out.join(format!("{stem}.{extension}")), &bytes)?;
                let back = read_bytes(format, &bytes)?;
                let same = back.same(back.root(), doc, doc.root());
                let status = if same { "round trip ok" } else { "reads back different" };
                lines.push(format!("{stem}.{extension}: {} bytes, {status}", bytes.len()));
            }
        }
        drop(files);
        lines.into_iter().for_each(|line| self.say(line));
        Ok(())
    }

    // ---- streaming

    fn start_stream(&mut self) -> Result<()> {
        if self.stream.as_ref().is_some_and(|s| !matches!(s.phase, Phase::Done)) {
            self.say("already streaming");
            return Ok(());
        }
        let file = BufWriter::new(File::create(self.folder.join("big.jsonl"))?);
        let phase = Phase::Write(JsonWriter::lines(file, &WriteOptions::default())?);
        let (written, progress, key) = (0, 0.0, String::new());
        self.stream =
            Some(Stream { phase, written, progress, records: 0, hp: 0, alive: 0, bytes: 0, size: 0, depth: 0, key });
        self.say(format!("streaming {} records through big.jsonl", self.records));
        Ok(())
    }

    /// One slice of the streaming job: a batch of records written, or one chunk read.
    fn stream_tick(&mut self) -> Result<()> {
        let (path, total) = (self.folder.join("big.jsonl"), self.records);
        let Some(s) = &mut self.stream else { return Ok(()) };
        s.phase = match std::mem::replace(&mut s.phase, Phase::Done) {
            Phase::Write(mut writer) => {
                let end = (s.written + STREAM_WRITE).min(total);
                for i in s.written..end {
                    writer.write_value(&record(i))?;
                }
                s.written = end;
                s.progress = 0.5 * end as f64 / total.max(1) as f64;
                if end < total {
                    Phase::Write(writer)
                } else {
                    writer.finish()?.into_inner().map_err(|e| e.into_error())?; // the buffer's last bytes too
                    let file = File::open(&path)?;
                    s.size = file.metadata()?.len();
                    Phase::Read(file, JsonReader::new(&ReadOptions { multiple: true, ..ReadOptions::default() }))
                }
            }
            Phase::Read(mut file, mut reader) => {
                let mut chunk = Vec::with_capacity(STREAM_CHUNK);
                file.by_ref().take(STREAM_CHUNK as u64).read_to_end(&mut chunk)?;
                let ended = chunk.is_empty();
                if ended {
                    reader.finish();
                } else {
                    reader.feed(&chunk)?;
                    s.bytes += chunk.len() as u64;
                }
                // every event the input so far holds; stops when more is needed
                while let Step::Event(event, _) = reader.next()? {
                    s.take(&event);
                }
                s.progress = 0.5 + 0.5 * s.bytes as f64 / s.size.max(1) as f64;
                if ended {
                    s.progress = 1.0;
                    self.streamed += 1;
                    let (records, size, hp, alive) = (s.records, s.size, s.hp, s.alive);
                    self.say(format!("streamed {records} records ({size} bytes): hp total {hp}, alive {alive}"));
                    return Ok(());
                }
                Phase::Read(file, reader)
            }
            Phase::Done => Phase::Done,
        };
        Ok(())
    }

    // ---- broken files

    /// Shows the next broken file's error.
    fn show_bad(&mut self) -> Result<()> {
        let name = BAD_FILES[self.next_bad];
        self.next_bad = (self.next_bad + 1) % BAD_FILES.len();
        let path = self.folder.join("bad").join(name);
        let read = load(&path, format_of(name)).and_then(|d| d.map::<Level>(d.root(), &MapOptions::default()));
        let (text, error) = (std::fs::read_to_string(&path)?, read.err());
        let line = error.as_ref().and_then(|e| text.split('\n').nth(e.line.checked_sub(1)? as usize)).unwrap_or("");
        self.say(format!("bad/{name}: {}", error.as_ref().map_or("None".to_string(), |e| e.to_string())));
        self.bad = Some(Bad { name, error, line: line.to_string() });
        let mut files = lock(&self.files);
        (files.bad_shown, files.selected) = (true, None);
        drop(files);
        self.errors_shown += 1;
        self.ui.view_invalidate(self.parts.tree)?;
        self.refresh_props()
    }

    // ---- the world save

    /// An entity world from the level (bats from a prefab), saved inside a save document and loaded back.
    fn world_save(&mut self) -> Result<()> {
        let Some(level) = self.level.as_ref().filter(|_| self.problem.is_none()) else {
            self.say("the level has an error; fix it first");
            return Ok(());
        };
        let mut world = World::new();
        world.register::<Stats>()?;
        let mut bats = 0;
        for ent in &level.entities {
            let is_bat = ent.kind == "bat";
            let e = if is_bat && bats > 0 { world.instantiate("Bat", None)? } else { world.spawn() };
            world.insert(e, Name::new(&ent.name));
            world.insert(e, Transform2D::at(ent.pos));
            if is_bat && bats == 0 {
                let wing = world.spawn();
                world.insert(wing, Name::new("wings"));
                world.insert(wing, Transform2D::at(Vec2::new(0.0, -4.0)));
                world.set_parent(wing, Some(e), usize::MAX)?;
                world.insert(e, Stats { hp: 20, kind: "bat".to_string() });
                world.define_prefab("Bat", e)?;
            }
            world.insert(e, Stats { hp: ent.hp, kind: ent.kind.clone() });
            bats += u32::from(is_bat);
        }
        let mut save = Document::from_value(&Value::Object(vec![
            ("level".to_string(), Value::String(level.name.clone())),
            ("ticks".to_string(), Value::Int(self.ticks as i64)),
            ("entities".to_string(), Value::Int(level.entities.len() as i64)),
        ]))?;
        let (place, data) = (save.insert(save.root(), "world", Value::Null)?, world.to_data());
        save.graft(place, &data, data.root())?;
        let path = self.folder.join(FILES[SAVE_FILE]);
        std::fs::write(&path, to_bytes(&save, Format::Json)?)?;
        let loaded = load(&path, Format::Json)?;
        let mut back = World::new();
        back.register::<Stats>()?;
        let node = loaded.node(loaded.root()).and_then(|root| root.get("world")).ok_or("the save has no world")?;
        back.load_data(&loaded, node.id(), &MapOptions::strict())?;
        let same = if back.to_text() == world.to_text() { "the same" } else { "DIFFERENT" };
        self.say(format!(
            "world saved in save.json: {} entities, {bats} bats from the prefab; loaded back {same}",
            back.len()
        ));
        lock(&self.files).docs[SAVE_FILE] = Some(loaded);
        self.show(SAVE_FILE)
    }

    // ---- frames

    fn event(&mut self, e: &InputEvent) -> Result<()> {
        if e.kind == BK_EV_QUIT {
            self.say("close requested (the window's close button)");
            self.running = false;
            return Ok(());
        }
        if e.kind == BK_EV_RESIZED {
            let scale = if e.fx > 0.0 { f64::from(e.fx) } else { self.base_scale };
            self.fit_window((e.a as u32, e.b as u32), scale)?;
        }
        let used = self.ui.handle_event(e);
        if !used || matches!(e.kind, BK_EV_KEYUP | BK_EV_MOUSEUP) {
            self.ctl.handle_event(e); // releases always reach the actions
        }
        Ok(())
    }

    /// Whether a panel widget (not the level's viewport) has the focus.
    fn in_panel(&self) -> bool {
        self.ui.focused().is_some_and(|f| f != self.parts.view)
    }

    /// Reads this frame's input, then advances by `dt` seconds of real time in whole 1/60 s ticks.
    fn advance(&mut self, dt: f64) -> Result<()> {
        if let Some(pads) = &mut self.pads {
            pads.update();
            while let Some(e) = pads.poll_event() {
                self.ctl.handle_pad(&e);
            }
        }
        self.ctl.update();
        let pressed = |name: &str| self.ctl.pressed(self.ctl.id(name).expect("an action of DEFAULTS"));
        let (previous, next, quit) = (pressed("prev_file"), pressed("next_file"), pressed("quit"));
        let buttons = BUTTONS.iter().zip(&self.parts.action_buttons);
        let wanted: Vec<bool> = buttons.map(|((name, _), b)| pressed(name) || self.ui.clicked(*b)).collect();
        for i in 0..FILES.len() {
            if self.ui.clicked(self.parts.file_buttons[i]) {
                self.show(i)?;
            }
        }
        // (from a broken file, both go back to the document browsed before)
        if previous {
            let (index, bad) = self.shown();
            self.show(if bad { index } else { index + FILES.len() - 1 })?;
        }
        if next {
            let (index, bad) = self.shown();
            self.show(if bad { index } else { index + 1 })?;
        }
        let actions: [fn(&mut Game) -> Result<()>; 6] =
            [Game::formats, Game::start_stream, Game::show_bad, Game::world_save, Game::write_back, Game::reset];
        for (_, action) in wanted.iter().zip(actions).filter(|(wanted, _)| **wanted) {
            action(self)?;
        }
        if quit && !self.in_panel() {
            let (index, bad) = self.shown();
            if bad {
                self.show(index)?;
            } else {
                self.say("quit pressed");
                self.running = false;
            }
        }
        while let Some(e) = self.ui.poll() {
            self.on_ui(&e)?;
        }
        self.acc = (self.acc + dt).min(0.25);
        while self.acc >= STEP - 1e-9 {
            self.acc -= STEP;
            self.ui.step(STEP as f32)?;
            self.ticks += 1;
            self.stream_tick()?;
        }
        self.update_labels()
    }

    /// The document browsed, and whether a broken file is shown instead.
    fn shown(&self) -> (usize, bool) {
        let files = lock(&self.files);
        (files.index, files.bad_shown)
    }

    fn on_ui(&mut self, e: &UiEvent) -> Result<()> {
        let (w, parts) = (e.widget, &self.parts);
        match e.kind {
            UiEventKind::Changed if w == parts.tree => {
                let first = self.ui.selection(w).and_then(|keys| keys.first().copied());
                let id = first.and_then(|key| NodeId::from_raw(key as u32));
                if id.is_some() && id != lock(&self.files).selected {
                    lock(&self.files).selected = id;
                    self.refresh_props()?;
                }
            }
            UiEventKind::Edited { .. } if w == parts.inspector => self.edited()?,
            UiEventKind::Back if w != parts.view => self.ui.focus(parts.view)?,
            _ => {}
        }
        Ok(())
    }

    fn update_labels(&mut self) -> Result<()> {
        let blank = self.parts.log.len() - self.lines.last.len().min(self.parts.log.len());
        for (i, w) in self.parts.log.iter().enumerate() {
            let line = i.checked_sub(blank).and_then(|i| self.lines.last.get(i));
            self.ui.set_text(*w, &clip(line.map_or("", |l| l), 150))?;
        }
        let ((index, bad), edits) = (self.shown(), lock(&self.files).edits);
        let place = if bad { "broken files" } else { FILES[index] };
        let status = format!(
            "{place}   edits: {edits}   PgUp/PgDn: document   F1: formats   F2: stream   F3: broken file   \
             F4: world save   F5: write   F9: reset   Esc: back / quit"
        );
        Ok(self.ui.set_text(self.parts.status, &status)?)
    }

    /// Fits the UI to a following surface on a window with scale factor `scale`.
    fn fit_window(&mut self, size: (u32, u32), scale: f64) -> Result<()> {
        self.ui.set_viewport(size.0, size.1);
        self.base_scale = scale;
        Ok(self.ui.set_scale(scale as f32)?)
    }

    fn summary(&self) -> String {
        let ((index, bad), edits) = (self.shown(), lock(&self.files).edits);
        let place = if bad { "bad" } else { FILES[index] };
        format!("file: {place}, edits: {edits}, streamed: {}, errors shown: {}", self.streamed, self.errors_shown)
    }

    // ---- drawing

    /// Keeps the registered render target the size of the viewport's rectangle.
    fn fit_target(&mut self) -> Result<()> {
        self.ui.layout();
        let r = self.ui.rect(self.parts.view).unwrap_or(rect(0, 0, 1, 1));
        let size = (r.w.max(1) as u32, r.h.max(1) as u32);
        if size != self.scene_size {
            self.scene_size = size;
            self.scene = None;
            self.ui.update_image(self.parts.scene, &Surface::new(size.0, size.1))?;
        }
        Ok(())
    }

    /// Draws a frame: the level into its render target, then the UI.
    fn draw_on(&mut self, target: &mut Target) -> Result<()> {
        self.fit_target()?;
        let (w, h) = target.size();
        target.rect(rect(0, 0, w as i32, h as i32), BG);
        let mut scene = match self.scene.take() {
            Some(scene) => scene,
            None => target.offscreen(self.scene_size.0, self.scene_size.1)?,
        };
        self.paint(&mut scene.target());
        show_scene(&mut self.ui, self.parts.scene, &mut scene)?;
        self.scene = Some(scene);
        draw_ui(&mut self.ui, target);
        Ok(())
    }

    /// Draws the level (or the broken file's error) on a target of its own.
    fn paint(&mut self, target: &mut Target) {
        let size = target.size();
        let (w, h) = (size.0 as i32, size.1 as i32);
        target.rect(rect(0, 0, w, h), BG);
        if self.shown().1 {
            self.paint_bad(target, w);
        } else {
            self.paint_level(target, fit(size));
            if let Some(problem) = &self.problem {
                target.text(&mut self.font, &clip(problem, 90), (12, h - 26), 16.0, RED);
            }
        }
        self.paint_stream(target, w, h);
    }

    fn paint_level(&mut self, target: &mut Target, fit: Fit) {
        let tile = f64::from(TILE);
        target.rect(rect(fit.x as i32, fit.y as i32, (WORLD_W * fit.k) as i32, (WORLD_H * fit.k) as i32), FLOOR);
        for (row, y) in self.grid.iter().zip(0..) {
            for (t, x) in row.iter().zip(0..) {
                let color = match t {
                    1 => rgb(90, 92, 112),
                    2 => rgb(70, 140, 76),
                    3 => rgb(50, 92, 172),
                    4 => rgb(176, 112, 206),
                    _ => continue,
                };
                let (x0, y0) = fit.at(f64::from(x) * tile, f64::from(y) * tile);
                let (x1, y1) = fit.at(f64::from(x + 1) * tile, f64::from(y + 1) * tile);
                target.rect(rect(x0, y0, x1 - x0, y1 - y0), color);
            }
        }
        if let Some(s) = &self.settings {
            let (x, y) = fit.at(f64::from(s.spawn.x), f64::from(s.spawn.y));
            target.line((x - 6, y), (x + 6, y), 2.0, rgb(255, 255, 255));
            target.line((x, y - 6), (x, y + 6), 2.0, rgb(255, 255, 255));
            let difficulty = match s.difficulty {
                Difficulty::Easy => "easy",
                Difficulty::Normal => "normal",
                Difficulty::Hard => "hard",
            };
            let line = format!(
                "{}   gravity {:.0}   {difficulty}   music {} at {:.0}%",
                s.title,
                s.gravity,
                s.music.track,
                s.music.volume * 100.0
            );
            target.text(&mut self.font, &line, (12, 10), 16.0, TEXT);
        }
        let Some(level) = &self.level else { return };
        for e in &level.entities {
            let color = match e.kind.as_str() {
                "player" => rgb(240, 200, 80),
                "bat" => rgb(210, 80, 104),
                "coin" => rgb(250, 222, 60),
                "chest" => rgb(164, 112, 60),
                "door" => rgb(120, 200, 224),
                _ => rgb(200, 200, 200),
            };
            let (x, y) = fit.at(f64::from(e.pos.x), f64::from(e.pos.y));
            let big = matches!(e.kind.as_str(), "player" | "bat");
            let r = ((if big { 9.0 } else { 6.0 } * fit.k) as i32).max(2);
            if matches!(e.kind.as_str(), "chest" | "door") {
                target.rect(rect(x - r, y - r, 2 * r, 2 * r), color);
            } else {
                target.circle((x, y), r, color);
            }
            if e.hp != 0 {
                let full = f64::from(e.hp) / 100.0 * 2.0 * f64::from(r);
                target.rect(rect(x - r, y - r - 5, (full as i32).max(1), 3), rgb(60, 220, 90));
            }
        }
        // a ring around the entity the selected node belongs to
        let files = lock(&self.files);
        let path = files.node().filter(|_| files.index == ENTITIES_FILE).map_or(String::new(), node_path);
        let number = path.strip_prefix("entities[").and_then(|rest| rest.split(']').next()?.parse::<usize>().ok());
        if let Some(e) = number.and_then(|i| level.entities.get(i)) {
            let at = fit.at(f64::from(e.pos.x), f64::from(e.pos.y));
            target.ring(at, ((14.0 * fit.k) as i32).max(4), 2, rgba(255, 255, 255, 200));
        }
    }

    fn paint_bad(&mut self, target: &mut Target, w: i32) {
        let (Some(bad), font) = (&self.bad, &mut self.font) else { return };
        target.text(font, &format!("bad/{}", bad.name), (16, 16), 16.0, TEXT);
        let Some(error) = &bad.error else {
            target.text(font, "no error (?)", (16, 44), 16.0, TEXT);
            return;
        };
        let path = if error.path.is_empty() { String::new() } else { format!(", at {}", error.path) };
        let place = format!("line {}, column {}{path}", error.line, error.column);
        target.text(font, &place, (16, 44), 16.0, AMBER);
        let mut y = 72;
        let message: Vec<char> = error.message.chars().collect();
        for part in message.chunks(70) {
            target.text(font, &part.iter().collect::<String>(), (16, y), 16.0, RED);
            y += 22;
        }
        y += 14;
        target.rect(rect(8, y - 6, w - 16, 58), FLOOR);
        // A window of the line around the column, so a long line still shows where the error is.
        let column = error.column.saturating_sub(1) as usize;
        let start = column.saturating_sub(30);
        let line: Vec<char> = bad.line.chars().collect();
        let mut shown: Vec<char> = if start > 0 { "...".chars().collect() } else { Vec::new() };
        let mark = shown.len() + column - start;
        shown.extend(line.iter().skip(start).take(60));
        if line.len() > start + 60 {
            shown.extend("...".chars());
        }
        target.text(font, &shown.iter().collect::<String>(), (16, y), 16.0, TEXT);
        let before: String = shown.iter().take(mark).collect();
        let x = 16 + font.measure(&before, 16.0).0;
        target.text(font, "\u{2191}", (x - 4, y + 22), 16.0, AMBER);
    }

    fn paint_stream(&mut self, target: &mut Target, w: i32, h: i32) {
        let Some(s) = &self.stream else { return };
        let y = h - 24;
        target.rect(rect(12, y, w - 24, 14), rgb(40, 44, 60));
        target.rect(rect(12, y, (f64::from(w - 24) * s.progress) as i32, 14), rgb(90, 170, 250));
        let what = match s.phase {
            Phase::Write(_) => format!("writing {} of {} records", s.written, self.records),
            Phase::Read(..) => format!("reading: {} records, {} of {} bytes", s.records, s.bytes, s.size),
            Phase::Done => format!("streamed {} records: hp total {}, alive {}", s.records, s.hp, s.alive),
        };
        target.text(&mut self.font, &what, (12, y - 22), 16.0, DIM);
    }

    /// Reports what went wrong and stops.
    fn stop_on(&mut self, r: Result<()>) {
        if let Err(e) = r {
            self.say(format!("the demo stopped: {e}"));
            self.running = false;
        }
    }
}

impl demo_common::Game for Game {
    fn opened(&mut self, target: &mut Target, scale: f64) -> Result<()> {
        self.fit_window(target.size(), scale)
    }

    fn handle(&mut self, e: &InputEvent) -> bool {
        let done = self.event(e);
        self.stop_on(done);
        self.running
    }

    fn step(&mut self, dt: f64) {
        let done = self.advance(dt);
        self.stop_on(done);
    }

    fn running(&self) -> bool {
        self.running
    }

    fn cursor(&self) -> Option<CursorShape> {
        Some(self.ui.cursor())
    }

    fn said(&mut self) -> Vec<String> {
        std::mem::take(&mut self.lines.said)
    }

    /// What is shown and what was done, for a script's log.
    fn state(&mut self) -> String {
        self.ui.layout();
        let rows = self.ui.view_row_count(self.parts.tree).unwrap_or(0);
        let files = lock(&self.files);
        let shown = files.node().map_or("none".to_string(), |n| format!("{} at {}", n.kind().name(), node_path(n)));
        let dirty: Vec<&str> = files.dirty.iter().copied().collect();
        let dirty = if dirty.is_empty() { "none".to_string() } else { dirty.join(" ") };
        drop(files);
        let stream = self.stream.as_ref().map_or("none".to_string(), |s| {
            let phase = match s.phase {
                Phase::Write(_) => "write",
                Phase::Read(..) => "read",
                Phase::Done => "done",
            };
            format!("{phase} {} written, {} read, {} of {} bytes", s.written, s.records, s.bytes, s.size)
        });
        format!(
            "tick {}: {}, selected: {shown}, rows {rows}, to write: {dirty}, problem: {}, stream: {stream}, running: {}",
            self.ticks,
            self.summary(),
            self.problem.as_deref().unwrap_or("none"),
            if self.running { "yes" } else { "no" }
        )
    }

    fn draw(&mut self, target: &mut Target) {
        let done = self.draw_on(target);
        self.stop_on(done);
    }
}

fn start() -> Result<()> {
    let o = Options::read();
    if let Some(folder) = &o.out {
        let mut golden = Golden::new(folder)?;
        let mut game = Game::new(golden.path("level"), 3000, None)?;
        play(&mut golden, &std::fs::read_to_string(beside("data", "data_demo.txt"))?, &mut game, (W, H))?;
        return golden.close();
    }
    let folder = o.value("--dir").map_or_else(|| std::env::temp_dir().join("brightkiln_data_demo"), PathBuf::from);
    let records = o.value("--records").map_or(Ok(100_000), str::parse)?;
    let mut game = Game::new(folder, records, Some(Gamepads::new()))?;
    let names: Vec<&str> = game.ctl.ids().filter_map(|id| game.ctl.name(id)).collect();
    println!("actions: {}", names.join(", "));
    println!("files: {} in {}", FILES[..SAVE_FILE].join(", "), game.folder.display());
    let mut options = WindowOptions::new(W, H);
    options.surface = BK_SURFACE_FOLLOW;
    let stats = run_game(&o, "brightkiln data", &options, &mut game)?;
    println!("{}", game.summary());
    println!("{}", stats.summary());
    Ok(())
}

fn main() {
    finish(start());
}

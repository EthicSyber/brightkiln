# The image editor

brightkiln 0.34 is an image editor: an app in its own window, built on brightkiln's own UI. Under the app is a
library you can use without any window, from Rust (`brightkiln::imaging::doc`), C (`bk_img_doc_*`,
[C API](c-api.md#imaging)) and Python (`brightkiln.imaging.Document`, [reference](reference.md#imagingdocument)),
with the same results in all three. This guide covers that library as it grows; so far, **layered documents**:
layers, groups, masks, clipping, adjustment layers, and drawing them (all of it, a part, or only what changed),
their **files**: brightkiln's own `.bkimage` format, image files imported as documents, and exports; and their
**history**: every change as a command that can be undone and redone, in named steps, recorded as **session
scripts** that play back onto a document; and **selections**: a grey mask over the canvas, made from shapes,
colours and layers, that the editing tools work inside.
It builds on the [imaging guide](imaging.md): a layer's pixels are a `Raster`, layers blend by
[compositing](imaging.md#operations)'s blend modes, and adjustment layers apply its colour adjustment steps.

The editor_lab demo is a complete program in each language ([Rust](../examples/editor_lab.rs),
[C](../examples/editor_lab.c), [Python](../python/editor_lab.py)): it builds a document of every kind of layer,
draws it whole and in part, hides a layer and counts the tiles that changed, and turns it to 16 bits; then it saves
it as a `.bkimage` file and reads it back, imports an image file, and exports the document flattened and layer by
layer; and it edits a copy in named steps, then undoes and redoes some of them, recording the session as a script
that it saves and plays back; and it makes a selection in named steps (an ellipse, a rectangle added, a lasso
taken out, the magic wand, grown and feathered), masks a layer with it and plays that session back too. The three
write the same files byte for byte. Every example below is run by the test suite.

## The shape of it

| Idea | Rust | C | Python |
|---|---|---|---|
| a layered image | `Document` | `BkImgDoc *` | `Document` |
| a layer | `Layer` (read with `Document::layer`, change with `Document::edit`) | a `uint64_t` id | `Layer` (a view by id) |
| what it holds | `Content::Pixels`, `Group`, `Adjustment` | `BK_IMG_LAYER_*` | `kind` |
| its settings | `Layer`'s fields | `BkImgLayerInfo` | properties (`opacity`, `blend`, ...) |
| a mask | `LayerMask` | `BkImgLayerMask` and a raster | `LayerMask` |
| drawing | `render`, `flatten` | `bk_img_doc_render`, `_flatten` | `render`, `flatten` |
| drawing only what changed | `Renderer` | `BkImgRenderer *` | `Renderer` |
| what changed | `stamp`, `changed_since` | `bk_img_doc_stamp`, `_changed_since` | `stamp`, `changed_since` |
| reading a file | `doc::load`, `doc::open` (`Loaded`) | `bk_img_doc_load`, `_open` (`BkImgLoaded`) | `load_document`, `open_document` |
| a `.bkimage` file | `to_bkimage`, `save` | `bk_img_doc_to_bkimage`, `_save` | `to_bkimage`, `save` |
| its preview | `doc::read_preview` | `bk_img_doc_read_preview` | `read_preview` |
| exporting | `export`, `export_to` | `bk_img_doc_export`, `_export_to` | `export`, `export_to` |
| each layer to a file | `export_layers`, `export_layers_to` | `bk_img_doc_export_layers`, `_export_layers_to` | `export_layers`, `export_layers_to` |
| a history of changes | `History` (owns the document) | `bk_img_doc_history_on` (on the document) | `history_on` |
| a change | `Command`, `History::apply` | the `bk_img_doc_*` calls | the `Document` and `Layer` calls |
| a named step | `begin`, `end`, `cancel` | `bk_img_doc_step_begin`, `_end`, `_cancel` | `with doc.step(name):` |
| undo and redo | `undo`, `redo` | `bk_img_doc_undo`, `_redo` | `undo`, `redo` |
| a session script | `Script` (`History::record`, `take_script`) | `BkImgScript *` (`bk_img_doc_record_start`, `_take`) | `Script` (`start_recording`, `take_script`, `record`) |
| playing one | `Script::play`, `play_document` | `bk_img_script_play` | `Script.play` |
| the selection | `selection`, `select` (`SelectOp`, `Combine`) | `bk_img_doc_selection`, `bk_img_doc_select_*` | `selection`, `select_*` |

## Documents and layers

A document is a canvas of a fixed size, 8 or 16 bits deep, in one working format: sRGB RGBA at that depth.
Layers are added at a place in a stack (the document's own, or a group's), bottom first; each gets an id, unique
in the document and never reused. A layer holds pixels (at an offset on the canvas, which may reach outside it), a
group of layers, or a colour adjustment applied to what is below it. Pixels and masks given in another format are
converted when they are stored.

```rust
use brightkiln::imaging::adjust::Hsl;
use brightkiln::imaging::batch::Step;
use brightkiln::imaging::composite::BlendMode;
use brightkiln::imaging::doc::{Document, Layer};
use brightkiln::imaging::{Depth, PixelFormat, Raster};

let mut doc = Document::new(64, 32, Depth::U8).unwrap();
let mut paper = Raster::new(64, 32, PixelFormat::RGB8).unwrap();
paper.fill([0.9, 0.9, 0.8, 1.0]);
doc.push(Layer::pixels("paper", paper)).unwrap();

let group = doc.push(Layer::group("ink")).unwrap();
let mut dot = Raster::new(8, 8, PixelFormat::RGBA8).unwrap();
dot.fill([0.2, 0.3, 0.9, 1.0]);
let mut layer = Layer::pixels_at("dot", dot, 20, 10);
layer.blend = BlendMode::Multiply;
let dot = doc.insert(Some(group), 0, layer).unwrap();

let mut warm = Layer::adjustment("warm", Step::Hsl(Hsl { hue: 15.0, ..Default::default() }));
warm.opacity = 0.5;
doc.push(warm).unwrap();

assert_eq!(doc.layers().len(), 3);
assert_eq!(doc.location(dot), Some((Some(group), 0)));
let flat = doc.flatten(&Default::default()).unwrap();
assert_eq!((flat.width(), flat.height(), flat.format()), (64, 32, PixelFormat::RGBA8));

// change a layer; a change the document refuses leaves it as it was
doc.edit(dot, |l| l.opacity = 0.5).unwrap();
assert!(doc.edit(dot, |l| l.opacity = 2.0).is_err());
assert_eq!(doc.layer(dot).unwrap().opacity, 0.5);
```

```python
from brightkiln import imaging

doc = imaging.Document.new(64, 32)
paper = imaging.Raster.new(64, 32, imaging.RGB8)
paper.fill((0.9, 0.9, 0.8))
doc.add_pixels(paper, "paper")

group = doc.add_group("ink")
dot = imaging.Raster.new(8, 8)
dot.fill((0.2, 0.3, 0.9, 1.0))
layer = doc.add_pixels(dot, "dot", x=20, y=10, parent=group)
layer.blend = "multiply"

warm = doc.add_adjustment({"hsl": {"hue": 15}}, "warm")
warm.opacity = 0.5

assert len(doc.layers) == 3
assert layer.parent == group and layer.index == 0
flat = doc.flatten()
assert (flat.width, flat.height, flat.format) == (64, 32, imaging.RGBA8)

layer.opacity = 0.5
try:
    layer.opacity = 2.0
except imaging.InvalidError:
    pass
assert layer.opacity == 0.5
```

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgDoc *doc = NULL;
    if (bk_img_doc_new(64, 32, BK_IMG_DEPTH_U8, &doc) != BK_OK) return 1;
    BkImgPixelFormat rgb = {BK_IMG_MODE_RGB, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *paper = NULL, *dot = NULL;
    bk_img_raster_new(64, 32, &rgb, &paper);
    float cream[4] = {0.9f, 0.9f, 0.8f, 1.0f};
    bk_img_raster_fill(paper, cream);
    uint64_t paper_id = 0, group = 0, dot_id = 0, warm = 0;
    BkImgNewLayer at = {0, 0, "paper", 5};
    if (bk_img_doc_add_pixels(doc, &at, paper, 0, 0, &paper_id) != BK_OK) return 1;
    BkImgNewLayer g = {0, 1, "ink", 3};
    bk_img_doc_add_group(doc, &g, 0, &group);

    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    bk_img_raster_new(8, 8, &rgba, &dot);
    float blue[4] = {0.2f, 0.3f, 0.9f, 1.0f};
    bk_img_raster_fill(dot, blue);
    BkImgNewLayer in_group = {group, 0, "dot", 3};
    bk_img_doc_add_pixels(doc, &in_group, dot, 20, 10, &dot_id);
    BkImgLayerInfo info;
    bk_img_doc_layer_info(doc, dot_id, &info);
    info.blend = BK_IMG_LAYER_BLEND_MULTIPLY;
    bk_img_doc_layer_set_info(doc, dot_id, &info);

    const char *hsl = "{\"hsl\": {\"hue\": 15}}";
    BkImgNewLayer top = {0, 2, "warm", 4};
    if (bk_img_doc_add_adjustment(doc, &top, hsl, strlen(hsl), &warm) != BK_OK) return 1;

    size_t n = 0;
    bk_img_doc_layer_count(doc, 0, &n);
    BkImgRaster *flat = NULL;
    if (bk_img_doc_flatten(doc, NULL, &flat) != BK_OK) return 1;
    uint32_t w = 0, h = 0;
    bk_img_raster_info(flat, &w, &h, NULL);

    info.opacity = 2.0f; /* refused: nothing changes */
    int refused = bk_img_doc_layer_set_info(doc, dot_id, &info) == BK_ERR_INVALID;

    bk_img_raster_free(flat);
    bk_img_raster_free(dot);
    bk_img_raster_free(paper);
    bk_img_doc_free(doc);
    return n == 3 && w == 64 && h == 32 && refused ? 0 : 1;
}
```

## How a document draws

Drawing starts from a transparent canvas and goes up each stack, and every step is a call of the imaging
library's `composite` (Porter–Duff over, the layer's blend mode, its opacity and mask), so a document of pixel
layers flattens to exactly the bytes of compositing its layers one after another. The other kinds:

- **Groups** are isolated by default: their layers are drawn onto a transparent backdrop of their own, and the
  result is blended down like one layer, with the group's blend mode, opacity and mask. A group **passing
  through** draws its layers straight onto what is below, as if they were not grouped; its opacity and mask then
  mix that result with what was there before.
- **Adjustment layers** apply a colour adjustment step (levels, curves, hue and saturation, exposure, ... any of
  the steps that change each pixel on its own) to everything below them in their stack; their opacity, mask and
  blend mode mix the adjusted pixels with the ones below.
- **Clipping**: a clipped layer shows only where its base (the nearest layer below it that is not clipped) has
  alpha. The base is drawn alone, the clipped layers on top of it keep its alpha, and the result is blended down
  with the base's blend mode and opacity.
- **Masks** are grey rasters at the document's depth, with an offset of their own: their value is the coverage,
  and outside their rectangle the layer is hidden (or shown, with `reveal_outside`). A mask can be turned off
  without removing it.
- Hidden layers are skipped, and so are the layers clipped to a hidden base.

The Rust documentation of `brightkiln::imaging::doc` gives each rule as the `composite` call it makes. Results are
bit-identical for every thread count, and any rectangle of a render is that rectangle of the whole render.

## Drawing a part, and only what changed

A view does not draw a whole large image for every change. `render` draws any rectangle of the canvas, and a
document records which canvas tiles (256 pixels square) each change touched: `stamp` names the latest change and
`changed_since(stamp)` lists the tiles changed after it. A **renderer** keeps the tiles it drew, each with the
stamp it was drawn at, and draws again only those that changed. Copies of a document (the states of an editor's
history) share their tiles, and the renderer reuses tiles between them where they are the same.

```rust
use brightkiln::imaging::doc::{Document, Layer, Renderer};
use brightkiln::imaging::{Depth, PixelFormat, Raster};
use brightkiln::Rect;

let mut doc = Document::new(600, 300, Depth::U8).unwrap();
let canvas = Raster::new(600, 300, PixelFormat::RGBA8).unwrap();
let paint = doc.push(Layer::pixels("paint", canvas)).unwrap();
let mut view = Renderer::new();
let all = doc.bounds();
view.render(&doc, all, &Default::default()).unwrap();
assert_eq!(view.tiles_drawn(), 6); // 3 x 2 tiles

let before = doc.stamp();
let spot = Rect { x: 300, y: 10, w: 4, h: 4 };
doc.edit_pixels(paint, spot, |r| r.write_rect(spot, PixelFormat::RGBA8, &[255; 64], 16)).unwrap();
assert_eq!(doc.changed_since(before), [Rect { x: 256, y: 0, w: 256, h: 256 }]);

let again = view.render(&doc, all, &Default::default()).unwrap();
assert_eq!(view.tiles_drawn(), 7); // only the changed tile was drawn again
assert_eq!(again.to_bytes(), doc.flatten(&Default::default()).unwrap().to_bytes());
let part = doc.render(spot, &Default::default()).unwrap();
assert_eq!(part.to_bytes(), [255; 64]);
```

```python
from brightkiln import imaging

doc = imaging.Document.new(600, 300)
paint = doc.add_pixels(imaging.Raster.new(600, 300), "paint")
view = imaging.Renderer()
view.render(doc)
assert view.tiles_drawn == 6

before = doc.stamp
paint.write(bytes([255]) * 64, rect=(300, 10, 4, 4))
assert doc.changed_since(before) == [(256, 0, 256, 256)]
assert view.render(doc) == doc.flatten()
assert view.tiles_drawn == 7
assert doc.render((300, 10, 4, 4)).tobytes() == bytes([255]) * 64
```

```c
#include <stdint.h>
#include "brightkiln.h"

int main(void) {
    BkImgDoc *doc = NULL;
    bk_img_doc_new(600, 300, BK_IMG_DEPTH_U8, &doc);
    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *canvas = NULL, *out = NULL;
    bk_img_raster_new(600, 300, &rgba, &canvas);
    uint64_t paint = 0;
    BkImgNewLayer at = {0, 0, "paint", 5};
    bk_img_doc_add_pixels(doc, &at, canvas, 0, 0, &paint);
    bk_img_raster_free(canvas);

    BkImgRenderer *view = NULL;
    bk_img_renderer_new(&view);
    bk_img_renderer_render(view, doc, NULL, NULL, &out);
    bk_img_raster_free(out);

    uint64_t before = 0;
    bk_img_doc_stamp(doc, &before);
    uint8_t white[64];
    for (int i = 0; i < 64; i++) white[i] = 255;
    BkImgRect spot = {300, 10, 4, 4};
    bk_img_doc_layer_write(doc, paint, &spot, &rgba, white, sizeof white, 0);
    BkImgRect changed[4];
    size_t n = 0;
    bk_img_doc_changed_since(doc, before, changed, 4, &n);

    bk_img_renderer_render(view, doc, NULL, NULL, &out);
    bk_img_raster_free(out);
    uint64_t drawn = 0;
    bk_img_renderer_stats(view, &drawn, NULL);

    bk_img_renderer_free(view);
    bk_img_doc_free(doc);
    return n == 1 && changed[0].x == 256 && drawn == 7 ? 0 : 1;
}
```

## History

Every change to a document can be a **command** that is undone and redone. In Rust a `History` owns the document
and makes every change through commands: its methods are named as the document's (`push`, `insert`, `remove`,
`move_layer`, `duplicate`, `edit`, `edit_pixels`, `edit_mask`, `set_meta`, `set_depth`), and `apply` takes a
`Command` (adding, removing, moving and duplicating layers; a layer's settings, offset, pixels, mask and step;
writing pixels or mask values into a rectangle; replacing a layer; the metadata and the depth). In C and Python the
history is part of the document: once `bk_img_doc_history_on` (`history_on`) has turned it on, every `bk_img_doc_*`
call (every `Document` and `Layer` change) is a command.

Commands go into named **steps**. A change made outside a step is a step of its own, named after it (`"add layer"`,
`"edit layer"`, `"paint"`, ...); `begin` and `end` put several into one step (inside an open step, a `begin` only
counts one more `end`), and `cancel` undoes the open step's changes. `undo` undoes the newest step (ending an open
step first) and `redo` redoes the step undone last; a new change drops what was left to redo. A change that changes
nothing (an opacity set to what it is) makes no step.

What a step keeps is what its commands replaced: the layer nodes they touched, cloned, their pixels sharing tiles
with the document's. A step therefore costs what it changed: painting one corner of a large layer keeps that
corner's tiles. Inside a step a layer's pixels are kept once, as they were before the step changed them, so a
**stroke** of many small writes costs each tile it touched once. A step begun with a **merge key**
(`begin_merging`, or a key given to `bk_img_doc_step_begin` and `step`) continues the newest step when that has the
same key, so a slider dragged through many values is one step. Undo and redo mark the canvas tiles they change, as
every change does: a renderer then redraws only those.

The history has two **limits** (`HistoryLimits`, 1 GiB and 100 steps by default): the bytes its steps keep (tiles
the document no longer holds, and the layer records, each tile counted once) and the number of steps. When either
is passed, the oldest steps are dropped first, then the farthest ones to redo. A step that alone keeps more than
the byte limit is dropped too when it ends (`oversize` counts them), so the limit always holds.

```rust
use brightkiln::imaging::doc::{Command, Document, History, HistoryLimits, Layer, Renderer};
use brightkiln::imaging::{Depth, PixelFormat, Raster};

let doc = Document::new(600, 300, Depth::U8).unwrap();
let mut h = History::new(doc.clone(), HistoryLimits::default());
let canvas = Raster::new(600, 300, PixelFormat::RGBA8).unwrap();
let paint = h.push(Layer::pixels("paint", canvas)).unwrap();

// a stroke: many small writes, one step, each tile kept once
h.begin("stroke");
for k in 0..20 {
    let dab = Raster::from_bytes(4, 4, PixelFormat::RGBA8, &[255; 64]).unwrap();
    h.apply(Command::WritePixels { id: paint, x: 300 + 4 * k, y: 10, pixels: dab }).unwrap();
}
h.end().unwrap();
// a slider: three changes merged into one step
for o in [0.75, 0.5, 0.25] {
    h.begin_merging("opacity", "paint opacity");
    h.edit(paint, |l| l.opacity = o).unwrap();
    h.end().unwrap();
}
let names: Vec<String> = h.steps().into_iter().map(|s| s.name).collect();
assert_eq!(names, ["add layer", "stroke", "opacity"]);
assert_eq!(h.steps()[1].bytes, 256 * 256 * 4 + 64); // one tile, and the record

let mut view = Renderer::new();
let all = h.document().bounds();
view.render(h.document(), all, &Default::default()).unwrap();
assert!(h.undo().unwrap()); // the opacity: the whole layer changes
let before = h.document().stamp();
assert!(h.undo().unwrap()); // the stroke: only its tile changes
assert_eq!(h.document().changed_since(before).len(), 1);
view.render(h.document(), all, &Default::default()).unwrap();
assert_eq!(view.tiles_drawn(), 6 + 6);
assert_eq!(h.redo_name(), Some("stroke"));
assert!(h.undo().unwrap());
assert_eq!(*h.document(), doc);
```

```python
from brightkiln import imaging

doc = imaging.Document.new(600, 300)
doc.history_on(max_bytes=1 << 30, max_steps=100)
paint = doc.add_pixels(imaging.Raster.new(600, 300), "paint")
with doc.step("stroke"):
    for k in range(20):
        paint.write(bytes([255]) * 64, rect=(300 + 4 * k, 10, 4, 4))
for o in (0.75, 0.5, 0.25):
    with doc.step("opacity", merge="paint opacity"):
        paint.opacity = o
h = doc.history
assert [s.name for s in h.steps] == ["add layer", "stroke", "opacity"]
assert h.steps[1].bytes == 256 * 256 * 4 + 64

assert doc.undo()  # the opacity
before = doc.stamp
assert doc.undo()  # the stroke: one tile
assert len(doc.changed_since(before)) == 1
assert doc.history.redo_name == "stroke"
assert doc.undo() and doc.layers == []
```

```c
#include <stdint.h>
#include "brightkiln.h"

int main(void) {
    BkImgDoc *doc = NULL;
    bk_img_doc_new(600, 300, BK_IMG_DEPTH_U8, &doc);
    bk_img_doc_history_on(doc, NULL); /* 1 GiB, 100 steps */
    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *canvas = NULL;
    bk_img_raster_new(600, 300, &rgba, &canvas);
    uint64_t paint = 0;
    BkImgNewLayer at = {0, 0, "paint", 5};
    bk_img_doc_add_pixels(doc, &at, canvas, 0, 0, &paint);
    bk_img_raster_free(canvas);

    uint8_t white[64];
    for (int i = 0; i < 64; i++) white[i] = 255;
    bk_img_doc_step_begin(doc, "stroke", 6, NULL, 0);
    for (uint32_t k = 0; k < 20; k++) {
        BkImgRect dab = {300 + 4 * k, 10, 4, 4};
        bk_img_doc_layer_write(doc, paint, &dab, &rgba, white, sizeof white, 0);
    }
    bk_img_doc_step_end(doc);

    BkImgHistoryInfo info;
    bk_img_doc_history_info(doc, &info);
    uint8_t name[32];
    size_t len = 0;
    uint64_t bytes = 0;
    bk_img_doc_history_step(doc, 1, name, sizeof name, &len, &bytes);

    uint64_t before = 0;
    bk_img_doc_stamp(doc, &before);
    int undone = bk_img_doc_undo(doc); /* 1: the stroke undone */
    size_t changed = 0;
    bk_img_doc_changed_since(doc, before, NULL, 0, &changed);
    bk_img_doc_free(doc);
    return info.undo_steps == 2 && len == 6 && bytes == 256 * 256 * 4 + 64 && undone == 1 && changed == 1 ? 0 : 1;
}
```

## Session scripts

A **session script** records a document's commands as they are made, in their steps, with the steps undone and
redone, and plays them back onto a document. `History::record` (`bk_img_doc_record_start`, `start_recording`)
starts a recording and drops the steps kept so far (a script undoes only its own); `take_script`
(`bk_img_doc_record_take`) stops it and gives the `Script`. A step still open is left out, and a cancelled step
leaves nothing in the script.

A script is text, a `brightkiln_session` document (JSON, or the binary form like the other brightkiln documents):
the canvas it was recorded on, the history limits it was recorded with, and its entries, each a step (its name,
its merge key and its commands, each an object with one key, the command's name), `"undo"`, `"redo"` or new
`limits`. Pixels are PNG files of the pixels as they were (every sample kept: 16-bit documents stay exact),
inline as base64 or, saved with `files`, in a `pixels` folder beside the script (`{"file": "pixels/0001.png"}`).
Writes to one raster inside a step are joined: a stroke of a hundred dabs is one `write_pixels` of the rectangle
it painted. Layers a command makes carry the ids they were given (`ids`); a later command names layers by those.

```json
{
  "format": "brightkiln_session",
  "version": 1,
  "canvas": {"width": 64, "height": 64, "depth": 8},
  "entries": [
    {
      "step": {
        "name": "add layer",
        "commands": [{"insert": {"index": 0, "layer": {"name": "hills", "group": {}}, "ids": [1]}}]
      }
    },
    {
      "step": {
        "name": "fade",
        "commands": [
          {
            "settings": {
              "id": 1,
              "name": "hills",
              "visible": true,
              "locked": false,
              "opacity": 0.5,
              "blend": "normal",
              "clip": false,
              "pass_through": false
            }
          }
        ]
      }
    },
    "undo"
  ]
}
```

The commands are `insert`, `remove`, `move`, `duplicate`, `settings`, `offset`, `pixels`, `write_pixels`,
`mask`, `write_mask`, `adjustment` (an adjustment layer's step, as a pipeline writes it), `replace`, `meta` (the
metadata as a `.bkimage` file records it, its byte strings in `blobs`) and `depth` (`{"bits": 16}`); a command
may say how many ids the recorded document gave before it that the script makes no layer with (`skip_ids`, the
layers of a cancelled step), so the layers get the ids they were recorded with.

**Playing** a script (`Script::play` onto a history, `play_document` onto a document, `bk_img_script_play`,
`Script.play`) makes its steps as recorded, in a history of the script's own limits, then gives the document and
those steps to the target: with its history on they join it (what was left to redo there is dropped), so they
can be undone. Played onto the document the session started from, it gives the document the session ended with,
the same pixels and ids, whatever the thread count. Layers the script made are named by the ids the document gives
them, the others by the ids recorded, so a script also plays onto another document holding those layers. A
script plays only onto a canvas of its size and depth, never while a step is open, and a failing script changes
nothing: its error names the entry and the command, with the line and column of a script read from text.

```rust
use brightkiln::imaging::doc::{Document, History, Layer, Script, ScriptSaveOptions};
use brightkiln::imaging::{Depth, PixelFormat, Raster};
use brightkiln::Rect;

let start = Document::new(64, 64, Depth::U8).unwrap();
let mut h = History::new(start.clone(), Default::default());
h.record();
let paper = Raster::new(64, 64, PixelFormat::RGBA8).unwrap();
let id = h.push(Layer::pixels("paper", paper)).unwrap();
h.begin("stroke");
for k in 0..30 {
    let dab = Rect { x: 10 + k, y: 20, w: 2, h: 2 };
    h.edit_pixels(id, dab, |r| r.write_rect(dab, PixelFormat::RGBA8, &[255; 16], 8)).unwrap();
}
h.end().unwrap();
h.edit(id, |l| l.opacity = 0.5).unwrap();
h.undo().unwrap();
let script = h.take_script().unwrap();
assert_eq!(script.len(), 4); // two steps and a third, then the undo

let text = script.to_text().unwrap();
assert_eq!(text.matches("write_pixels").count(), 1); // the stroke is one write
let back = Script::from_text(&text, &Default::default()).unwrap();
let mut doc = start.clone();
back.play_document(&mut doc, &Default::default()).unwrap();
assert_eq!(doc, *h.document());

let dir = std::env::temp_dir().join(format!("bk_editor_guide_script_{}", std::process::id()));
std::fs::create_dir_all(&dir).unwrap();
script.save(dir.join("session.json"), &ScriptSaveOptions { files: true }).unwrap();
assert!(dir.join("pixels/0001.png").exists());
let again = Script::load(dir.join("session.json"), &Default::default()).unwrap();
let mut doc = start.clone();
again.play_document(&mut doc, &Default::default()).unwrap();
assert_eq!(doc, *h.document());
std::fs::remove_dir_all(&dir).unwrap();

let e = Script::from_text(r#"{"format": "brightkiln_session", "version": 1,
    "canvas": {"width": 64, "height": 64, "depth": 8}, "entries": ["undo"]}"#, &Default::default())
    .unwrap()
    .play_document(&mut doc, &Default::default())
    .unwrap_err();
assert_eq!(e.to_string(), "line 2, column 68: entries[0]: undo: there is no step to undo");
```

```python
from brightkiln import imaging

doc = imaging.Document.new(64, 64)
start = doc.copy()
doc.history_on()
with doc.record() as rec:
    paper = doc.add_pixels(imaging.Raster.new(64, 64), "paper")
    with doc.step("stroke"):
        for k in range(30):
            paper.write(bytes([255]) * 16, rect=(10 + k, 20, 2, 2))
    paper.opacity = 0.5
    doc.undo()
script = rec.script
assert len(script) == 4 and script.canvas == (64, 64, 8)
text = script.to_text()
assert text.count("write_pixels") == 1
played = start.copy()
imaging.Script.from_text(text).play(played)
assert played == doc
```

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgDoc *doc = NULL, *played = NULL;
    bk_img_doc_new(64, 64, BK_IMG_DEPTH_U8, &doc);
    bk_img_doc_clone(doc, &played);
    bk_img_doc_history_on(doc, NULL);
    bk_img_doc_record_start(doc);
    uint64_t g = 0;
    BkImgNewLayer at = {0, 0, "hills", 5};
    bk_img_doc_add_group(doc, &at, 0, &g);
    bk_img_doc_undo(doc);
    bk_img_doc_redo(doc);
    BkImgScript *script = NULL;
    bk_img_doc_record_take(doc, &script);

    uint8_t *text = NULL;
    size_t len = 0;
    bk_img_script_to_text(script, &text, &len);
    BkImgScript *back = NULL;
    bk_img_script_from_text((const char *)text, len, NULL, 0, &back);
    bk_buffer_free(text, len);
    int32_t played_ok = bk_img_script_play(back, played, NULL);
    int32_t same = bk_img_doc_equal(played, doc);
    size_t entries = 0;
    bk_img_script_info(back, NULL, NULL, NULL, &entries);
    bk_img_script_free(script);
    bk_img_script_free(back);
    bk_img_doc_free(played);
    bk_img_doc_free(doc);
    return played_ok == BK_OK && same == 1 && entries == 3 ? 0 : 1;
}
```

## Selections

The **selection** is a grey mask over the whole canvas at the document's depth: its value at a pixel says how
much of that pixel the editing tools change (the largest code: all of it). A document holds one selection, or
none (`Document::selection` gives `None`), and then the tools work on the whole canvas. Changing the selection
changes no pixels, so it marks no canvas tiles; `selection_stamp` tells a view when to draw its outline again. It
goes through the history like every change (a step of its own, named after what was done), is recorded in
session scripts, is converted when the document's depth changes, and is kept in `.bkimage` files (OpenRaster and
PSD files leave it out).

A selection is made, then met with the one there is by a **combine**: `replace` (the default), `add` (the larger
value of the two), `subtract` (the old value times one minus the new, rounded to the nearest code) or `intersect`
(the smaller value). With nothing selected, adding is making and subtracting or intersecting gives nothing. The
ways to make one, all from Rust's `SelectOp`:

- **rectangles, ellipses, polygons and the lasso**, in canvas pixels with any fraction, antialiased (a pixel's
  value is the area of the shape inside it) or not (by the pixel's centre). Shapes are filled by brightkiln's own
  rasterizer ([`imaging::path`](#the-coverage-rasterizer)) with the nonzero rule: a lasso drawn in a figure eight
  selects both loops, and a loop drawn over itself counts once.
- the **magic wand** at a pixel: the pixels none of whose four samples differs from that pixel's by more than the
  **tolerance** (0 to 255 in 8-bit units at both depths, 32 by default; pixels of alpha 0 count as all zero),
  joined to it through such pixels (`contiguous`, the default: by their sides, or also their corners with
  `diagonal`) or anywhere on the canvas. Colours are read from the merged image (the document as drawn) or from
  one pixel layer's own pixels (`Sample::Layer`: transparent where it has none).
- a **colour range**: every pixel whose largest sample difference `d` from a colour is at most the tolerance is
  selected fully, and beyond it the value falls linearly to 0 at `tolerance + softness`.
- a pixel layer's **alpha**, or a layer's **mask** (its outside value outside it), at their places on the canvas;
  or any canvas-sized raster given as the mask (`SelectOp::Set`; colour turned to grey by luma).

And the ways to change the selection there is (they take no combine):

- **select all**, **deselect**, **invert** (one minus the selection; with none, everything);
- **grow** and **shrink** by a radius (0 to 500): the largest or smallest value within a disc of that radius
  (`dx² + dy² ≤ r²`), counting only pixels on the canvas, so shrinking does not wear away the canvas's edge;
- **feather** by a radius (0 to 1000): a Gaussian blur of standard deviation `r / 2` on the stored values, the
  canvas's edge pixels extended;
- **border** of a width (1 to 200): grown by `ceil(w / 2)`, minus shrunk by `floor(w / 2)`.

A selection also becomes a layer's **mask** (`selection_to_mask`: canvas-sized at the origin) or a pixel layer's
**alpha** (`selection_to_alpha`: the colour kept, 0 outside the canvas). Both refuse a locked layer, as every
editing tool does (the document's own calls do not check the lock).

```rust
use brightkiln::imaging::doc::{Combine, Document, History, Layer, SelectOp, Wand};
use brightkiln::imaging::{Depth, PixelFormat, Raster};

let mut doc = Document::new(8, 4, Depth::U8).unwrap();
let blue = Raster::from_bytes(8, 4, PixelFormat::RGBA8, &[0, 0, 255, 255].repeat(32)).unwrap();
let id = doc.push(Layer::pixels("blue", blue)).unwrap();
let mut h = History::new(doc, Default::default());
// half of pixel 0, all of pixels 1 and 2, half of pixel 3, on row 0
h.select(SelectOp::Rect { x: 0.5, y: 0.0, w: 3.0, h: 1.0, antialias: true }, Combine::Replace).unwrap();
assert_eq!(h.document().selection().unwrap().to_bytes()[..5], [128, 255, 255, 128, 0]);
h.select(SelectOp::Rect { x: 2.0, y: 0.0, w: 6.0, h: 1.0, antialias: true }, Combine::Subtract).unwrap();
assert_eq!(h.document().selection().unwrap().to_bytes()[..5], [128, 255, 0, 0, 0]);
// the wand on the blue canvas selects all of it
h.select(SelectOp::Wand(Wand::at(5, 2)), Combine::Add).unwrap();
assert!(h.document().selection().unwrap().to_bytes().iter().all(|&v| v == 255));
h.select(SelectOp::Shrink(1), Combine::Replace).unwrap(); // the canvas's edge stays
h.selection_to_mask(id).unwrap();
let names: Vec<String> = h.steps().iter().map(|s| s.name.clone()).collect();
assert_eq!(names, ["select rectangle", "select rectangle", "magic wand", "selection to mask"]);
```

From Python the same calls are `Document` methods, with combines by name:

```python
from brightkiln import imaging

doc = imaging.Document.new(8, 4)
doc.add_pixels(imaging.Raster.from_bytes(8, 4, imaging.RGBA8, bytes([0, 0, 255, 255]) * 32), "blue")
doc.history_on()
doc.select_rect(0.5, 0, 3, 1)
assert list(doc.selection.tobytes()[:5]) == [128, 255, 255, 128, 0]
doc.select_rect(2, 0, 6, 1, combine="subtract")
doc.feather_selection(2)
doc.select_wand(5, 2, tolerance=10, combine="add")  # the canvas is one colour
assert set(doc.selection.tobytes()) == {255}
doc.undo()
doc.deselect()
assert doc.selection is None
assert [s.name for s in doc.history.steps] == ["select rectangle", "select rectangle", "feather selection",
                                               "deselect"]
```

In C every change is a call of its own (`bk_img_doc_select_rect`, `_ellipse`, `_polygon`, `_lasso`, `_wand`,
`_color_range`, `_from_layer`, `_all`, `_none`, `_invert`, `_grow`, `_shrink`, `_feather`, `_border`), combines are
`BK_IMG_SELECT_REPLACE`, `_ADD`, `_SUBTRACT` and `_INTERSECT`, and the wand's and colour range's settings are JSON
text as a session script writes them:

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgDoc *doc = NULL;
    bk_img_doc_new(8, 4, BK_IMG_DEPTH_U8, &doc);
    bk_img_doc_history_on(doc, NULL);
    bk_img_doc_select_ellipse(doc, 0, 0, 8, 4, BK_IMG_SELECT_REPLACE, 1);
    const float tri[] = {0, 0, 8, 0, 0, 4};
    bk_img_doc_select_polygon(doc, tri, 3, BK_IMG_SELECT_INTERSECT, 0);
    const char *wand = "{\"tolerance\": 0, \"contiguous\": false}";
    bk_img_doc_select_wand(doc, 0, 0, wand, strlen(wand), BK_IMG_SELECT_ADD);
    BkImgRaster *mask = NULL;
    bk_img_doc_selection(doc, &mask);
    uint8_t v[32];
    BkImgPixelFormat grey = {BK_IMG_MODE_GREY, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    bk_img_raster_read(mask, NULL, &grey, v, sizeof v, 8);
    bk_img_raster_free(mask);
    bk_img_doc_select_none(doc);
    BkImgRaster *none = NULL;
    bk_img_doc_selection(doc, &none);
    bk_img_doc_free(doc);
    /* the canvas is one colour (transparent): the wand added everything */
    return v[0] == 255 && v[31] == 255 && none == NULL ? 0 : 1;
}
```

### The coverage rasterizer

Shapes are filled by `imaging::path` (Rust only for now): a `Path` of lines, quadratic and cubic curves,
rectangles, ellipses and polygons, and `coverage`, which gives each pixel of a rectangle the area of the path
inside it, each part counted by its winding number and the total's magnitude capped at 1 (exact for a shape whose
outline does not cross itself), or without antialiasing 1 where the winding number at the pixel's centre is not 0.
Curves become lines at most 1/64 pixel from them, and ellipses go through points exactly on them (no
trigonometry); only additions, multiplications, divisions and square roots are used, so the results are the same
on every machine. A path takes at most 2²⁰ points, coordinates up to 2²⁴, and edges crossing at most 2³¹ pixel
rows in all; beyond that it fails cleanly.

## Files

A document is saved in brightkiln's own format, **`.bkimage`**, which keeps every part of it: layers, groups,
masks, clipping, adjustment steps, ids and the metadata. Loading it gives back a document equal to the one saved
(and saving that again gives the same bytes, whatever the thread count). It is also saved and read as
**OpenRaster** (below), the layered format other editors share, and **PSD** files (Photoshop's) are read with
their layers. Any image file the codecs read can be
**imported** as a document: `load` tells them apart by their content, so one call opens any of them. A document is
**exported** through any codec, flattened, or each layer to its own file.

```rust
use brightkiln::imaging::doc::{self, DocFormat, Document, ExportOptions, Layer, LayerExportOptions};
use brightkiln::imaging::{self, Depth, EncodeOptions, Format, PixelFormat, Raster};

let mut d = Document::new(64, 32, Depth::U8).unwrap();
let mut sky = Raster::new(64, 32, PixelFormat::RGBA8).unwrap();
sky.fill([0.3, 0.5, 0.9, 1.0]);
d.push(Layer::pixels("Sky", sky)).unwrap();
let mut sun = Raster::new(10, 10, PixelFormat::RGBA8).unwrap();
sun.fill([1.0, 0.8, 0.2, 1.0]);
d.push(Layer::pixels_at("Sun", sun, 40, 4)).unwrap();

let file = d.to_bkimage(&Default::default()).unwrap();
let back = doc::load(&file, &Default::default()).unwrap();
assert!(back.document == d && back.format == DocFormat::BkImage);
let thumb = doc::read_preview(&file, &Default::default()).unwrap().unwrap();
assert_eq!((thumb.width(), thumb.height()), (64, 32)); // small documents keep their size

let jpeg = d.export(&ExportOptions { encode: EncodeOptions::for_format(Format::Jpeg).unwrap(), ..Default::default() });
let imported = doc::load(&jpeg.unwrap(), &Default::default()).unwrap();
assert_eq!(imported.format, DocFormat::Image(Format::Jpeg));
assert_eq!(imported.document.layers()[0].name, "Background");

let o = LayerExportOptions { names: "{name}".into(), trim: true, ..Default::default() };
let files = d.export_layers(&o).unwrap();
assert_eq!((files[1].name.as_str(), imaging::probe(&files[1].data).unwrap().width), ("Sun.png", 10));
```

```python
from brightkiln import imaging

doc = imaging.Document.new(64, 32)
doc.add_pixels(imaging.Raster.new(64, 32), "Sky")
doc.add_pixels(imaging.Raster.new(10, 10), "Sun", x=40, y=4)
file = doc.to_bkimage(preview=32)
back = imaging.load_document(file)
assert back.document == doc and back.format == "bkimage"
assert imaging.read_preview(file).size == (32, 16)
png = doc.export("png")
assert imaging.load_document(png).format == imaging.Format.PNG
assert [f.name for f in doc.export_layers(names="{name}", trim=True)] == ["Sky.png", "Sun.png"]
```

```c
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgDoc *doc = NULL;
    bk_img_doc_new(64, 32, BK_IMG_DEPTH_U8, &doc);
    uint8_t *file = NULL;
    size_t len = 0;
    const char *opts = "{\"preview\": \"none\"}";
    bk_img_doc_to_bkimage(doc, opts, strlen(opts), NULL, &file, &len);
    BkImgLoaded back;
    int ok = bk_img_doc_load(file, len, NULL, 0, NULL, &back) == BK_OK;
    ok = ok && back.kind == BK_IMG_DOC_BKIMAGE && bk_img_doc_equal(doc, back.doc) == 1;
    bk_img_doc_free(back.doc);
    bk_buffer_free(file, len);
    const char *jpeg = "{\"format\": {\"jpeg\": {\"quality\": 90}}}";
    ok = ok && bk_img_doc_export(doc, jpeg, strlen(jpeg), NULL, &file, &len) == BK_OK;
    bk_buffer_free(file, len);
    bk_img_doc_free(doc);
    return ok ? 0 : 1;
}
```

**Importing.** A still image becomes one layer, `Background`, turned upright by its EXIF orientation (unless
`apply_orientation` is off) with its metadata kept. An animation (GIF, APNG, WebP) gives one layer per frame, each
the whole canvas as composed at that frame and named with its delay (`Frame 1 (100 ms)`); a TIFF file of several
pages gives one layer per page (`Page 1`) at the corner of page 0's canvas. Frames and pages go from the bottom
up and only the first is visible, so the document looks like the first frame; `frames_as_layers: false` reads only
the first frame (or the page `page` names). Documents are 8 bits deep, or 16 when any frame or page is deeper; float
images come in clamped to 16 bits with a warning.

**Exporting.** `export` flattens the document and encodes it with the codec's options; metadata goes wherever the
format can hold it. With a `background` colour (8-bit RGB) the image is flattened onto it first. Without one,
formats with alpha keep it, JPEG fills it as its own `alpha` option says (white by default) and PFM, which has no
alpha, is flattened onto white. `export_layers` draws each layer alone (visible, normal, not clipped, with its
opacity and mask; adjustment layers draw nothing alone and are left out) in the order of `Document::ids`:

| Option | Default | Meaning |
|---|---|---|
| `names` | `{index:3}-{name}` | the file names: `{index}` (from 1), `{index:N}` (zero-padded), `{name}`, `{id}`; the extension is added |
| `trim` | false | each file the layer's own rectangle (parts outside the canvas included) instead of the canvas |
| `groups` | false | each group of the document's own stack as one file (drawn alone, isolated) instead of its layers |
| `hidden` | true | hidden layers too (false: no hidden layers, nothing in hidden groups) |

Names are made safe for any file system (`/ \ : * ? " < > |` and control characters become `_`, at most 120
characters, Windows device names get a `_` in front), and no two names of one export differ only in case: a
later one gets `-2`, `-3`, ... `export_layers_to` writes the files into a folder.

**Options as text.** C and Python give the options as JSON (Python as keyword arguments): `SaveOptions` with
`preview` (`"none"`, `"full"` or a thumbnail's longest side, default 256) and `level` (DEFLATE, 0 to 9, default
6); `LoadOptions` with the decoding options' keys (`limits`, `strict`, `allow_partial`, ...), `max_layers`,
`max_document_bytes`, `frames_as_layers` and `zip` (`max_entries`, `max_entry_size`, `max_total`); `OraOptions`
with `level` (DEFLATE, 0 to 9, default 6); `ExportOptions` with `format` (an encoding text, `{"jpeg":
{"quality": 90}}` or `"qoi"`) and `background`; `LayerExportOptions` with those and the table's keys.

### OpenRaster

**OpenRaster** (`.ora`, spec 0.0.6) is the layered format other editors share (Krita, MyPaint, GIMP, ...): a zip
archive holding `mimetype` (stored first, `image/openraster`), `stack.xml` (the layer tree), each layer as a PNG
in `data/` at the document's depth (16-bit documents stay 16-bit), `mergedimage.png` (the flattened document,
holding the document's metadata: ICC profile, EXIF, text, density, ...) and a thumbnail of at most 256 pixels
(`Thumbnails/thumbnail.png`). `to_ora` makes one and `save_ora` writes one to disk, each with warnings; `load` and
`open` read one (`DocFormat::OpenRaster`, `BK_IMG_DOC_OPENRASTER`, `"openraster"`).

OpenRaster holds a layer's name, offset, opacity, visibility and edit lock, groups (isolated as
`isolation="isolate"`; passing through at opacity 1 without a mask as `isolation="auto"`), the density (`xres`
and `yres`, in pixels per inch) and the blend modes with an `svg:` operation (all but exclusion, subtract and
divide). What it cannot hold is **baked into pixels** with a warning, so the file draws as the document does:

| In the document | In the file |
|---|---|
| a mask | multiplied into its layer's alpha (rounded, so drawn pixels may differ by one level); a group with a mask is drawn into one layer first |
| a clipped run | the base and the layers clipped to it drawn into one layer, with the base's blend mode and opacity |
| an adjustment layer, a pass-through group with a mask or an opacity below 1, a blend mode OpenRaster lacks | the layer and everything below it in its isolated stack drawn into one layer at the bottom of that stack |
| Add | `svg:plus` where that is exact (the layer at opacity 1, fully opaque, over pixels fully opaque); else baked as the row above |
| a hidden layer caught in one of these | kept, hidden, just above the layer baked |
| a hidden adjustment layer, a disabled mask, clipping that changes nothing | left out |

There are no private attributes: `.bkimage` is the format that keeps everything. Reading, an `auto` stack's
opacity is multiplied into its layers (the group then passes through at opacity 1, which is how OpenRaster draws
it); `svg:plus` reads as Add with a warning (partly transparent pixels may differ); the Porter-Duff operations
(`svg:dst-in`, `svg:dst-out`, `svg:src-atop`, `svg:dst-atop`) and unknown ones read as normal with a warning.
Unknown elements (`text` included) are skipped with a warning; unknown attributes and zip entries are skipped
quietly. A layer file of any format the codecs read is decoded; SVG and unknown files are skipped with a warning;
a missing one is an error, or an empty layer with a warning under `allow_partial`. The document is 16 bits deep
when any layer file or `mergedimage.png` is deeper than 8 bits; the metadata comes from `mergedimage.png`, its
density unless `stack.xml`'s `xres` and `yres` say otherwise. `max_layers`, `max_document_bytes`, the codecs'
`limits` (`max_metadata` for `stack.xml`) and `zip` (the archive's `ZipLimits`) bound what a file may make.

```rust
use brightkiln::imaging::doc::{self, DocFormat, Document, Layer, LayerMask, OraOptions};
use brightkiln::imaging::{Depth, PixelFormat, Raster};

let mut d = Document::new(16, 16, Depth::U16).unwrap();
let mut px = Raster::new(8, 8, PixelFormat::RGBA16).unwrap();
px.fill([0.9, 0.4, 0.1, 1.0]);
let mut l = Layer::pixels_at("Patch", px, 4, 4);
l.mask = Some(LayerMask::new(Raster::new(8, 8, d.mask_format()).unwrap(), 4, 4));
d.push(l).unwrap();
let ora = d.to_ora(&OraOptions::default()).unwrap();
assert!(ora.warnings[0].message.contains("its mask was multiplied into its pixels"));
let back = doc::load(&ora.data, &Default::default()).unwrap();
assert_eq!((back.format, back.document.depth()), (DocFormat::OpenRaster, Depth::U16));
assert!(back.document.layers()[0].mask.is_none());
```

```python
from brightkiln import imaging

doc = imaging.Document.new(16, 16)
doc.add_pixels(imaging.Raster.new(8, 8), "Patch", x=4, y=4)
doc.add_adjustment({"invert": {}}, "Invert")
ora = doc.to_ora(level=9)
assert "an adjustment layer" in ora.warnings[0].message
back = imaging.load_document(ora.data)
assert back.format == "openraster" and [l.name for l in back.document.layers] == ["Invert"]
```

```c
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgDoc *doc = NULL;
    bk_img_doc_new(16, 16, BK_IMG_DEPTH_U8, &doc);
    uint8_t *file = NULL;
    size_t len = 0;
    const char *opts = "{\"level\": 9}";
    int ok = bk_img_doc_to_ora(doc, opts, strlen(opts), NULL, &file, &len) == BK_OK;
    ok = ok && bk_img_warning_count() == 0;
    BkImgLoaded back;
    ok = ok && bk_img_doc_load(file, len, NULL, 0, NULL, &back) == BK_OK && back.kind == BK_IMG_DOC_OPENRASTER;
    if (ok) bk_img_doc_free(back.doc);
    bk_buffer_free(file, len);
    bk_img_doc_free(doc);
    return ok ? 0 : 1;
}
```

### PSD

**PSD** files (and **PSB**, Photoshop's large form) are read with their layers: `load` and `open` tell them by
their content (`DocFormat::Psd`, `BK_IMG_DOC_PSD`, `"psd"`). RGB and greyscale files at 8 and 16 bits give a
document at their depth; the layers of other files (CMYK, indexed, bitmap, duotone, 1-bit) are not read, and their
flattened image comes in as one layer with a warning (Lab, multichannel and 32-bit files are refused). A file
without layers is one layer, "Background" (a file brightkiln wrote from an empty document reads back empty).
`to_psd` makes a PSD file and `save_psd` writes one to disk, each with warnings (below).

What a PSD file holds comes in as the document's own parts where the meaning is the same:

| In the file | In the document |
|---|---|
| pixel layers (raw, run-length, ZIP and ZIP with prediction; `Lr16` in 16-bit files) | pixel layers at their offsets (outside the canvas too), greyscale as RGB |
| the Unicode name (`luni`), else the Pascal name | the name (Pascal names as MacRoman) |
| opacity, visibility, clipping, the lock-all and pixel-and-position locks | opacity (code / 255), visibility, clip, locked |
| groups (`lsct`), pass-through and blend modes of groups | groups: isolated, or passing through |
| the 19 blend modes brightkiln draws (normal, multiply, ..., linear dodge as Add, subtract, divide, hue, ...) | the same blend mode |
| a user mask; the real user mask (`-3`, the user and vector masks drawn together by Photoshop) when there is one | a mask, its colour outside it as `reveal_outside`, disabled as `enabled = false`; "invert when blending" and a density applied to its values |
| invert, levels, curves, posterize, threshold and channel mixer adjustment layers | adjustment layers with the matching step |

The rest is read with a warning: blend modes brightkiln does not draw (dissolve, linear burn, vivid light, linear
light, pin light, hard mix, darker and lighter colour) as normal; fill opacity folded into the opacity; text
layers, smart objects and fill layers as their stored pixels; layer effects, vector masks without a real user
mask, vector strokes, blend-if ranges, knockout, a mask's feather and the other adjustment layers (hue/saturation,
colour balance, exposure, ...) left out. Curves of more than two points, posterize above 2 levels and threshold
on colour images are kept with a warning: Photoshop draws them by its own formulas (a natural spline through the
points, equal bands, its own luma weights), so the document can differ a little from what Photoshop shows.
Saved selections (alpha and spot channels) are not kept. The metadata comes from the image resources: the ICC
profile, the resolution (pixels per inch), EXIF (kept as stored; its orientation is not applied, as Photoshop
stores pixels as they are shown) and XMP; IPTC data is left out with a warning.

Blocks that change nothing drawn and have no place in a document (layer ids, sheet colours, the layer's
selection and timeline settings, guides, slices, print settings, ...) are skipped without a warning. `strict`
makes damage an error (lengths, padding, run-length rows, data after the end), while what is not kept stays a
warning; `allow_partial` gives a file cut short or a damaged channel with the samples it holds (the rest 0),
with a warning. `max_layers` counts every record (the ends of groups too) and `max_document_bytes` the pixels and
masks before they are decoded.

The flattened image (what `imaging::decode` gives for `Format::Psd`) is read for greyscale, RGB, CMYK, indexed and
bitmap files at 1, 8 and 16 bits. Photoshop stores the flattened colour of a transparent RGB or greyscale image
composited onto white; that is undone. A file saved without it (Photoshop's "maximize compatibility" off) is drawn
from its layers by brightkiln's rules, with a warning.

Writing (`to_psd`, `save_psd`; `bk_img_doc_to_psd`, `bk_img_doc_save_psd`; `Document.to_psd`, `save_psd`)
makes a PSD file (version 1) at the document's depth: the layers with what the table above maps, written the same
way back (Unicode and MacRoman names, the lock-all flag, masks with their colour outside them, disabled masks and
hidden layers kept), and the flattened document as the file's composite, stored over white as Photoshop stores
it, with the ICC profile, the resolution, EXIF and XMP as image resources. What PSD cannot hold is **baked** or
left out, with a warning:

| In the document | In the file |
|---|---|
| an adjustment PSD lacks (hue/saturation, exposure, ...), or one whose values are off PSD's grid (levels in 0-255 codes and hundredths of gamma, curves in codes, the mixer in whole percents, threshold in codes) or that uses linear light, dithering or the alpha channel | the layer and everything below it in its isolated stack drawn into one layer, as OpenRaster bakes; a clipped run holding one is drawn into one layer first |
| a hidden adjustment of that kind | left out |
| an opacity off the 1/255 grid | rounded |
| curves of more than two points, posterize above 2 levels, threshold on colour | kept, with a note that Photoshop draws them by its own formulas |
| gamma, chromaticities, the sRGB intent, text other than XMP, the time, significant bits, the background colour, PNG chunks and JPEG segments | left out |
| a side over 30 000 pixels | refused (`ErrorKind::Limit`; PSB is read, not written) |

`PsdOptions` has `compression` (`rle`, the default: run-length rows, as Photoshop writes 8-bit files; `raw`; or
`zip`: ZIP with each row's differences, as Photoshop writes 16-bit files, the composite staying run-length) and
`grey` (`rgb`, the default; `auto`: a greyscale file when every pixel is grey and every adjustment acts on grey
alike; `grey`: colour pixels made grey by Rec. 709 luma, with a warning). As text:
`{"compression": "zip", "grey": "auto"}`. 16-bit layers go in an `Lr16` block, as Photoshop writes them. The
bytes do not depend on the thread count.

```rust
use brightkiln::imaging::adjust::Hsl;
use brightkiln::imaging::batch::Step;
use brightkiln::imaging::doc::{self, DocFormat, Document, Layer, PsdOptions};
use brightkiln::imaging::{self, Depth, Format, PixelFormat, Raster};

let mut d = Document::new(16, 16, Depth::U16).unwrap();
let mut px = Raster::new(8, 8, PixelFormat::RGBA16).unwrap();
px.fill([0.9, 0.4, 0.1, 1.0]);
d.push(Layer::pixels_at("Patch", px, 4, 4)).unwrap();
d.push(Layer::adjustment("Invert", Step::Invert(Default::default()))).unwrap();
let psd = d.to_psd(&PsdOptions::default()).unwrap();
assert!(psd.warnings.is_empty());
let back = doc::load(&psd.data, &Default::default()).unwrap();
assert_eq!((back.format, back.document.depth()), (DocFormat::Psd, Depth::U16));
assert_eq!(back.document, d);
// the flattened image, as an image
let flat = imaging::decode(&psd.data, &Default::default()).unwrap();
assert_eq!((flat.format, flat.raster.width()), (Format::Psd, 16));
// an adjustment PSD lacks is baked
d.push(Layer::adjustment("Hue", Step::Hsl(Hsl { hue: 30.0, ..Default::default() }))).unwrap();
let baked = d.to_psd(&PsdOptions::default()).unwrap();
assert!(baked.warnings[0].message.contains("an adjustment PSD cannot hold exactly"));
```

```python
from brightkiln import imaging

doc = imaging.Document.new(16, 16)
doc.add_pixels(imaging.Raster.new(8, 8), "Patch", x=4, y=4)
doc.add_adjustment({"invert": {}}, "Invert")
psd = doc.to_psd(compression="zip")
assert psd.warnings == [] and psd.data.startswith(b"8BPS")
back = imaging.load_document(psd.data)
assert back.format == "psd" and [l.name for l in back.document.layers] == ["Patch", "Invert"]
assert imaging.decode(psd.data).format is imaging.Format.PSD
```

```c
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgDoc *doc = NULL;
    bk_img_doc_new(16, 16, BK_IMG_DEPTH_U8, &doc);
    uint8_t *file = NULL;
    size_t len = 0;
    const char *opts = "{\"compression\": \"zip\"}";
    int ok = bk_img_doc_to_psd(doc, opts, strlen(opts), NULL, &file, &len) == BK_OK;
    ok = ok && bk_img_warning_count() == 0;
    BkImgLoaded back;
    ok = ok && bk_img_doc_load(file, len, NULL, 0, NULL, &back) == BK_OK && back.kind == BK_IMG_DOC_PSD;
    if (ok) bk_img_doc_free(back.doc);
    bk_buffer_free(file, len);
    bk_img_doc_free(doc);
    return ok ? 0 : 1;
}
```

### The native file

A `.bkimage` file is an 8-byte signature, `89 42 4B 49 0D 0A 1A 0A`, then chunks, little-endian throughout:

| Bytes | Field |
|---|---|
| 4 | type (`HEAD`, `MANI`, ...) |
| 1 | flags: bit 0 set means a reader that does not know the type must refuse the file |
| 3 | zero |
| 4 | body length |
| n | body |
| 4 | CRC-32 of everything from the type to the end of the body |

| Chunk | Body |
|---|---|
| `HEAD` | first: format version (`u16`, 1), 2 zero bytes, width and height (`u32`), depth (8 or 16), 3 zero bytes |
| `MANI` | the manifest: JSON, laid out one value per line, with `format` (`"brightkiln_image"`), `version`, the size and depth, `next_id`, `meta` (every metadata field, its byte strings as blob numbers), `rasters` (each raster's `[width, height]`) and `layers` (the tree: each layer's `id`, `name`, `visible`, `locked`, `opacity`, `blend`, `clip`, optional `mask` and one of `pixels`, `group` or `adjustment`, the step in the pipeline text form) |
| `PREV` | optional: the flattened document as an 8-bit RGBA PNG, kept right after the manifest so browsers read nothing more |
| `BLOB` | a metadata byte string (ICC profile, EXIF, kept PNG chunks and JPEG segments): its number (`u32`), then the bytes |
| `TILE` | one 256-pixel tile of one raster: the raster's number and the tile's (`u32`, row by row), the scheme (1), 3 zero bytes, then the tile's rows, each after a PNG filter byte, compressed with raw DEFLATE; samples are little-endian; tiles all zero are left out |
| `SELN` | optional, only when the document has a selection (even an empty one): for each of its tiles that is not all zero, the tile's number and its length (`u32`), then the tile as a `TILE` holds it from the scheme byte on; a reader that does not know it skips it with a warning |
| `END ` | last, empty |

Rasters are numbered as the manifest meets them, depth first: a pixel layer's pixels (RGBA at the document's
depth), then its mask (grey). A reader refuses a newer version, a required chunk it does not know, or a manifest
with keys it does not know, saying the file was made by a newer brightkiln; it skips optional chunks it does not
know with a warning. A file whose manifest is wrong gives an error with the line, column and key.

## Errors and limits

A change the document refuses leaves it as it was: an opacity outside 0 to 1, a step that is not a colour
adjustment (or that dithers) in an adjustment layer, a parent that is not a group, a place past the top of a
stack, a group moved into itself, groups nested more than 64 deep, a rectangle outside the canvas. A canvas has at
least one pixel and at most `BK_MAX_PIXELS`. These are `ImagingError`s of kind `Invalid` (or `Limit` for a canvas
too large) in Rust, `BK_ERR_INVALID` (`BK_ERR_LIMIT`) with a message in C, and `imaging.InvalidError`
(`imaging.LimitError`) in Python; an unknown layer id is `BK_ERR_INVALID` in C and a `KeyError` from Python's
`Document.layer`. Drawing takes threads and a cancel flag (`RenderOptions`, a `BkImgControl`, an
`imaging.Control`): once the flag is set it stops with `Cancelled`.

Reading a file never panics, whatever its bytes. A damaged or inconsistent `.bkimage` file (a CRC that does not
match, a tile given twice, a raster no layer owns, ids repeated) is a `Format` error with the byte where it was
found; with `allow_partial`, damaged tiles and a file cut short give the tiles that survived, the rest clear, with
warnings. The `limits` bound the canvas and every raster (`max_width`, `max_height`, `max_pixels`), each chunk
(`max_chunk`) and the manifest and metadata (`max_metadata`); `max_layers` and `max_document_bytes` bound the
layers and the bytes of pixels. A broken OpenRaster file (no `stack.xml`, XML that does not parse, an `<image>`
without its size, a layer file missing, a damaged zip archive) is a `Format` error, and one past the limits a
`Limit` error. Exporting refuses a bad name template (an unknown field, a `/`) as `Invalid`.

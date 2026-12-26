# The image editor

brightkiln 0.34 is an image editor: an app in its own window, built on brightkiln's own UI. Under the app is a library
you can use without any window, from Rust (`brightkiln::imaging::doc`), C (`bk_img_doc_*`, [C API](c-api.md#imaging))
and Python (`brightkiln.imaging.Document`, [reference](reference.md#imagingdocument)), with the same results in all
three. This guide covers that library: **layered documents**: layers, groups, masks, clipping, adjustment layers, and
drawing them (all of it, a part, or only what changed), their **files**: brightkiln's own `.bkimage` format, image files
imported as documents, and exports; and their **history**: every change as a command that can be undone and redone, in
named steps, recorded as **session scripts** that play back onto a document; and **selections**: a grey mask over the
canvas, made from shapes, colours and layers, that the editing tools work inside; and **painting**: the brush, the
eraser and the clone stamp, stroked whole or point by point as the pen moves, colour picking, bucket fills, gradients
and shapes; and the canvas's **geometry**: crops, canvas and image sizes, turns and mirrors, and layer transforms; and
**text layers**: rich text (fonts, sizes, weights, colours, decorations) in lines or wrapped in a box, drawn from the fonts' outlines and kept editable;
and **filters**: the imaging guide's filters and adjustments applied to a layer inside the selection, with **previews**
computed on a thread of their own while the settings change; and the **canvas view**: a document shown zoomed and panned
on a screen, drawn in the background and shown headless, in a UI viewport or on the GPU; and **guides**: lines kept in
the document, with the rulers' marks and snapping, and an options bar's numbers; and the **image browser**: folders
listed, sorted and watched, thumbnails made on worker threads and cached, and the open and save dialogs; and finally
**the app** itself, with its window, menus, panels and dialogs, its settings folder, and app scripts that drive it with
no window. It builds on the [imaging guide](imaging.md): a layer's pixels are a `Raster`, layers blend by
[compositing](imaging.md#operations)'s blend modes, and adjustment layers apply its colour adjustment steps.

The editor_lab demo is a complete program in each language ([Rust](../demos/editor/editor_lab.rs),
[C](../demos/editor/editor_lab.c), [Python](../demos/editor/editor_lab.py)): it builds a document of every kind of
layer, draws it whole and in part, hides a layer and counts the tiles that changed, and turns it to 16 bits; then it
saves it as a `.bkimage` file and reads it back, imports an image file, and exports the document flattened and layer by
layer; and it edits a copy in named steps, then undoes and redoes some of them, recording the session as a script that
it saves and plays back; and it makes a selection in named steps (an ellipse, a rectangle added, a lasso taken out, the
magic wand, grown and feathered), masks a layer with it and plays that session back too; and it paints inside a
selection (a stroke with pen pressure, a live eraser, a clone, a mask, a picked colour with an image tip, a bucket fill,
a gradient and four shapes), recorded with hashes and played back; and it crops, grows, turns, mirrors, rotates and
resamples the canvas, undoing and redoing some of it, and plays that back too; and it moves, turns, flips and transforms
layers and the selection's contents; and it adds a title and a skewed note as text layers, edits, moves and flips them,
turns the canvas with them, rasterizes one and saves them in a `.bkimage` file, playing that session back too; and it
blurs, sharpens and adjusts a layer and a mask inside a soft selection, previews a blur on a thread (cancelling one
preview for a newer one, polling the progress, drawing the preview) and applies it, playing that session back too; and
it shows the document in a canvas view, rendered headless at five zooms, on a high-DPI screen, with the selection's
ants, grids, bounds and guides, and again after a change, which redraws only the chunks over it; and it lists a folder
of pictures by name, size and dimensions, makes their thumbnails through a disk cache twice (decoded, then from the
disk) and saves over a file through a save dialog driven by keys; and it keeps guides in a document and its files, lists
a view's ruler marks, drags a guide out of a ruler, snaps a layer to it, sets a free transform and a crop box by numbers
and samples a colour. The three write the same files byte for byte. Every example below is run by the test suite.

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
| a stroke | `Stroke` (`StrokeTool`, `Brush`), `History::stroke` | `bk_img_doc_stroke` | `stroke`, `erase`, `clone_stamp` |
| a live stroke | `stroke_begin`, `stroke_add`, `stroke_end`, `stroke_cancel` | `bk_img_doc_stroke_begin`, `_add`, `_end`, `_cancel` | `with doc.live_stroke(...) as s:` |
| a colour picked | `Document::pick` | `bk_img_doc_pick` | `pick` |
| a bucket fill | `Fill`, `Command::Fill` | `bk_img_doc_fill` | `fill` |
| a gradient | `Gradient`, `Command::Gradient` | `bk_img_doc_gradient` | `gradient` |
| a shape | `Shape` (`ShapeKind`, `LineStyle`), `Command::Shape` | `bk_img_doc_shape` | `draw_rect`, `draw_ellipse`, `draw_polygon`, `draw_line` |
| a filter | `Filter`, `Command::Filter`, `History::filter` | `bk_img_doc_filter` | `filter` |
| a preview | `FilterPreview` (`History::preview`, `apply_preview`) | `BkImgPreview *` (`bk_img_doc_preview`, `bk_img_preview_*`, `bk_img_doc_apply_preview`) | `FilterPreview` (`preview`, `apply_preview`) |
| a canvas view | `View` (`ViewSettings`, `Grid`, `Outline`, `ViewState`) | `BkImgView *` (`bk_img_view_*`; settings as JSON text) | `View` (`settings` a dict) |
| guides | `Document::guides`, `set_guides` (`Guide`), `History::set_guides` | `bk_img_doc_guides`, `_set_guides` (JSON text) | `Document.guides` |
| the rulers | `View::ruler_marks` (`RulerUnits`, `RulerMark`) | `bk_img_view_ruler_marks` (`BkImgRulerMark`) | `View.ruler_marks` (`RulerMark`) |
| tiles kept for drawing | `RenderCache` (`History::render_cache`, `Renderer::with_cache`) | `BkImgCache *` (`bk_img_doc_cache`, `bk_img_cache_*`) | `RenderCache` (`Document.render_cache`) |
| the tile pyramid | `Renderer::level_count`, `level_size`, `render_level` | `bk_img_doc_level_count`, `_level_size`, `bk_img_renderer_render_level` | `level_count`, `level_size`, `Renderer.render_level` |
| the canvas's geometry | `crop`, `canvas_size`, `image_size` (`Resampling`), `orient`, `rotate` | `bk_img_doc_crop`, `_canvas_size`, `_image_size`, `_orient`, `_rotate` | `crop`, `canvas_size`, `image_size`, `orient`, `rotate` |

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

### Linear light

By default a document blends its stored values, as most editors do: half-transparent white over black gives code
128, which looks darker than half the light. `Document::set_linear_light(true)` (a history command,
`History::set_linear_light`; the script entry `linear_light` with `"on"`) draws the document in linear light
instead: every pixel and text layer is decoded by the working profile's curves into linear floats, the layers,
groups, clipping and masks composite as above on those floats (no rounding between layers, at either depth), and
the result is encoded back by the same curves, so half white over black gives sRGB code 188. Masks and opacity stay
coverage. An adjustment layer still works on stored values: what is below it is encoded to the document's depth,
the step runs as in any document, and its result is mixed back in linear light. The pyramid's levels are halved in
linear light too. Turning it on or off changes no layer and marks every canvas tile; in linear light, assigning a
profile with other curves marks every tile as well. A document without it draws exactly as before, and a working
profile brightkiln cannot apply is read with sRGB's curve.

Editing follows the same setting. Painting, fills and shapes composite a pixel layer in linear light (the layer and
the paint decoded, one `composite`, the result encoded; a pixel the composite leaves, or copies whole from the
paint, keeps its codes exactly), gradients mix their stops' colours in linear values, and image size, rotation, free
transforms and moved selections resample pixel layers in linear values (the nearest sampler picks pixels, so it is
the same either way). Masks and the selection stay coverage, and filters keep their own light setting.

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
inline as base64 or, saved with `files`, in a `pixels` folder beside the script (`{"file": "pixels/0001.png"}`);
a raster without pixels (0 wide or high), which PNG cannot hold, is written `{"empty": [width, height]}`.
Writes to one raster inside a step are joined: a hundred small writes are one `write_pixels` of the rectangle
they changed. A brush, eraser or clone stamp stroke ([Painting](#painting)) is a `stroke` command of its tool's
values and points (`"points": [[x, y, pressure], ...]`), painted again when played. Layers a command makes carry
the ids they were given (`ids`); a later command names layers by those. A script recorded with hashes gives each
step a `"hash"` (16 hexadecimal digits; see [Painting](#painting)).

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
on every machine. `Path::stroked` gives a path's outline stroked with a `LineStyle` (width, joins, caps; see
[Painting](#painting)) as another path to fill; its arcs (round joins and caps) go through points exactly on
them, at most 1/64 pixel from the arcs between. A path takes at most 2²⁰ points, coordinates up to 2²⁴, and edges crossing at most 2³¹ pixel
rows in all; beyond that it fails cleanly.

## Painting

A **stroke** paints one layer: a pixel layer's pixels, or any layer's mask, inside the selection (the whole canvas
when nothing is selected). A locked layer is refused. It is one step of the history, named after its tool, and a
session script records it as its tool's values and points, played by the engine again (so a later change to how
brightkiln paints would need a new script version). The tools (`StrokeTool`):

- the **brush**: a colour (straight RGBA from 0 to 1) with any of the blend modes; on a mask, the colour's Rec. 709
  luma;
- the **eraser**: takes alpha away (destination-out); on a mask it paints 0;
- the **clone stamp**: the pixels at `(x + dx, y + dy)` (a whole-pixel offset) of a pixel layer, or of the merged
  image, as they were before the stroke, with a blend mode; on a mask it reads that mask.

A stroke's **brush** (`Brush`) sets its dabs: a **size** (diameter, 0 to 4096 pixels), a round tip's **hardness**
(0 to 1) or an image **tip** (its alpha, else its grey, the larger side scaled to the diameter), an **opacity** and
a **flow** (0 to 1), a **spacing** (0.01 to 10 times the diameter, at least a quarter of a pixel), and how much
the **pen pressure** of its points (0 to 1) changes the size and the opacity (`size_pressure`, `opacity_pressure`,
0 by default: not at all). Pressure comes from the library and scripts only (the window gives none yet).

How a stroke paints, exactly (the same on every machine and thread count):

- dabs go at the first point, then every `max(spacing · d, 1/4)` pixels along the lines between the points, the
  pressure taken linearly along each line; a dab's diameter is `size · (1 − k + k·p)` (`k` the size pressure) and
  its cap `c` is `opacity · (1 − k + k·p)` (`k` the opacity pressure);
- a round dab of diameter `d` (`R = d / 2`) gives a pixel whose centre is `r` from its centre the value
  `v = S(clamp((R + ½ − r) / (1 + (1 − hardness) · R), 0, 1))`, `S(t) = t²(3 − 2t)`: hardness 1 is a disc with a
  one-pixel antialiased edge, hardness 0 a falloff over the whole radius. An image tip is sampled bilinearly, from
  a copy halved in size as often as needed so that it is never shrunk more than twice. Diameters under one pixel
  multiply the values by `d²`, so a tiny brush fades instead of vanishing;
- the dabs add up in a float **coverage** `m`, 0 at first: each dab makes `m = max(m, min(c, m + flow · v ·
  (1 − m)))`, so a stroke never covers more than its opacity, however often it crosses itself;
- then the layer as it was before the stroke is composited once with the tool's source under the coverage `m`
  times the selection (`composite` with the stored values, or in linear light in a document drawn in it; colours
  rounded to the document's codes first). Only the canvas tiles the dabs touch are composited and marked changed.

Painting outside a layer's raster (or mask) **grows** it to take in the canvas tiles the dabs touch, by whole tiles
of its own grid (256 pixels), so its tiles stay shared with the history; a grown raster may reach up to 255 pixels
past the canvas's edge. What it grows by is transparent (a mask: its outside value), so the growth changes nothing
drawn. The eraser does not grow a pixel layer.

A **live stroke** paints as the pen moves: `stroke_begin` with the tool and brush, `stroke_add` with each batch of
points (each call paints at once, marking only the tiles it touched, so a view redraws them), and `stroke_end`,
which makes it one step exactly as one `stroke` call with every point would be (a script records it so), or
`stroke_cancel`, which leaves the layer as it was. While a stroke is live every other change, undo and redo fails.

**Picking** (`pick`) reads the colour at a pixel, straight RGBA from 0 to 1, from the merged image or a pixel
layer's own pixels: one pixel, or the mean of the square of side `2r + 1` around it (r up to 500, inside the
canvas), weighted by alpha.

Limits: a stroke has at most 2²⁰ points, 2²⁴ dabs and 2³⁴ pixels of dabs in all; coordinates that are not finite
or past 2²⁴, pressures outside 0 to 1 and values out of range are refused, changing nothing (a live stroke stays
live).

```rust
use brightkiln::imaging::doc::{Brush, Document, History, Layer, Sample, Stroke, StrokePoint, StrokeTool};
use brightkiln::imaging::{Depth, PixelFormat, Raster};

let mut doc = Document::new(16, 16, Depth::U8).unwrap();
let paper = Raster::from_bytes(16, 16, PixelFormat::RGBA8, &[255, 255, 255, 255].repeat(256)).unwrap();
let id = doc.push(Layer::pixels("paper", paper)).unwrap();
let mut h = History::new(doc, Default::default());
// a hard red dab of diameter 6 at the centre of pixel (8, 8)
let red = StrokeTool::paint([1.0, 0.0, 0.0, 1.0]);
h.stroke(Stroke::new(id, red, Brush::round(6.0), vec![StrokePoint::new(8.5, 8.5)])).unwrap();
assert_eq!(h.document().pick(8, 8, 0, Sample::Merged).unwrap(), [1.0, 0.0, 0.0, 1.0]);
assert_eq!(h.document().pick(1, 1, 0, Sample::Merged).unwrap(), [1.0, 1.0, 1.0, 1.0]);
// a live eraser stroke, point by point: one step, as one call would be
h.stroke_begin(id, false, StrokeTool::Erase, Brush::round(4.0)).unwrap();
h.stroke_add(&[StrokePoint::new(2.0, 2.0)]).unwrap();
h.stroke_add(&[StrokePoint::with_pressure(14.0, 2.0, 0.5)]).unwrap();
h.stroke_end().unwrap();
assert_eq!(h.document().pick(8, 2, 0, Sample::Merged).unwrap()[3], 0.0);
let names: Vec<String> = h.steps().iter().map(|s| s.name.clone()).collect();
assert_eq!(names, ["brush", "eraser"]);
```

From Python, `stroke`, `erase` and `clone_stamp` take the points as `(x, y)` or `(x, y, pressure)` and the brush's
values as keywords, and `live_stroke` is a `with` block (ended when it ends, cancelled when it raises):

```python
from brightkiln import imaging

doc = imaging.Document.new(16, 16)
paper = doc.add_pixels(imaging.Raster.from_bytes(16, 16, imaging.RGBA8, bytes([255] * 4) * 256), "paper")
doc.history_on()
doc.stroke(paper, [(8.5, 8.5)], color=(1, 0, 0, 1), size=6)
assert doc.pick(8, 8) == (1.0, 0.0, 0.0, 1.0)
with doc.live_stroke(paper, "eraser", size=4) as s:
    s.add([(2, 2)])
    s.add([(14, 2, 0.5)])
assert doc.pick(8, 2)[3] == 0.0
assert [step.name for step in doc.history.steps] == ["brush", "eraser"]
```

In C a stroke's settings are JSON text as a script writes them (`tool`, `color`, `blend`, `mask`, the clone's
`layer`, `dx`, `dy`, and `brush`: `size`, `hardness`, `opacity`, `flow`, `spacing`, `size_pressure`,
`opacity_pressure`), the points `x, y, pressure` float triples and an image tip an optional raster:

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgDoc *doc = NULL;
    bk_img_doc_new(16, 16, BK_IMG_DEPTH_U8, &doc);
    uint8_t white[16 * 16 * 4];
    memset(white, 255, sizeof white);
    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *paper = NULL;
    bk_img_raster_from_bytes(16, 16, &rgba, white, sizeof white, 0, &paper);
    BkImgNewLayer at = {0, 0, "paper", 5};
    uint64_t id = 0;
    bk_img_doc_add_pixels(doc, &at, paper, 0, 0, &id);
    bk_img_raster_free(paper);
    bk_img_doc_history_on(doc, NULL);
    const char *red = "{\"color\": [1, 0, 0, 1], \"brush\": {\"size\": 6}}";
    const float dab[] = {8.5f, 8.5f, 1};
    bk_img_doc_stroke(doc, id, red, strlen(red), NULL, dab, 1);
    const char *eraser = "{\"tool\": \"eraser\", \"brush\": {\"size\": 4}}";
    bk_img_doc_stroke_begin(doc, id, eraser, strlen(eraser), NULL);
    const float a[] = {2, 2, 1}, b[] = {14, 2, 0.5f};
    bk_img_doc_stroke_add(doc, a, 1);
    bk_img_doc_stroke_add(doc, b, 1);
    bk_img_doc_stroke_end(doc);
    float c[4], e[4];
    bk_img_doc_pick(doc, 8, 8, NULL, 0, c);
    bk_img_doc_pick(doc, 8, 2, NULL, 0, e);
    bk_img_doc_free(doc);
    return c[0] == 1 && c[1] == 0 && e[3] == 0 ? 0 : 1;
}
```

### Fills, gradients and shapes

Three more tools paint a pixel layer or a mask inside the selection, each one step, recorded in scripts by its
values and painted again when played. Like strokes they composite the layer as it was once per canvas tile they
touch (with their opacity and blend mode, colours rounded to the document's codes, on masks the colour's Rec. 709
luma), grow a raster by whole tiles of its own grid where they reach past it, and refuse locked layers.

- The **bucket fill** (`Fill`) paints the pixels that match the colour at a pixel, as the magic wand matches them:
  none of the four samples further than the **tolerance** (8-bit units at both depths), joined to it by sides (or
  also corners, `diagonal`) when **contiguous**, else anywhere. Colours are matched in the layer itself (its pixels,
  or its mask's values as grey) by default, or in the merged image or another pixel layer. It touches the tiles
  holding matching pixels.
- A **gradient** (`Gradient`) gives each pixel centre `p` a position `t`: **linear**, `(p − start)·(end − start) /
  |end − start|²`; **radial**, `|p − start| / |end − start|`; then its **spread**: `pad` clamps `t` to 0..1,
  `repeat` takes `t − ⌊t⌋`, `reflect` folds it back and forth. Its **stops** (1 to 256, positions 0 to 1 in order;
  two at one position make a hard edge) give the colour: before the first and after the last, theirs; between two,
  the premultiplied colours mixed linearly, divided by the mixed alpha (so a fade to a transparent stop keeps its
  colour). `start` equal to `end` gives the last stop's colour everywhere. It touches every tile where something
  is selected.
- A **shape** (`Shape`): a rectangle, an ellipse, a closed polygon (filled by the nonzero rule) or an open line,
  filled (not lines) and then stroked, antialiased or not. The stroke (`imaging::path::LineStyle`) has a **width**
  (0 to 4096), **joins** (`Join::Miter` with a limit of 1 to 100 times the width, past which it bevels; `Round`;
  `Bevel`) on the outer side of corners, the inner side going through the corner itself, and **caps** for open
  lines (`Cap::Butt`, `Round`, `Square`); a single point is a dot with round or square caps. The outline is a path
  (`Path::stroked`) filled by the rasterizer, so where it overlaps itself (inner corners of sharp turns, lines
  crossing or shorter than the width) its coverage is the parts' sum capped at 1, as for any path. It touches the
  tiles its coverage reaches.

```rust
use brightkiln::imaging::doc::{Command, Document, Fill, Gradient, GradientKind, History, Layer, Shape, ShapeKind};
use brightkiln::imaging::path::LineStyle;
use brightkiln::imaging::{Depth, PixelFormat, Raster};

let mut doc = Document::new(8, 1, Depth::U8).unwrap();
let id = doc.push(Layer::pixels("p", Raster::new(8, 1, PixelFormat::RGBA8).unwrap())).unwrap();
let mut h = History::new(doc, Default::default());
// black at pixel 0's centre to white at pixel 7's
let stops = vec![(0.0, [0.0, 0.0, 0.0, 1.0]), (1.0, [1.0, 1.0, 1.0, 1.0])];
h.apply(Command::Gradient(Gradient::new(id, GradientKind::Linear, [0.5, 0.5], [7.5, 0.5], stops))).unwrap();
// only pixel 3 has its colour: it alone is filled
let mut f = Fill::new(id, 3, 0, [1.0, 0.0, 0.0, 1.0]);
f.tolerance = 0.0;
h.apply(Command::Fill(f)).unwrap();
// a rectangle over pixels 1.5 to 3.5 filled, then a line along the row stroked 1 pixel wide
let mut r = Shape::new(id, ShapeKind::Rect { x: 1.5, y: 0.0, w: 2.0, h: 1.0 });
r.fill = Some([0.0, 0.0, 1.0, 1.0]);
h.apply(Command::Shape(r)).unwrap();
let mut l = Shape::new(id, ShapeKind::Line(vec![[6.0, 0.5], [8.0, 0.5]]));
(l.stroke, l.line) = (Some([0.0, 1.0, 0.0, 1.0]), LineStyle::new(1.0));
h.apply(Command::Shape(l)).unwrap();
let px = h.document().flatten(&Default::default()).unwrap().to_bytes();
// pixel 1 half blue over the gradient's 36, pixel 2 blue, pixel 3 half blue over the fill's red
assert_eq!(px[..16], [0, 0, 0, 255, 18, 18, 146, 255, 0, 0, 255, 255, 128, 0, 128, 255]);
assert_eq!(px[24..32], [0, 255, 0, 255, 0, 255, 0, 255]);
let names: Vec<String> = h.steps().iter().map(|s| s.name.clone()).collect();
assert_eq!(names, ["gradient", "fill", "rectangle", "line"]);
```

From Python they are `Document` methods, colours straight RGBA and settings as keywords; a stroke's width is
`line_width` (beside a rectangle's `width`):

```python
from brightkiln import imaging

doc = imaging.Document.new(8, 1)
lay = doc.add_pixels(imaging.Raster.from_bytes(8, 1, imaging.RGBA8, bytes(32)), "p")
doc.history_on()
doc.gradient(lay, (0.5, 0.5), (7.5, 0.5), [(0, (0, 0, 0, 1)), (1, (1, 1, 1, 1))])
doc.fill(lay, 3, 0, (1, 0, 0, 1), tolerance=0)
doc.draw_rect(lay, 1.5, 0, 2, 1, fill=(0, 0, 1, 1))
doc.draw_line(lay, [(6, 0.5), (8, 0.5)], stroke=(0, 1, 0, 1), line_width=1)
assert doc.pick(7, 0) == (0.0, 1.0, 0.0, 1.0)
assert [s.name for s in doc.history.steps] == ["gradient", "fill", "rectangle", "line"]
```

In C the settings are JSON text, as a script writes them; a polygon's or a line's points come as `x, y` float
pairs:

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgDoc *doc = NULL;
    bk_img_doc_new(8, 1, BK_IMG_DEPTH_U8, &doc);
    uint8_t clear[32] = {0};
    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *r = NULL;
    bk_img_raster_from_bytes(8, 1, &rgba, clear, sizeof clear, 0, &r);
    BkImgNewLayer at = {0, 0, "p", 1};
    uint64_t id = 0;
    bk_img_doc_add_pixels(doc, &at, r, 0, 0, &id);
    bk_img_raster_free(r);
    const char *g = "{\"start\": [0.5, 0.5], \"end\": [7.5, 0.5], \"stops\": [[0, [0, 0, 0, 1]], [1, [1, 1, 1, 1]]]}";
    bk_img_doc_gradient(doc, id, g, strlen(g));
    const char *f = "{\"color\": [1, 0, 0, 1], \"tolerance\": 0}";
    bk_img_doc_fill(doc, id, 3, 0, f, strlen(f));
    const char *rect = "{\"shape\": \"rect\", \"x\": 1.5, \"y\": 0, \"w\": 2, \"h\": 1, \"fill\": [0, 0, 1, 1]}";
    bk_img_doc_shape(doc, id, rect, strlen(rect), NULL, 0);
    const float pts[] = {6, 0.5f, 8, 0.5f};
    const char *line = "{\"shape\": \"line\", \"stroke\": [0, 1, 0, 1], \"width\": 1}";
    bk_img_doc_shape(doc, id, line, strlen(line), pts, 2);
    float c[4];
    bk_img_doc_pick(doc, 7, 0, NULL, 0, c);
    bk_img_doc_free(doc);
    return c[0] == 0 && c[1] == 1 && c[3] == 1 ? 0 : 1;
}
```

**Checking a script's steps.** Recording with hashes (`History::record_hashed`, `bk_img_doc_record_start_hashed`,
`record(hashes=True)` in Python) gives each step of the script a hash of the document's tiles after it (a 64-bit
FNV-1a over every layer's place, size and tiles, depth first, and the selection's; ids, names and settings not
counted). Playing the script checks every hash it holds, so a step that comes out otherwise (a brightkiln that
paints differently, say) is an error naming it. The hashes count the whole document: play such a script onto the
document it was recorded from, or drop them first (`Script::without_hashes`, `bk_img_script_drop_hashes`,
`drop_hashes`).

## Geometry

The canvas itself can be cropped, resized and turned. Each of these operations changes every layer, mask and the
selection with the canvas, and is one step. Adjustment layers have no pixels and are left as they are, apart from
their masks. Locked layers are moved too: the lock is for tools, and these operations change the canvas.

- **Crop** (`Document::crop`, a step named `"crop"`) keeps a rectangle of the canvas. The rectangle may reach outside
  the canvas, which then grows there. The canvas becomes the rectangle's size, and every layer and mask moves by minus
  the rectangle's corner. The selection is cut to the new canvas, or padded with unselected pixels.
  `crop_to_selection` crops to `selection_bounds`, the smallest rectangle holding every pixel selected above 0; it
  fails when nothing is selected.
- **Canvas size** (`canvas_size`, `"canvas size"`) gives the canvas a new width and height, and places the old canvas
  in it by an `Anchor`. The anchor is one of the nine of the `pad` step, and a middle is rounded down, as in
  `Anchor::place`.
- **Orient** (`orient`) turns and mirrors the whole document as an EXIF `Orientation` says, the way `Raster::orient`
  turns an image. The step is named `"rotate canvas 90"`, `"rotate canvas 180"`, `"rotate canvas 270"`, `"flip canvas
  horizontal"`, `"flip canvas vertical"`, `"transpose canvas"` or `"transverse canvas"`. Every raster is turned and
  moved by whole pixels. For example, with a quarter turn clockwise, a raster at `(x, y)` of `w × h` on a `W × H`
  canvas goes to `(H − y − h, x)` on an `H × W` canvas. The inverse orientation gives the document back exactly.
- **Image size** (`image_size`, `"image size"`) resamples to a new canvas size. Every raster at `(x, y)` is mapped
  through the scale `(W′/W, H′/H)` about the canvas's top-left corner, as `resample::transform` maps it, into its
  fitted bounds (`Affine::bounds`), so a canvas-sized layer stays canvas-sized. The metadata (its density too) is left
  as it is.
- **Rotate** (`rotate`, `"rotate canvas"`) turns the document by any angle clockwise about the canvas's centre. The
  canvas grows to the turned canvas's fitted bounds, and every raster is mapped into its own fitted bounds. The
  corners the old canvas leaves are transparent. Multiples of 90° are `orient`, which is exact. Angles that are not
  finite fail.

Resampling (`Resampling`, default Lanczos 3) works on the stored values (on pixel layers in linear light, in a
document drawn in it), with no dither. Layers have transparent edges, and masks have their outside value as the edge. The selection is
resampled bilinearly, or with the nearest pixel when `Sampler::Nearest` is chosen, so it never rings.

Crops and canvas sizes keep the parts of rasters outside the new canvas by default, so no pixel changes. With
`delete`, those parts are dropped. Whatever is kept outside the canvas shows again if the canvas later grows there.

**What the history keeps.** Crops and canvas sizes that drop nothing, orientations and quarter turns keep no pixels.
Undoing one moves the layers back, or turns the document back, so a rotation of a large document can always be undone.
A crop or canvas size keeps the old selection, because cutting it may lose part of it. The steps that resample, and
those that delete, keep the old layers. Their tiles are shared, so only the rasters that changed count against the
byte limit. A new canvas size marks every tile. Scripts record these operations by their values and play them again.

```rust
use brightkiln::imaging::batch::Anchor;
use brightkiln::imaging::doc::{Content, Document, History, Layer, Resampling};
use brightkiln::imaging::resample::Sampler;
use brightkiln::imaging::{Depth, Orientation, PixelFormat, Raster};
use brightkiln::Rect;

let mut doc = Document::new(4, 2, Depth::U8).unwrap();
let red = Raster::from_bytes(2, 1, PixelFormat::RGBA8, &[255, 0, 0, 255].repeat(2)).unwrap();
let id = doc.push(Layer::pixels_at("red", red, 1, 0)).unwrap();
let mut h = History::new(doc.clone(), Default::default());
h.crop(Rect { x: 1, y: 0, w: 3, h: 2 }, false).unwrap(); // 3 x 2, the layer at (0, 0)
h.orient(Orientation::Rotate90).unwrap(); // 2 x 3, the layer turned to 1 x 2 at (1, 0)
h.canvas_size(4, 5, Anchor::TopLeft, false).unwrap();
h.image_size(8, 10, &Resampling::with(Sampler::Nearest)).unwrap();
let d = h.document();
assert_eq!((d.width(), d.height()), (8, 10));
let Content::Pixels { raster, x, y } = &d.layer(id).unwrap().content else { unreachable!() };
assert_eq!((raster.width(), raster.height(), *x, *y), (2, 4, 2, 0));
let names: Vec<String> = h.steps().iter().map(|s| s.name.clone()).collect();
assert_eq!(names, ["crop", "rotate canvas 90", "canvas size", "image size"]);
assert!(h.steps()[1].bytes < 1024); // the turn keeps no pixels
while h.can_undo() {
    h.undo().unwrap();
}
assert!(*h.document() == doc);
```

From Python they are `Document` methods. Orientations are named as the batch steps name them, and `flip_horizontal`
and `flip_vertical` are short for two of them:

```python
from brightkiln import imaging

doc = imaging.Document.new(4, 2)
red = doc.add_pixels(imaging.Raster.from_bytes(2, 1, imaging.RGBA8, bytes([255, 0, 0, 255]) * 2), "red", x=1)
doc.history_on()
doc.crop(1, 0, 3, 2)
doc.orient("rotate90")
doc.canvas_size(4, 5, anchor="top_left")
doc.image_size(8, 10, sampler="nearest")
assert doc.size == (8, 10) and red.offset == (2, 0) and red.size == (2, 4)
doc.rotate(30)  # the canvas grows to fit
assert [s.name for s in doc.history.steps][-1] == "rotate canvas"
```

In C, orientations are their EXIF numbers. The canvas size's and the resampling's settings are JSON text, as a script
writes them:

```c
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgDoc *doc = NULL;
    bk_img_doc_new(4, 2, BK_IMG_DEPTH_U8, &doc);
    bk_img_doc_crop(doc, 1, 0, 3, 2, 0);
    bk_img_doc_orient(doc, 6); /* a quarter turn clockwise: 2 x 3 */
    const char *c = "{\"anchor\": \"top_left\"}";
    bk_img_doc_canvas_size(doc, 4, 5, c, strlen(c));
    const char *s = "{\"sampler\": \"nearest\"}";
    bk_img_doc_image_size(doc, 8, 10, s, strlen(s));
    uint32_t w = 0, h = 0, depth = 0;
    bk_img_doc_info(doc, &w, &h, &depth);
    bk_img_doc_free(doc);
    return w == 8 && h == 10 ? 0 : 1;
}
```

### Layer transforms

A single layer, or the selected part of one, can be moved, flipped, turned and transformed freely (scale,
rotation, skew and perspective) without touching the rest of the document. Each operation is one step. A locked
layer is refused, and so is a group holding one.

- **Move** (`Document::translate`, a step named `"move"`) shifts a layer by whole pixels; no pixel is resampled.
- **Free transform** (`transform`, `"free transform"`) maps a layer through a `Projective`, canvas to canvas.
  Every raster is resampled into its fitted bounds, as `resample::project` maps it, with `Resampling`'s sampler on
  the stored values (pixels in linear light, in a document drawn in it). Pixels have a transparent edge, and masks have their outside value as the edge. A map is an
  `Affine` turned into one with `.into()` (a scale, a turn, a skew), or a perspective from `Projective::quad`,
  which takes a rectangle's corners onto four points. A map that only moves by whole pixels is a move.
- **Flips and turns** (`orient_layer`: `"flip layer horizontal"`, `"rotate layer 90"`, ...) are exact. They pivot on
  the box of what the layer shows, `content_bounds`: pixels with alpha above 0, and mask values other than the
  mask's outside value. The turned box keeps the old box's centre, with its corner rounded down: a `w × h` box at
  `(x, y)` turned a quarter becomes `h × w` at `(x + ⌊(w − h)/2⌋, y + ⌊(h − w)/2⌋)`. Turning back can therefore land
  a pixel away when the sides differ by an odd number; undoing the turn is always exact.

`Parts` says what moves: `Both` by default (a mask is linked to its layer), `Content` (the pixels, or a group's
layers) or `Mask`. A group moves every layer in it, each with its own mask, and its own mask too. An adjustment
layer has no pixels, so only its mask moves. A part the layer lacks is an error, as is an adjustment without a
mask. Layer transforms leave the selection as it is.

**The selection's contents.** `move_selected` (`"move selection contents"`, whole pixels) and `transform_selected`
(`"transform selection contents"`) work on a pixel layer or a mask, through the selection `s` (0 to 1):

- the lifted part is the pixels with alpha `α·s`, and what is left keeps alpha `α·(1 − s)`, each rounded to the
  nearest code. On a mask with outside value `o`, the lifted part is grey `v` with alpha `s`, and what is left is
  `v·(1 − s) + o·s`, so the part the contents leave takes the outside value;
- the lifted part is mapped as a layer is, then composited with normal blending over what is left. The layer grows
  by whole tiles of its own grid when the mapped part reaches outside it, wherever that is, off the canvas too;
- the selection is mapped with it, bilinearly (with the nearest pixel when that is the sampler). A hard selection
  moved by whole pixels moves bytes.

Both fail when nothing is selected. **The selection itself** moves with `SelectOp::Translate` (`"move
selection"`, whole pixels) and `SelectOp::Transform` (`"transform selection"`, bilinear or nearest).

**Perspective.** `resample::project` is `resample::transform` exactly wherever the map is affine. Otherwise each
output pixel's centre is mapped back through the inverse matrix. Where `w ≤ 0` it lies behind the horizon and gets
the edge colour. Elsewhere it is weighed as `transform`'s 2D sampler weighs it, for the map's Jacobian at that
point: the window stretches along the directions the map shrinks, so detail far off in the perspective does not
alias. A window is stretched at most 128 times. A pixel whose window misses the image (in the source, or mapped
to the output around the pixel) is the edge colour exactly. The image's corners must lie in front of the
horizon, so a quad that folds over is refused.

**What the history keeps.** Moves and flips and turns keep their values, so undoing them moves the layer back. Free
transforms keep the layer as it was. Moving the selection's contents keeps the tiles it changed and the old
selection. Scripts record each operation by its values (a map as its nine numbers) and play it again.

```rust
use brightkiln::imaging::doc::{Combine, Document, History, Layer, Parts, Resampling, SelectOp};
use brightkiln::imaging::resample::Projective;
use brightkiln::imaging::{Depth, Orientation, PixelFormat, Raster};
use brightkiln::Rect;

let mut doc = Document::new(40, 30, Depth::U8).unwrap();
let mut card = Raster::new(10, 6, PixelFormat::RGBA8).unwrap();
card.fill([1.0, 0.5, 0.0, 1.0]);
let id = doc.push(Layer::pixels_at("card", card, 5, 4)).unwrap();
let mut h = History::new(doc.clone(), Default::default());
h.translate(id, 3, 2, Parts::Both).unwrap(); // at (8, 6)
h.orient_layer(id, Orientation::Rotate90, Parts::Both).unwrap(); // 6 x 10, the centre kept
let shown = h.document().content_bounds(id, Parts::Both).unwrap();
assert_eq!(shown, Some(Rect { x: 10, y: 4, w: 6, h: 10 }));
// the top edge drawn in: a perspective
let q = Projective::quad([10.0, 4.0, 6.0, 10.0], [[11.0, 4.0], [15.0, 4.0], [16.0, 14.0], [10.0, 14.0]]).unwrap();
h.transform(id, &q, &Resampling::default(), Parts::Both).unwrap();
// the lower part moved right, the selection with it
h.select(SelectOp::Rect { x: 10.0, y: 9.0, w: 6.0, h: 5.0, antialias: false }, Combine::Replace).unwrap();
h.move_selected(id, false, 12, 0).unwrap();
assert_eq!(h.document().selection_bounds(), Some(Rect { x: 22, y: 9, w: 6, h: 5 }));
let names: Vec<String> = h.steps().iter().map(|s| s.name.clone()).collect();
assert_eq!(names, ["move", "rotate layer 90", "free transform", "select rectangle", "move selection contents"]);
assert!(h.steps()[0].bytes < 1024 && h.steps()[1].bytes < 1024); // moves and turns keep no pixels
while h.can_undo() {
    h.undo().unwrap();
}
assert!(*h.document() == doc);
```

From Python, maps are `imaging.Projective`s (or nine numbers). Images go through one with the `project` step:

```python
from brightkiln import imaging

doc = imaging.Document.new(40, 30)
card = doc.add_pixels(imaging.Raster.from_bytes(10, 6, imaging.RGBA8, bytes([255, 128, 0, 255]) * 60), "card",
                      x=5, y=4)
doc.history_on()
doc.translate_layer(card, 3, 2)
doc.orient_layer(card, "rotate90")
assert doc.content_bounds(card) == (10, 4, 6, 10)
q = imaging.Projective.quad((10, 4, 6, 10), [(11, 4), (15, 4), (16, 14), (10, 14)])
doc.transform_layer(card, q)
doc.select_rect(10, 9, 6, 5, antialias=False)
doc.move_selected(card, 12, 0)
assert doc.selection_bounds == (22, 9, 6, 5)
flat = doc.flatten().project(matrix=imaging.Projective.quad((0, 0, 40, 30), [(5, 0), (35, 0), (40, 30), (0, 30)]))
assert flat.size == (40, 30)
```

In C, a map is nine doubles, row by row; `bk_img_projective_quad` makes one from a rectangle and four corners:

```c
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgDoc *doc = NULL;
    bk_img_doc_new(40, 30, BK_IMG_DEPTH_U8, &doc);
    BkImgRaster *card = NULL;
    bk_img_raster_new(10, 6, &(BkImgPixelFormat){BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB}, &card);
    const float orange[4] = {1, 0.5f, 0, 1};
    bk_img_raster_fill(card, orange);
    BkImgNewLayer place = {0, 0, "card", 4};
    uint64_t id = 0;
    bk_img_doc_add_pixels(doc, &place, card, 5, 4, &id);
    bk_img_raster_free(card);
    bk_img_doc_history_on(doc, NULL);
    bk_img_doc_translate(doc, id, 3, 2, NULL, 0);
    bk_img_doc_orient_layer(doc, id, 6, NULL, 0); /* a quarter turn clockwise */
    int32_t box[4] = {0};
    bk_img_doc_content_bounds(doc, id, NULL, 0, box);
    const double rect[4] = {10, 4, 6, 10}, corners[8] = {11, 4, 15, 4, 16, 14, 10, 14};
    double map[9];
    bk_img_projective_quad(rect, corners, map);
    const char *o = "{\"sampler\": \"bilinear\"}";
    bk_img_doc_transform(doc, id, map, o, strlen(o));
    bk_img_doc_free(doc);
    return box[0] == 10 && box[1] == 4 && box[2] == 6 && box[3] == 10 ? 0 : 1;
}
```

## Text layers

A text layer holds rich text and its settings, not pixels: `TextLayer`'s `text` (a `RichText`: the text, a root
style and nested spans, styled as CSS styles text: families, sizes, weights, italics, colours, line heights, letter
spacing, underlines, overlines and line-throughs; lines break at `\n`, tabs go to tab stops, no other control
character), `fonts` (the families its styles can name: `TextLayerFont`s, each a `TextFont` under a family name),
`frame` (`Point`, or `Area { width, height }`), `align` (`Left`, `Centre`, `Right`, `Justify`), `placement` (an
`Affine` from text space to the canvas) and `antialias`. A new layer's root style is `font-size: 32px` alone: bk_sans,
black, `line-height: normal`; `set_size`, `set_color`, `set_line_spacing` and `set_font` change the root style, and
`set_plain_text` replaces the text, keeping the spans where they still fit. Styles have a text form, CSS
declarations (`Style::to_css`, `Style::from_css`), which files, scripts and the C and Python calls use.

**Point and area text.** Point text breaks lines only at line breaks; text space's origin is the alignment point at
the top of the first line box: a left-aligned line starts there, a centred one is centred on it, a right-aligned
one ends there. Area text wraps at the area's width and aligns in it (justified text stretches wrapped lines to both
edges), text space's origin at the area's top-left corner; with a height, the lines whose box ends below it are not
drawn (`TextLayer::overflows`). The document draws a text layer whenever its settings change (and when the depth
does), so it always shows exactly its settings' drawing, `TextLayer::drawn`; from then on it draws, clips, masks and
blends as a pixel layer of those pixels. `TextLayer::layout` gives the text engine's `Layout` (lines, glyphs,
decorations, hit testing and carets) and where it sits in text space, for an editor's cursor.

**The drawing rule.** The text is laid out by brightkiln's text engine (`text::FontSet::layout`: shaping with
kerning, fallback per grapheme cluster, synthesized bold and oblique, CSS line boxes and decorations; see
`brightkiln::text`) with the layer's fonts and bk_sans. Each glyph's outline point `(u, v)` (font units, y up) goes
to `placement(x + u·k, baseline − v·k)` with `k = size / units_per_em` and the glyph's pen and baseline from the
layout; decoration lines are paths of their thickness (double, dashed, dotted and wavy as the engine draws them).
Underlines and overlines are painted first, then the glyphs, then line-throughs; shapes of one colour are filled
together by brightkiln's own rasterizer with the nonzero rule (`path::coverage`: antialiased by the area covered, or
by pixel centres), and colours go over each other by source-over. A layer of one colour draws as 0.34 drew it: a
pixel of coverage `c` is the colour's codes with alpha `round(A·c)` (all zero where that is 0).

**Fonts.** bk_sans covers ASCII, Latin-1, Latin Extended-A, Greek, Cyrillic and common punctuation, arrows and
symbols; a character none of a style's families has falls back to bk_sans, then to the first family's glyph 0. Any
TrueType or OpenType font file can be given (at most 64 MiB; it needs horizontal metrics, outlines and an em of
16 to 16 384 units), under its own family name (`TextLayerFont::named`) or one of yours. Its bytes are shared by
every layer and step using it, kept in `.bkimage` files once, and in scripts inline or beside them. A glyph the
font cannot give (a damaged file) draws nothing; a document's font the reader cannot read at all draws as bk_sans,
its bytes kept.

**Editing.** `Document::set_text` (`History::set_text`, a step named `"edit text"`) replaces the text and
settings; changing a `TextLayer` through `History::edit` is the same step. Adding a text layer is `"add text"`.
Settings out of their ranges (styles that do not read back from their CSS, at most 4096 spans and 64 fonts, an area
of 2²⁰ pixels a side), and a drawing past 32 768 pixels a side or 2²⁶ in all, are refused. The history keeps the
settings as they were (and the pixels they drew, so undoing draws nothing). The text tool clicks point text and
drags area text; the app's [Text dialog](#the-text-dialog) edits the text and styles any part of it (0.36), and the
options bar sets new layers' family, size, bold, italic, underline, alignment and line spacing.

**0.34's text layers.** Files of versions 2 to 4 and 0.34's scripts held one font, a size, a colour and a line
spacing; they read as rich text layers drawn where 0.34 drew them (the root style holding the size, colour and the
line height as pixels, the placement moved by the half-leading 0.34 did not have). Fonts with kerning are kerned
now, and characters the font lacks fall back to bk_sans.

**What else does with a text layer.** Moves, flips, turns and affine free transforms compose into its placement and
draw it again (sharp, never resampled); so do crops, canvas and image sizes, orientations and rotations of the
canvas (a crop with `delete` keeps the text whole). A perspective, painting, fills, gradients, shapes, writing
pixels, the selection to alpha and lifting the selection's contents refuse a text layer until it is rasterized:
`Document::rasterize` (`"rasterize"`) turns it into a pixel layer of the same pixels. Its mask paints as any mask;
selections from its alpha, the clone stamp, colour picking and fills reading it use its pixels. OpenRaster and PSD
files get its pixels (a warning says so); `.bkimage` keeps it as text. Undoing a step that mapped text puts its
placement back exactly. Converting the document's colours maps every colour its styles give.

```rust
use brightkiln::imaging::doc::{Content, Document, History, Layer, Parts, TextAlign, TextFrame, TextLayer};
use brightkiln::imaging::resample::Affine;
use brightkiln::imaging::{Depth, Orientation};
use brightkiln::text::Style;

let mut doc = Document::new(120, 60, Depth::U8).unwrap();
let mut t = TextLayer::new("Hello,\nkiln!");
t.set_size(24.0);
t.set_color([0.9, 0.3, 0.1, 1.0]);
t.text.push_span(7..11, Style::from_css("font-weight: bold; text-decoration: underline").unwrap()).unwrap();
t.align = TextAlign::Centre;
t.placement = Affine::translate(60.0, 4.0); // centred on x = 60, the first line box's top at y = 4
let mut h = History::new(doc.clone(), Default::default());
let id = h.push(Layer::text("title", t)).unwrap();
let l = match &h.document().layer(id).unwrap().content {
    Content::Text(t) => t.layout().unwrap(),
    _ => unreachable!(),
};
assert_eq!(l.layout.lines().len(), 2);
let first = &l.layout.lines()[0];
assert!((l.offset.0 + (first.x + first.width / 2.0) as f64).abs() < 1e-4); // centred on the origin
h.edit(id, |l| {
    if let Content::Text(t) = &mut l.content {
        t.set_plain_text("Hello,\nbrightkiln!"); // the bold span stays on "kiln"
        t.frame = TextFrame::Area { width: 60.0, height: None };
    }
})
.unwrap();
h.orient_layer(id, Orientation::MirrorHorizontal, Parts::Both).unwrap(); // drawn again, mirrored
h.rasterize(id).unwrap();
assert!(matches!(h.document().layer(id).unwrap().content, Content::Pixels { .. }));
let names: Vec<String> = h.steps().iter().map(|s| s.name.clone()).collect();
assert_eq!(names, ["add text", "edit text", "flip layer horizontal", "rasterize"]);
while h.can_undo() {
    h.undo().unwrap();
}
assert!(*h.document() == doc);
```

From Python, `Document.add_text` takes the settings as keywords and gives the layer; `set_text` changes those
given, `text_layout` reads the lines (in text space), and a font is given as a file's bytes or path (styles,
spans and frames are keywords too, and [the text guide](text.md#text-layers) shows them):

```python
from brightkiln import imaging

doc = imaging.Document.new(120, 60)
doc.history_on()
title = doc.add_text("Hello,\nkiln!", size=24, color=(0.9, 0.3, 0.1, 1), align="centre",
                     placement=(1, 0, 60, 0, 1, 4), name="title")
assert title.kind == "text"
layout = doc.text_layout(title)
assert len(layout["lines"]) == 2 and abs(layout["lines"][0]["x"] + layout["lines"][0]["width"] / 2) < 1e-4
doc.set_text(title, text="Hello,\nbrightkiln!")
doc.flip_layer_horizontal(title)
doc.rasterize(title)
assert title.kind == "pixels"
assert [s.name for s in doc.history.steps] == ["add text", "edit text", "flip layer horizontal", "rasterize"]
```

In C, the text and settings are JSON text (`text`, `style` and `spans` with CSS declarations, `frame`, `align`,
`placement`, `antialias`, and 0.34's `size`, `color` and `line_spacing`), and `BkImgTextFont` gives a font file's
bytes (null: the built-in font):

```c
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgDoc *doc = NULL;
    bk_img_doc_new(120, 60, BK_IMG_DEPTH_U8, &doc);
    bk_img_doc_history_on(doc, NULL);
    BkImgNewLayer place = {0, 0, "title", 5};
    const char *s = "{\"text\": \"Hello,\\nkiln!\", \"size\": 24, \"align\": \"centre\", "
                    "\"placement\": [1, 0, 60, 0, 1, 4]}";
    uint64_t id = 0;
    bk_img_doc_add_text(doc, &place, s, strlen(s), NULL, &id);
    const char *edit = "{\"text\": \"Hello,\\nbrightkiln!\"}";
    bk_img_doc_set_text(doc, id, edit, strlen(edit));
    BkImgLayerInfo info;
    bk_img_doc_layer_info(doc, id, &info);
    int ok = info.kind == BK_IMG_LAYER_TEXT && info.width > 0;
    bk_img_doc_rasterize(doc, id);
    bk_img_doc_layer_info(doc, id, &info);
    ok = ok && info.kind == BK_IMG_LAYER_PIXELS;
    bk_img_doc_free(doc);
    return ok ? 0 : 1;
}
```

## Filters

A filter applies the [imaging guide](imaging.md#pipelines)'s steps (a `Pipeline`: blurs, sharpening, the median
and morphology, noise, edges, every colour adjustment) to one layer's pixels, or its mask, inside the selection: one
step of the history named after the step (`"gaussian blur"`, `"filter"` for several), none when nothing changes.

**The rule.** The steps run on the layer's whole image `E`: its pixels (or mask) over the canvas and the
layer's own rectangle together, transparent where it has no pixels (a mask's outside value). So a blur or a median
reads the old pixels around each pixel, inside the selection or not, and past the layer's own raster what the layer
shows there; the step's own edge option applies only past `E`. A mask is filtered as linear grey values (its
values are coverage, so blurs keep them as stored); pixels as the imaging guide filters any sRGB image (blurs in
linear light by default). The result (converted back to the layer's format if a step changed it, as detect edges
does) is mixed with the old pixels by the selection inside the canvas: where it is fully selected the filtered
pixel is taken, where nothing is selected the old one stays, and between them they are mixed by the selection's
value (`composite` with `PorterDuff::Source` under the selection as coverage: `m · new + (1 − m) · old`,
premultiplied). With nothing selected the whole canvas is filtered; a layer's parts outside the canvas never
change. The layer grows by whole tiles where the result spreads into transparency.

**Steps.** Every step that keeps the image's size and reads no pictures. Auto levels, auto contrast and equalize
measure the whole of `E` (with their own options: `skip_transparent` leaves out transparent pixels). Geometry
steps, convert, quantize, metadata, overlay, alpha from grey and custom steps are refused, as are the pixels of
groups and adjustment layers, text layers until rasterized, and locked layers; a mask can be filtered on any layer
that has one. The work goes in bands of canvas tiles, each band's part of `E` with what the steps read around it,
so a small selection on a large layer costs little; the pixels are those of running the steps on all of `E`, on
every thread count (steps that measure the image, diffusion dithers and wrapping edges run on all of `E` at once).

**History and scripts.** The history keeps the tiles the filter changed. A script records the filter's steps
(`{"filter": {"id": 3, "mask": false, "steps": [{"gaussian_blur": {"sigma_x": 2, "sigma_y": 2}}]}}`) and plays
them again.

```rust
use brightkiln::imaging::batch::{Pipeline, Step};
use brightkiln::imaging::doc::{Combine, Document, Filter, History, Layer, SelectOp};
use brightkiln::imaging::filter::{GaussianBlur, Sharpen};
use brightkiln::imaging::{Depth, PixelFormat, Raster};

let mut doc = Document::new(64, 32, Depth::U8).unwrap();
let px: Vec<u8> = (0..64 * 32).flat_map(|i| if i % 64 < 32 { [230, 40, 30, 255] } else { [20, 60, 200, 255] }).collect();
let id = doc.push(Layer::pixels("photo", Raster::from_bytes(64, 32, PixelFormat::RGBA8, &px).unwrap())).unwrap();
let mut h = History::new(doc.clone(), Default::default());
h.select(SelectOp::Ellipse { x: 16.0, y: 4.0, w: 32.0, h: 24.0, antialias: true }, Combine::Replace).unwrap();
h.filter(Filter::step(id, Step::GaussianBlur(GaussianBlur::new(3.0)))).unwrap();
let both = Pipeline { steps: vec![Step::Sharpen(Sharpen::default()), Step::Invert(Default::default())], ..Default::default() };
h.filter(Filter::new(id, both)).unwrap();
let names: Vec<String> = h.steps().iter().map(|s| s.name.clone()).collect();
assert_eq!(names, ["select ellipse", "gaussian blur", "filter"]);
// outside the selection the pixels are the old ones
let flat = h.document().flatten(&Default::default()).unwrap().to_bytes();
assert_eq!(flat[..4], [230, 40, 30, 255]);
while h.can_undo() {
    h.undo().unwrap();
}
assert!(*h.document() == doc);
```

From Python, `Document.filter` takes the steps as a `Pipeline`, a list of step dicts or one dict:

```python
from brightkiln import imaging

doc = imaging.Document.new(64, 32)
px = bytes(b for i in range(64 * 32) for b in ((230, 40, 30, 255) if i % 64 < 32 else (20, 60, 200, 255)))
photo = doc.add_pixels(imaging.Raster.from_bytes(64, 32, imaging.RGBA8, px), name="photo")
doc.history_on()
doc.select_ellipse(16, 4, 32, 24)
doc.filter(photo, {"gaussian_blur": {"sigma_x": 3, "sigma_y": 3}})
doc.filter(photo, [{"sharpen": {}}, {"invert": {}}])
assert [s.name for s in doc.history.steps] == ["select ellipse", "gaussian blur", "filter"]
assert doc.flatten().tobytes()[:4] == bytes([230, 40, 30, 255])
```

From C, `bk_img_doc_filter` takes a `BkImgPipeline`:

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgDoc *doc = NULL;
    BkImgRaster *r = NULL, *flat = NULL;
    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    static uint8_t px[64 * 32 * 4];
    for (int i = 0; i < 64 * 32; i++) memcpy(px + 4 * i, i % 64 < 32 ? "\xe6\x28\x1e\xff" : "\x14\x3c\xc8\xff", 4);
    if (bk_img_doc_new(64, 32, BK_IMG_DEPTH_U8, &doc) != BK_OK) return 1;
    if (bk_img_raster_from_bytes(64, 32, &rgba, px, sizeof px, 0, &r) != BK_OK) return 1;
    BkImgNewLayer top = {0, 0, "photo", 5};
    uint64_t photo = 0;
    if (bk_img_doc_add_pixels(doc, &top, r, 0, 0, &photo) != BK_OK) return 1;
    bk_img_raster_free(r);
    bk_img_doc_history_on(doc, NULL);

    BkImgPipeline *blur = NULL;
    const char *step = "{\"gaussian_blur\": {\"sigma_x\": 3, \"sigma_y\": 3}}";
    if (bk_img_pipeline_new(&blur) != BK_OK || bk_img_pipeline_insert_step(blur, 0, step, strlen(step), NULL) != BK_OK) return 1;
    if (bk_img_doc_select_ellipse(doc, 16, 4, 32, 24, BK_IMG_SELECT_REPLACE, 1) != BK_OK) return 1;
    if (bk_img_doc_filter(doc, photo, 0, blur) != BK_OK) return 1;           /* 0: its pixels, not its mask */
    bk_img_pipeline_free(blur);

    uint8_t name[32], corner[4];
    size_t n = 0;
    bk_img_doc_history_step(doc, 1, name, sizeof name, &n, NULL);
    int ok = n == 13 && memcmp(name, "gaussian blur", 13) == 0;
    BkImgRect one = {0, 0, 1, 1};
    if (bk_img_doc_flatten(doc, NULL, &flat) != BK_OK) return 1;
    bk_img_raster_read(flat, &one, &rgba, corner, sizeof corner, 0);
    ok = ok && memcmp(corner, "\xe6\x28\x1e\xff", 4) == 0;                  /* outside the selection: as it was */
    bk_img_raster_free(flat);
    bk_img_doc_free(doc);
    return ok ? 0 : 1;
}
```

## Previews

A preview computes a filter's pixels on a thread of its own, so a view can show them while the user moves a
slider. `History::preview(filter, region)` (or `FilterPreview::start` for any document) checks the filter at once
and starts computing the canvas tiles meeting `region` (the view; `None`: every tile the filter changes) from the
document as it is; the steps run on the history's threads. Starting another preview from the same history cancels
the one before. While it runs, `progress()` gives the canvas tiles done and the tiles to do (rising to the total),
`state()` where it stands (`Running`, `Done`, `Failed`, `Cancelled`), and `cancel()` stops it at its next tile;
`wait()` and `wait_for(limit)` wait for it.

A finished preview holds the layer's pixels with the computed tiles filtered. `document(base)` gives a copy of the
document showing them, only those tiles marked changed, so a `Renderer` draws again only them, with the layer's
blend mode, mask and clipping as they will be. `History::apply_preview(&preview)` makes it the filter's step,
keeping the tiles it computed and computing the others: the same pixels as `History::filter`, on any thread
count. Both refuse a preview once what it read has changed: the layer's pixels (or mask) and place, the selection
or the canvas (`is_current` tells); edits elsewhere (other layers, settings) do not matter. Dropping a preview
cancels it and waits for its thread.

```rust
use brightkiln::imaging::batch::Step;
use brightkiln::imaging::doc::{Document, Filter, History, Layer, PreviewState, Renderer};
use brightkiln::imaging::filter::{GaussianBlur, Median};
use brightkiln::imaging::{Depth, PixelFormat, Raster};
use brightkiln::Rect;

let mut doc = Document::new(600, 300, Depth::U8).unwrap();
let px: Vec<u8> = (0..600 * 300).flat_map(|i| [(i % 600 / 3) as u8, (i / 600) as u8, 90, 255]).collect();
let id = doc.push(Layer::pixels("photo", Raster::from_bytes(600, 300, PixelFormat::RGBA8, &px).unwrap())).unwrap();
let mut h = History::new(doc, Default::default());
let mut view = Renderer::new();
view.render(h.document(), h.document().bounds(), &Default::default()).unwrap();

// the user drags a slider: each new value replaces the preview before it
let first = h.preview(Filter::step(id, Step::Median(Median { radius: 8, ..Median::default() })), None).unwrap();
let shown = Rect { x: 0, y: 0, w: 300, h: 300 };
let p = h.preview(Filter::step(id, Step::GaussianBlur(GaussianBlur::new(4.0))), Some(shown)).unwrap();
assert!(matches!(first.wait(), PreviewState::Cancelled | PreviewState::Done));
while p.wait_for(std::time::Duration::from_millis(5)) == PreviewState::Running {
    let (done, total) = p.progress(); // for a progress bar
    assert!(done <= total || total == 0);
}
assert_eq!(p.progress(), (4, 4)); // the four canvas tiles meeting the view
let preview = p.document(h.document()).unwrap();
view.render(&preview, shown, &Default::default()).unwrap(); // draws only those tiles again
h.apply_preview(&p).unwrap(); // computes the other two tiles
assert_eq!(h.undo_name(), Some("gaussian blur"));
```

From Python, `Document.preview` gives a `FilterPreview` (`progress`, `state`, `cancel`, `wait`, `render`,
`is_current`, closed by `close` or a `with` block) and `Document.apply_preview` makes it the step:

```python
from brightkiln import imaging

doc = imaging.Document.new(600, 300)
px = bytes(b for i in range(600 * 300) for b in (i % 600 // 3, i // 600 % 256, 90, 255))
photo = doc.add_pixels(imaging.Raster.from_bytes(600, 300, imaging.RGBA8, px), name="photo")
doc.history_on()
with doc.preview(photo, {"median": {"radius": 8}}) as first:
    p = doc.preview(photo, {"gaussian_blur": {"sigma_x": 4, "sigma_y": 4}}, region=(0, 0, 300, 300))
    assert first.wait() in ("cancelled", "done")
with p:
    while p.wait(timeout=0.005) == "running":
        done, total = p.progress
    assert p.progress == (4, 4)
    shown = p.render(doc, (0, 0, 300, 300))
    assert p.is_current(doc)
    doc.apply_preview(p)
assert doc.history.steps[-1].name == "gaussian blur"
```

In C, a filter takes a `BkImgPipeline`; a preview is a `BkImgPreview` handle, polled with
`bk_img_preview_progress`, `_state` and `_wait`, drawn with `bk_img_preview_render` and applied with
`bk_img_doc_apply_preview`:

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgDoc *doc = NULL;
    bk_img_doc_new(300, 200, BK_IMG_DEPTH_U8, &doc);
    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *px = NULL;
    bk_img_raster_new(300, 200, &rgba, &px);
    float c[4] = {0.8f, 0.3f, 0.1f, 1.0f};
    bk_img_raster_fill(px, c);
    BkImgNewLayer place = {0, 0, "photo", 5};
    uint64_t id = 0;
    bk_img_doc_add_pixels(doc, &place, px, 0, 0, &id);
    bk_img_doc_history_on(doc, NULL);
    bk_img_doc_select_ellipse(doc, 50, 20, 200, 160, 0, 1);
    const char *t = "{\"format\": \"brightkiln_pipeline\", \"version\": 1, \"steps\": "
                    "[{\"add_noise\": {\"kind\": {\"gaussian\": {\"sigma\": 0.1}}}}]}";
    BkImgPipeline *noise = NULL;
    bk_img_pipeline_from_text(t, strlen(t), "", 0, NULL, &noise);
    int ok = bk_img_doc_filter(doc, id, 0, noise) == BK_OK;
    BkImgPreview *p = NULL;
    ok = ok && bk_img_doc_preview(doc, id, 0, noise, NULL, &p) == BK_OK;
    uint32_t state = 0;
    bk_img_preview_wait(p, -1, &state);
    uint64_t done = 0, total = 0;
    bk_img_preview_progress(p, &done, &total);
    ok = ok && state == BK_IMG_PREVIEW_DONE && done == total && total == 1; /* the one canvas tile the ellipse reaches */
    BkImgRaster *shown = NULL;
    ok = ok && bk_img_preview_render(p, doc, NULL, NULL, &shown) == BK_OK;
    ok = ok && bk_img_doc_apply_preview(doc, p) == BK_OK;
    bk_img_raster_free(shown);
    bk_img_preview_free(p);
    bk_img_pipeline_free(noise);
    bk_img_raster_free(px);
    bk_img_doc_free(doc);
    return ok ? 0 : 1;
}
```

## The canvas view

A `View` shows a document on a screen: `width` x `height` physical pixels at a device `scale` (2 on most high-DPI
screens). Its zoom counts logical pixels per canvas pixel (1 is 100%, from 1/128 to 128) and its `origin` says
where the canvas's corner falls, in whole physical pixels. `set_zoom(zoom, anchor)` keeps the canvas point under
the pointer where it is, `zoom_step` walks `zoom_steps` (1/128, ... 1/2, 2/3, 1, 2, 3, ... 128), `actual_size` is
100% and `actual_pixels` one canvas pixel per screen pixel; `fit`, `fit_rect` and `fit_selection` centre the canvas,
a rectangle or the selection; `pan_by` moves it, keeping the view's centre over the canvas. `to_canvas` and
`to_screen` map points both ways in logical pixels (`to_canvas_px` and `to_screen_px` in physical ones), and
`pixel_at` gives the canvas pixel a screen pixel shows.

The view holds no document. `update(doc)` takes a copy (cheap: tiles are shared) and draws on a thread of its own,
in chunks of 256 physical pixels of the zoomed canvas: what the view shows and one ring more, so a small pan finds
them drawn. It returns at once; `state()` says `Current`, `Working` or `Failed`, `progress()` counts chunks,
`wait()` and `wait_for(limit)` wait, `cancel()` stops, and a newer update replaces an older one. A chunk is drawn
again only when the canvas tiles under it changed, so after an edit only the chunks over it are redrawn; until
then `pixels()` shows the chunks drawn before (or the zoom before's, scaled), and `render(doc)` gives the exact
view (update, wait, pixels). At 100% and above each screen pixel shows the canvas pixel under its centre; below,
an area average of the tile pyramid's level that covers it once or twice, which `Renderer::render_level` draws and
the view's `RenderCache` keeps. Give the view a history's cache (`set_cache(h.render_cache().clone())`) and the
tools' tiles and the view's are the same tiles.

`ViewSettings` holds what is drawn besides the canvas: the checkerboard under transparency, the background and an
edge line around the canvas, the pixel grid (from 800% by default), a user `Grid` of major and minor lines, the
selection's `Outline` (marching ants by default, moved along with `set_ants_phase`, or one colour), a layer's
bounds; and the document's guides ([below](#guides-rulers-and-snapping)) are drawn too. `draw(&mut surface)` puts the pixels in a `Surface`,
`show(&mut ui, image)` into a UI image (a viewport's: see the [UI guide](tutorial.md#a-document-in-a-viewport)),
and, with the `gpu` feature, `draw_gpu(&mut canvas, x, y)` onto a GPU canvas, each chunk a texture uploaded once:
the same pixels everywhere.

```rust
use brightkiln::imaging::doc::{
    Document, Grid, Guide, History, Layer, Outline, Renderer, View, ViewSettings, ViewState,
};
use brightkiln::imaging::{Depth, PixelFormat, Raster};
use brightkiln::Rect;

let mut doc = Document::new(600, 300, Depth::U8).unwrap();
let mut red = Raster::new(300, 300, PixelFormat::RGBA8).unwrap();
red.fill([1.0, 0.0, 0.0, 1.0]);
let id = doc.push(Layer::pixels("red", red)).unwrap();
let mut h = History::new(doc, Default::default());

let mut view = View::new(400, 300, 2.0).unwrap(); // 200 x 150 logical pixels on a high-DPI screen
view.set_cache(h.render_cache().clone()); // the tools' tiles and the view's are shared
view.fit(h.document());
assert_eq!((view.zoom(), view.origin()), (1.0 / 3.0, (0, 50)));
let shown = view.render(h.document()).unwrap(); // the exact view: 400 x 300, RGBA8
let px = shown.to_bytes();
let at = |x: usize, y: usize| px[(y * 400 + x) * 4..][..4].to_vec();
assert_eq!(at(100, 150), [255, 0, 0, 255]); // the red half
assert_eq!(at(200, 20), [40, 40, 40, 255]); // the background around the canvas
assert_eq!(view.pixel_at(200, 100), (300, 75)); // the canvas pixel a screen pixel shows

// zoom about the pointer, pan, and what is drawn over the canvas
view.set_zoom(4.0, Some((50.0, 50.0))).unwrap();
view.pan_by(-20.0, 0.0).unwrap();
let mut s = ViewSettings::default();
s.grid = Some(Grid::new(16.0, 4));
s.bounds = Some(id);
s.outline = Outline::Static([255, 128, 0]);
view.set_settings(s).unwrap();
h.set_guides(vec![Guide::Vertical(300.0)]).unwrap(); // guides are the document's

// an editor's loop: update after a change, show what is in while it draws
h.edit(id, |l| l.opacity = 0.5).unwrap();
view.update(h.document()); // returns at once
while view.wait_for(std::time::Duration::from_millis(5)) == ViewState::Working {
    let (done, total) = view.progress(); // chunks drawn of the chunks to draw
    assert!(done <= total);
    let _now = view.pixels(); // older chunks where new ones are missing
}
assert_eq!(view.state(), ViewState::Current);

// the tile pyramid the view reads below 100%
assert_eq!(Renderer::level_size(h.document(), 1), Some((300, 150)));
let mut r = Renderer::with_cache(h.render_cache().clone());
let half = r.render_level(h.document(), 1, Rect { x: 0, y: 0, w: 300, h: 150 }, &Default::default()).unwrap();
assert_eq!((half.width(), half.height()), (300, 150));
```

From Python, `imaging.View(width, height, scale=1.0)` has the same calls; its `settings` is a dict (the keys of
`imaging.VIEW_DEFAULTS`; `configure` changes only some), its `state` a name, and `close` (or a `with` block) stops
its drawing and waits for its thread. `Document.render_cache` is the cache to share:

```python
from brightkiln import imaging

doc = imaging.Document.new(600, 300)
red = imaging.Raster.new(300, 300)
red.fill((1, 0, 0, 1))
layer = doc.add_pixels(red, name="red")
with imaging.View(400, 300, scale=2) as view:
    view.cache = doc.render_cache        # the tools' tiles and the view's are shared
    view.fit(doc)
    assert (view.zoom, view.origin) == (1 / 3, (0, 50))
    shown = view.render(doc).tobytes()
    assert shown[(150 * 400 + 100) * 4:][:4] == bytes([255, 0, 0, 255])   # the red half
    assert shown[(20 * 400 + 200) * 4:][:4] == bytes([40, 40, 40, 255])   # the background
    assert view.pixel_at(200, 100) == (300, 75)
    view.set_zoom(4, anchor=(50, 50))
    view.pan_by(-20, 0)
    view.configure(grid={"spacing": 16, "subdivisions": 4}, bounds=layer, outline={"static": [255, 128, 0]})
    doc.guides = [{"vertical": 300}]     # guides are the document's
    layer.opacity = 0.5
    view.update(doc)                     # returns at once
    while view.wait(timeout=0.005) == "working":
        done, total = view.progress
        now = view.pixels()              # older chunks where new ones are missing
    assert view.state == "current"
assert doc.level_size(1) == (300, 150)
half = imaging.Renderer(doc.render_cache).render_level(doc, 1)
assert half.size == (300, 150)
```

In C a view is a `BkImgView` handle and a cache a `BkImgCache` handle; settings are JSON text, as the Python dict
writes them, and a wait lets go of the view while it waits, so another thread can cancel it:

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgDoc *doc = NULL;
    bk_img_doc_new(600, 300, BK_IMG_DEPTH_U8, &doc);
    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *red = NULL;
    bk_img_raster_new(300, 300, &rgba, &red);
    float c[4] = {1.0f, 0.0f, 0.0f, 1.0f};
    bk_img_raster_fill(red, c);
    BkImgNewLayer place = {0, 0, "red", 3};
    uint64_t id = 0;
    bk_img_doc_add_pixels(doc, &place, red, 0, 0, &id);
    BkImgCache *cache = NULL;
    bk_img_doc_cache(doc, &cache); /* the document's tools' cache, shared with the view */
    BkImgView *view = NULL;
    int ok = bk_img_view_new(400, 300, 2.0, &view) == BK_OK;
    bk_img_view_set_cache(view, cache);
    bk_img_view_fit(view, doc);
    double zoom = 0;
    int64_t ox = 0, oy = 0;
    bk_img_view_zoom(view, &zoom);
    bk_img_view_origin(view, &ox, &oy);
    ok = ok && zoom == 1.0 / 3.0 && ox == 0 && oy == 50;
    BkImgRaster *shown = NULL;
    ok = ok && bk_img_view_render(view, doc, &shown) == BK_OK;
    uint8_t px[4] = {0};
    BkImgRect one = {100, 150, 1, 1};
    ok = ok && bk_img_raster_read(shown, &one, &rgba, px, 4, 4) == BK_OK;
    ok = ok && px[0] == 255 && px[1] == 0 && px[2] == 0 && px[3] == 255; /* the red half */
    const double anchor[2] = {50, 50};
    bk_img_view_set_zoom(view, 4, anchor);
    const char *s = "{\"grid\": {\"spacing\": 16, \"subdivisions\": 4}}";
    ok = ok && bk_img_view_set_settings(view, s, strlen(s)) == BK_OK;
    const char *g = "[{\"vertical\": 300}]"; /* guides are the document's */
    ok = ok && bk_img_doc_set_guides(doc, g, strlen(g)) == BK_OK;
    ok = ok && bk_img_view_update(view, doc) == BK_OK; /* returns at once */
    uint32_t state = BK_IMG_VIEW_WORKING;
    while (state == BK_IMG_VIEW_WORKING && bk_img_view_wait(view, 5, &state) == BK_OK) {
        uint64_t done = 0, total = 0;
        bk_img_view_progress(view, &done, &total); /* chunks drawn of the chunks to draw */
    }
    ok = ok && state == BK_IMG_VIEW_CURRENT;
    bk_img_raster_free(shown);
    bk_img_view_free(view);
    bk_img_cache_free(cache);
    bk_img_raster_free(red);
    bk_img_doc_free(doc);
    return ok ? 0 : 1;
}
```

A view can turn and mirror (`set_rotation(degrees)`, about its centre; `set_flip(true)`, left to right): the chunks
are drawn unturned and the view samples them, exact at quarter turns and bilinear otherwise, and `to_canvas` /
`to_screen` follow. Its **overlay** (`set_overlay`) is a list of `Overlay` shapes in canvas coordinates drawn over
everything at a fixed size on the screen: lines (marching ants, one colour, or black on white), ellipses, handles,
and shading outside a polygon. The tool controller sets it as its gestures go.

## The tool controller

`imaging::doc::tools::Tools` turns pointer, pen, wheel and key events in a view's logical pixels into commands on
a `History` and changes of the `View`, headless: it is what an editor's canvas runs on. It holds neither: each
call takes the history and the view the events happened in. Each gesture makes at most one history step (a brush
stroke, a fill, a move, a selection, a crop, a free transform), named after what it did; `poll` gives what the app
should know (`ToolEvent`: steps made, the status bar's contents, the cursor, a colour picked, text wanted, ...),
and the overlay goes on the view.

The tools: move, marquee, lasso, magic wand, pan, zoom, rotate view, crop, **brush**, **eraser**, **eyedropper**,
**paint bucket**, **gradient** and **text**, with free transform as a command (primary+T). The brush and eraser
paint live: each event's points are painted at once, so a view redraws only the chunks over them, and the stroke
is one step on release. A pen's pressure goes through `PenOptions::pressure`, a monotone curve of up to 8
points; its eraser end is the eraser while it is used. The pointer's path goes through a stabiliser (a string
`BrushOptions::smoothing` logical pixels long pulled by the pointer) and curves between its points, with one point
of lag, depending on the events alone, so a recorded stroke plays back to the same pixels. A gradient stays open
once drawn, its two ends handles to drag, until Enter (or a press elsewhere, or another tool) keeps it. The text
tool asks the app for text (`ToolEvent::TextWanted`: a click away from text for point text there, a drag for area
text in the box dragged, a click on a text layer for its text) and takes it with `set_text`, or with
`set_rich_text` for styled text (0.36), starting from `wanted_rich_text`: the layer's rich text, or for a new layer
no text under the style the options give; the editor app asks with its Text dialog. Options and presets have a text
form (`ToolSettings::to_text`); `commands` lists the commands with their shortcuts (B brush, E eraser, I
eyedropper, G fill and gradient, T text, [ and ] the brush's size, X and D the colours, number keys the opacity,
...) and `install` adds them to a `Ui`.

```rust
use brightkiln::actions::Mods;
use brightkiln::imaging::doc::tools::{Device, Input, Sample, Tool, ToolEvent, Tools};
use brightkiln::imaging::doc::{Document, History, Layer, View};
use brightkiln::imaging::{Depth, PixelFormat, Raster};

let mut doc = Document::new(200, 150, Depth::U8).unwrap();
let mut paper = Raster::new(200, 150, PixelFormat::RGBA8).unwrap();
paper.fill([1.0, 1.0, 1.0, 1.0]);
let id = doc.push(Layer::pixels("paper", paper)).unwrap();
let mut h = History::new(doc, Default::default());
let mut view = View::new(400, 300, 1.0).unwrap();
view.set_cache(h.render_cache().clone());
view.fit(h.document()); // 200%
view.set_rotation(30.0).unwrap(); // turned: the tools follow the view's mapping
let mut tools = Tools::new();
tools.set_layer(Some(id));
let n = Mods::NONE;

// a pen stroke: painted as the pen moves, one "brush" step when it lifts
tools.set_tool(Tool::Brush);
tools.set_foreground([0.8, 0.1, 0.1, 1.0]).unwrap();
let p = |x: f64, y: f64, t: f64, pressure: f32| {
    let s = view.to_screen(x, y);
    Sample { pressure, ..Sample::at(s.0, s.1, t) }
};
let (a, b, c) = (p(20.0, 20.0, 0.0, 0.3), p(80.0, 50.0, 0.1, 0.9), p(140.0, 40.0, 0.2, 0.6));
tools.event(&mut h, &mut view, &Input::Down { pointer: 1, device: Device::Pen, button: Default::default(), at: a, mods: n }).unwrap();
tools.event(&mut h, &mut view, &Input::Move { pointer: 1, device: Device::Pen, buttons: 1, samples: vec![b, c], mods: n }).unwrap();
tools.event(&mut h, &mut view, &Input::Up { pointer: 1, button: Default::default(), at: c, mods: n }).unwrap();
assert_eq!(h.undo_name(), Some("brush"));
let steps: Vec<ToolEvent> = std::iter::from_fn(|| tools.poll()).collect();
assert!(steps.contains(&ToolEvent::StepMade("brush".into())));

// the eyedropper picks the colour back
tools.set_tool(Tool::Eyedropper);
let s = view.to_screen(80.5, 50.5);
tools.event(&mut h, &mut view, &Input::press(s.0, s.1, 1.0, n)).unwrap();
tools.event(&mut h, &mut view, &Input::release(s.0, s.1, 1.1, n)).unwrap();
assert!(std::iter::from_fn(|| tools.poll())
    .any(|e| e == ToolEvent::ColorPicked { color: [204, 26, 26, 255], background: false }));

// a gradient: drawn as it is dragged, kept by Enter
tools.set_tool(Tool::Gradient);
let (g0, g1) = (view.to_screen(0.0, 140.0), view.to_screen(200.0, 140.0));
tools.event(&mut h, &mut view, &Input::press(g0.0, g0.1, 2.0, n)).unwrap();
tools.event(&mut h, &mut view, &Input::drag(g1.0, g1.1, 2.1, true, n)).unwrap();
tools.event(&mut h, &mut view, &Input::release(g1.0, g1.1, 2.2, n)).unwrap();
assert!(tools.busy() && tools.gradient_ends().is_some()); // its ends can be dragged now
tools.event(&mut h, &mut view, &Input::key(brightkiln::keys::BK_K_RETURN, true, n)).unwrap();
assert_eq!(h.undo_name(), Some("gradient"));

// text: the tool asks, the app answers
tools.set_tool(Tool::Text);
let t = view.to_screen(30.0, 90.0);
tools.event(&mut h, &mut view, &Input::press(t.0, t.1, 3.0, n)).unwrap();
tools.event(&mut h, &mut view, &Input::release(t.0, t.1, 3.1, n)).unwrap();
assert!(std::iter::from_fn(|| tools.poll()).any(|e| matches!(e, ToolEvent::TextWanted { layer: None, .. })));
tools.set_text(&mut h, &mut view, "Hello").unwrap();
assert_eq!(h.undo_name(), Some("add text"));
// styled (0.36): the layer's rich text, with a bold word
let mut rich = tools.wanted_rich_text(&h).unwrap();
rich.push_span(0..2, brightkiln::text::Style::from_css("font-weight: bold").unwrap()).unwrap();
tools.set_rich_text(&mut h, &mut view, &rich).unwrap();
assert_eq!(h.undo_name(), Some("edit text"));

// the view shows the document; while a free transform is open, `tools.shown(&h)` is its preview
view.update(tools.shown(&h));
view.wait();
```

From Python, `imaging.Tools()` takes the document and the view in each call; events are `imaging.ToolEvent`s:

```python
from brightkiln import imaging

doc = imaging.Document.new(200, 150)
paper = imaging.Raster.new(200, 150)
paper.fill((1, 1, 1, 1))
layer = doc.add_pixels(paper, name="paper")
doc.history_on()
with imaging.View(400, 300) as view, imaging.Tools() as tools:
    view.cache = doc.render_cache
    view.fit(doc)
    view.rotation = 30
    tools.layer = layer
    tools.set_tool(doc, view, "brush")
    tools.foreground = (0.8, 0.1, 0.1, 1)
    a, b, c = view.to_screen(20, 20), view.to_screen(80, 50), view.to_screen(140, 40)
    tools.press(doc, view, *a, time=0.0, device="pen", pressure=0.3)
    tools.move(doc, view, [(*b, 0.1, 0.9), (*c, 0.2, 0.6)], device="pen")
    tools.release(doc, view, *c, time=0.2)
    assert [e.text for e in tools.events() if e.kind == "step_made"] == ["brush"]
    tools.set_tool(doc, view, "eyedropper")
    s = view.to_screen(80.5, 50.5)
    tools.press(doc, view, *s, time=1.0)
    tools.release(doc, view, *s, time=1.1)
    picked = [e for e in tools.events() if e.kind == "color_picked"]
    assert picked[0].color == (204, 26, 26, 255)
    tools.set_tool(doc, view, "text")
    t = view.to_screen(30, 90)
    tools.press(doc, view, *t, time=3.0)
    tools.release(doc, view, *t, time=3.1)
    assert any(e.kind == "text_wanted" for e in tools.events())
    tools.set_text(doc, view, "Hello")
    rich = tools.wanted_rich_text(doc)              # styled (0.36): the layer's rich text, with a bold word
    rich.push_span(0, 2, "font-weight: bold")
    tools.set_rich_text(doc, view, rich)
    assert doc.history.undo_steps == 3
    assert "brush.size = 20" in tools.options
    tools.update_view(doc, view)
    view.wait()
```

In C the controller is a `BkImgTools` handle; an event is a `BkImgToolInput` (its samples an array), and the events
come back from `bk_img_tools_poll` as `BkImgToolEvent`s:

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

static int send(BkImgTools *t, BkImgDoc *d, BkImgView *v, uint32_t kind, uint32_t device, double x, double y,
                double time, float pressure) {
    BkImgToolSample s = {x, y, time, pressure, {0, 0}};
    BkImgToolInput e;
    memset(&e, 0, sizeof e);
    e.kind = kind;
    e.pointer = 1;
    e.device = device;
    e.buttons = 1;
    e.samples = &s;
    e.sample_count = 1;
    return bk_img_tools_event(t, d, v, &e);
}

int main(void) {
    BkImgDoc *doc = NULL;
    bk_img_doc_new(200, 150, BK_IMG_DEPTH_U8, &doc);
    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *paper = NULL;
    bk_img_raster_new(200, 150, &rgba, &paper);
    float white[4] = {1, 1, 1, 1};
    bk_img_raster_fill(paper, white);
    BkImgNewLayer place = {0, 0, "paper", 5};
    uint64_t id = 0;
    bk_img_doc_add_pixels(doc, &place, paper, 0, 0, &id);
    BkImgHistoryLimits limits = {1u << 30, 100};
    bk_img_doc_history_on(doc, &limits); /* the tools need the history on */
    BkImgView *view = NULL;
    bk_img_view_new(400, 300, 1.0, &view);
    bk_img_view_fit(view, doc);
    bk_img_view_set_rotation(view, 30.0);
    BkImgTools *tools = NULL;
    int ok = bk_img_tools_new(&tools) == BK_OK;
    bk_img_tools_set_layer(tools, id);
    bk_img_tools_set_tool(tools, doc, view, BK_IMG_TOOL_BRUSH);
    float red[4] = {0.8f, 0.1f, 0.1f, 1.0f};
    bk_img_tools_set_colors(tools, red, NULL);
    double x0, y0, x1, y1;
    bk_img_view_to_screen(view, 20, 20, &x0, &y0);
    bk_img_view_to_screen(view, 140, 40, &x1, &y1);
    ok = ok && send(tools, doc, view, BK_IMG_INPUT_DOWN, BK_IMG_DEVICE_PEN, x0, y0, 0.0, 0.3f) == BK_OK;
    ok = ok && send(tools, doc, view, BK_IMG_INPUT_MOVE, BK_IMG_DEVICE_PEN, x1, y1, 0.1, 0.9f) == BK_OK;
    ok = ok && send(tools, doc, view, BK_IMG_INPUT_UP, BK_IMG_DEVICE_PEN, x1, y1, 0.2, 0.9f) == BK_OK;
    int steps = 0;
    BkImgToolEvent ev;
    while (bk_img_tools_poll(tools, &ev) == 1) {
        if (ev.kind == BK_IMG_TOOL_EVENT_STEP_MADE && ev.text_len == 5 && memcmp(ev.text, "brush", 5) == 0) {
            steps++;
        }
    }
    ok = ok && steps == 1;
    /* the overlay the tools set (the brush's outline at the pointer), as JSON */
    uint8_t *shapes = NULL;
    size_t len = 0;
    ok = ok && bk_img_view_overlay(view, &shapes, &len) == BK_OK && len > 2;
    bk_buffer_free(shapes, len);
    ok = ok && bk_img_tools_update_view(tools, doc, view) == BK_OK;
    uint32_t state = 0;
    bk_img_view_wait(view, -1, &state);
    ok = ok && state == BK_IMG_VIEW_CURRENT;
    bk_img_tools_free(tools);
    bk_img_view_free(view);
    bk_img_raster_free(paper);
    bk_img_doc_free(doc);
    return ok ? 0 : 1;
}
```

## Guides, rulers and snapping

**Guides** are lines across the canvas at a position, vertical or horizontal, kept in the document
(`Document::guides`, `set_guides`; in a history `History::set_guides`, a step named `"guides"`). They change no
pixel and mark no tile. Crops and canvas sizes move them with the canvas, image sizes scale them, and quarter turns
and mirrors map them (a vertical guide becomes horizontal when the size swaps); a turn by any other angle leaves
them where they are. Each of these is undone with the guides put back exactly. A document holds at most 4096 guides,
each within 1e9 pixels of the canvas's origin. `.bkimage` files keep them (version 4, a `GUID` chunk), PSD files
too (to 1/32 pixel, image resource 1032, with a warning when that rounds one), OpenRaster files do not (a warning).
Every view of the document draws them: `View::update` takes them with the rest.

A view's **rulers** run along its top edge (canvas x) and left edge (canvas y). `View::ruler_marks(doc, vertical,
units)` gives their marks for the view as it is: where each falls on the screen (`at`, logical pixels from the
view's edge), the length it stands for (`value`), and for major marks their number (`label`). Major marks are
1, 2 or 5 times a power of ten apart, the smallest such step at least 64 logical pixels long; minor marks divide
each step into 10, 5, 4 or 2 while they stay 6 apart. `RulerUnits` are pixels (whole pixels only), inches,
centimetres and millimetres, from the document's density, or 72 pixels per inch without one. A turned view's
rulers have no marks (its canvas axes do not run along its edges). The view gives the marks; the app draws them,
with its own text.

The tool controller drags guides: the move tool drags one from where it is, and `Tools::guide_from_ruler` starts a
new one where a ruler was pressed (the app calls it from its ruler's press, then sends the moves and the release
as usual). A guide moves on whole pixels, live, in a step held open (`"move guide"`, `"add guide"`); dropped
outside the view it goes (`"remove guide"`), and a new one released outside is not made. With
`GeneralOptions::snap` on (off by default; the editor app turns it on), what is dragged snaps when it comes within
`snap_distance` logical pixels (6 by default) of a guide (`snap_to_guides`) or of the canvas's edges and centre
(`snap_to_canvas`): a marquee's corners, a crop box's corners, edges and middle, a free transform's box when it
moves (its bounds) and its handles when it is upright, a moved layer's edges and middle, a guide (to the canvas
only). A move held to an axis by Shift does not snap.

An options bar's fields go through numbers: `Tools::transform_numbers` gives an open free transform's box as its
centre, width, height (negative when mirrored) and angle (`TransformNumbers`), and `set_transform_numbers` sets
it to that rectangle; `set_crop_box` opens or replaces a crop box of a size and turn. `CropOptions::ratio` holds a
width to height ratio that new crop boxes and their handles keep (`crop.ratio = 3:2` in the options text).
`Tools::sample_once` makes the next press sample a colour for the app (`ToolEvent::Sampled`) without changing
the tools' colours: a colour panel's eyedropper button.

```rust
use brightkiln::actions::Mods;
use brightkiln::imaging::doc::tools::{Input, Tool, ToolEvent, ToolSettings, Tools, TransformNumbers};
use brightkiln::imaging::doc::{Document, Guide, History, Layer, Parts, RulerUnits, View};
use brightkiln::imaging::{Depth, PixelFormat, Raster};
use brightkiln::Rect;

let mut doc = Document::new(120, 90, Depth::U8).unwrap();
let card = Raster::from_bytes(40, 30, PixelFormat::RGBA8, &[255, 51, 26, 255].repeat(1200)).unwrap();
let card = doc.push(Layer::pixels_at("card", card, 20, 20)).unwrap();
let mut h = History::new(doc, Default::default());
h.set_guides(vec![Guide::Vertical(30.0), Guide::Horizontal(10.5)]).unwrap();
h.crop(Rect { x: 10, y: 5, w: 100, h: 80 }, false).unwrap(); // the guides move with the canvas
assert_eq!(h.document().guides(), &[Guide::Vertical(20.0), Guide::Horizontal(5.5)]);
h.undo().unwrap();

// the rulers of a view at 200%, the canvas's corner 30 logical pixels in
let mut view = View::new(480, 360, 1.0).unwrap();
view.update(h.document());
view.set_zoom(2.0, None).unwrap();
view.set_origin(30, 30);
let top = view.ruler_marks(h.document(), false, RulerUnits::Pixels);
let numbers: Vec<_> = top.iter().filter(|m| m.major).map(|m| (m.at, m.label.clone().unwrap())).collect();
assert_eq!(&numbers[..3], [(30.0, "0".to_string()), (130.0, "50".into()), (230.0, "100".into())]);

// a guide out of the left ruler, let go near the canvas's centre: it snaps there
let mut tools = Tools::new();
tools.set_settings(ToolSettings::from_text("brightkiln tools 1\ngeneral.snap = true\n").unwrap()).unwrap();
let n = Mods::NONE;
tools.guide_from_ruler(&mut h, &mut view, 0, true, (10.0, 100.0)).unwrap();
let p = view.to_screen(61.5, 35.0);
tools.event(&mut h, &mut view, &Input::drag(p.0, p.1, 0.1, true, n)).unwrap();
tools.event(&mut h, &mut view, &Input::release(p.0, p.1, 0.2, n)).unwrap();
assert_eq!(h.document().guides()[2], Guide::Vertical(60.0));
assert!(std::iter::from_fn(|| tools.poll()).any(|e| e == ToolEvent::StepMade("add guide".into())));

// a free transform set by numbers: a quarter turn
tools.set_layer(Some(card));
tools.run_command(&mut h, &mut view, "edit.free_transform").unwrap();
let box0 = tools.transform_numbers().unwrap();
assert_eq!((box0.x, box0.y, box0.width, box0.height), (40.0, 35.0, 40.0, 30.0));
tools.set_transform_numbers(&mut h, &mut view, TransformNumbers::new(40.0, 35.0, 40.0, 30.0, 90.0)).unwrap();
tools.finish(&mut h, &mut view);
let b = h.document().content_bounds(card, Parts::Both).unwrap().unwrap();
assert_eq!((b.x, b.y, b.w, b.h), (25, 15, 30, 40));

// a colour sampled for the app: the next press
tools.set_tool(Tool::Brush);
tools.sample_once(&mut h, &mut view);
let p = view.to_screen(30.5, 30.5);
tools.event(&mut h, &mut view, &Input::press(p.0, p.1, 1.0, n)).unwrap();
let sampled = std::iter::from_fn(|| tools.poll()).find_map(|e| match e {
    ToolEvent::Sampled(c) => Some(c),
    _ => None,
});
assert_eq!(sampled, Some([255, 51, 26, 255]));
```

From Python, `Document.guides` is a list of `{"vertical": x}` and `{"horizontal": y}` dicts (set it to such a list,
or to `("vertical", x)` pairs), `View.ruler_marks(doc, vertical=False, units="pixels")` gives `RulerMark` tuples,
and `Tools` has `guide_from_ruler`, `transform_numbers` (a `TransformNumbers` tuple), `set_transform_numbers`,
`set_crop_box`, `sample_once` and `sampling`:

```python
from brightkiln import imaging

doc = imaging.Document.new(120, 90)
card = doc.add_pixels(imaging.Raster.from_bytes(40, 30, imaging.RGBA8, bytes((255, 51, 26, 255)) * 1200),
                      name="card", x=20, y=20)
doc.history_on()
doc.guides = [{"vertical": 30}, ("horizontal", 10.5)]
doc.crop(10, 5, 100, 80)
assert doc.guides == [{"vertical": 20.0}, {"horizontal": 5.5}]
doc.undo()
with imaging.View(480, 360) as view:
    view.update(doc)
    view.set_zoom(2)
    view.origin = (30, 30)
    numbers = [(m.at, m.label) for m in view.ruler_marks(doc) if m.major]
    assert numbers[:3] == [(30.0, "0"), (130.0, "50"), (230.0, "100")]
    with imaging.Tools() as tools:
        tools.options = "brightkiln tools 1\ngeneral.snap = true\n"
        tools.guide_from_ruler(doc, view, True, (10, 100))
        x, y = view.to_screen(61.5, 35)
        tools.move(doc, view, (x, y, 0.1))
        tools.release(doc, view, x, y, 0.2)
        assert doc.guides[2] == {"vertical": 60.0}
        tools.layer = card
        tools.run_command(doc, view, "edit.free_transform")
        assert tools.transform_numbers[:4] == (40.0, 35.0, 40.0, 30.0)
        tools.set_transform_numbers(doc, view, 40, 35, 40, 30, angle=90)
        tools.finish(doc, view)
        tools.sample_once(doc, view)
        x, y = view.to_screen(30.5, 30.5)
        tools.press(doc, view, x, y, 1.0)
        assert [e.color for e in tools.events() if e.kind == "sampled"] == [(255, 51, 26, 255)]
```

In C the guides are JSON text, as Python's list writes them (`bk_img_doc_guides` gives a buffer to free,
`bk_img_doc_set_guides` takes one); `bk_img_view_ruler_marks` fills `BkImgRulerMark`s (`BK_IMG_RULER_*` units, the
label a NUL-terminated string); `bk_img_tools_guide_from_ruler`, `_transform_numbers` and
`_set_transform_numbers` (`BkImgTransformNumbers`), `_set_crop_box` (five doubles, as `_crop_box` gives them),
`_sample_once` and `_sampling` (a `BK_IMG_TOOL_EVENT_SAMPLED` event) are the tools' calls:

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgDoc *doc = NULL;
    bk_img_doc_new(120, 90, BK_IMG_DEPTH_U8, &doc);
    BkImgHistoryLimits limits = {1 << 30, 100};
    bk_img_doc_history_on(doc, &limits);
    const char *g = "[{\"vertical\": 30}, {\"horizontal\": 10.5}]";
    int ok = bk_img_doc_set_guides(doc, g, strlen(g)) == BK_OK;
    ok = ok && bk_img_doc_crop(doc, 10, 5, 100, 80, 0) == BK_OK; /* the guides move with the canvas */
    uint8_t *text = NULL;
    size_t len = 0;
    ok = ok && bk_img_doc_guides(doc, &text, &len) == BK_OK;
    const char *want = "[{\"vertical\": 20.0}, {\"horizontal\": 5.5}]";
    ok = ok && len == strlen(want) && memcmp(text, want, len) == 0;
    bk_buffer_free(text, len);
    ok = ok && bk_img_doc_undo(doc) == 1;
    BkImgView *view = NULL;
    bk_img_view_new(480, 360, 1.0, &view);
    bk_img_view_update(view, doc);
    bk_img_view_set_zoom(view, 2.0, NULL);
    bk_img_view_set_origin(view, 30, 30);
    BkImgRulerMark marks[64];
    size_t n = 0;
    ok = ok && bk_img_view_ruler_marks(view, doc, 0, BK_IMG_RULER_PIXELS, marks, 64, &n) == BK_OK && n > 0;
    int majors = 0;
    for (size_t k = 0; k < n && k < 64; k++) {
        if (marks[k].major && strcmp(marks[k].label, "50") == 0) {
            ok = ok && marks[k].at == 130.0;
            majors++;
        }
    }
    ok = ok && majors == 1;
    BkImgTools *tools = NULL;
    bk_img_tools_new(&tools);
    bk_img_tools_set_tool(tools, doc, view, BK_IMG_TOOL_CROP);
    const double crop[5] = {50, 40, 60, 40, 0};
    ok = ok && bk_img_tools_set_crop_box(tools, doc, view, crop) == BK_OK;
    double got[5] = {0};
    ok = ok && bk_img_tools_crop_box(tools, got) == 1 && got[2] == 60 && got[3] == 40;
    bk_img_tools_finish(tools, doc, view);
    uint32_t w = 0, h = 0;
    bk_img_doc_info(doc, &w, &h, NULL);
    ok = ok && w == 60 && h == 40;
    bk_img_tools_free(tools);
    bk_img_view_free(view);
    bk_img_doc_free(doc);
    return ok ? 0 : 1;
}
```

## Colour

A document's colours mean something only through its **working profile**: the profile its metadata holds (an
opened image's ICC profile or PNG colour chunks), sRGB when it holds none (`Document::profile`,
`bk_img_doc_profile`, `imaging.Document.profile`). A grey profile stands as an RGB profile of its curve with
sRGB's primaries. A profile brightkiln cannot apply (lookup tables, CMYK) is kept in the metadata as it is, and
`profile` fails for it. Profiles and transforms themselves are covered in the [imaging guide](imaging.md#colour-management).

- **Assigning** a profile (`assign_profile`, a step `"assign profile"`) keeps the pixels' values and changes the
  colours they mean, as an image opened with the wrong profile is put right. It marks no canvas tile (views keep
  their chunks under the new profile's key), except in a document drawn in linear light.
- **Converting** (`convert_profile`, a step `"convert to profile"`) keeps the colours and changes the values: every
  pixel layer and every text layer's colour goes through the transform from the working profile to the new one,
  which is then assigned. Masks are coverage and adjustment layers' settings are left alone; each layer is converted
  on its own, so where layers blend the result can differ from converting the flattened image, as in every editor.
- **Loading** keeps a file's profile (`LoadOptions::profile` converts what is loaded instead); **exporting** writes
  the working profile's values with that profile embedded (`ExportOptions::profile` and
  `LayerExportOptions::profile` convert the flattened image and embed the target).
- **Linear light** (`set_linear_light`, a step `"linear light"`; [above](#linear-light)) composites the layers,
  and paints and resamples, in the working profile's linear values.

**The display profile.** A canvas view shows the stored values as they are unless it is given the monitor's profile
(`View::set_display_profile`, `bk_img_view_set_display_profile`, `imaging.View.display_profile`): then each chunk
is converted from the document's working profile to it before it goes on the checkerboard, so a Display P3
document looks right on an sRGB screen and the other way round. The view's own colours (checkerboard, grids,
outlines, overlays) are not converted. `View::display_color` gives the 8-bit colour a swatch of a document colour
should show (the colour picker's swatches, the eyedropper's sample); a colour picker draws its square, strips and
swatches through a transform (`Ui::set_color_picker_display`, `bk_ui_set_color_picker_display`,
`Ui.set_color_picker_display`) while its colour and fields stay the stored codes.

The app passes the profile, and a brightkiln window knows it (0.36): `Display::pixel_profile` and
`GpuDisplay::pixel_profile` (`bk_display_pixel_profile`, `bk_gpu_window_pixel_profile`; `get_pixel_profile` in Python)
give the profile that window's pixels are shown in on the screen it is on. It changes when the window goes to another
monitor or the user picks another profile, so ask now and then, as the editor app does. `monitor_profile` gives any
monitor's as ICC bytes. For a window of another library, what to pass depends on how it shows its pixels. On a Mac:

- A **GPU window** (wgpu 30 on Metal): the surface is configured with an sRGB colour space, which wgpu applies by
  setting the `CAMetalLayer`'s `colorspace` to nil, and Apple documents nil as "the rendered content isn't
  color-matched": the pixels go to the screen as they are. Pass the screen's own profile
  (`CGDisplayCopyColorSpace` with `CGColorSpaceCopyICCData`, which is what `pixel_profile` gives for a GPU window).
- A **software window** (softbuffer 0.4.6; the editor app's own): each frame is a `CGImage` in `CGColorSpaceCreateDeviceRGB()`, which
  current macOS treats as sRGB and colour-matches to the screen. Pass sRGB as the display profile, as `pixel_profile` does (a document
  in another working profile is then converted to sRGB and macOS does the rest; colours outside sRGB clip), or
  nothing when the document is sRGB itself. Apple does not document how it treats device RGB, so check the app
  against Preview on a wide-gamut screen.

On Windows and Linux the system usually shows a window's pixels as they are: pass the monitor's profile, as for a
Mac GPU window (where Windows 11's automatic colour management is on, it treats them as sRGB: pass sRGB then;
`pixel_profile` gives the monitor's all the same). On X11 the profile is what the desktop's colour manager keeps in the
root window's `_ICC_PROFILE`; on Wayland none is known. A monitor's profile built on lookup tables (some calibrators'
are) cannot be used yet: `pixel_profile` says so, and the editor app shows sRGB, with a note.

```rust
use brightkiln::imaging::color::Profile;
use brightkiln::imaging::doc::{Document, Layer, View};
use brightkiln::imaging::{Depth, PixelFormat, Raster};

let mut d = Document::new(64, 64, Depth::U8).unwrap();
d.push(Layer::pixels("red", Raster::from_bytes(1, 1, PixelFormat::RGBA8, &[255, 0, 0, 255]).unwrap())).unwrap();
assert_eq!(d.profile().unwrap(), Profile::srgb());
d.convert_profile(&Profile::display_p3(), 0).unwrap(); // the same red, as Display P3 codes
assert_eq!(d.flatten(&Default::default()).unwrap().to_bytes()[..4], [234, 51, 35, 255]);

let mut v = View::new(64, 64, 1.0).unwrap();
v.set_display_profile(Some(Profile::srgb())); // an sRGB screen: shown as sRGB red again
assert_eq!(v.display_color(&d, [234, 51, 35, 255]), [255, 0, 0, 255]);
d.set_linear_light(true);
assert!(d.linear_light());
```

```python
from brightkiln import imaging

d = imaging.Document.new(64, 64, 8)
d.add_pixels(imaging.Raster.from_bytes(1, 1, imaging.RGBA8, bytes([255, 0, 0, 255])))
assert d.profile == imaging.Profile.srgb()
d.convert_profile(imaging.Profile.display_p3())
assert d.flatten().tobytes()[:4] == bytes([234, 51, 35, 255])

with imaging.View(64, 64) as v:
    v.display_profile = imaging.Profile.srgb()
    assert v.display_color(d, (234, 51, 35, 255)) == (255, 0, 0, 255)
d.linear_light = True
assert d.linear_light
```

```c
#include <stdint.h>
#include "brightkiln.h"

int main(void) {
    BkImgDoc *d = NULL;
    if (bk_img_doc_new(64, 64, BK_IMG_DEPTH_U8, &d) != BK_OK) return 1;
    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    uint8_t red[4] = {255, 0, 0, 255};
    BkImgRaster *r = NULL;
    if (bk_img_raster_from_bytes(1, 1, &rgba, red, 4, 0, &r) != BK_OK) return 1;
    BkImgNewLayer place = {0, 0, NULL, 0};
    uint64_t id = 0;
    if (bk_img_doc_add_pixels(d, &place, r, 0, 0, &id) != BK_OK) return 1;

    BkImgProfile *srgb = NULL, *p3 = NULL;
    if (bk_img_profile_builtin("srgb", 4, &srgb) != BK_OK) return 1;
    if (bk_img_profile_builtin("display_p3", 10, &p3) != BK_OK) return 1;
    if (bk_img_doc_convert_profile(d, p3) != BK_OK) return 1;

    BkImgView *v = NULL;
    if (bk_img_view_new(64, 64, 1.0, &v) != BK_OK) return 1;
    if (bk_img_view_set_display_profile(v, srgb) != BK_OK) return 1;
    uint16_t codes[4] = {234, 51, 35, 255};
    uint8_t shown[4];
    if (bk_img_view_display_color(v, d, codes, shown) != BK_OK) return 1;
    if (bk_img_doc_set_linear_light(d, 1) != BK_OK) return 1;
    int ok = shown[0] == 255 && shown[1] == 0 && bk_img_doc_linear_light(d) == 1;

    bk_img_view_free(v);
    bk_img_profile_free(p3);
    bk_img_profile_free(srgb);
    bk_img_raster_free(r);
    bk_img_doc_free(d);
    return ok ? 0 : 1;
}
```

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
| a mask | multiplied into its layer's alpha (rounded, so drawn pixels may differ by about one level; the stored colour of nearly clear pixels by more, which does not show); a group with a mask is drawn into one layer first |
| a clipped run | the base and the layers clipped to it drawn into one layer, with the base's blend mode and opacity |
| an adjustment layer, a pass-through group with a mask or an opacity below 1, a blend mode OpenRaster lacks | the layer and everything below it in its isolated stack drawn into one layer at the bottom of that stack |
| Add | `svg:plus` where that is exact (the layer at opacity 1, fully opaque, over pixels fully opaque); else baked as the row above |
| a hidden layer caught in one of these | kept, hidden, just above the layer baked |
| a hidden adjustment layer, a disabled mask, clipping that changes nothing | left out |

There are no private attributes: `.bkimage` is the format that keeps everything (guides are left out, with a
warning). Reading, an `auto` stack's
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
stores pixels as they are shown) and XMP; IPTC data is left out with a warning. The guides come from the grid and
guides resource (1032, positions in 1/32 pixel) and go back into it (a guide off that grid is rounded to it, with a
warning).

Blocks that change nothing drawn and have no place in a document (layer ids, sheet colours, the layer's
selection and timeline settings, slices, print settings, ...) are skipped without a warning. `strict`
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
| `HEAD` | first: format version (`u16`: 1, 3 when it is drawn in linear light, 4 when it has guides, 5 when the document holds a text layer; 0.34 wrote 2 for text layers), 2 zero bytes, width and height (`u32`), depth (8 or 16), 3 zero bytes |
| `MANI` | the manifest: JSON, laid out one value per line, with `format` (`"brightkiln_image"`), `version`, the size and depth, `next_id`, `linear_light` (`true`, only in version 3), `meta` (every metadata field, its byte strings as blob numbers), `rasters` (each raster's `[width, height]`) and `layers` (the tree: each layer's `id`, `name`, `visible`, `locked`, `opacity`, `blend`, `clip`, optional `mask` and one of `pixels`, `group`, `adjustment` (the step in the pipeline text form) or `text` (its `text`, its `fonts`: `[{"family": name, "builtin": "bk_sans"}]` or `{"family": name, "blob": n, "face": f}`, and the settings that are not their defaults: `style` (the root style's CSS), `spans` (`[{"start", "end", "style"}]`), `frame` (`"point"` or `{"area": {"width", "height"}}`), `align`, `placement` as six numbers, `antialias`; versions 2 to 4 held one `font` and `size`, `color` and `line_spacing` instead)) |
| `PREV` | optional: the flattened document as an 8-bit RGBA PNG, kept right after the manifest so browsers read nothing more |
| `BLOB` | a byte string (ICC profile, EXIF, kept PNG chunks and JPEG segments, a text layer's font file, each font once): its number (`u32`), then the bytes |
| `TILE` | one 256-pixel tile of one raster: the raster's number and the tile's (`u32`, row by row), the scheme (1), 3 zero bytes, then the tile's rows, each after a PNG filter byte, compressed with raw DEFLATE; samples are little-endian; tiles all zero are left out |
| `SELN` | optional, only when the document has a selection (even an empty one): for each of its tiles that is not all zero, the tile's number and its length (`u32`), then the tile as a `TILE` holds it from the scheme byte on; a reader that does not know it skips it with a warning |
| `GUID` | only when the document has guides (version 4): their count (`u32`), then for each its direction (`u8`: 0 vertical, 1 horizontal) and position (`f64`) |
| `END ` | last, empty |

Rasters are numbered as the manifest meets them, depth first: a pixel layer's pixels (RGBA at the document's
depth), then its mask (grey); a text layer's pixels are not stored (they are drawn again on reading). A file is
version 1, as every brightkiln of 0.34 before text layers reads it, unless it is drawn in linear light (version 3),
has guides (version 4) or holds a text layer (version 5, rich text; 0.34 wrote version 2, which reads as above). A reader refuses a newer version, a required chunk it does not know, or a manifest
with keys it does not know, saying the file was made by a newer brightkiln; it skips optional chunks it does not
know with a warning. A file whose manifest is wrong gives an error with the line, column and key.

## The image browser

The browser is how a user finds pictures: folders listed and sorted, details and thumbnails made on worker threads
and kept in caches, the places to start from, and the **open and save dialogs** and a **browser panel** built from
these parts. It lives in `brightkiln::imaging::browse` (Rust), `bk_img_folder_*`, `bk_img_infos_*`,
`bk_img_thumbnailer_*`, `bk_img_disk_cache_*`, `bk_img_file_dialog_*` and `bk_img_browser_*` (C,
[C API](c-api.md#imaging)) and `brightkiln.browse` (Python, [reference](reference.md#browse)). It needs no window:
the model is plain data your app shows its own way, and the dialogs are `ui` widgets that a headless `Ui` drives as
well as a window does. Nothing waits on a worker: you poll for answers each frame, as you poll the UI's events.

### Folders

A **listing** reads a folder once (one `read_dir`) and keeps its entries in order: folders first by default, then
by name in natural order (`IMG_2` before `IMG_10`), by size, date, kind or dimensions, up or down. The default
filter shows the files brightkiln can open (images and documents, by extension); `Filter::Images`, `Documents`,
`All` or a list of extensions (`"png,jpg"` in the text) choose others, and hidden files are left out unless asked.
Each entry has a **key**, a number made from its name, that stays the same while the order changes and while the
folder is watched, so an app keys its rows, its details and its thumbnails by it.

A **watcher** reads the folder again, on a thread of its own, as soon as the system says that something changed there
(kqueue, inotify or `ReadDirectoryChangesW`), and gives what changed: entries added, removed, changed (written again: their details
and thumbnails are stale) and the folder becoming unreadable or readable again. Applying the changes keeps every
other entry's key. F5 in the dialogs and `refresh` read it at once. Systems do not tell everything: changes made
by other computers on a network drive may go untold, so the folder is also read every ten seconds, and where that finds
something the system never told, every second from then on (or the interval you give, `watch_ms` in C and Python; zero:
no watching).

**Details** say what a file is without decoding it: `file_info` reads the first bytes (256 KiB at most, more only
when a header runs past them) for the kind (image, `.bkimage`, OpenRaster, PSD), the format, the size as shown
(turned by its EXIF orientation), whether it is animated and how many frames. `Infos` does the same on worker
threads for a whole folder, the rows on screen first (`Priority::Visible`, then `Soon`, then `Later`). Sorting by
dimensions uses the sizes the details gave (by area; an entry without one goes last).

```rust
use brightkiln::imaging::browse::{file_info, Infos, ListOptions, Listing, Priority, SortKey, Watcher};
use brightkiln::imaging::{self, EncodeOptions, PixelFormat, Raster};
use std::collections::HashMap;
use std::time::Duration;

let dir = std::env::temp_dir().join(format!("bk_guide_browse_{}", std::process::id()));
std::fs::create_dir_all(dir.join("old")).unwrap();
for (name, w, h) in [("wide.png", 64, 20), ("tall.png", 8, 40), ("square.png", 32, 32)] {
    let r = Raster::new(w, h, PixelFormat::RGBA8).unwrap();
    imaging::save(dir.join(name), &r, &Default::default(), &EncodeOptions::Png(Default::default())).unwrap();
}
std::fs::write(dir.join("notes.txt"), "not a picture").unwrap();

let mut list = Listing::read(&dir, &ListOptions::default()).unwrap();
let names = |l: &Listing| l.entries().iter().map(|e| e.display_name()).collect::<Vec<_>>();
assert_eq!(names(&list), ["old", "square.png", "tall.png", "wide.png"]); // folders first, no notes.txt

assert_eq!(file_info(dir.join("tall.png"), &Default::default()).unwrap().size(), (8, 40));
let infos = Infos::new(2, Default::default()).unwrap();
for e in &list.entries()[1..] {
    infos.request(e.key, list.path_of(e.key).unwrap(), Priority::Visible);
}
let mut dims = HashMap::new();
while dims.len() < 3 && infos.wait(Duration::from_secs(10)) {
    for (key, info) in infos.poll() {
        dims.insert(key, info.unwrap().size());
    }
}
list.set_sort(SortKey::Dimensions.ascending(), |k| dims.get(&k).copied());
assert_eq!(names(&list), ["old", "tall.png", "square.png", "wide.png"]); // 320, 1024 and 1280 pixels

let watcher = Watcher::new(&list, Duration::from_secs(1));
let key = list.key_of("wide.png".as_ref()).unwrap();
std::fs::rename(dir.join("square.png"), dir.join("box.png")).unwrap();
let applied = list.apply(&watcher.poll_now(), |k| dims.get(&k).copied()); // poll() each frame in an app
assert_eq!((applied.added.len(), applied.removed.len()), (1, 1));
assert_eq!(list.key_of("wide.png".as_ref()), Some(key)); // the others keep their keys
std::fs::remove_dir_all(&dir).unwrap();
```

```python
import os
from brightkiln import browse, imaging

os.makedirs("pics/old")
for name, w, h in (("wide.png", 64, 20), ("tall.png", 8, 40), ("square.png", 32, 32)):
    imaging.save(os.path.join("pics", name), imaging.Raster.new(w, h))

with browse.Folder("pics") as f:                          # Folder("pics", watch=1.0) reads it again each second
    assert [e.name for e in f] == ["old", "square.png", "tall.png", "wide.png"]
    assert browse.file_info("pics/tall.png").size == (8, 40)
    infos = browse.Infos(2)
    for e in f[1:]:
        infos.request(e.key, f.path_of(e.key))
    got = 0
    while got < 3:
        answer = infos.poll()                              # (key, FileInfo or the error) or None
        if answer:
            f.set_dims(answer[0], *answer[1].size)
            got += 1
    f.sort("dimensions")
    assert [e.name for e in f] == ["old", "tall.png", "square.png", "wide.png"]
    os.rename("pics/square.png", "pics/box.png")
    changes = f.refresh()                                  # or poll() each frame while watching
    assert (len(changes.added), len(changes.removed)) == (1, 1)
```

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <sys/stat.h>
#include "brightkiln.h"

int main(void) {
    mkdir("pics", 0777);
    mkdir("pics/old", 0777);
    const char *names[3] = {"pics/wide.png", "pics/tall.png", "pics/square.png"};
    uint32_t sizes[3][2] = {{64, 20}, {8, 40}, {32, 32}};
    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    for (int i = 0; i < 3; i++) {
        BkImgRaster *r = NULL;
        bk_img_raster_new(sizes[i][0], sizes[i][1], &rgba, &r);
        bk_img_save(names[i], strlen(names[i]), r, NULL, NULL, 0, NULL);
        bk_img_raster_free(r);
    }
    BkImgFolder *f = NULL;
    const char *by_dims = "{\"sort\": \"dimensions\"}";
    if (bk_img_folder_open("pics", 4, by_dims, strlen(by_dims), 0, &f) != BK_OK) return 1;
    BkImgInfos *infos = NULL;
    bk_img_infos_new(2, &infos);
    for (size_t i = 1; i < 4; i++) {
        BkImgEntry e;
        char path[256];
        size_t n = 0;
        bk_img_folder_entry(f, i, &e);
        bk_img_folder_path_of(f, e.key, (uint8_t *)path, sizeof path, &n);
        bk_img_infos_request(infos, e.key, path, n, BK_IMG_PRIORITY_VISIBLE);
    }
    for (int got = 0; got < 3 && bk_img_infos_wait(infos, 10000) == 1;) {
        uint64_t key;
        BkImgFileInfo info;
        int32_t status;
        while (bk_img_infos_poll(infos, &key, &info, &status) == 1 && status == BK_OK) {
            bk_img_folder_set_dims(f, key, info.width, info.height); /* sorts again */
            got++;
        }
    }
    BkImgEntry first;
    char name[64];
    size_t n = 0;
    bk_img_folder_entry(f, 1, &first);
    bk_img_folder_name(f, first.key, (uint8_t *)name, sizeof name - 1, &n);
    name[n] = 0;
    int ok = strcmp(name, "tall.png") == 0;
    rename("pics/square.png", "pics/box.png");
    BkImgFolderChanges ch;
    ok = ok && bk_img_folder_refresh(f, &ch) == BK_OK && ch.added == 1 && ch.removed == 1;
    bk_img_infos_free(infos);
    bk_img_folder_free(f);
    return ok ? 0 : 1;
}
```

### Thumbnails and their caches

`thumbnail` makes one picture's thumbnail now, on the calling thread; a `Thumbnailer` makes them on worker
threads (two by default), the visible ones first, and keeps them. Thumbnails are 8-bit sRGB RGBA, shrunk by area
averaging to a **bucket**: the size asked is rounded up to 128, 256, 512 or 1024 pixels on the long side, so a
grid that zooms a little reuses what it has. A picture smaller than its bucket keeps its own size (never
enlarged), and its colours are converted from its profile to sRGB (`ThumbProfile` says whether they were, were
assumed sRGB, or had a profile brightkiln cannot apply). The answer says where it came from (`ThumbSource`):

| Source | When |
|---|---|
| memory | the thumbnailer made it before, and the file's size and date are unchanged (an LRU of 128 MiB by default) |
| disk | the disk cache holds it, stamped with the same size and date |
| embedded | the file's own preview: `.bkimage`'s, OpenRaster's thumbnail, PSD's thumbnail resource, a JPEG's EXIF thumbnail, used only when its long side reaches the bucket (`Embedded::IfLargeEnough`, the default; `Never`, `Always`) |
| decoded | the picture decoded (a JPEG at a reduced scale, a document drawn); refused for files over 512 MiB or images over 100 megapixels |

The **disk cache** is a folder of PNG files of brightkiln's own (not the freedesktop layout). Each file is named by
the MD5 of the picture's path as given (its UTF-8 text, else `hex:` and its bytes), a 0 byte and the bucket in
decimal, so `pictures/a.png` at bucket 128 is `md5("pictures/a.png" + "\0" + "128").png`; the same picture
reached by two paths is kept twice. Text keys in the file (`bk:path`, `bk:size`, `bk:mtime`, `bk:bucket`, ...) are
checked on reading, so a stale or damaged entry is made again. The cache holds 512 MiB by default and prunes
itself: entries whose pictures are gone, left-over temporary files, then the least recently used. Pictures under
64 KiB are not kept on disk (`disk_min_file`: they are about as quick to make again), nor files inside the cache
folder itself. `DiskCache::default_dir` is the system's usual place (`~/.cache/brightkiln/thumbnails`,
`~/Library/Caches/brightkiln/thumbnails`, `%LOCALAPPDATA%\brightkiln\thumbnails`). A thumbnailer you make writes
there unless told otherwise; the dialogs' own thumbnailers keep memory only, so nothing is written to a user's cache
folder unasked.

A **folder's thumbnail** (`folder_thumbnail`, `request_folder`) is up to four of its pictures shrunk into cells
over a folder shape; it is kept in memory only. **Share one thumbnailer** between the dialogs, the browser panel
and the app's own views (the `thumbnailer` option): each polls only the keys it asked for, and its caches serve
them all.

```rust
use brightkiln::imaging::browse::{
    bucket, DiskCache, Priority, Stamp, ThumbSource, Thumbnail, Thumbnailer, ThumbnailerOptions,
};
use brightkiln::imaging::{self, EncodeOptions, PixelFormat, Raster};
use std::time::Duration;

let dir = std::env::temp_dir().join(format!("bk_guide_thumbs_{}", std::process::id()));
std::fs::create_dir_all(&dir).unwrap();
let photo = dir.join("photo.png");
let mut r = Raster::new(600, 300, PixelFormat::RGBA8).unwrap();
r.fill([0.2, 0.5, 0.8, 1.0]);
imaging::save(&photo, &r, &Default::default(), &EncodeOptions::Png(Default::default())).unwrap();

let options = || ThumbnailerOptions { disk: Some(dir.join("cache")), disk_min_file: 0, ..Default::default() };
let ask = |t: &Thumbnailer| -> Thumbnail {
    t.request(1, &photo, Stamp::read(&photo).unwrap(), 200, Priority::Visible); // 200: bucket 256
    let mut got = Vec::new();
    while got.is_empty() && t.wait(Duration::from_secs(10)) {
        got = t.poll(); // each frame in an app
    }
    got.remove(0).1.unwrap()
};
let t = Thumbnailer::new(options()).unwrap();
let thumb = ask(&t);
assert_eq!((thumb.raster.width(), thumb.raster.height(), thumb.source), (256, 128, ThumbSource::Decoded));
assert_eq!(ask(&t).source, ThumbSource::Memory);
let t = Thumbnailer::new(options()).unwrap(); // a new one: an empty memory cache, the same disk cache
assert_eq!(ask(&t).source, ThumbSource::Disk);
let cache = DiskCache::new(dir.join("cache"), 1 << 20).unwrap();
assert!(cache.file_for(&photo, bucket(200)).is_file());
assert_eq!(cache.usage().0, 1);
std::fs::remove_dir_all(&dir).unwrap();
```

```python
import hashlib, os
from brightkiln import browse, imaging

r = imaging.Raster.new(600, 300)
r.fill((0.2, 0.5, 0.8))
imaging.save("photo.png", r)
sources = []
for _ in range(2):                                   # a new thumbnailer each time: an empty memory cache
    with browse.Thumbnailer(disk="cache", disk_min_file=0) as t:
        t.request(1, "photo.png", 200)               # bucket 256
        answer = None
        while answer is None:
            t.wait(10)
            answer = t.poll()                         # (key, Raster or the error, ThumbInfo) or None
        key, thumb, info = answer
        assert thumb.size == (256, 128) and info.size == (600, 300)
        sources.append(info.source)
assert sources == ["decoded", "disk"]
name = hashlib.md5(b"photo.png" + b"\x00" + b"256").hexdigest() + ".png"
assert os.listdir("cache") == [name]
assert os.path.basename(browse.DiskCache("cache").file_for("photo.png", 256)) == name
```

In Python, write the 0 byte as `b"\x00"`: `b"\0128"` would be an octal escape (a line feed and `8`).

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *r = NULL;
    bk_img_raster_new(600, 300, &rgba, &r);
    bk_img_save("photo.png", 9, r, NULL, NULL, 0, NULL);
    bk_img_raster_free(r);
    const char *o = "{\"disk\": \"cache\", \"disk_min_file\": 0}";
    int ok = 1;
    for (int pass = 0; pass < 2; pass++) {
        BkImgThumbnailer *t = NULL;
        if (bk_img_thumbnailer_new(o, strlen(o), &t) != BK_OK) return 1;
        bk_img_thumbnailer_request(t, 1, "photo.png", 9, 200, BK_IMG_PRIORITY_VISIBLE, 0);
        uint64_t key = 0;
        BkImgRaster *thumb = NULL;
        BkImgThumbInfo info;
        int32_t status = -1;
        while (bk_img_thumbnailer_poll(t, &key, &thumb, &info, &status) == 0) bk_img_thumbnailer_wait(t, 10000);
        uint32_t w = 0;
        ok = ok && status == BK_OK && bk_img_raster_info(thumb, &w, NULL, NULL) == BK_OK && w == 256;
        ok = ok && info.source == (pass == 0 ? BK_IMG_THUMB_DECODED : BK_IMG_THUMB_DISK);
        bk_img_raster_free(thumb);
        bk_img_thumbnailer_free(t);
    }
    BkImgDiskCache *c = NULL;
    size_t files = 0;
    uint64_t bytes = 0;
    bk_img_disk_cache_new("cache", 5, 1 << 20, &c);
    ok = ok && bk_img_disk_cache_usage(c, &files, &bytes) == BK_OK && files == 1;
    bk_img_disk_cache_free(c);
    return ok ? 0 : 1;
}
```

### Places

The places a browser starts from are the system's (`places`: the home folder, the desktop, documents, downloads and
pictures folders where they exist, as `user-dirs.dirs` names them on Linux, the disks (`/Volumes` on the Mac,
`/media/$USER` and `/run/media/$USER` elsewhere on Unix, the drive letters on Windows) and the root) and the user's
own (`UserPlaces`: **bookmarks**, folders the user adds from a folder's context menu ("Add to bookmarks"), removes
from the places' context menu and drags to change their order, and **recent** folders, the last ten by default,
added each time a dialog gives a result). An app keeps the user's places between runs as text
(`UserPlaces::to_text`, the `user_places` of a dialog or panel in C and Python) and gives them back in the browser's
`places` option. Tests and sandboxed apps give `system_places` themselves (an empty list: none) instead of asking
the system.

```python
from brightkiln import browse

for p in browse.places():                            # Place(name, path, kind)
    assert p.kind in ("home", "desktop", "documents", "downloads", "pictures", "volume", "root")
places = {"bookmarks": [{"name": "Shots", "path": "/tmp/shots"}], "recent": ["/tmp"], "max_recent": 10}
# browse.FileDialog(u, browser={"places": places, "system_places": []}) shows them; d.user_places gives them back
```

```rust
use brightkiln::imaging::browse::{places, UserPlaces};

for p in places() {
    println!("{} ({:?}): {}", p.name, p.kind, p.path.display());
}
let mut mine = UserPlaces::default();
mine.add_bookmark("Shots", "/tmp/shots");
mine.add_recent("/tmp");
let text = mine.to_text().unwrap(); // kept between runs; BrowserOptions::places takes it back
assert_eq!(UserPlaces::from_text(&text).unwrap(), mine);
```

```c
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    static uint8_t text[16384];
    size_t n = 0;
    if (bk_img_places(text, sizeof text, &n) != BK_OK || n > sizeof text) return 1;
    printf("%.*s\n", (int)n, (const char *)text);        /* a list: name, path and kind of each */

    /* the user's own go in a browser's or dialog's options, and come back from it */
    BkUi *ui = NULL;
    BkImgBrowser *b = NULL;
    const char *o = "{\"folder\": \".\", \"system_places\": [], \"watch_ms\": 0, \"places\": "
                    "{\"bookmarks\": [{\"name\": \"Shots\", \"path\": \"/tmp/shots\"}], \"recent\": [\"/tmp\"]}}";
    if (bk_ui_new(800, 500, &ui) != BK_OK) return 1;
    if (bk_img_browser_new(ui, BK_UI_ROOT, o, strlen(o), NULL, NULL, &b) != BK_OK) return 1;
    if (bk_img_browser_user_places(b, text, sizeof text - 1, &n) != BK_OK || n >= sizeof text) return 1;
    text[n] = 0;
    int ok = strstr((const char *)text, "/tmp/shots") != NULL;
    bk_img_browser_free(b);
    bk_ui_free(ui);
    return ok ? 0 : 1;
}
```

### The open and save dialogs

`FileDialog` is a `ui` dialog made once and opened as often as needed: `FileDialogOptions::open()` to pick files,
`FileDialogOptions::save(name)` to pick a name, a folder and a format. Its parts:

- **Places** on the left: the system's places, bookmarks and recent folders, as a tree.
- **The path bar**: one button per part of the folder (the first parts behind a "..." menu when they do not fit).
  Ctrl+L (Cmd+L on the Mac), or a click on the bar's empty space, turns it into a text field taking a path (`~` for
  home); **Tab** there completes the path from the folder's names, one level per press, with a menu of the
  matches.
- **The folder** as a table (name, size, kind, dimensions, date; a click on a header sorts) or a grid of thumbnails
  (folders show four of their pictures). Typing finds a file by its name; a band dragged from empty space selects
  several (open dialogs select several unless `multiple` is off). Files dragged from their names or thumbnails go to
  other programs, as copies (0.36: `Browser` gives `BrowserEvent::DragOut`, a dialog `FileDialog::take_drag`, and the app
  gives the paths to its window's `drag_files`, as the editor app does).
- **The preview**: a 256-pixel thumbnail of the selected file and its details.
- **Open**: the filter button chooses what is listed (the app's `filters`; by default images and documents,
  images, documents, all files).
- **Save**: the name field (a typed extension of a format offered picks that format, also when the name was typed
  over the stem alone and the extension offered still stands after it; a name without one gets the chosen format's), the format button with a menu of the `formats` offered, and **Options...**, a dialog of the
  chosen format's main options (JPEG's quality, PNG's compression, ...; the rest kept as the app gave them).
  Saving over an existing file asks first ("Replace it?"): **Yes** gives the result, **No** goes back to the
  name.
- **New folder** (Ctrl+Shift+N) and **Rename** (F2) ask for a name in a small dialog of their own; a refused name
  (one that exists, a slash) keeps the dialog open under a message.

| Keys | Do |
|---|---|
| Tab, Shift+Tab | move between the parts (in the path field: complete) |
| Enter | open the selected file, or go into the selected folder; Save in the name field |
| Escape | cancel |
| Backspace, Alt+Up | the folder above |
| Alt+Left, Alt+Right | back and forward |
| Ctrl+L | type a path |
| Ctrl+1, Ctrl+2 | the table, the grid |
| Ctrl+H | show hidden files |
| F5 | read the folder again |
| Ctrl+Shift+N | new folder |
| F2 | rename |
| letters | find a file by name |

On the Mac, Cmd takes Ctrl's place (`Ui::platform`).

**Embedding.** Make the dialog with `FileDialog::new` on your `Ui`, `open` it from a menu command, then each frame
call `update` (details, thumbnails and the watcher's changes come in) and give it every event the UI polls
(`handle`). When the user is done, `handle` gives the result: `Opened` with the paths, `Saved` with the path and the
`SaveFormat` (whose `write` saves a document so; `bk_img_doc_save_as` in C and `doc.save_as` in Python), or `Cancelled`; the dialog is closed by then. `busy` says whether
workers still owe answers. The dialog's **state** (folder, view, order, hidden files, the panes' widths, the grid's
box size) is `BrowserState`, as text with `to_text`, to keep in the app's settings and give back with `set_state`
the next time.

```rust
use brightkiln::actions::Mods;
use brightkiln::imaging::browse::{BrowserState, FileDialog, FileDialogOptions, FileDialogResult};
use brightkiln::imaging::{self, EncodeOptions, PixelFormat, Raster};
use brightkiln::keys::BK_K_RETURN;
use brightkiln::ui::Ui;
use std::time::Duration;

let dir = std::env::temp_dir().join(format!("bk_guide_dialog_{}", std::process::id()));
std::fs::create_dir_all(&dir).unwrap();
let dir = std::fs::canonicalize(&dir).unwrap(); // the dialog shows paths as given (macOS's /var is a link)
let r = Raster::new(8, 8, PixelFormat::RGBA8).unwrap();
imaging::save(dir.join("cat.png"), &r, &Default::default(), &EncodeOptions::Png(Default::default())).unwrap();

let mut ui = Ui::new(1000, 680);
let mut o = FileDialogOptions::save("Untitled");
o.browser.folder = Some(dir.clone());
o.browser.system_places = Some(Vec::new());
let mut d = FileDialog::new(&mut ui, o).unwrap();
// frames: lay out, give every event to the dialog, take in the workers' answers, until all is quiet
let frame = |ui: &mut Ui, d: &mut FileDialog| -> Option<FileDialogResult> {
    let (mut done, mut quiet) = (None, 0);
    for _ in 0..2000 {
        ui.layout();
        while let Some(e) = ui.poll() {
            done = d.handle(ui, &e).or(done);
        }
        quiet = if d.update(ui) || d.busy() { 0 } else { quiet + 1 };
        if quiet == 3 {
            break;
        }
        std::thread::sleep(Duration::from_millis(5));
    }
    done
};
d.open(&mut ui).unwrap(); // from the app's File > Save As... command
frame(&mut ui, &mut d);
ui.set_text(d.parts().name.unwrap(), "cat.png").unwrap(); // the user types a name...
let enter = |ui: &mut Ui| {
    ui.key(BK_K_RETURN, true, Mods::NONE);
    ui.key(BK_K_RETURN, false, Mods::NONE);
};
enter(&mut ui);
assert!(frame(&mut ui, &mut d).is_none() && d.confirm_dialog().is_some()); // ...which exists: replace it?
enter(&mut ui); // Yes
match frame(&mut ui, &mut d) {
    Some(FileDialogResult::Saved { path, format }) => {
        assert_eq!(path, dir.join("cat.png"));
        assert_eq!(format.to_text().unwrap(), r#"{"image": {"format": {"png": {}}}}"#);
    }
    other => panic!("{other:?}"),
}
let kept = d.state(&ui).to_text().unwrap(); // into the app's settings, and back next time
let again = BrowserState::from_text(&kept).unwrap();
assert_eq!(again.folder.as_deref(), Some(dir.as_path()));
d.set_state(&mut ui, &again).unwrap();
std::fs::remove_dir_all(&dir).unwrap();
```

```python
import json, os, time
from brightkiln import browse, imaging, keys, ui

imaging.save("cat.png", imaging.Raster.new(8, 8))
u = ui.Ui(1000, 680)
d = browse.FileDialog(u, mode="save", name="Untitled", browser={"folder": ".", "system_places": []})


def frame():
    """Gives every event to the dialog and takes in its workers' answers, until all is quiet: the result or None."""
    done, quiet = None, 0
    while quiet < 3:
        u.layout()
        for e in iter(u.poll, None):
            done = d.handle(e) or done
        quiet = 0 if d.update() or d.busy else quiet + 1
        time.sleep(0.005)
    return done


d.open()                                           # from the app's File > Save As... command
frame()
u.set_text(d.parts.name, "cat.png")                # the user types a name...
u.key(keys.K_RETURN, True)
u.key(keys.K_RETURN, False)
assert frame() is None and d.overlay("confirm")    # ...which exists: replace it?
u.key(keys.K_RETURN, True)                         # Yes
u.key(keys.K_RETURN, False)
r = frame()
assert r.kind == "saved" and os.path.basename(r.paths[0]) == "cat.png"
assert r.format == {"image": {"format": {"png": {}}}}
with open("settings.json", "w") as f:              # the dialog's state, kept between runs
    json.dump({"save_dialog": d.state(), "places": d.user_places}, f)
with open("settings.json") as f:
    d.set_state(json.load(f)["save_dialog"])
```

```c
#include <stdint.h>
#include <string.h>
#include <time.h>
#include "brightkiln.h"

static BkUi *ui;
static BkImgFileDialog *dialog;

/* Lays out, gives every event to the dialog and takes in its workers' answers, until all is quiet: 1 when the
 * user is done. */
static int frame(void) {
    int done = 0, quiet = 0;
    for (int i = 0; i < 2000 && quiet < 3; i++) {
        bk_ui_layout(ui);
        BkUiEvent e;
        while (bk_ui_poll(ui, &e) == 1)
            if (bk_img_file_dialog_handle(dialog, ui, &e) == 1) done = 1;
        int changed = bk_img_file_dialog_update(dialog, ui) == 1 || bk_img_file_dialog_busy(dialog, ui) == 1;
        quiet = changed ? 0 : quiet + 1;
        struct timespec t = {0, 5000000L};
        nanosleep(&t, NULL);
    }
    return done;
}

static void enter(void) {
    bk_ui_key(ui, BK_K_RETURN, 1, 0);
    bk_ui_key(ui, BK_K_RETURN, 0, 0);
}

int main(void) {
    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *r = NULL;
    bk_img_raster_new(8, 8, &rgba, &r);
    bk_img_save("cat.png", 7, r, NULL, NULL, 0, NULL);
    bk_img_raster_free(r);
    bk_ui_new(1000, 680, &ui);
    const char *o = "{\"mode\": \"save\", \"name\": \"Untitled\", \"browser\": {\"folder\": \".\", "
                    "\"system_places\": []}}";
    if (bk_img_file_dialog_new(ui, o, strlen(o), NULL, NULL, &dialog) != BK_OK) return 1;
    bk_img_file_dialog_open(dialog, ui); /* from the app's File > Save As... command */
    frame();
    BkImgFileDialogParts parts;
    bk_img_file_dialog_parts(dialog, &parts);
    bk_ui_set_text(ui, parts.name, "cat.png", 7); /* the user types a name... */
    enter();
    uint32_t question = 0;
    int ok = !frame() && bk_img_file_dialog_overlay(dialog, 1, &question) == 1; /* ...which exists */
    enter(); /* Yes */
    size_t n = 0, len = 0;
    ok = ok && frame() && bk_img_file_dialog_result(dialog, &n) == BK_IMG_DIALOG_SAVED && n == 1;
    char format[256], state[4096];
    ok = ok && bk_img_file_dialog_result_format(dialog, (uint8_t *)format, sizeof format - 1, &len) == BK_OK;
    format[len] = 0;
    ok = ok && strcmp(format, "{\"image\": {\"format\": {\"png\": {}}}}") == 0;
    /* the state as text, kept in the app's settings and given back next time */
    ok = ok && bk_img_file_dialog_state(dialog, ui, (uint8_t *)state, sizeof state - 1, &len) == BK_OK;
    ok = ok && bk_img_file_dialog_set_state(dialog, ui, state, len) == BK_OK;
    bk_img_file_dialog_free(dialog);
    bk_ui_free(ui);
    return ok ? 0 : 1;
}
```

### The browser panel

`Browser` is the same browser as a panel filling a widget of your layout, for an app's dock: no name field, no
buttons, and events instead of a result. `handle` gives `Selected` (the selection changed: its paths),
`Activated` (files opened by Enter, a double click or the menu's Open) and `FolderChanged`; `new_folder` and
`rename` ask for a name as the dialogs do. Its state and the user's places are kept as the dialog's are.

```python
import time
from brightkiln import browse, imaging, keys, ui

imaging.save("cat.png", imaging.Raster.new(8, 8))
u = ui.Ui(800, 500)
b = browse.Browser(u, ui.ROOT, folder=".", view="grid", system_places=[], watch_ms=0)
quiet = 0
while quiet < 3:                                      # the frames before the user acts
    u.layout()
    for e in iter(u.poll, None):
        b.handle(e)
    quiet = 0 if b.update() or b.busy else quiet + 1
    time.sleep(0.005)
u.focus(b.parts.grid)
events = []
for k in (keys.K_HOME, keys.K_RETURN):
    u.key(k, True)
    u.key(k, False)
    events += [b.handle(e) for e in iter(u.poll, None)]
assert [e.kind for e in events if e] == ["selected", "activated"]
assert b.state()["view"] == "grid"
```

```rust
use brightkiln::actions::Mods;
use brightkiln::imaging::browse::{Browser, BrowserEvent, BrowserOptions, BrowserView};
use brightkiln::imaging::{self, EncodeOptions, PixelFormat, Raster};
use brightkiln::keys::{BK_K_HOME, BK_K_RETURN};
use brightkiln::ui::Ui;
use std::time::Duration;

let dir = std::env::temp_dir().join(format!("bk_guide_browser_{}", std::process::id()));
std::fs::create_dir_all(&dir).unwrap();
let r = Raster::new(8, 8, PixelFormat::RGBA8).unwrap();
imaging::save(dir.join("cat.png"), &r, &Default::default(), &EncodeOptions::Png(Default::default())).unwrap();

let mut ui = Ui::new(800, 500);
let root = ui.root();
let o = BrowserOptions {
    folder: Some(dir.clone()),
    view: BrowserView::Grid,
    system_places: Some(Vec::new()),
    watch_interval: Duration::ZERO,
    ..Default::default()
};
let mut b = Browser::new(&mut ui, root, o).unwrap();
let mut quiet = 0;
while quiet < 3 {
    ui.layout(); // the frames before the user acts
    while let Some(e) = ui.poll() {
        b.handle(&mut ui, &e);
    }
    quiet = if b.update(&mut ui) || b.busy() { 0 } else { quiet + 1 };
    std::thread::sleep(Duration::from_millis(5));
}
ui.focus(b.parts().grid).unwrap();
let mut events = Vec::new();
for k in [BK_K_HOME, BK_K_RETURN] {
    ui.key(k, true, Mods::NONE);
    ui.key(k, false, Mods::NONE);
    while let Some(e) = ui.poll() {
        events.extend(b.handle(&mut ui, &e));
    }
}
assert!(matches!(&events[..], [BrowserEvent::Selected(s), BrowserEvent::Activated(a)] if s == a && a.len() == 1));
assert_eq!(b.view(), BrowserView::Grid);
std::fs::remove_dir_all(&dir).unwrap();
```

```c
#include <stdint.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
    BkImgPixelFormat rgba = {BK_IMG_MODE_RGBA, BK_IMG_DEPTH_U8, BK_IMG_SPACE_SRGB};
    BkImgRaster *r = NULL;
    if (bk_img_raster_new(8, 8, &rgba, &r) != BK_OK || bk_img_save("cat.png", 7, r, NULL, NULL, 0, NULL) != BK_OK) return 1;
    bk_img_raster_free(r);

    BkUi *ui = NULL;
    BkImgBrowser *b = NULL;
    BkUiEvent e;
    const char *o = "{\"folder\": \".\", \"view\": \"grid\", \"filter\": \"images\", \"system_places\": [], "
                    "\"watch_ms\": 0}";
    if (bk_ui_new(800, 500, &ui) != BK_OK) return 1;
    if (bk_img_browser_new(ui, BK_UI_ROOT, o, strlen(o), NULL, NULL, &b) != BK_OK) return 1;
    for (int quiet = 0; quiet < 3;) {                     /* the frames before the user acts */
        bk_ui_layout(ui);
        while (bk_ui_poll(ui, &e) == 1) bk_img_browser_handle(b, ui, &e);
        quiet = bk_img_browser_update(b, ui) == 1 || bk_img_browser_busy(b, ui) == 1 ? 0 : quiet + 1;
    }
    BkImgBrowserParts parts;
    bk_img_browser_parts(b, &parts);
    bk_ui_focus(ui, parts.grid);

    int32_t got[2] = {0, 0};
    uint8_t path[1024];
    size_t n = 0, count = 0, len = 0;
    const int32_t keys[2] = {BK_K_HOME, BK_K_RETURN};
    for (int k = 0; k < 2; k++) {
        bk_ui_key(ui, keys[k], 1, 0);
        bk_ui_key(ui, keys[k], 0, 0);
        while (bk_ui_poll(ui, &e) == 1) {
            int32_t what = bk_img_browser_handle(b, ui, &e);  /* 0: not one of these */
            if (what > 0 && n < 2) got[n++] = what;
            if (what > 0) bk_img_browser_event_path(b, 0, &count, path, sizeof path, &len);
        }
    }
    int ok = got[0] == BK_IMG_BROWSER_SELECTED && got[1] == BK_IMG_BROWSER_ACTIVATED && count == 1
             && len >= 7 && memcmp(path + len - 7, "cat.png", 7) == 0;
    bk_img_browser_free(b);
    bk_ui_free(ui);
    return ok ? 0 : 1;
}
```

**Limits.** A file changed without its size or date changing is not seen as changed. While Windows watches a folder, the
folders above it cannot be renamed. There is no Trash for deleting yet. Dates are in the system's time zone, each with the offset in force
at its own time, unless the app gives a `utc_offset` (0: UTC); a script of the editor app shows UTC.
Thumbnails are 8-bit and shrunk on stored values; animations give their first frame and TIFF its first page.
Previews embedded in files carry no profile and are taken as sRGB. A dialog's size is fixed. Paths that are not
UTF-8 work everywhere in Rust; from C and Python, on Unix only.

## The app

Everything above comes together in the **editor app**: documents in tabs over canvas views, the tool controller, menus
and shortcuts, panels for the layers, the history and the colours, the filter and adjustment dialogs, and the file
dialogs, in one window built on brightkiln's own UI. It lives in `brightkiln::editor` (Rust), `bk_editor_*` (C, [C
API](c-api.md#the-image-editor-app)) and `brightkiln.editor` (Python, [reference](reference.md#editor)). The app is a
library like the rest: an `App` owns a headless `Ui` and is given input, run a frame at a time and drawn, so a window, a
script and a test all drive it the same way. `editor::run` opens it in a window; `editor::run_script` drives it from an
**app script** with no window, writing screenshots and files. The image_editor demo
([Rust](../demos/editor/image_editor.rs), [C](../demos/editor/image_editor.c),
[Python](../demos/editor/image_editor.py)) does both: with no arguments (or files to open) it opens the window, and with
`--script OUT` it runs [`demos/editor/image_editor.txt`](../demos/editor/image_editor.txt), which paints a small
landscape the way a user would. The [tutorial](tutorial.md#21-an-image-editor) builds that landscape step by step.

### The window

The window is the **menu bar**, the **options bar** under it and the **main dock** below. The dock holds named panels,
arranged the way the user leaves them: by default the toolbox (`tools`) down the left, the document area
(`documents`) in the middle, and on the right the navigator, colours and info as tabs over the layers and history as
tabs. Panels are dragged by their tab into another group (as a tab) or beside it (a split), and the splits'
dividers are dragged; the arrangement is kept in the settings folder's `layout.txt`, in the dock's own text form
([`Ui::dock_layout_text`](reference.md#ui)), whenever it changes.

The **document area** is a dock of its own: each open document is a tab there, named after its file (or
`Untitled-N`), with ` *` after the name while it has unsaved changes and a close mark (a middle click on the tab
closes it too). Tabs can be dragged into splits to see two documents side by side; Ctrl+Tab and Ctrl+Shift+Tab go
to the next and previous one. The active document is the one whose tab was chosen last: the menus, the panels and
the options bar work on it, and its name is in the window's title. Each document has its own
[history](#history), [canvas view](#the-canvas-view) and [tool controller](#the-tool-controller), so its zoom, its
tool's gesture and its undo steps are its own; the tool chosen, its options and the colours carry over to the
document made active.

Each document shows **rulers** along its top and left (View > Rulers), in the units of View > Ruler Units, read from the
document's density (72 pixels per inch without one); the button in their corner cycles through the units. A press on a
ruler drags out a [guide](#guides-rulers-and-snapping) (a horizontal one from the top ruler, a vertical one from the
left), which the move tool drags again later (dropped outside the view, it goes); View > Clear Guides removes them all,
as one step. **Snapping** (View > Snap, or the check box at the start of the options bar) is on in the app and holds for
every document: moves, selections, crops and transforms snap to the guides and to the canvas's edges and centre.

The **toolbox** is a column of buttons, one per tool (Move, Marquee, Lasso, Wand, Crop, Picker, Brush, Eraser,
Fill, Gradient, Text, Hand, Zoom, Rotate); the Tools menu holds the same tools with their keys. The **options bar**
shows the chosen tool's options as fields (check boxes for switches): a number typed and Enter (or a check box
clicked) sets it, and a value the tool refuses is put back with a note. While a free transform or a crop box is
open, the bar shows its numbers instead (x, y, width, height and angle), which set it when typed. The tools
themselves (gestures, modifiers, sessions, the number keys for opacity) work as [the tool
controller](#the-tool-controller) describes; their keys work while the focus is in the document area (a click on
the canvas puts it there).

### Documents: new, open, save, close

**New** (Ctrl+N) asks for the width and height in pixels, the resolution in pixels per inch, 16 bits per channel or
8, and a transparent background or white, starting from the values used last. **Open** (Ctrl+O) shows the [open
dialog](#the-image-browser) and opens each file chosen in a tab of its own; a file already open is made active
instead. `.bkimage`, OpenRaster and PSD files open as the layered documents they hold, and an image file (PNG, JPEG,
WebP, TIFF and the rest) is **imported**: it becomes a document with one layer, which has no file of its own yet.
File > Open Recent lists the last ten files opened or saved, newest first; one that fails to open is dropped from the
list with a message, and Clear Recent empties it.

**Save** (Ctrl+S) writes the document to its file in its format. A document with no file (new, or imported) goes to
**Save As** (Ctrl+Shift+S), which offers the layered formats, `.bkimage` first: `.bkimage` keeps everything, while
OpenRaster and PSD bake what they cannot hold and say so in a message after the save (see [Files](#files)). After a
save the document belongs to that file and is no longer unsaved. **Export** (Ctrl+Shift+E) writes a flattened copy
in an image format, offering the last export's (or the imported file's) folder and name; the document's own file and
unsaved state stay as they were. A gesture under way (a stroke, a transform) ends before Save, Save As, Export or
Close, so the file holds what the history holds.

**Close** (Ctrl+W) closes the active document, asking first when it has unsaved changes: **Save**, **Don't Save** or
**Cancel** (Escape). Save on a document with no file opens Save As, and the document closes once that is saved.
**Quit** (Ctrl+Q, or the window's close button) asks the same about every unsaved document in the order they were
opened; Cancel on any of them stops quitting and closes nothing. Once every one is answered for, the documents close,
the settings are written and the app ends.

### Menus and shortcuts

Every menu item runs a **command** by name, the same names an app script's `command` runs. The shortcuts below are
the defaults: on the Mac, Cmd takes Ctrl's place (a shortcut written `primary+` in the shortcuts text). The app's
commands work anywhere in the window; the tools' (the Edit, Select, View zoom and Tools items, marked by keys
without Ctrl, and Ctrl+T, Ctrl+A, Ctrl+D, Ctrl+Shift+I and the zoom keys) work while the focus is in the document
area, and undo and redo work everywhere. Items that need a document are greyed while none is open, and Undo and
Redo while there is nothing to undo or redo.

#### File

| Item | Command | Windows, Linux | Mac |
| --- | --- | --- | --- |
| New... | `file.new` | Ctrl+N | Cmd+N |
| Open... | `file.open` | Ctrl+O | Cmd+O |
| Open Recent > Clear Recent | `file.recent_clear` |  |  |
| Save | `file.save` | Ctrl+S | Cmd+S |
| Save As... | `file.save_as` | Ctrl+Shift+S | Shift+Cmd+S |
| Export... | `file.export` | Ctrl+Shift+E | Shift+Cmd+E |
| Close | `file.close` | Ctrl+W | Cmd+W |
| Quit | `app.quit` | Ctrl+Q | Cmd+Q |

#### Edit

| Item | Command | Windows, Linux | Mac |
| --- | --- | --- | --- |
| Undo | `edit.undo` | Ctrl+Z | Cmd+Z |
| Redo | `edit.redo` | Ctrl+Shift+Z | Shift+Cmd+Z |
| Free Transform | `edit.free_transform` | Ctrl+T | Cmd+T |
| Paint on Mask | `edit.paint_mask` |  |  |

#### Image

| Item | Command | Windows, Linux | Mac |
| --- | --- | --- | --- |
| Mode > 8 Bits/Channel | `image.depth_8` |  |  |
| Mode > 16 Bits/Channel | `image.depth_16` |  |  |
| Mode > Linear Light | `image.linear_light` |  |  |
| Mode > Assign Profile > None | `image.assign_none` |  |  |
| Mode > Assign Profile > sRGB | `image.assign_srgb` |  |  |
| Mode > Assign Profile > Display P3 | `image.assign_display_p3` |  |  |
| Mode > Assign Profile > Linear sRGB | `image.assign_linear_srgb` |  |  |
| Mode > Convert to Profile > sRGB | `image.convert_srgb` |  |  |
| Mode > Convert to Profile > Display P3 | `image.convert_display_p3` |  |  |
| Mode > Convert to Profile > Linear sRGB | `image.convert_linear_srgb` |  |  |
| Adjustments > Brightness/Contrast... | `adjust.brightness_contrast` |  |  |
| Adjustments > Levels... | `adjust.levels` | Ctrl+L | Cmd+L |
| Adjustments > Curves... | `adjust.curves` | Ctrl+M | Cmd+M |
| Adjustments > Exposure... | `adjust.exposure` |  |  |
| Adjustments > Gamma... | `adjust.gamma` |  |  |
| Adjustments > Hue/Saturation... | `adjust.hsl` | Ctrl+U | Cmd+U |
| Adjustments > Vibrance... | `adjust.vibrance` |  |  |
| Adjustments > Color Balance... | `adjust.color_balance` |  |  |
| Adjustments > White Balance... | `adjust.white_balance` |  |  |
| Adjustments > Black & White... | `adjust.greyscale` |  |  |
| Adjustments > Channel Mixer... | `adjust.channel_mixer` |  |  |
| Adjustments > Invert... | `adjust.invert` | Ctrl+I | Cmd+I |
| Adjustments > Posterize... | `adjust.posterize` |  |  |
| Adjustments > Threshold... | `adjust.threshold` |  |  |
| Image Size... | `image.size` | Ctrl+Alt+I | Option+Cmd+I |
| Canvas Size... | `image.canvas_size` | Ctrl+Alt+C | Option+Cmd+C |
| Rotate Canvas > 90 Degrees Clockwise | `image.rotate_cw` |  |  |
| Rotate Canvas > 90 Degrees Counterclockwise | `image.rotate_ccw` |  |  |
| Rotate Canvas > 180 Degrees | `image.rotate_180` |  |  |
| Rotate Canvas > Arbitrary... | `image.rotate` |  |  |
| Rotate Canvas > Flip Horizontal | `image.flip_horizontal` |  |  |
| Rotate Canvas > Flip Vertical | `image.flip_vertical` |  |  |
| Crop to Selection | `image.crop_to_selection` |  |  |

#### Layer

| Item | Command | Windows, Linux | Mac |
| --- | --- | --- | --- |
| New Layer | `layer.new` | Ctrl+Shift+N | Shift+Cmd+N |
| New Group | `layer.new_group` |  |  |
| New Adjustment Layer > Brightness/Contrast... | `layer.adjustment.brightness_contrast` |  |  |
| New Adjustment Layer > Levels... | `layer.adjustment.levels` |  |  |
| New Adjustment Layer > Curves... | `layer.adjustment.curves` |  |  |
| New Adjustment Layer > Exposure... | `layer.adjustment.exposure` |  |  |
| New Adjustment Layer > Gamma... | `layer.adjustment.gamma` |  |  |
| New Adjustment Layer > Hue/Saturation... | `layer.adjustment.hsl` |  |  |
| New Adjustment Layer > Vibrance... | `layer.adjustment.vibrance` |  |  |
| New Adjustment Layer > Color Balance... | `layer.adjustment.color_balance` |  |  |
| New Adjustment Layer > White Balance... | `layer.adjustment.white_balance` |  |  |
| New Adjustment Layer > Black & White... | `layer.adjustment.greyscale` |  |  |
| New Adjustment Layer > Channel Mixer... | `layer.adjustment.channel_mixer` |  |  |
| New Adjustment Layer > Invert... | `layer.adjustment.invert` |  |  |
| New Adjustment Layer > Posterize... | `layer.adjustment.posterize` |  |  |
| New Adjustment Layer > Threshold... | `layer.adjustment.threshold` |  |  |
| Duplicate | `layer.duplicate` | Ctrl+J | Cmd+J |
| Delete | `layer.delete` |  |  |
| Rename... | `layer.rename` |  |  |
| Layer Properties... | `layer.properties` |  |  |
| Group Layers | `layer.group` | Ctrl+G | Cmd+G |
| Ungroup | `layer.ungroup` | Ctrl+Shift+G | Shift+Cmd+G |
| Layer Mask > Add | `layer.mask_add` |  |  |
| Layer Mask > Reveal All | `layer.mask_reveal` |  |  |
| Layer Mask > Hide All | `layer.mask_hide` |  |  |
| Layer Mask > From Selection | `layer.mask_selection` |  |  |
| Layer Mask > Enable or Disable | `layer.mask_toggle` |  |  |
| Layer Mask > Apply | `layer.mask_apply` |  |  |
| Layer Mask > Delete | `layer.mask_delete` |  |  |
| Clipping Mask | `layer.clip` | Ctrl+Alt+G | Option+Cmd+G |
| Lock | `layer.lock` |  |  |
| Rasterize | `layer.rasterize` |  |  |
| Merge Down | `layer.merge_down` | Ctrl+E | Cmd+E |
| Merge Layers | `layer.merge` |  |  |
| Merge Visible | `layer.merge_visible` |  |  |
| Flatten Image | `layer.flatten` |  |  |

#### Select

| Item | Command | Windows, Linux | Mac |
| --- | --- | --- | --- |
| All | `select.all` | Ctrl+A | Cmd+A |
| None | `select.none` | Ctrl+D | Cmd+D |
| Invert | `select.invert` | Ctrl+Shift+I | Shift+Cmd+I |

#### Filter

| Item | Command | Windows, Linux | Mac |
| --- | --- | --- | --- |
| Gaussian Blur... | `filter.gaussian_blur` |  |  |
| Box Blur... | `filter.box_blur` |  |  |
| Sharpen... | `filter.sharpen` |  |  |
| Unsharp Mask... | `filter.unsharp_mask` |  |  |
| Median... | `filter.median` |  |  |
| Minimum/Maximum... | `filter.morphology` |  |  |
| Add Noise... | `filter.add_noise` |  |  |
| Find Edges... | `filter.detect_edges` |  |  |

#### View

| Item | Command | Windows, Linux | Mac |
| --- | --- | --- | --- |
| Zoom In | `view.zoom_in` | Ctrl+= | Cmd+= |
| Zoom Out | `view.zoom_out` | Ctrl+- | Cmd+- |
| Fit on Screen | `view.fit` | Ctrl+0 | Cmd+0 |
| Actual Size | `view.actual_size` | Ctrl+1 | Cmd+1 |
| Reset Rotation | `view.reset_rotation` | Shift+R | Shift+R |
| Flip | `view.flip` |  |  |
| Rulers | `view.rulers` | Ctrl+R | Cmd+R |
| Ruler Units > Pixels | `view.units_pixels` |  |  |
| Ruler Units > Inches | `view.units_inches` |  |  |
| Ruler Units > Centimeters | `view.units_centimeters` |  |  |
| Ruler Units > Millimeters | `view.units_millimeters` |  |  |
| Snap | `view.snap` | Ctrl+Shift+; | Shift+Cmd+; |
| Clear Guides | `view.clear_guides` |  |  |

#### Tools

| Item | Command | Windows, Linux | Mac |
| --- | --- | --- | --- |
| Move | `tool.move` | V | V |
| Marquee | `tool.marquee` | M | M |
| Lasso | `tool.lasso` | L | L |
| Wand | `tool.wand` | W | W |
| Crop | `tool.crop` | C | C |
| Picker | `tool.eyedropper` | I | I |
| Brush | `tool.brush` | B | B |
| Eraser | `tool.eraser` | E | E |
| Fill | `tool.fill` |  |  |
| Gradient | `tool.gradient` |  |  |
| Text | `tool.text` | T | T |
| Hand | `tool.pan` | H | H |
| Zoom | `tool.zoom` | Z | Z |
| Rotate | `tool.rotate_view` | R | R |
| Marquee Shape | `tool.marquee_shape` | Shift+M | Shift+M |
| Lasso Mode | `tool.lasso_mode` | Shift+L | Shift+L |
| Brush Smaller | `brush.smaller` | [ | [ |
| Brush Larger | `brush.larger` | ] | ] |
| Brush Softer | `brush.softer` | Shift+[ | Shift+[ |
| Brush Harder | `brush.harder` | Shift+] | Shift+] |
| Swap Colours | `color.swap` | X | X |
| Default Colours | `color.reset` | D | D |

#### Window

| Item | Command | Windows, Linux | Mac |
| --- | --- | --- | --- |
| Next Document | `window.next` | Ctrl+Tab | Control+Tab |
| Previous Document | `window.previous` | Ctrl+Shift+Tab | Control+Shift+Tab |

Besides the menus, the tools have four commands with no menu item: `tool.fill_group` (G: the paint bucket or the
gradient, whichever was chosen last), `tool.fill_cycle` (Shift+G: the other of the two), `tool.cancel` and
`tool.finish` (what Escape and Enter do to a gesture or session under way).

### Panels

**Layers** shows the active document's layers as a tree, the top layer first, each row with its visibility box, a
thumbnail of the layer's own pixels and its name, followed by what the row does not show otherwise: `text`,
`adjustment: levels`, `pass through`, `clipped`, `mask` (or `mask off`), `locked`, its blend mode and its opacity when
under 100%. The row with the cursor is the **target layer** the tools paint on and the commands change; Ctrl+click
(Cmd+click) and Shift+click select several rows, which Group Layers and Merge Layers take (the target alone
otherwise). Rows are dragged to reorder them and into or out of groups. A double click opens the layer's settings
(Layer > Layer Properties): an adjustment layer's dialog, or the name of any other layer. Under the tree, the target
layer's **blend mode** (a menu), **opacity** (a slider and a number; a drag is one step), **Lock**, **Clip** (a
clipping mask onto the layer below) and, for a group, **Pass through**; and buttons for a **New** layer, **Group**,
a **Mask** (from the selection when there is one, else revealing all), an **Adjustment** layer (a menu of them) and
**Delete**. A new group passes through, so grouping changes nothing drawn; a new pixel layer goes right above the
target, in its group. Merging draws the layers together over transparency into one pixel layer named after the
bottom one, and Flatten Image keeps the visible layers only, as one layer named "Background".

**History** lists the active document's steps under "Start", the last done marked and those undone dimmed; a click on a
row undoes or redoes to it, and a new change after an undo drops the dimmed ones. The history keeps a bounded number of
steps and bytes (see [History](#history)); once the oldest are dropped, "Start" is the oldest state kept.

**Colours** shows the foreground and background swatches (a click opens the colour picker, holding exact codes at
the document's depth), **Swap** (X) and **Default** (D: black and white), and **Pick**, which makes the next press on
the canvas sample a colour into the foreground. The colours are the same for every document.

**Navigator** draws the active document small, with the view's rectangle on it: a click or drag there centres the
view on that point, and the slider below zooms from 1/128 to 128 times, with the zoom shown beside it.

**Info** shows the canvas point under the pointer (in the rulers' units), the merged image's colour at that pixel (its
stored codes, 0 to 255 or 0 to 65535) and the selection's size (the canvas's when nothing is selected).

### Filter and adjustment dialogs

Image > Adjustments and the Filter menu open a **dialog** for the step on the target layer (or on its mask, with
Edit > Paint on Mask on), inside the selection when there is one. Each option is a slider with a number field (or a
check box, or a choice button); a number typed takes effect as it is typed, and Enter is OK. The canvas shows a
**preview**, computed on a thread of its own while the values change, with its progress on the dialog's status line
(see [Previews](#previews)); the **Preview** check box shows the layer as it is instead. **OK** applies the step as one
history step (waiting for the filter to finish), and **Cancel** (or Escape) puts everything back.

**Curves** draws its curve over a grid: a press on the graph picks the nearest point or adds one, a drag moves it,
and a point dragged well off the graph is removed (the two ends stay); its channel button switches between the
master curve and red, green and blue. **Levels** draws the luminance histogram of what is under the dialog behind
its input and output marks.

Layer > New Adjustment Layer (and the layers panel's Adjustment button) makes an **adjustment layer** above the target
and opens the same dialog on it: the change shows at once on the canvas (the layer is live), OK keeps the layer and
its settings as one step, and Cancel removes it. A double click on an adjustment layer opens its dialog again.

Image > Image Size asks for the width and height (Keep proportions holds the ratio) and the resampling; Canvas Size
for the new size and the anchor the old canvas keeps; Rotate Canvas > Arbitrary for an angle and the resampling.
Image > Mode turns the document to 8 or 16 bits per channel, switches [linear light](#colour), and assigns or
converts its colour profile.

### The Text dialog

The text tool's click on a text layer, or its click or drag for a new one, opens the **Text dialog** (0.36): the
text in its own styles, with a row of controls that show the selected text's look and change it.

| Control | What it does | Windows, Linux | Mac |
| --- | --- | --- | --- |
| The family | A menu of bk_sans and the families the document's text layers have fonts for; a font of another layer's is added to this one. |  |  |
| The size | In the layer's pixels, taken on Enter, or when another place is clicked. |  |  |
| B (`text.bold`) | Bold: on, or off when all of the selected text is bold. | Ctrl+B | Cmd+B |
| I (`text.italic`) | Italic. | Ctrl+I | Cmd+I |
| U (`text.underline`) | Underline. | Ctrl+U | Cmd+U |
| S | Strikethrough. |  |  |
| The colour | A colour dialog for the selected text. |  |  |
| Clear | Takes every style off, back to the layer's root style (links stay). |  |  |

Where the selected text differs a control is blank. With nothing selected a change is for the text typed next. Ctrl+F
opens a [find bar](text.md#finding-and-replacing-036) and Ctrl+H one that replaces; Ctrl+Z undoes inside the dialog.
**OK** gives the text to the layer as one step, `"add text"` or `"edit text"` (none when nothing changed), and
**Cancel** leaves the layer as it was.

The dialog shows sizes in proportion: the root style's at the size of the app's own text, the others by it, none
under 9 pixels or over 72 (the size field says what they are); line heights, letter spacing and line thicknesses go
with them. What is shown is only a picture of the text: values not touched go back exactly. The ground is light or
dark, whichever the root's colour stands out on. The layer keeps its root style, but for an underline (or another
line) taken off a part of the text: CSS draws the root's line across everything inside it, so it moves from the root
to the text that still has it. The styles of text copied in the dialog paste in the same dialog only; elsewhere it
pastes plain.

```app-script
brightkiln editor script 1
size 1024 640
command file.new
set dialog.width "420"
set dialog.height "120"
answer 1
command tool.text
click canvas 20 30                # away from text: a new layer, asked for in the Text dialog
type "Fired at "
key primary+b                     # what is typed next is bold
type "1200 degrees"
answer 1
click canvas 30 50                # on the text: its dialog again, all of it selected
key primary+f
set dialog.find.query "degrees"
click dialog.find.next            # the word found is selected ...
click dialog.underline            # ... and underlined
answer 1
wait
screenshot "text.png"
```

### The settings folder

What the app keeps between runs lives in a **settings folder** of four text files, read when it starts and written
when it quits (and `layout.txt` whenever the dock changes). With no folder, the app starts from the defaults and
writes nothing; a missing or unreadable file gives the defaults for that part, with a note.

- `layout.txt`: the main dock's arrangement, in the dock's text form. Documents are not reopened at start.
- `settings.txt`: one line of JSON (`AppSettings`): `recent` (up to ten paths, newest first), `window` (the
  window's size in logical pixels, `[w, h]`, 1280 x 800 by default), `display_profile` (an ICC file for the
  monitor, in place of the one the system has for it), `rulers`, `ruler_units` (`"pixels"`, `"inches"`, `"centimeters"`, `"millimeters"`), New's last values
  (`new_size`, `new_bits`, `new_ppi`, `new_background`: `"white"` or `"transparent"`), `tools` (the tools' options
  and presets as [the options text](#the-tool-controller)), `tool` (the one chosen) and the `foreground` and
  `background` colours (`[r, g, b, a]`, 0 to 1). Keys equal to their defaults are left out, and keys left out take
  their defaults.
- `browser.txt`: the file dialogs' state ([`BrowserState`](#the-image-browser): the folder, the view, the sort).
- `places.txt`: the file dialogs' bookmarks and recent folders (`UserPlaces`).

### The app script

An **app script** drives the app as a user would, with no window: commands, keys, pointer presses and drags on named
widgets or canvas points, typed text and dialog answers, with **screenshots** drawn by the software renderer. It is
for demos, documentation and tests (the editing itself is still recorded as [session scripts](#session-scripts),
which replay onto a document by number; an app script replays the clicks). Its first line is
`brightkiln editor script 1`; then one action a line, with `#` starting a comment and strings in double quotes with
JSON's escapes. After each line the app runs a frame (a sixtieth of a second).

| Line | What it does |
| --- | --- |
| `size W H [SCALE]` | The window's size in physical pixels, and its scale (physical pixels per logical one). |
| `open "a.png" ...` | Opens files, relative to the base folder. |
| `command NAME` | Runs a command by name, as its menu item or shortcut does. |
| `set WIDGET VALUE` | A field's text, a check box (`true`, `false`), a slider (a number) or a colour picker (`"#rrggbb"`, or `"#rrggbbaa"`). |
| `answer N` | Closes the top dialog with the result `N`: 1 is OK, Create or Save, 2 Cancel (the unsaved question's are 1 Save, 2 Don't Save, 3 Cancel). |
| `answer file "out.png"` | Answers the open file dialog with a file in the output folder: Open opens it; Save As and Export write the document in the dialog's format with that extension. |
| `key CHORD`, `key down CHORD`, `key up CHORD` | A chord pressed and let go (`primary+z`, `shift+m`, `escape`), or held and let go. |
| `type "text"` | Text typed into the focused field. |
| `click TARGET`, `double TARGET` | A left click, or two. |
| `press BUTTON TARGET`, `move TARGET`, `release BUTTON TARGET` | A button (`left`, `middle`, `right`) held, the pointer moved, the button let go: a drag. |
| `wheel DX DY TARGET` | The wheel turned by lines over a target. |
| `show PANEL` | A panel's tab chosen: `layers`, `history`, `colors`, `navigator` or `info`. |
| `frames N` | N frames run. |
| `wait` | Frames until the views, previews and file dialogs have finished (at most `max_frames`, 6000 by default). |
| `screenshot "name.png"` | The window drawn (views finished first) as a PNG in the output folder. |
| `quit` | Quit: unsaved documents still ask, so answer them on the next lines. |

A **target** is a widget by name (its middle, or a point given in logical pixels from its top-left corner:
`click layers.tree 40 12`), `canvas X Y` (a point of the active document's canvas, in its pixels, wherever the view
shows it), or `at X Y` (a point of the window, in physical pixels). Shortcuts follow `Platform::Other` in scripts
(Ctrl), so a script runs alike on every machine; `primary` is Ctrl there.

**Widgets by name** (`App::widget_named`, all of them listed by `App::widget_names`):

- the panels: `panel.layers`, `panel.history`, `panel.colors`, `panel.navigator`, `panel.info`, `panel.tools`,
  `panel.documents`;
- the layers panel: `layers.tree`, `layers.blend`, `layers.opacity` (the slider), `layers.opacity_text` (the number),
  `layers.lock`, `layers.clip`, `layers.pass_through`, and the buttons `layers.new`, `layers.group`, `layers.mask`,
  `layers.adjust`, `layers.delete`;
- `history.list`; `colors.foreground`, `colors.background`, `colors.swap`, `colors.default`, `colors.pick`;
  `navigator.picture`, `navigator.zoom`, `navigator.percent`; `info.position`, `info.color`, `info.selection`;
- the toolbox's buttons, `tools.<tool>` for each tool of the Tools menu (`tools.move`, `tools.marquee`,
  `tools.lasso`, `tools.wand`, `tools.crop`, `tools.eyedropper`, `tools.brush`, `tools.eraser`, `tools.fill`,
  `tools.gradient`, `tools.text`, `tools.pan`, `tools.zoom`, `tools.rotate_view`); `menu_bar` and `options_bar`;
- the open dialog's parts, `dialog.<part>`: `dialog.dialog` itself; an adjustment's or filter's fields by their key in
  the step's text (`dialog.sigma_x`, `dialog.master.in_black`: the slider, check box or choice button, with `.text`
  after the key for its number field), `dialog.preview`, `dialog.status`, and Curves' and Levels' `dialog.graph` and
  `dialog.channel`; New's `dialog.width`, `dialog.height`, `dialog.resolution`, `dialog.16_bits` and
  `dialog.transparent`; Image Size's and Canvas Size's `dialog.width`, `dialog.height`, `dialog.keep` and
  `dialog.choice`; Rotate's `dialog.angle` and `dialog.choice`; the layer name's `dialog.name`; a colour's
  `dialog.picker`; the Text dialog's `dialog.text` (the text area), `dialog.family`, `dialog.size`, `dialog.bold`,
  `dialog.italic`, `dialog.underline`, `dialog.strikethrough`, `dialog.color` and `dialog.clear`, and its find bar
  `dialog.find` with `dialog.find.query`, `dialog.find.count`, `dialog.find.previous`, `dialog.find.next`,
  `dialog.find.close`, `dialog.find.match_case`, `dialog.find.whole_word`, `dialog.find.in_selection`,
  `dialog.find.replacement`, `dialog.find.replace` and `dialog.find.replace_all`.

Screenshots, the files answered to file dialogs and the settings folder (`settings` inside it, unless given) go
into the **output folder**; `open` paths are relative to the **base folder** (the current folder unless given). The
run gives a report: the lines run, the screenshots written, the app's notes and the messages its dialogs showed
(Rust), and whether the app quit; an error names the line. This script makes a card with a red rectangle, warms it
with an adjustment layer and saves it both ways:

```app-script
brightkiln editor script 1
size 1024 640
command file.new                  # New: 240 x 160, white
set dialog.width "240"
set dialog.height "160"
answer 1
command layer.new                 # "Layer 1", above the background
show colors
click colors.foreground
set dialog.picker "#c0392b"
answer 1
command tool.marquee
press left canvas 40 40           # a rectangle dragged out ...
move canvas 120 80
release left canvas 200 120
command tool.fill                 # ... and filled
click canvas 120 80
command select.none
command layer.adjustment.hsl      # an adjustment layer over both
set dialog.hue.text "30"
answer 1
show layers
wait
screenshot "card-shot.png"
command file.save                 # no file yet: Save As
answer file "card.bkimage"
command file.export
answer file "card.png"
quit
```

### Starting the app

From Rust, `editor::run(AppOptions, &files)` opens the window (the `window` feature) and returns when the app has
quit; `AppOptions` gives the settings folder (`settings`), the threads, the platform whose shortcuts it follows and
the places the file dialogs show. `editor::run_script(text, &ScriptOptions)` runs an app script: `ScriptOptions`
holds the app's options, the output folder (`out`), the base folder (`base`) and `max_frames`, and the report is a
`ScriptReport`.

```rust
use brightkiln::editor::{run_script, ScriptOptions};

let out = std::env::temp_dir().join(format!("bk_editor_guide_app_{}", std::process::id()));
let mut o = ScriptOptions { out: out.clone(), ..Default::default() };
o.app.system_places = Some(Vec::new()); // the file dialogs list no places of the system
let text = "brightkiln editor script 1\n\
            size 800 500\n\
            command file.new\n\
            answer 1\n\
            command layer.new\n\
            screenshot \"new.png\"\n\
            quit\n\
            answer 2\n"; // the question about the unsaved picture: Don't Save
let r = run_script(text, &o).unwrap();
assert_eq!((r.lines, r.screenshots.len(), r.quit), (7, 1, true));
assert!(out.join("settings/layout.txt").is_file());
# std::fs::remove_dir_all(&out).unwrap();

// The window, with its settings kept in a folder of the program's choosing:
#[cfg(feature = "window")]
if std::env::args().any(|a| a == "--window") {
    let o = brightkiln::editor::AppOptions { settings: Some("editor-settings".into()), ..Default::default() };
    brightkiln::editor::run(o, &[]).unwrap();
}
```

From C, `BkEditorOptions` (filled by `bk_editor_options_defaults`) holds the settings folder, the threads, the
platform (`BK_EDITOR_PLATFORM_NATIVE`, `BK_EDITOR_PLATFORM_MAC`, `BK_EDITOR_PLATFORM_OTHER`), for scripts the
window's size and scale and the output and base folders, and for the file dialogs a folder they keep to
(`files_root`), a thumbnail cache folder, the UTC offset of their dates and their places (`places`, as JSON). Start
from `bk_editor_options_defaults`: it sets `struct_size`, which later versions use to read options made with an
older header. `bk_editor_run(opts, paths, lens, n)` opens the window and
blocks until the app quits; `bk_editor_run_script(script, len, opts, report)` runs a script and fills a
`BkEditorReport` (`lines`, `screenshots`, `quit`).

```c
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

int main(int argc, char **argv) {
    BkEditorOptions o;
    bk_editor_options_defaults(&o);
    if (argc > 1 && strcmp(argv[1], "--window") == 0) {
        o.settings = "editor-settings";
        o.settings_len = strlen(o.settings);
        return bk_editor_run(&o, NULL, NULL, 0) == BK_OK ? 0 : 1;
    }
    o.platform = BK_EDITOR_PLATFORM_OTHER;
    o.width = 800;
    o.height = 500;
    o.out = "out";
    o.out_len = 3;
    const char *s = "brightkiln editor script 1\n"
                    "command file.new\n"
                    "answer 1\n"
                    "screenshot \"new.png\"\n"
                    "quit\n";
    BkEditorReport r;
    if (bk_editor_run_script(s, strlen(s), &o, &r) != BK_OK) {
        uint8_t msg[256];
        size_t n = bk_last_error_message(msg, sizeof msg);
        printf("%.*s\n", (int)(n < sizeof msg ? n : sizeof msg), (const char *)msg);
        return 1;
    }
    return r.lines == 4 && r.screenshots == 1 && r.quit ? 0 : 1;
}
```

From Python, `editor.run(settings=None, open=(), threads=0, platform="native")` opens the window, and
`editor.run_script(script, out, settings=None, base=None, width=1280, height=800, scale=1.0, threads=0,
platform="other")` runs a script, returning an `editor.ScriptReport` (`lines`, `screenshots`, `quit`).

```python
import sys
from brightkiln import editor

script = editor.SCRIPT_HEADER + """
command file.new
answer 1
command layer.new
screenshot "new.png"
quit
answer 2
"""
r = editor.run_script(script, "out", width=800, height=500)   # answer 2: Don't Save the new picture
assert (r.lines, r.screenshots, r.quit) == (6, 1, True)

if "--window" in sys.argv:
    editor.run(settings="editor-settings")
```

**Limits.** The window is drawn by the software renderer (no GPU path for the app yet), every frame at 60 a second,
and its position is not kept. Documents are not watched for changes on disk. The toolbox
is text buttons (icons come later). The layers panel's thumbnails show a layer's own pixels (not its opacity, mask
or blend mode) and there is no mask thumbnail; the Text dialog shows the text's own colours
without the display profile; Curves
edits points only, Levels the master channel only, and the filter dialogs offer no convolution kernel. Merging
draws the layers given over transparency, so a layer blending with layers not merged may look different after.
App scripts set fields without the events a user's typing makes (`type` makes them), answer file dialogs by path
(the dialog's own browsing is not driven) and cannot drive native windows; `answer file` refuses an extension the
dialog does not offer (an image format in Save As, a layered one in Export). The Text dialog offers no line
heights, letter spacing, or lines in colours and styles of their own (text that has them keeps them), and a text
layer's alignment is set when it is made.

## Errors and limits

A change the document refuses leaves it as it was: an opacity outside 0 to 1, a step that is not a colour
adjustment (or that dithers) in an adjustment layer, a parent that is not a group, a place past the top of a
stack, a group moved into itself, groups nested more than 64 deep, a rectangle outside the canvas. A canvas has at
least one pixel and at most `BK_MAX_PIXELS`. These are `ImagingError`s of kind `Invalid` (or `Limit` for a canvas
too large) in Rust, `BK_ERR_INVALID` (`BK_ERR_LIMIT`) with a message in C, and `imaging.InvalidError`
(`imaging.LimitError`) in Python; an unknown layer id is `BK_ERR_INVALID` in C and a `KeyError` from Python's
`Document.layer`. Drawing takes threads and a cancel flag (`RenderOptions`, a `BkControl`, an
`imaging.Control`): once the flag is set it stops with `Cancelled`.

Reading a file never panics, whatever its bytes. A damaged or inconsistent `.bkimage` file (a CRC that does not
match, a tile given twice, a raster no layer owns, ids repeated) is a `Format` error with the byte where it was
found; with `allow_partial`, damaged tiles and a file cut short give the tiles that survived, the rest clear, with
warnings. The `limits` bound the canvas and every raster (`max_width`, `max_height`, `max_pixels`), each chunk
(`max_chunk`) and the manifest and metadata (`max_metadata`); `max_layers` and `max_document_bytes` bound the
layers and the bytes of pixels. A broken OpenRaster file (no `stack.xml`, XML that does not parse, an `<image>`
without its size, a layer file missing, a damaged zip archive) is a `Format` error, and one past the limits a
`Limit` error. Exporting refuses a bad name template (an unknown field, a `/`) as `Invalid`.

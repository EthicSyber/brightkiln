# The image editor

brightkiln 0.34 is an image editor: an app in its own window, built on brightkiln's own UI. Under the app is a
library you can use without any window, from Rust (`brightkiln::imaging::doc`), C (`bk_img_doc_*`,
[C API](c-api.md#imaging)) and Python (`brightkiln.imaging.Document`, [reference](reference.md#imagingdocument)),
with the same results in all three. This guide covers that library as it grows; so far, **layered documents**:
layers, groups, masks, clipping, adjustment layers, and drawing them (all of it, a part, or only what changed).
It builds on the [imaging guide](imaging.md): a layer's pixels are a `Raster`, layers blend by
[compositing](imaging.md#operations)'s blend modes, and adjustment layers apply its colour adjustment steps.

The editor_lab demo is a complete program in each language ([Rust](../examples/editor_lab.rs),
[C](../examples/editor_lab.c), [Python](../python/editor_lab.py)): it builds a document of every kind of layer,
draws it whole and in part, hides a layer and counts the tiles that changed, and turns it to 16 bits; the three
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

## Errors and limits

A change the document refuses leaves it as it was: an opacity outside 0 to 1, a step that is not a colour
adjustment (or that dithers) in an adjustment layer, a parent that is not a group, a place past the top of a
stack, a group moved into itself, groups nested more than 64 deep, a rectangle outside the canvas. A canvas has at
least one pixel and at most `BK_MAX_PIXELS`. These are `ImagingError`s of kind `Invalid` (or `Limit` for a canvas
too large) in Rust, `BK_ERR_INVALID` (`BK_ERR_LIMIT`) with a message in C, and `imaging.InvalidError`
(`imaging.LimitError`) in Python; an unknown layer id is `BK_ERR_INVALID` in C and a `KeyError` from Python's
`Document.layer`. Drawing takes threads and a cancel flag (`RenderOptions`, a `BkImgControl`, an
`imaging.Control`): once the flag is set it stops with `Cancelled`.

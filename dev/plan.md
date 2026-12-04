# The current version: 0.34.0, image editor

The versions after this one are in [ROADMAP.md](../ROADMAP.md). Each piece is one chat; its CHANGELOG bullet says what
it did.

0.33.0 (image processing) is released and tagged v0.33.0 (2de85dd); its pieces are in the CHANGELOG's 0.33.0
section.

## Pieces

Agreed in 0.34's first chat (from 2de85dd). Every sub-piece ships its own Rust, C and Python API with tests and
docs (`docs/editor.md` grows with each), and the demo grows with them: editor_lab (Rust, C, Python, byte for byte)
until piece 5 makes the windowed app. Choices made: documents are 8 or 16 bits (sRGB RGBA); the native file is
`.bkimage` (one chunked binary file with a text manifest, deflated tiles, CRCs and a flattened PNG preview);
OpenRaster and PSD in and out, PSD's flattened image also through `imaging::decode` (read only); colour management
applies ICC matrix/TRC profiles; text layers now (one font, size and colour, several lines; redrawn with whatever
text engine brightkiln has, so 0.35 changes their pixels on purpose); adjustment layers and clipping masks in 1a;
pen pressure in the library and scripts only (winit 0.29 gives none); encryption of zip archives is for 0.48.
Choices made for 1b (from f8cc856): `.bkimage` previews are a 256-pixel thumbnail by default (`none` and `full` as
options); exports to formats without alpha flatten onto a background option (white by default: JPEG's own `alpha`
option, PFM onto white); each layer to its own file is canvas-sized by default (`trim` for its own rectangle),
drawn alone with its mask and opacity, groups as their layers (`groups` for one file each); OpenRaster bakes what
it cannot hold into pixels with a warning (no private `brightkiln:` attributes); PSD adjustment layers map both
ways only where the meaning matches exactly (invert, posterize, threshold, levels, curves), others dropped with a
warning on reading and merged into pixels on writing; PSB read, PSD written (a too-large write refused);
`Format::all()` becomes `&'static [Format]` with `Format::Psd`; psd-tools and pyora as test-only references; 1b2
in two tarballs (1b2a zip, 1b2b OpenRaster).

1. **The document** (library, no window)
   - 1a model and render: layers (pixels, groups isolated or passing through, adjustments), blend modes, opacity,
     masks, clipping, drawing any rectangle by `composite` calls, change records by canvas tile, a renderer
     keeping tiles. **Done.**
   - 1b1 the native file format (`.bkimage`), import (any codec, auto-oriented; animation frames or TIFF pages as
     layers) and export (flattened through every codec, or each layer to a file). **Done.**
   - 1b2 zip reading and writing (`compress::zip`: stored and deflated, ZIP64, UTF-8 names; methods and encryption
     flags kept for later) and OpenRaster in and out. 1b2a (zip, with whole-buffer DEFLATE in C and Python):
     **Done.** 1b2b (OpenRaster): **Done**; its choices: what OpenRaster cannot hold is baked into pixels with a
     warning; Add is written as `svg:plus` only where that is exact (the layer, and the backdrop under its
     rectangle, fully opaque; else baked), and `svg:plus` reads as Add with a warning; the document's metadata goes
     into `mergedimage.png` and is read back from there. Choices made in 1b2b (from 5d38e38): masks multiplied
     into alpha are rounded (drawn pixels may differ by one level; every other baking is exact); hidden layers
     caught in a baking are kept, hidden, above the baked layer; the document is 16-bit when any layer file or
     `mergedimage.png` is; `LoadOptions::zip` holds the archive's `ZipLimits`; `mergedimage.png`'s density wins
     unless `stack.xml`'s `xres` / `yres` (rounded pixels per inch) disagree; names XML cannot hold are written
     with U+FFFD. 1b3 (PSD) next, in its own chat.
   - 1b3 PSD in and out (pixel layers, names, offsets, opacity, visibility, blend modes, masks, groups, clipping;
     8 and 16 bits, RGB and grey; what we cannot edit comes in as pixels with a warning), and `Format::Psd`
     decoding the flattened image. In two tarballs, both in one chat (from 1f66aee): 1b3a reading (documents and
     `Format::Psd`): **Done**; 1b3b writing (`to_psd` / `save_psd`, the demo): **Done**. Choices made (from 1f66aee):
     curves of more than two points, posterize above 2 levels and threshold on colour images map both ways by
     their parameters with a warning that Photoshop's formulas differ (its natural spline, equal bands, its own
     luma weights); the channel mixer maps too (integer percents, alpha untouched); blend modes map by name as
     OpenRaster's do, Photoshop's others read as normal with a warning; fill opacity is folded into opacity;
     effects, blend-if, knockout and vector masks (without a real user mask, which is used when there is one) are
     left out with a warning (rasterizing paths waits for 2c's rasterizer); a mask's density is applied, its
     feather left out; documents read RGB and grey at 8 and 16 bits, other files come in as their flattened image
     (Lab, multichannel and 32-bit refused); `Format::Psd` decodes grey, RGB, CMYK, indexed and bitmap, and draws
     a file without a flattened image from its layers; writing gets `compression` (RLE by default, raw, ZIP with
     prediction), `grey` (rgb by default, auto, grey), 16-bit layers in `Lr16`, opacity rounded to 1/255 with a
     warning, no JPEG thumbnail; ICC, resolution, EXIF (orientation not applied) and XMP both ways, the rest left
     out with a warning; only what changes the look warns, and `strict` makes damage (not what is left out) an
     error. Errors use `ErrorKind::Format` for what is not supported (imaging's `ErrorKind` has no `Unsupported`).
     Made in 1b3b: adjustments whose values are off PSD's grid (levels' 0-255 codes and hundredths of gamma,
     curves' codes, the mixer's integer percents, threshold's code), or that use linear light, dithering or the
     alpha channel, are baked like the kinds PSD lacks (not rounded); a clipping run is merged only when its base or
     a layer clipped to it is such an adjustment (or a pass-through group holding one), so clipping, masks and
     pass-through groups otherwise stay as they are; an empty document is written with a layer info of no records
     (and reads back empty). **Piece 1 is done.**
2. **The editing core** (library, no window): 2a commands and history (layer nodes cloned, tiles shared; limits in
   bytes and steps; strokes coalesced) and session scripts (text with `format`/`version`), in two tarballs, both
   in one chat (from 5ba3d5a): 2a1 commands and history: **Done**; 2a2 session scripts: **Done**. Choices made (from
   5ba3d5a): in Rust a `History` owns the document (the document's method names, plus `apply` of a `Command`); in
   C and Python the history is on the document handle, off until turned on, and every existing change call is then
   a command; the byte limit always holds (a step over it alone is dropped too, `oversize` counts them); 1 GiB and
   100 steps by default; undo with a step open ends it first, then undoes it. For 2a2: pixels in scripts as base64
   PNG inline (RGBA unreduced), or as `pixels/NNNN.png` beside the script with a `files` option; undo and redo
   recorded as entries. Made in 2a2: starting a recording drops the history's steps (a script undoes only its
   own); a script carries the limits it was recorded with, and playing makes its steps in a history of those
   limits, then hands the document and steps to the target, so the result is the recorded one exactly; ids a
   cancelled step used are skipped on playing (`skip_ids`); a script plays only onto its canvas; `depth` is
   written `{"bits": 16}` (every command an object). 2b selections and the coverage rasterizer: **Done**
   (from f1b0eb0). Choices made for 2b and 2c (from f1b0eb0): 2b, 2c1 (brush engine: brush, eraser, clone
   stamp, live strokes, pen pressure, colour picking) and 2c2 (bucket fill, gradients, shapes) as three
   tarballs; a selection is a canvas-sized grey mask at the document's depth or none (tools then work on the
   whole canvas), stored on the document (compared, converted with the depth, kept in `.bkimage` as an optional
   `SELN` chunk, left out of OpenRaster and PSD), its changes steps that mark no tiles (`selection_stamp`);
   combines replace, add (max), subtract (old times one minus new, rounded) and intersect (min); the nonzero rule
   only, coverage the winding-weighted area capped at 1; wand and colour range tolerances in 8-bit units at both
   depths, the wand 4-connected by default; grow and shrink by a disc inside the canvas (the canvas's edge does
   not wear away), feather a Gaussian of `r / 2`, border grow `ceil(w/2)` minus shrink `floor(w/2)`; "to alpha"
   replaces a pixel layer's alpha keeping its colour; tools refuse locked layers; scripts record the tools'
   parameters, played by the engine again (a later change to their results needs a script version), with an
   opt-in per-step hash check to come with 2c1; painting outside a layer's raster grows it
   by whole tiles of its own grid within the canvas (masks with their outside value); the eraser paints 0 on
   masks; the clone source is read as it was before the stroke; stroke buffers sparse by tile (only touched tiles
   composited and marked); painting on stored values (linear light later, with 4a). Made in 2b: the tools' thread
   count is the history's (`History::set_threads`, `bk_img_doc_set_threads`, `Document.set_threads`; results
   never depend on it), and playing a script uses the target history's. 2c1 the brush engine (brush, eraser, clone
   stamp, live strokes, pen pressure, colour picking): **Done** (from f0179c4). Choices made for 2c1 and 2c2 (from
   f0179c4): the per-step hash check is opted into when recording (`History::record_hashed`) and checked whenever
   a script holds hashes (no new `PlayOptions` field); stroke outlines that overlap themselves keep 2b's
   capped-sum rule (exact areas tested where outlines do not overlap); gradients interpolate premultiplied
   colours; pen pressure changes nothing unless asked (`size_pressure`, `opacity_pressure` 0 by default); while
   a stroke is live every other change, undo and redo fails; a grown raster may reach up to 255 pixels past the
   canvas's edge, its tiles kept whole. Made in 2c1: a round dab's value is `S(clamp((R + ½ − r) / (1 + (1 −
   hardness) · R), 0, 1))` with `S` the smoothstep, times `d²` under one pixel; image tips are their alpha (else
   luma), sampled bilinearly from halved copies (never shrunk more than twice); dabs are at least 1/4 pixel apart;
   colours are rounded to the document's codes before compositing; on masks the brush paints the colour's luma
   and the clone reads the mask itself; the eraser does not grow pixel layers; a step's hash is a 64-bit FNV-1a
   of every layer's place, size and tiles and the selection (no ids, names or settings); picking averages
   alpha-weighted; `History::record` ends a live stroke first; scripts write a raster of no pixels as `{"empty":
   [w, h]}` (a fix: 2a2 could not write one). 2c2 the other tools (bucket fill, gradients, shapes with joins and
   caps through the in-house rasterizer): **Done**. Made in 2c2: the fill matches as the wand does (its region
   search shared), in the layer itself by default (a mask's values as grey), the merged image or a pixel layer; a
   gradient's position is computed in 64-bit floats at pixel centres, its stops in order (equal positions a hard
   edge), equal start and end giving the last stop's colour; strokes' inner corners go through the corner itself
   (the pivot), a closed back-and-forth of two points is the line with its joins as caps, a lone point is a dot
   for round and square caps; tools touch: the fill the tiles of matching pixels, a gradient the tiles where
   something is selected, a shape the tiles its coverage reaches; opacity is `Composite::opacity`; Python names a
   stroke's width `line_width`. 2d geometry (crop, canvas and image size, rotate, flip, free transform, move) and
   text layers, in three tarballs (from d2b8fea): 2d1 the document's geometry (crop, crop to the selection, canvas
   size, image size, orientations, rotation by any angle): **Done**; 2d2 layer transforms (free transform with
   perspective through a new `resample::project`, move, layer flips and turns, the selection's contents, the
   selection itself moved and transformed): **Done** (from aea2a1f); 2d3 text layers, in two tarballs in one chat
   (from ce7c3f6): 2d3a the Rust model, drawing, history, transforms, geometry, tools, files and scripts: **Done**;
   2d3b C, Python, the docs' examples and the demo: **Done**. Choices made for 2d3 (from ce7c3f6): lines break at `\n` only (no
   box width: wrapping needs 0.35's line breaking); the placement's origin is the alignment point at the top of the
   first line; bk_sans is the only built-in font (characters it lacks draw its glyph 0); `.bkimage` keeps the
   settings and fonts, not the drawn pixels (drawn again on reading); control characters other than `\n` refused;
   OpenRaster and PSD bake text into its pixels with a warning (no PSD type layer). Made in 2d3a: fonts are kept in
   `.bkimage` as `BLOB`s (no new chunk); scripts hold a font inline (`ttf`) or as a file (`fonts/NNNN.ttf` with
   `files`) at each use, not once per script (no `again`); a text-only `History::edit` is named `"edit text"`; a
   crop with `delete` keeps text layers whole; a text layer's mask paints (only its pixels are refused);
   undoing a step that mapped text puts the placements back exactly (`Rec::Texts`), while `Document::orient` and
   its inverse outside a history may leave them a rounding apart. Choices made for 2d (from d2b8fea): crops and canvas
   sizes keep what falls outside the new canvas unless `delete`; one default sampler, Lanczos 3, for layers and
   masks, the selection bilinear (nearest when nearest is chosen); stored values (linear light with 4a); lossless
   operations kept in the history as their parameters (undone by the inverse); masks linked by default (`parts`);
   rotation by any angle grows the canvas to fit; image size leaves the density alone; layer flips and turns pivot
   on the content's bounds, rounded down; text drawn from swash's outlines through the in-house rasterizer (0.35
   replaces only where the outlines come from); fonts built in or embedded (`.bkimage` version 2 only with text
   layers); perspective, lifting the selection's contents and painting refuse text layers until rasterized; text
   last (2d3). Made in 2d1: `Resampling` (non-exhaustive, `Resampling::with`); a crop's rectangle may reach outside
   the canvas (which grows there); `selection_bounds` is public (every pixel above 0); a crop or canvas size kept
   as a shift still keeps the old selection (cutting it may lose part of it); resampled rasters go into their
   fitted bounds (`Affine::bounds`), empty rasters stay empty at the origin; locked layers move with the canvas;
   scripts write the five commands as objects (`{"orient": {"orientation": "rotate90"}}`); C names the drop flag
   `delete_outside` (cbindgen renames `delete`). Choices made for 2d2 (from aea2a1f): `resample::project` reaches
   C and Python as a `project` batch step (`matrix` or `quad`), a pipeline or batch holding it written as version
   2 (others stay version 1); layer flips and turns pivot on what shows (`content_bounds`: alpha above 0, mask
   values unlike the outside value); the selection's contents need a selection (else "nothing is selected"); a
   layer holding a locked layer is refused too; moved contents grow the layer by whole tiles wherever they go (off
   the canvas too, past painting's 255-pixel bound); `parts` naming nothing (an adjustment without a mask) is an
   error; C and Python build maps from an affine's six numbers, `quad`, `then`, `inverse` and `apply` only (no
   angles). Made in 2d2: near the horizon a window built from the Jacobian can stretch across the image though the
   pixel lies just outside the quad, so a window is stretched at most 128 times (singular values held at 1/128 or
   above), and a pixel is the edge colour when its box misses the image or its window, mapped to the output by
   the Jacobian around the pixel, misses the quad of the image's mapped pixel centres; the image's corners must
   lie in front of the horizon, and a repeating edge refuses a frame reaching behind it; the selection is mapped
   from its bounds only (so only their corners need lie in front of the horizon); a whole-pixel map is a move
   (kept as values, step still named `"free transform"`); the remainder grows only when the mapped part reaches
   outside the target; `SelectOp::Transform` takes `nearest` (bilinear otherwise); session text keys `dx`, `dy`,
   `parts` (left out when `both`), `matrix` (nine numbers), `mask` (for the contents), and `{"translate": [dx,
   dy]}` / `{"transform": {"matrix", "nearest"}}` in `select`. 2e 0.33's filters on layers inside the selection,
   previews on a thread with cancel and progress, in two tarballs in one chat (from e08872f): 2e1 the Rust filter
   command, previews, history, scripts, tests and fuzzing: **Done**; 2e2 C, Python, `docs/editor.md` ("Filters",
   "Previews") and the demo: **Done**; **piece 2 is done**. Choices made for 2e (from e08872f): the steps run on the layer's whole image `E`
   (its rectangle united with the canvas, transparent or the mask's outside value where it has no pixels; the
   step's own edge only past `E`), so neighbours are the old pixels inside the selection or not; the result is
   mixed by the selection (`composite` with `Source` under its codes; top codes take the filtered bytes, 0 the old)
   inside the canvas only, the target growing by whole tiles where it changes; the steps that keep the size and
   read no pictures are taken (geometry, convert, quantize, metadata, overlay, alpha from grey and custom steps
   refused); pixels only on pixel layers, masks on any layer having one, locked layers refused; auto levels,
   auto contrast and equalize measure the whole of `E`; one step is named by its kind in words (`"gaussian
   blur"`), several `"filter"`; previews compute the canvas tiles meeting a region on a thread of their own,
   polled (no callbacks), one per history (a newer one cancels the older), shown as a copy of the document with the
   target swapped in, refused when what they read changed (the target, the selection, the canvas; other layers do
   not matter), applied keeping their tiles and computing the rest. Made in 2e1: masks are filtered as linear grey
   (their values are coverage, so `Light::Auto` keeps them as stored); the work goes in bands of canvas tile rows,
   each a crop of `E` on its own tile grid with the summed reach around it (whole for steps that measure the
   image, diffusion dithers and wrapping edges); `FilterPreview` (`Preview` is `.bkimage`'s option) with
   `PreviewState`, `History::preview`, `apply_preview(&preview)`, `Filter::step`; scripts write `{"filter":
   {"id", "mask", "steps": [...]}}`. Made in 2e2: C takes the steps as a `BkImgPipeline` and gives previews as
   `BkImgPreview` handles (polled: `_progress`, `_state`, `_wait` with a timeout, `_cancel`; `_render`,
   `_is_current`, `bk_img_doc_apply_preview`), a preview held shared so a wait does not block other calls on it;
   Python's `Document.filter` / `preview` take a `Pipeline`, a list of step dicts or one, and `FilterPreview` closes
   (cancelling and joining) on `close`, `with` or collection; a filter grows a layer only where a changed tile
   reaches past its raster.
3. **The view and the UI it needs**: 3a canvas view (tile pyramid, zoom, pan, high-DPI, checkerboard, grid,
   overlays; per-group caches of composed tiles), in three tarballs in one chat (from 601c41f): 3a1 render caches
   (`RenderCache`, group tiles, the tile pyramid, the tools reading through a history's cache): **Done**; 3a2 the
   view in Rust (model, chunks, drawing, overlays, threads, headless, the Surface and GPU display): **Done**; 3a3 C, Python,
   `docs/editor.md` "The canvas view", the UI guide's viewport part and the demo, in two tarballs in one chat (from
   a718586): 3a3a the C and Python view and render caches (`BkImgView`, `BkImgCache`, `imaging.View`,
   `imaging.RenderCache`, the pyramid's levels, tests, fuzz `view_ffi_calls`, the reference lists): **Done**; 3a3b
   the guide's "The canvas view", the UI guide's viewport part and editor_lab in three languages: **Done** (3a is
   done; 3b and 3c are left of piece 3). Choices made for
   3a3 (from a718586): the cache a handle of its own, shared by handle between documents, renderers and views;
   settings text the whole of `ViewSettings` plus `guides` (keys left out take their defaults, `null` turns off),
   the phase its own call; Python's `View` takes a document in each call (`view.cache = doc.render_cache` to share);
   C and Python waits and renders let go of the view while they wait (a render cut off by a cancel or a newer update
   fails as cancelled); `bk_img_view_live_threads` for leak checks; `fit_rect` from C takes a `BkImgRect`. Choices made for 3a (from
   601c41f): 3b and 3c each in a fresh chat; below 100% an area (box) average from the level 1 to 2 times the
   screen (per-axis overlap weights scaled to 4096, the last tap taking the rest); no rotation (the mapping an
   affine inside, for later); guides held by the view (into the document, with a `.bkimage` chunk, in 5a); caches
   for isolated groups only (and groups drawn isolated as clipping bases); a history owns a `RenderCache` its tools
   use, which a view can share; levels at the document's depth; the CPU composes chunks of the zoomed canvas and
   the GPU shows them 1:1 (byte for byte the headless render); pan keeps the view's centre over the canvas;
   checkerboard 8 logical pixels of #FFFFFF and #CCCCCC on #282828, the pixel grid from 800%, zoom 1/128 to 128,
   the cache's budget 512 MiB, the view's chunks counted apart. Made in 3a1: a level tile (canvas tiles too) is kept
   by the newest stamp of the canvas tiles under it (stamps name pixels exactly across clones, so no versions are
   kept); group tiles are kept by a hash of what they were made from (several states of one group at once), the
   entry holding all of it to compare; the cache rides along with the document (clones of a history's document
   read through it too); `Renderer::new` keeps its own canvas tiles as before and makes a cache of its own only for
   levels. Made in 3a2: a chunk is kept with the newest stamp of the canvas tiles under it (below 100% exactly the
   canvas under the level pixels its footprints cover) and the look it was drawn with (zoom, scale, checkerboard,
   background, edge, grids); outlines apart, by the selection's stamp; the edge, pixel grid and user grid are in the
   chunks, the outline, bounds and guides drawn over them; the GPU shows chunks as textures of their own (no
   `Ui::update_image_rect` or `GpuImage::write_rect`: `show` replaces the UI image's pixels, the GPU path uploads
   only new chunks); `Guide` is exhaustive (two kinds), `Grid::new`; 3b menus, context menus, shortcuts, modal dialogs, a colour
   picker, a thumbnail grid, in three tarballs in one chat (from 57ae764), each in Rust, C and Python with its docs,
   demo part and tests: 3b1 the popup layer, commands, menus, context menus and shortcuts: **Done**; 3b2 modal
   dialogs and the colour picker, in two tarballs in one chat (from 6328334): 3b2a modal dialogs: **Done**; 3b2b the
   colour picker and the images the UI owns: **Done**; 3b3 the thumbnail grid, the `ui_events` fuzzing made whole and the demo
   finished (in a fresh chat, from f7ded7a): **Done** (3b is done; 3c is left of piece 3).
   Choices made for 3b (from 57ae764): menu items, separators and menus are widgets never laid out in their parent
   (open menus are popups the UI lays out, draws and gives input first); every item runs a command, and a
   command's state (enabled, checkable, radio group, checked) is shared by its items and shortcuts; on the Mac
   platform no Alt mnemonics or Alt tap (F10 and Ctrl+F2 reach the bar); dialogs centred, not movable (5a may add
   it); the colour picker an HSV square only (no wheel); unknown scope names in shortcuts text are errors; images
   the UI owns (the picker's, the grid's) take ids from `0x8000_0000` up, recycled with their widget, read through
   the usual image calls. Made in 3b1: `Platform` (native by default; tests and demos set it), chords match their
   modifiers exactly and collide when equal on either platform; a focused text editor keeps plain and Shift keys,
   Ctrl/Cmd with A, C, X, V, Z, Y, the editing keys, and Alt keys on a Mac; shortcuts run before Alt mnemonics and
   the focused widget's own keys, and not at all while a menu is open; Mac labels in
   Apple's order ("Shift+Cmd+S"); the theme's `menu_bar`, `menu` and `menu_item` styles (`menu_item`'s padding is
   the bar titles' too); a right release never chooses (a release chooses only after a press since opening, or
   after a drag from the bar); a press outside open menus closes them and is taken; `menu_title_rect`,
   `menu_popup_rect`, `menu_row_rect` for tests and tools; context menus may be added to rows, columns, grids,
   anchor boxes, scroll boxes and splits (not tabs, docks or inspectors). Choices made for 3b2 and 3b3 (from
   6328334): 3b2 split into 3b2a (dialogs) and 3b2b (the picker), all three in one chat; the dim under the top
   dialog only (black at 40%); buttons close their dialog unless it holds; Escape does nothing without a cancel
   result; built-in dialogs are removed once closed, the app's own stay; the picker holds exact codes at the
   document's depth with `[f32; 4]` helpers; the grid reuses `RowSource` and the views' selection, asks for
   thumbnails by event and keeps scaled copies under an LRU byte budget (64 MiB; shown copies kept past it); owned
   image ids reuse the lowest free one, are read with `image_pixels` / `bk_ui_image_read` and refused by
   `update_image`; Alt mnemonics on dialog buttons, moving dialogs and dragging grid items out are for later. Made
   in 3b2a: a dialog's parent is the root but it is not among the root's children (so `children`, immediate-style
   reconciliation and the tree walks never meet it); its body and button row are made with it and cannot be removed;
   `hit`, the focus order, `deepest_at` and `first_bar` read `live_order` (the top dialog's part of the drawing
   order); a press outside the top dialog returns early (taken) before hover or focus change; Enter is taken by
   `dialog_key` after shortcuts and before mnemonics; the owned-image store moved to 3b2b, its first user. Made in
   3b2b: the picker is a node laid out as a column of widgets it makes (rows, image widgets for the square, strips and
   swatches, a grid of labelled text inputs, the hex field on a row of its own), which users cannot add to or remove;
   its images are drawn 1:1 at the parts' physical size after each layout (keyed by size, hue and colour) and the
   markers over them as draw commands; HSV fields show 2 decimals at 8 bits and 4 at 16; it keeps the HSV it came
   from (a depth change keeps it too) and changes codes only from codes or by rounding a changed HSV; recent colours are
   16-bit codes on the `Ui` (16, newest first), their text writes alpha only when not opaque; a colour dialog stays
   after closing (its picker is read then); owned image ids are the lowest free first, from a free set, the table
   shrinking at its end. Choices made for 3b3 (from f7ded7a): a right press moves the cursor in every view kind (lists,
   trees, tables and grids), not only grids; a new scale or box size drops the copies and asks again (the grid keeps
   no originals); items left-aligned with fixed gaps (`thumbnail_gap`); `set_thumbnail` takes any key (copies that do
   not show count toward the budget and are dropped first). Made in 3b3: the grid is `Content::View` with
   `WidgetKind::Thumbnails` and a `Grid` (`views/thumbs.rs`: box size, budget, copies by key with an LRU index by
   when they last showed, the keys shown and asked for, the physical side the copies were made for, the item
   metrics); `ViewState` gained `cols` and `pitch` (1 and the row height for the other kinds, so `move_to` scrolls by
   row); `tree()` is true for trees and tables only. Its selection mode is multiple at first. Wanted thumbnails are
   collected during layout (`grid_wants`) and queued after it, once per showing (a key that goes out of view is
   asked again when it comes back without a copy). An item's part is its whole cell (box and label); parts and the
   shown keys are only items whose cell meets the view. Labels are centred and cut by a binary search on characters
   with "..." (bk_sans has no ellipsis); a box too narrow for "..." shows no label. Copies are drawn 1:1 centred in a
   box of side `round(size * scale)` placed at the rounded corner; icons are scaled to fit it (nearest). A context
   press on an item before the menu opens: Select unless selected, else Only; the Menu key places the menu under the
   cursor's row or item. 3c the tool controller (events to commands, headless), in four tarballs (from 4944b17): 3c1 the
   controller's core, the event model, commands, overlays, view rotation and flip, the view tools, the selection
   tools, the move tool and guides, fuzz `tool_events`: **Done**; 3c2 free transform (handles, perspective, a live
   preview) and crop with straighten: **Done**; 3c3 painting (brush and eraser with pen pressure through a curve and smoothed
   strokes, the stroke latency bench), eyedropper, fill, gradient, text: **Done** (from d174633); 3c4 C, Python, the
   docs and the demo: **Done** (**piece 3 is done**). 3c1
   and 3c2 in one chat, 3c3 and 3c4 in a fresh one. Choices made for 3c (from 4944b17): `Tools` holds no document or
   view (each call takes the `History` and the `View`), its events polled; view rotation and flip go into `View`
   (about its centre, the chunks unturned, the view sampling them bilinearly, quarter turns and mirrors exact, the
   GPU showing what the CPU put together when turned); overlays are `Overlay` shapes in canvas coordinates set on the
   view, drawn at a fixed size on the screen through the coverage rasterizer, handles hit at a fixed distance; a
   gesture is one step: moves and gradient ends held in a step that is cancelled and done again from the gesture's
   start at each change (scripts drop cancelled steps), free transform shown as a preview document, crop as a box
   turning on the screen, committed as a rotate and a crop in one step; interruptions (focus lost, deactivated, a
   modal dialog, a second pointer) commit a stroke so far and cancel other drags, leaving the view does not, Escape
   cancels, a missed release ends a gesture; selection tools combine by the modifiers at the press, Shift and Alt
   shape the drag, Space moves a marquee; pressure through a monotone curve of up to 8 points, smoothing a
   pulled string and centripetal Catmull-Rom (3c3); options and presets with a text form like the theme's; cursors
   as data; guides stay the view's (moving one is not a step). Made in 3c1: the controller is
   `imaging::doc::tools` (a module of its own: `Tools`, `Input`, `Sample`, `Device`, `Button`, `Tool`, `ToolEvent`,
   `Status`, `ToolCursor`, the options); a press becomes a drag past `drag_threshold` (3 logical pixels), and a
   marquee or lasso click without a drag deselects (a wand's click inside the selection selects again); a move with
   a selection moves what is selected of a pixel layer (the layer otherwise); arrows make a step a press (no
   merging); the overlay's points are put on pixel centres (odd widths), solid lines end square, ants are dashes of
   four line widths by distance along the line with the view's phase; a turned view draws the bounds and guides as
   overlay lines; `Tools::finish` / `cancel` end a gesture before the app changes the history itself. Made in 3c2:
   free transform and crop are sessions (`Gesture::Xform`, `Gesture::Crop`) open across clicks, committed by Enter,
   a double click inside, a tool chosen or `finish`, cancelled by Escape or undo; corner drags of a parallelogram
   scale in the box's own axes (from the opposite corner, or Alt the centre), of a distorted box move the corner
   alone; the pivot is carried with the box when it scales (not when moved or turned); the preview maps the layer
   bilinearly on every change (the whole layer); a crop box keeps whole-pixel sides and, unturned, whole-pixel
   corners; a straightening line turns the box by its angle to the nearer axis (within ±45°); several commands one
   step through `change` (begin and end around them). Choices made for 3c3 and 3c4 (from d174633): two tarballs in
   one chat; `Input::Key` gains `time` (`Input::key_at`; `Input::key` gives 0) and the number keys come as keys, not
   shortcuts (two within `general.digit_time`, 0.6 s, an exact percent; `00` none, `0` 100%); a gradient stays open
   after its drag with draggable ends (kept by Enter, a press away, a tool chosen or `finish`; Escape and undo drop
   it; an interruption puts an end's drag back); the text tool makes no layer until there is text
   (`TextWanted`, `Tools::set_text`); a pen's eraser end is a temporary eraser while events come from
   `Device::Eraser` (hovering too), ending at another device's event or Leave; `Tools::set_mask` for painting
   masks; smoothing 10 and curves on by default (smoothing 0 without curves is 2c1's straight lines, no lag); a
   pressure curve of 2 to 8 points, x strictly up from 0 to 1, y never down; Shift+click lines. Made in 3c3:
   `tools/brush.rs` (`Live`: the smoother, the layer, the last canvas point and pressure, the points given),
   `tools/smooth.rs` (`Smoother`, `catmull`, `monotone`), `tools/fills.rs` (eyedropper, `fill_click`, `Grad`,
   text); the stabiliser runs in canvas units with the string scaled by the canvas pixels a logical pixel spans at
   the press (the view's map is a similarity, so it is the screen's rule); each curve segment is cut into at most
   1024 steps; the release's own sample pressure is not used (pens report 0 there): the tail takes the last move's;
   when the history refuses a stroke's points (past 2²⁴, or its limits) the stroke ends as painted with a
   `Refused`; the brush's default `size_pressure` is 1 (mice press fully, so only pens change it); new text layers
   sit above the current layer, named by their first line (32 characters), their origin on the pixel corner nearest
   the click; brush sizes step 1, 2, 5, 10, 20, 50, 100 pixels as they grow; `f32` options are checked against
   their limits in `f32`; `Tools::last_stroke` (tests compare points with it), `Tools::gradient_ends`. Made in 3c4:
   C's tool calls lock the controller, then the document, then the view, and refuse a document whose history is off
   (an untracked history keeps no records, so a cancelled step could not be undone); `BkImgToolInput` reads only
   the fields its kind needs; event text lives in the handle until the next poll; tools, cursors and event kinds are
   numbered in Rust's order (`Tool::ALL`); the overlay's text is a JSON array read and written in
   `batch/text/view.rs` (`closed`, `kind` and `hot` left out when false or square); Python's `ToolEvent` is one
   class with the fields each kind sets, its `mods` the window's `KMOD_*` bits (turned into `BK_UI_MOD_*`).
4. **Colour management and the browser**: 4a ICC v2/v4 matrix/TRC and grey TRC profiles read and applied (opt-in:
   0.33's results unchanged), display transform, convert and assign; 4b the image browser (thumbnails on threads,
   a cache, open and save dialogs). In eight tarballs (from d9e3d3a; 4a3 split in two), 4a1 to 4a4 in one chat and 4b in a fresh one:
   4a1 profiles and transforms on images (`imaging::color`, the codecs' tags, the `convert_profile` step):
   **Done**; 4a2 documents (working profile, assign, convert, import and export), the view's display transform,
   the picker's swatches and the eyedropper: **Done**; 4a3 linear light per document, in two tarballs (4a3a the
   option, drawing, caches, pyramid and files: **Done**; 4a3b painting, fills, gradients, geometry and layer
   transforms in linear values: **Done**); 4a4 C, Python, docs and demo for 4a: **Done**;
   4b in four tarballs, 4b1a and 4b1b in one chat (from af2bdaf): 4b1a the folder model (listing, filters, sorting,
   watching, file details on worker threads, places): **Done**; 4b1b the thumbnailer, the memory cache and the PNG
   disk cache: **Done**; 4b2 and 4b3 in six tarballs (from 99dbd17, one chat if it holds): 4b2a type-ahead find,
   rubber-band selection, rows dragged among their siblings and the grid's display map in every view (`ui`, with C
   and Python): **Done**; 4b2b the open and save dialogs and the browser panel (`imaging::browse`, Rust): **Done**; 4b2c
   folder thumbnails, new folder, rename, path completion and the dialog's state as text: **Done**; 4b3a C and Python for all
   of 4b, fuzz `browse_ffi_calls`: **Done**; 4b3b the docs and editor_lab's `browser` section: **Done** (4b
   **Done**). Choices made for 4b2 and 4b3
   (from 99dbd17): a focused view takes plain printable keys (codes 32 to 126 without Ctrl, Cmd or Alt) from
   shortcuts, as a focused text input does; the band is the theme's `selection` colour with a one-pixel outline of
   it opaque (no theme field, so the C `BkUiTheme` is unchanged); a new display map (another key) drops the grid's
   copies and asks again (the grid keeps no originals); the dialog and panel share an optional `Arc<Thumbnailer>`,
   else make their own with memory caching only (nothing written to the user's cache folder unasked); sizes in
   decimal units ("999 bytes", "1.2 MB"); the kind column the format's name, "Folder", or the extension in capitals
   and " file"; the open dialog has a filter button of the app's `Filter`s; folder thumbnails, bookmarks dragged,
   new folder, rename, path completion and the state text pulled in (delete waits for 0.36's Trash). Made in 4b2a:
   `views/gesture.rs` (a child module of `views`: `Gesture` in `ViewState::gesture`, held by `Drag::View`; the
   band's selection worked out again from the press on every move, in content coordinates so scrolling extends it;
   a moved row's gap found by a binary search over its siblings' shown positions, the segments giving them; the
   overlay drawn inside the view's clip); `ViewState::typed` / `typed_at` (cleared by a press and by any key the
   view uses; Space inside a search returns used and lets its text come); `RowSource::find_prefix` asked only while
   the shown rows are the top level in order; `Ui::step` runs `view_autoscroll` (10 px/s per px past the edge,
   40 to 2400); `Grid::display` maps each copy after shrinking it; `UiEventKind::RowMoved` reaches C through
   `BkUiEvent::ascending` (no struct change). Made in 4b2b: `browse/dialog/` (`panel.rs` the parts and model the dialogs
   and `Browser` share: `Panel` builds the widgets, holds the `Listing`, its `Watcher`, its own `Infos` (two
   threads) and a thumbnailer (its own, two threads and memory only, or the one given), and asks thumbnails under
   entry key xor a per-panel salt (`poll_where` takes only its own answers; the preview's xor a mark too);
   `rows.rs` the views' sources (`Files` shared behind a mutex, `find_prefix` on names; the places tree keyed by
   group in the high half), `save.rs` the name rules and the options' properties, `text.rs` sizes, kinds, cleaned
   paths and crumbs); the dialog holds its result (`set_dialog_hold`): Enter in the path field or Escape there reach
   it as the dialog's response and are taken as the field's; paths are cleaned lexically (links kept as named, no
   `canonicalize`); a folder that cannot be read leaves the dialog where it was (a message dialog), the history
   skipping folders gone; the path bar fits by hiding its first parts after a layout (one more layout per part
   hidden); each panel adds about twenty unnamed commands (radio groups from its salt); `BrowserOptions::
   system_places` replaces the system's places (tests and sandboxed apps); `FileDialog::busy` and `Browser::busy`
   say whether workers still owe answers. Made in 4b2c: folder thumbnails are composed on the worker (`folder_thumbnail`:
   `Listing::read` with images only, each picture made by `thumbnail` and shrunk into a cell, blended over the
   folder's front in 8-bit straight alpha; integer geometry from the bucket); the name dialog is the panel's (it
   holds its answer, so a refused name keeps it under a message); completion reads the folder with `read_dir` on
   each Tab (names not UTF-8 left out) and keeps up to 32 commands for its menu; `Ui::set_tab_completes` is a flag
   on the text editor, read in `key_down` before Tab moves the focus; `BrowserState`'s text lives in
   `batch/text/browse.rs` (`text_names!` for the view and sort key). Made in 4b3a: `src/ffi_imaging_browse.rs`
   (handles in `Table`s like the rest of imaging; a dialog or panel handle remembers its `BkUi` and every call takes
   it, locked first; worker answers queued per handle and given one per poll; a C thumbnailer handle polls only the
   keys asked through it, so a dialog sharing its `Arc` keeps its own; UI errors in these calls are `BK_ERR_INVALID`
   of the imaging kind, so Python raises `imaging.InvalidError`; `ffi_ui::rust_event` turns a `BkUiEvent` back into
   a `UiEvent`); every option set the C API takes has text (`ListOptions`, `ThumbnailerOptions`, `BrowserOptions`,
   `FileDialogOptions`, `places_text`); `SaveFormat`'s text always writes the image codec (`ImageRec`); Python's
   `browse` passes the same texts from keywords. Made in 4b3b (from e8f2fde): editor.md's "The image browser"
   kept lean (one example per topic; the parts 0.36 replaces, watching and dates, briefly), the tutorial's "File
   dialogs" moved to 0.36 (written against 5a's app; ROADMAP); editor_lab's `browser` section works in
   OUT_FOLDER/browser as the current folder (restored after), so the disk cache's names, the MD5 of relative paths,
   are the same on every machine, and empties its cache first (a run into the same folder starts afresh).
   Choices made for 4b (from af2bdaf): `imaging::browse` (no window; imaging uses `ui`, never the reverse); watching
   by reading the folder again every second (native watchers are 0.36's platform services); dates in UTC unless the
   app gives its offset (Python gives `time.localtime().tm_gmtoff`); thumbnails shrunk (3b3's area average) and
   then converted to sRGB 8-bit RGBA, in buckets of 128, 256, 512 and 1024 pixels on the long side (the smallest
   at least the size asked); a memory cache of 128 MiB, a disk cache of 512 MiB (files under 64 KiB and files in
   the cache itself not cached), thumbnail decodes refusing files over 512 MiB and images over 100 megapixels; an
   embedded preview (`.bkimage`'s `PREV`, ORA's thumbnail or merged image, PSD's resource 1036 / 1033, EXIF IFD1
   in a JPEG's APP1) used only when at least the size asked (`IfLargeEnough`), an EXIF thumbnail refused when its
   shape is not the image's; every job run under `catch_unwind`; a hanging worker (10 s) answered "not
   responding", set aside and replaced, at most 4 at once; the disk cache prunes entries whose files are gone; the
   save dialog's format chooser a button opening a menu of radio items (no combo box in `ui`); type-ahead find and
   rubber-band selection added to every list, table and grid (4b2); the dialog's grid shows thumbnails through the
   view's display map, as the colour picker does (4b2). Made in 4b1a: `Listing` (keys by FNV-1a of the name, moved
   on past a collision, given in name-byte order; `apply` keeps keys and gives a removed name's key back to it when
   it returns), `Watcher` (`poll_now` for tests; one reading at a time; a folder that fails removes its entries and
   says so once), `file_info` / `info_of_bytes` / `Infos` (a crate-private `browse::pool::Pool<T>` with
   `Priority`, generations, `cancel`, `again` for a key being read, `live_threads` and `hanging`, which 4b1b's
   thumbnailer shares), `places` and `UserPlaces` (text in `batch/text/browse.rs`), `format_time`;
   `doc::bkimage_probe` reads `HEAD` alone. Made in 4b1b: `thumbnail` / `thumbnail_of_bytes` (`ThumbOptions`,
   `Embedded`, `Thumbnail` with the size shown, `ThumbSource`, `ThumbProfile`), `bucket`, `DiskCache` (`Stamp`,
   `Pruned`, `default_dir`), `Thumbnailer` (`ThumbnailerOptions`); an embedded preview counts as large enough when
   its long side reaches the bucket (not merely the size asked), so a bucket's entries are always its size (an
   EXIF thumbnail of 160 pixels serves bucket 128 only); previews carry no profile and are taken as sRGB
   (`Assumed`), OpenRaster's merged image keeps the document's; grey profiles are applied as RGB of their curve;
   the 3b3 grid's shrink is `ui::shrink_rgba` (crate-private), its results unchanged; cache files are written
   through a temporary file renamed over them, without a sync (a cut entry is made again), named by the MD5 of the
   path's text (UTF-8, else `hex:` and its bytes), a 0 byte and the bucket in decimal; keys `bk:version` (1),
   `bk:path`, `bk:size`, `bk:mtime` (nanoseconds from 1970, or `none`), `bk:bucket`, `bk:profile`, `bk:shown`;
   pruning reads `bk:path` from the text chunks before the image data. Choices made (from d9e3d3a): profiles that are not matrix/TRC (lookup tables, CMYK, Lab, links)
   are recognised and refused, or passed through with a warning where a document or file only keeps them; one
   intent, relative colorimetric; an exact rule in float64 tested code for code against an independent reference,
   Little CMS (Pillow's ImageCms, test-only) within one code; nothing applies a profile unless asked; no display
   profile by default (the app passes one: winit gives none); importing keeps profiles by default; linear light
   now, as a per-document option (4a3: compositing, painting, gradients and the geometry's resampling in the
   working profile's linear values; filters keep their own `Light`, adjustments stay on stored values); the
   browser's disk cache is brightkiln's own (PNG files named by the MD5 of the path and size bucket, with the
   path, size and mtime as text keys checked on reading), not the freedesktop layout. Made in 4a1: profiles are
   kept as their ICC bytes and compare equal when they map colours the same (`fingerprint` tells bytes apart);
   built profiles are written as ICC version 4.4 `mntr` profiles (`desc` and `cprt` as `mluc`, `wtpt` D50,
   `chad` the Bradford adaptation, equal curves sharing one tag, the MD5 profile ID) and read back, so they hold
   the fixed point's values (sRGB's curve is a `para` 3 of 16.16 parameters, not the exact IEC curve that
   `imaging::srgb_to_linear` uses); a raster tagged linear holds linear values of the profile's primaries (no
   curve), floats in an encoded space come out at 16-bit precision; grey pixels become RGB with an RGB
   destination (and RGB grey with a grey one), palettes are transformed in place (a grey destination writes grey
   into red, green and blue); a profile with both lookup tables and matrix/TRC tags is applied by its matrix/TRC
   tags; unsupported profiles use `ErrorKind::Format` (imaging's `ErrorKind` has no `Unsupported`); the pipeline
   step is `convert_profile` (`ProfileConversion`: `to`, `source`, `assume` sRGB, `embed` true, `keep_unsupported`
   false), a pipeline holding it written as version 3 (older builds refuse it as a newer version). Made in 4a2:
   a document's working profile is its metadata's (sRGB when none), a grey one standing as an RGB profile of its
   curve and sRGB's primaries (assigning or loading one stores that RGB profile); assigning marks no tiles (views
   key their chunks by the profiles instead), converting marks every tile and keeps the old layers (`Rec::All`);
   converting leaves masks and adjustment settings alone and maps text colours at 16-bit precision (the text drawn
   again); loading never refuses a profile it cannot apply (kept, with a warning when an image is imported or a
   conversion asked for, not for `.bkimage`, OpenRaster or PSD documents); exports convert after the
   background; profiles in text are a built-in name, `{"file": ...}` (pipelines with recorded sources) or
   `{"icc": base64}` (scripts always inline); the display transform maps each chunk's rendered canvas (or level)
   at the document's depth before it goes over the checkerboard, so below 100% between levels the view averages
   transformed level pixels; the eyedropper has no ring of its own, so `View::display_color` gives the colour a
   swatch should show; the picker's display map is the UI's `ColorMap` trait (ui does not depend on imaging). Made in 4a3a: a
   crate-private `color::lin::Lin` per curves (a few kept process-wide) holds per-depth tables (decoded `f32` and
   `f64` values, 4a1's thresholds); `Document` keeps `linear` and its `Lin` (made again in `put_meta`, which every
   metadata change goes through); the render's `Ctx` works in linear-tagged RGBA floats (layers decoded as they are
   cut, the region encoded in `finish`), adjustments run on the backdrop encoded to the document's depth; group
   tiles are floats keyed by the curves (`GroupKey::light`); `halve` takes the tables; linear light, and assigning
   other curves while on, mark every tile; `.bkimage` version 3 only when on (refused in versions 1 and 2), a
   profile it cannot apply read with sRGB's curve and a warning on load; ORA and PSD export warn first. Made in
   4a3b: `Painter::lin` (pixel targets only) sends `composite_area` through `Lin::composite_keeping` (decode both,
   one composite, encode, a pixel equal to the decoded backdrop or source keeping its codes, so flat curves lose
   nothing); gradients give linear floats from stops decoded unrounded (`Lin::linear`); `geom::in_light` wraps
   resampling of pixel rasters (image size, rotation, free transform, the lifted part), skipping the nearest
   sampler; the lifted part's composite keeps codes too. Made in 4a4: `src/ffi_imaging_color.rs` (`BkImgProfile`
   and `BkImgTransform` handles, `BkImgCurve` with `BK_IMG_CURVE_*`, `BkImgPrimaries`, `BkImgProfileInfo`,
   `BkImgIccHeader` (its class field is `device_class`: cbindgen renames `class`); the document, view and picker
   calls live there too); profiles in option and step text stay text (`{"icc": base64}`); Python's
   `_imaging_color.py` (`Curve` a small class, not a named tuple, so the reference names no tuple methods;
   `Profile`, `Transform`, `profile_header`, the primaries; `Document.profile` / `assign_profile` /
   `convert_profile` / `linear_light`, `View.display_profile` / `display_color` and `Ui.set_color_picker_display`
   patched on; a Profile in options or steps becomes `{"icc": base64}` through `_json_value`; `export` and its
   kin gain `profile=`); docs: imaging.md "Colour management", editor.md "Colour" (the Mac's GPU and software
   windows), c-api.md, reference.md; editor_lab's `color` section in three languages; fuzz `profile_ffi_calls`.
5. **The app and the release**: 5a the editor app (dock, panels, menus, documents in tabs, layout saved); 5b entry
   points (`editor::run`, `bk_editor_run`, `brightkiln.editor.run`), the demo windowed and scripted, docs and a
   tutorial chapter; 5c 0.34.0. Agreed in piece 5's first chat (from 8fe1c14), with every recommended choice: six
   tarballs, 5a1 (the library's additions: guides in the document, rulers, snapping, numbers, a crop ratio, a
   colour sampled for the app; Rust, C, Python), 5a2 (the app core, `brightkiln::editor`, Rust), 5a3 (its panels),
   5b1 (entry points, C and Python, the demo windowed and scripted), 5b2 (guide and tutorial chapter), 5c (0.34.0);
   5a1 and 5a2 in that chat, 5a3 and 5b1 in a fresh one, 5b2 and 5c in a third. Choices: `brightkiln::editor` (`App`
   builds in every feature set, `run` needs `window`); guides in `.bkimage` as a `GUID` chunk (version 4 only when
   there are guides), in PSD both ways (resource 1032), left out of OpenRaster with a warning; a settings folder of
   four text files (`layout.txt` in the dock's own form, `settings.txt` one object of recent files, window size,
   colour settings and ruler units, `browser.txt` the dialogs' `BrowserState`, `places.txt` their `UserPlaces`), a
   missing or unreadable one giving the defaults with a warning, nothing saved without a folder (a system default
   waits for 0.36's platform services); a scripted mode of its own (lines naming commands, keys, pointer events on
   named widgets or canvas points, typed text, dialog answers and `screenshot`; outputs the saved files, PNG
   screenshots from the software renderer and the settings folder; document edits still 2a2's scripts); document
   tabs only in the document area, which can be split; rulers in pixels, inches, cm and mm from the density; up to
   10 recent files, a file that fails to open dropped with an error dialog; the library's additions first (5a1).
   5a1: **Done**. Made in 5a1: `Guide` moved to `imaging/doc/guides.rs` (`Document::guides`, `set_guides`,
   `MAX_GUIDES` 4096, `GUIDE_REACH` 1e9; `History::set_guides`, `Command::SetGuides`, `Rec::Guides`, put first in
   a step's records by `exec`, which compares the guides before and after every command, so a geometry command
   that moves them is undone with them; the geometry moves them in `reframe`, `orient` and `image_size_with`, not in
   the undo paths (`shift_to`, `swap_all`), and any other turn leaves them); a view takes the document's guides in
   `update` (`View::set_guides` and the settings text's `guides` removed; the controller calls the crate-private
   `View::take_guides` as a guide moves); `View::ruler_marks` (`imaging/doc/ruler.rs`: steps as `m · 10^k` made
   exactly, by a product or one division, so every machine gives the same marks; pixels never below 1 and minors
   only on whole pixels; 72 pixels per inch without a density); the tool controller's `snap.rs` (`snap_value`,
   `snap_point`, `snap_span`: the nearest of a span's ends and middle; snapping off by default, as a library change
   asked for by no one; the app turns it on), `Gesture::Guide` held open as a step (`guide_put` cancels and applies
   again), `guide_from_ruler`, `Gesture::Moving`'s `span` (what moves, found at the first drag),
   `TransformNumbers` (centre, edge lengths, top edge's angle, a negative height for a mirrored box, `rectangle`),
   `set_crop_box`, `CropOptions::ratio`, `sample_once` (a press before any gesture; `ToolEvent::Sampled`); C in
   `src/ffi_imaging_doc_guides.rs` (guides, rulers) and `ffi_imaging_doc_tools.rs`; Python at the end of
   `_imaging_doc.py`. 5a2 the app core, in two tarballs in one chat (from 94ad7c8): 5a2a the shell (`App`, documents in
   tabs, the file commands and their questions, recent files, the settings folder): **Done**; 5a2b the canvas
   (menus and shortcuts filled in, the toolbox, the options bar, rulers and guides, snapping): **Done**. Choices made for 5a2
   (from 94ad7c8): documents are closable panels of a dock inside the main dock's `documents` panel (a `ui`
   addition: `Ui::set_tab_closable`, `UiEventKind::CloseRequested`; C and Python setters with 5b1); unsaved means
   the history's state differs from the saved one (`History::state`, Rust now, C and Python with 5b1); opened images
   are imported (no file: Save goes to Save As offering `.bkimage`, Export offers the image's own name and folder);
   Save and Save As write the layered formats, warnings in a dialog after; Export writes a flattened copy, leaving
   the document's file and unsaved state alone; `layout.txt` holds the main dock only (documents are not reopened
   at start); opening a file already open makes it active; the toolbox is a dock panel (`tools`), the options bar a
   fixed row; a gesture under way ends before Close, Save or a tool change; New remembers its values in
   `settings.txt`; files are not watched for changes (0.36). Made in 5a2a: the unsaved question has its own
   buttons (Save, Don't Save, Cancel: 1, 2, 3); quitting closes nothing until every unsaved document is answered
   for (in the order they were opened); the settings files are one line of JSON each (`settings.txt` is
   `AppSettings`), and the tools' choices go with the active document; a missing settings file is noted like a bad
   one. Made in 5a2b: the toolbox is a column of text buttons (icons wait for 5a3's panels or later), the options
   bar is built from the tools' option text (every key of the chosen tool's group, check boxes for booleans) and
   shows a free transform's or crop box's numbers while one is open; snapping is one switch for every document.
   5a3 the panels and the Image, Layer and Filter menus (from 6565a96): **Done**, in one tarball (5a3a and 5a3b,
   proposed as two, share their commands and dialogs). Choices made (from 6565a96, every recommended one): merging
   draws the layers alone over transparency into one normal pixel layer at full opacity, trimmed, at the topmost's
   place and named after the bottom one (Merge Down too); rows move into and out of groups by dragging (a `ui`
   addition: `Ui::set_rows_move_anywhere`, `ViewRow::holds_rows`, `UiEventKind::RowMovedTo`); several layers
   selected, the cursor row the target; generic dialogs for every adjustment and filter, with Curves' curve and
   Levels' histogram; Image > Mode in; the toolbox keeps its text buttons (icons with 0.36's pass). Made in 5a3: new
   groups pass through (`group_layers` and New Group), so grouping changes nothing drawn; flatten removes hidden
   layers and names the result "Background"; History rows dimmed (`ViewRow::dim`); number fields update the step
   as they are typed and Enter is OK (a dialog's default); a new adjustment layer and its settings are one step,
   Cancel removing it; new pixel layers start as one transparent pixel (rasters grow as painted); a new mask
   reveals or hides all from one pixel with `reveal_outside`; Mask adds from the selection when there is one;
   panel and dialog widgets are named for scripts (`App::widget_named`).
   5b1 entry points and the demo (from 5a3's commit): **Done**, in one tarball (5b1a and 5b1b). Made in 5b1:
   `editor::run(AppOptions, open)` (window feature; the settings' window size, a following surface at the screen's
   pixels, the tool's cursor, the active document in the title); `editor::run_script` (no window; script words
   `size`, `open`, `command`, `set`, `answer` (a number or `file`), `key` (`down`, `up`), `type`, `click`, `double`,
   `press`, `move`, `release`, `wheel`, `show`, `frames`, `wait`, `screenshot`, `quit`; targets a widget name with
   an optional logical offset, `canvas X Y` or `at X Y`; the settings folder `settings` inside the output folder
   unless given; Ctrl shortcuts (`Platform::Other`) by default so scripts run alike everywhere); a file dialog is
   answered by `App::answer_file_dialog` (the format from the extension among the dialog's formats); C's
   `BkEditorOptions` carries the script's output and base folders; Python's `brightkiln.editor`. The demo is one
   script, `examples/image_editor.txt`, run by the three languages' `image_editor --script OUT`. Fuzzing found a
   layout that grew by the scale every frame (a ruler image redrawn at its rectangle): an image along a `Fill` axis
   now asks for no room, as a viewport does.

Chats: piece 1 in the first chat (1a, 1b1, 1b2, 1b3); then 2a to 2c, 2d and 2e, 3, 4 and 5 each in a fresh chat.
Next: 5b2 (the guide's app chapter, the tutorial chapter, the app script described) and 5c (0.34.0) in a fresh chat,
from 5b1's commit.
Before piece 5 (done): 5a the editor app (dock, panels, menus, documents in tabs,
layout saved), then 5b (entry points, the demo windowed and scripted, docs and a tutorial chapter) and 5c
(0.34.0). Piece 4 is done (4a and 4b; there is no 4c).

Roadmap reordered (after 3c2): Web Kiln is divided into I to V; Web Kiln I (HTML, CSS and URLs as data, HTML a
data format behind an `html` feature, the rest in `brightkiln::web`) and II (pages and sites from code) are 0.37 and
0.38, every later version moves up by two (III and IV at 0.57 and 0.58, V under "Then"). 0.35's proposal must cover
the rich-text style model aligned one to one with CSS properties (font, size, weight, style, colour, decoration).

Roadmap reordered (after 4a4): numerics is 0.39 (n-dimensional arrays, linear algebra, the FFT, statistics and
random generators, numerical methods, charts; NumPy and SciPy as test-only references), placed before the curves
(now 0.40) and the 3D math (now in 0.42's 3D core) that build on it; every later version moves up by one
(compression, encryption and signatures 0.49, Web Kiln III and IV 0.58 and 0.59). Type III (now 0.56) gains maths
typesetting (TeX-style layout, TeX-like text or MathML), which Web Kiln III uses to draw MathML.

## How pieces go (from 0.33)

- One tarball per sub-piece, each on top of the one before, applied with `tar xmf`; each checked on the Mac with
  `scripts/test_quick.sh` (what `dev/quick.txt` lists) and committed locally; `scripts/test_all.sh` once when a
  piece is complete, then push.
- Library results stay byte for byte as they are unless a piece changes them on purpose; a bug found on the way is
  fixed with a test and its own CHANGELOG bullet. Tests use temporary folders only, and no two names differ only in
  case.

## Left open from 0.33

Carried as they were at the release; the imaging points are where the editor may run into them.

- Colour management stops at tags (0.33): ICC profiles, gamma and chromaticities are kept and written, not applied
  (taken up in 0.34's 4a).

- The C API (5a1): decoding and encoding check a control's cancel flag only before they start (the codecs take no
  cancel flag); conversion likewise. Reading and writing pixels converts with the default conversion options only
  (convert first for dithering or a background). Paths are UTF-8. Python: `Meta` property setters read the
  fields and write them back, so two threads setting fields of one `Meta` at once can lose one change (the same
  for `Animation`'s `plays`, `background` and canvas size). 5b: `bk_img_anim_compose` checks the cancel flag only
  before it starts (`bk_img_anim_canvases` checks it before each canvas); Python's `Meta.text`, `png_chunks` and
  `jpeg_segments` setters replace every entry, one call each. 5c1: orient, crop, pad, `alpha_to_grey` and metadata
  steps check the cancel flag only before they start (tile copies); quantizing counts an image's colours without
  checking it (between images and refinement passes it does). A newer pipeline document using the 5c steps read by
  an older brightkiln gives "unknown step", not a version error (the document stays version 1). Python step methods
  take keyword arguments only (every step's text is an object), and their signatures are generic
  (`**options`). 5c2: `bk_img_auto_levels_settings` applied with the levels step differs from auto levels on CMYK
  images (auto levels measures and applies them as RGB); `BK_IMG_OPTIONS_COMPOSITE`'s normal form cannot read a mask
  (no sources there); `imaging_ffi_calls` compares quantizing one raster only (several have no public Rust call;
  `tests/ffi_imaging_data.rs` checks them against the quantize step on an animation). 5d1: `on_item` cancels
  through the control's flag (or the run's own without a control), which stays set after the run (reset the
  control to use it again); a report's text pointers (`BkImgItem`, `BkImgOutput`) live as long as the report; the
  output sink stays Rust-only; a custom step's `run` gets fresh handles for every call (a copy of the image, tiles
  shared). 5d2: Python custom steps run one at a time (each call takes the GIL), and the library keeps their
  ctypes callbacks in `imaging._HELD` until it calls `release`; `on_item` gets each `Item` with the counts of its
  outputs and warnings (the report has the lists); memory outputs' bytes are moved into `Output.data` when the
  `Report` is made.
- image_lab (6b): the C demo is POSIX only (`mkdir`, `opendir`); `EncodeOptions::with_threads` is crate-private,
  so the Rust demo sets each format's `threads` itself (`threaded`). The demos are run by the tests, not by
  `scripts/test_all.sh` on their own (`test_image_lab.py` builds and runs the C one).
- Docs (6a): batch documents are the only way to set a batch's `output_format`, `existing` and `open` options
  from C and Python (no setters; inputs in memory are added after `bk_img_batch_from_text` / `Batch.from_text`).
  The guide's examples show the calls, not every option: the Rust documentation of `imaging::batch` is the full
  list of steps and keys.
- TIFF JPEG (4k1) is written at 8 bits only and baseline only: our TIFF reader, default libtiff builds and Pillow
  read no 12-bit JPEG pages, and progressive or arithmetic strips are poorly supported by readers.
- JPEG writing: no DAC segment is written (the default conditioning only); scan scripts hold up to 32 scans; a
  long XMP packet goes whole into extended XMP (properties are not split between the main and extended packets).
  Pillow cannot read arithmetic-coded files over about 64 KB (its own limit, jpegtran's files too); the reference
  decoder (pylibjpeg-libjpeg) predicts the first sample differently from the standard when there is a point
  transform (its issue, noted in `dev/internals.md`).

- Lossy WebP token decoding: with the 4k4a pipeline the token reader alone sets the decode's time on files with
  many tokens (the bit reader is libwebp's own scalar form; 4k4a left it as it is). Files with several token
  partitions could be read in a wavefront of rows (each row needs only the contexts above it); not done, as
  cwebp and our encoder write one partition by default. Small frames (under 1 024 macroblocks) decode on one
  thread.
- The lossy encoder's serial parts after 4k4b: the boolean coder of each partition (one by default) still codes
  every token in order; the walk and the alpha plane run on threads. The alpha cleanup and padding stay serial.
- 4e2's instruction counts (callgrind, x86) fell 15 to 28%, but the M4 times only 1 to 16%: speed work is judged
  by the Mac's `sample` profiles and bench (`dev/checks.md`); the sandbox cannot build for aarch64. See
  `dev/sandbox.md`.
- `FrameLayout::Optimized` (4j3) chooses frame by frame (greedy, no look-ahead: a choice that helps one frame can
  cost the next), from a quick estimate (sampled rows, DEFLATE level 1 or effort 0), and keeps exact equality of
  pixels (no near-equal pixels as libwebp's lossy `-min_size` tolerates, no merging of frames that change nothing:
  the frame count is kept). APNG writes animations not in sRGB as given, and can reach a dead end in formats
  without a clear value (then writes the frames as given). Since 4k4c the rebuild works inside the rectangles
  that change, and WebP's as-given pass reuses the rebuilt frames' chunks (4k4c2); APNG's as-given pass still
  encodes again whenever a frame was rebuilt. What Optimized still costs over as given on frames already small is
  the candidates themselves (APNG: palette lookups in `fit` and the sampled DEFLATE estimates, about a third of
  the write on the sandbox). WebP `Over` frames need the frames as given to already make the
  file say it has alpha. GIF keeps its own writer (its frames are cropped by `needs_canvases` only).

## Left open from 0.34

- 1a: the drawing rules are brightkiln's own (`imaging::doc`), close to the usual editors' but not copies of any:
  clipped layers blend with their base only (not with what is under the base), a pass-through group's opacity and
  mask mix inside the rectangle its layers cover, an adjustment layer is never a clipping base, and documents work
  on the stored sRGB values (no linear light). A group's extent is the bounding box of its layers' rectangles, so a
  change inside a group marks no more than that box; an adjustment layer marks the whole canvas. The renderer keeps
  only finished canvas tiles unless made with a `RenderCache` (3a1), which keeps isolated groups' tiles too. The C API's layer setters read the settings and write
  them back (`bk_img_doc_layer_info` / `_set_info`), so two threads setting fields of one layer at once can lose one
  change (Python's `Layer` properties likewise).
- 1b1: `.bkimage` files are read whole into memory (`open` reads the file, then parses it); tiles load all at once
  (no lazy loading of layers yet). A manifest key a newer version adds needs a version bump (version 1 readers
  refuse unknown keys, as made by a newer brightkiln). Importing an animation keeps each frame's composed canvas,
  not the frames as stored (their offsets, disposal and blending): exporting back to an animation is not done
  yet. Layer export names come from brightkiln's own template (not `batch::Template`), with no `{ext}` or folders.
  The preview is drawn by flattening the whole document again at save (no reuse of a renderer's tiles). Python's
  `export_layers_to` gives how many files it wrote (the C call gives no paths); Rust's gives the paths.
- 1b2a: reading checks a data descriptor's CRC only (not its sizes), and does not compare a local header's CRC and
  sizes with the central directory's (the central ones are used, as other readers do). Names differing only in
  case are not caught by `safe_path`. The archive comment is raw bytes (no encoding is defined for it). Archives
  are not changed in place: copy entries with `add_raw` into a new one. C and Python write archives in memory only
  (`bk_zip_writer_save` writes the finished bytes; no streaming entries, which are Rust's `add_from`), and their
  entry options have no raw extra fields; a C reader made from bytes copies them. Methods besides stored and
  deflated, and encryption, are for 0.48 (entries keep what they need). The option text of `EntryOptions` and
  `ZipLimits` lives in `imaging::batch::text::zip`, with the other option sets' text machinery.
- 1b2b: masks baked into alpha round once (the renderer multiplies coverage unrounded), so a file can draw one
  level away where a mask was; each baking with a backdrop merges everything below in its isolated stack, so an
  adjustment near the top of a big document becomes one layer (the topmost one decides; nothing finer is tried).
  Layers outside the canvas lose their outside parts only when baked. An empty (0 x 0) layer is written as one
  transparent pixel. Reading decodes `mergedimage.png` whole for its metadata and depth, and every layer file
  before building (each once, even if named twice); layer files are decoded on one thread each in turn (the
  codecs' own threads only). `strict` changes nothing for OpenRaster files. The ORA text element and
  `selected` are not kept; a stack's `x` / `y` (gone in 0.0.6) are ignored. The density read from `xres` /
  `yres` alone is in pixels per inch, which PNG writes as pixels per metre: saving such a document as OpenRaster
  again reads back in metres (the same within rounding).
- 1b3a: PSD files are read whole into memory, and every layer's channels are decoded before the document is
  built (on threads, one layer per item). Pascal names are read as MacRoman (Windows' Photoshop writes its own
  code page there, but also writes `luni`). A mask's "position relative to layer" flag is not used (psd-tools
  reads the rectangle as the canvas's too). The flattened image's white matte is undone in integers, so colour
  under small alpha is approximate (as in every reader). Only the main `Lr16` / `Lr32` layer info is read (one per
  file); `Layr` and the 32-bit layers are not. Adjustment layers' own pixels are ignored. ZIP with prediction at
  32 bits is refused (32-bit files are). IPTC, alpha channel names and saved selections have no place in
  `ImageMeta` or a document. Fill layers come in as their stored pixels (no fill is drawn from the `SoCo` /
  `GdFl` / `PtFl` settings), and Photoshop's own blend formulas are not matched (soft light, the hue modes' luma
  weights): blend modes map by name.
- 1b3b: PSD files are written in memory whole (as every brightkiln file), PSD only (no PSB: a side over 30 000
  pixels is refused). Photoshop's own reading of what is written could not be tried here: psd-tools reads every
  file, and Photoshop's formulas for curves, posterize, threshold and some blend modes differ from brightkiln's
  (each written with a note). Opacity is rounded to 1/255 (a warning when that changes it), so a document reads
  back a little different where its opacities were off the grid. The composite is stored over white, as
  Photoshop does, so its colour under small alpha is approximate when read back as an image (the layers are
  exact). A greyscale file (`grey`) holds grey layers only: colour pixels are made grey by luma, and a document's
  adjustments with parts per colour channel are baked first. No JPEG thumbnail, no layer ids (`lyid`), sheet
  colours or the other blocks Photoshop adds, and the blending ranges are the defaults. Masks are written at the
  document's depth with their colour outside them; disabled masks and hidden adjustments PSD holds are kept.
  A pass-through group that is clipped or a clipping base (drawn isolated, with its blend mode) is written
  isolated when its blend mode is not normal (a warning; PSD's pass-through key has no blend mode). Fuzzing
  `psd_roundtrip` found that case, and that the bake test must leave out pixels transparent in both (a baked layer
  is trimmed); `probe_image`'s 2 GB limit on a large GIF (older code, default limits) is noted in
  `dev/sandbox.md`.
- 2a1: a settings change of a group goes through `Document::edit`, which clones the group's subtree (nodes only,
  tiles shared): a change costs the layers in it, not their pixels. The bytes counted are the tiles the steps keep
  that the document does not hold (each once, for the newest step holding it in dropping order, so dropping frees
  exactly what is counted) plus fixed sizes for records (64 bytes) and layer nodes (256 bytes and the name), not
  their real sizes; an open step is counted when it ends, so it can pass the limit while open. Undo does not roll
  back the document's `next_id` (ids are never reused; documents still compare equal). A record that cannot be put
  back (only running out of memory can do that) drops the history. Inside a merged step opened again, the records
  from before it are not merged with the new ones (so `cancel` can give the step back as it was). A change of a
  layer's kind or of the layers in a group is kept as the whole layer (`Command::Replace`). Canvas commands
  (crop, canvas and image size, ...) come with 2d. C: `bk_img_doc_clone` copies the document without its history;
  Python `Layer` setters are a step each unless inside `with doc.step(...)`.
- 2a2: a script plays a session exactly onto the document it was recorded from; onto another document it names
  the layers it did not make by their recorded ids (an id that is free there keeps its layer, as when recorded),
  and the layers it makes get the document's ids. Its pictures are PNG files decoded whole when read (each under
  the open options' limits), and a whole raster is written for a `pixels` command, so a script of large layers is
  large: brush strokes (2c) are written as the pixels they changed, not as the stroke's points. Playing goes
  through a private history and copies the steps over (two passes over the steps' records, no pixels copied).
  Scripts record `apply` and the document-named calls; a history's `set_limits` is an entry, `clear` is not (a
  script plays its steps whatever the history held). C and Python scripts give no access to the entries one by one.
- 2b: the rasterizer has the nonzero rule only (no even-odd), and a pixel holding a crossing of a self-crossing
  outline gets the capped sum of its parts, not the area of their union. C and Python reach it only through the
  selection calls (a direct `bk_img_path_coverage` can come with 0.35's text engine, which can reuse it; PSD
  vector masks could now be rasterized too). Grow and shrink are exact and fast (a distance transform) for hard
  selections only; soft ones cost the canvas times the radius (max 500). The wand and colour range read the merged
  image through the history's render cache (3a1; a document outside a history flattens it each time), and their tolerances are 8-bit units at
  16 bits too. A selection is always a whole-canvas raster (tiles all zero or all selected share one buffer).
  The canvas commands crop, grow and transform the selection with the layers (2d1), and moving or transforming the
  selection's contents moves the selection with them (2d2). A `.bkimage` file with
  a selection read by a 0.34 build from before 2b warns that `SELN` was skipped. The tools' thread count is not
  recorded in scripts.
- 2c1: dabs go along straight lines between the points (no smoothing of the pen's path: the tool controller, 3c,
  may smooth); image tips do not rotate or follow the stroke, and have no scatter, jitter or texture; pressure
  changes only the size and the opacity (not flow or hardness), and tilt and speed are not read. Painting works on
  the stored values (linear light with 4a). Scripts hold a stroke's points (a long stroke makes a long script). Each
  `stroke_add` composites again every canvas tile it touches, from the layer as it was; a live stroke keeps a float
  coverage per canvas tile touched (256 KB each) until it ends. The clone stamp's merged source and picking from
  the merged image render the document as it was through the history's render cache (3a1). A hashed script's hashes
  count the whole document, so they hold only when it is played onto the document it was recorded from. An image
  tip is read whole once per stroke (up to 4096 x 4096).
- 2c2: shapes are rectangles, ellipses, polygons and lines (no rounded rectangles, curves or text yet; `Path` can
  stroke curves, the tools take none); strokes have no dashes, and a stroke's alignment is centred only. A stroke
  outline that overlaps itself (inner corners of sharp turns, a line crossing itself or shorter than its width)
  counts the parts' sum capped at 1 in pixels holding an overlap's edge (2b's rule), so such pixels can come out
  a little darker than the exact area; a closed polygon doubling back on itself can cancel its two sides there.
  Gradients have no dither (8-bit gradients band), no conical or diamond kinds, no colour spaces other than the
  stored one (linear light with 4a) and no hue interpolation. The fill matches colours by their largest sample
  difference only (no anti-aliased edge, no gap closing), and reads the merged image through the history's render
  cache (3a1). A gradient without a selection touches every canvas tile, so it grows a layer to the
  whole canvas.
- 2d1: a crop or canvas size without `delete` keeps every raster whole (a later crop that grows the canvas shows
  what was kept outside), so layers can lie far outside the canvas; resampled steps keep the old rasters (a large
  document's image size or rotation can pass the byte limit and be dropped as oversize). The per-step hash does
  not count the canvas size (as in 2c1: a crop of a document without layers or selection hashes the same). The
  selection after a resample is bilinear whatever the sampler but nearest. `doc_fix::command` now makes geometry
  commands too (two in 27), so the 2a to 2c random sessions run other sequences than before (still passing);
  their whole-canvas mark checks skip steps that change the canvas size (which mark every tile, checked in
  `imaging_doc_geom`). Image size scales about the canvas's corner, so layers off the canvas scale away from it.
  C and Python pass orientations as EXIF numbers and names; there is no C call for a canvas size by an offset
  (only an anchor; a crop takes any offset).
- 2d2: a perspective's window is stretched at most 128 times, so a part shrunk more than 128:1 (near the horizon)
  aliases; a pixel just outside a steep quad may still weigh the image through its stretched window. Each raster of
  a group is mapped on its own (edges where layers meet may soften differently than a flattened image would). The
  lifted part uses the document's sampler and the selection moved with it bilinear, so at soft edges the new
  selection and the moved alpha can differ slightly; the lifted and remaining alpha each round, so together they
  can be a code away from the original. Every transform commits at once (no floating selection: moving contents
  twice resamples twice; a live preview can come with the tool controller, 3c), and free transforms keep the old
  layer (a few of a big layer fill the byte limit). `content_bounds` scans the layer's tiles (all-transparent tiles
  skipped). Moved contents can grow a layer far off the canvas. Turning a layer back can land a pixel away when the
  box's sides differ by an odd number (undoing is exact). C and Python have no angle constructors for
  `Projective` (a turn by an angle is built in Rust, or as a quad), and reach `project` only through the `project`
  step. Noticed, not changed: painting (2c) grows a raster to its tile grid whenever the canvas tiles it touches
  reach past the raster's own grid line, even when the painted pixels lie inside the raster. Builds before 2d2
  refuse a version 2 pipeline as an unknown version (not "unknown step").
- 2d3a: text is laid out by advances only (no kerning, ligatures, shaping or bidi), unhinted, from a font's default
  instance (no variations), one font per layer, lines broken at `\n` only: 0.35's engine. Only bk_sans is built in
  (printable ASCII and a few symbols); other characters draw its glyph 0. CFF (cubic) outlines are drawn by the
  same rule but no CFF font was at hand to test with (bk_sans and the test font are TrueType). A glyph's flattened
  points are rounded to f32 before filling (as `Path` takes them). Each tile fills only the glyphs whose bounds
  reach it, so a pixel can differ by float noise (never past a rounding tie) from filling every glyph. A text
  layer is drawn on every settings change (no partial redraw, no glyph bitmap cache: outlines and advances are
  cached per font, 4096 each) on all cores; drawing a large text costs its area. A drawing is refused past 2²⁶
  pixels, 2²² flattened points, or 2²⁶ points visited by the tiles' fills (each glyph's points once per tile its
  bounds reach): limits found by fuzzing damaged fonts, whose glyphs can be huge and finely flattened. A redrawn turn or crop of the
  canvas can round a few pixels a code apart from turning the old pixels (two flattening checks allow 2 codes).
  `Document::orient` and other inverse maps outside a history may leave a placement a rounding (under 1e-9)
  apart; the history puts it back exactly. Fonts in scripts are written at every use (inline or a file each time
  the same file). The step hash counts a text layer's drawn tiles, so 0.35's redrawing will need a script version.
- 2d3b: C and Python give text and settings as JSON text (a dict in Python) and a font as a file's bytes each time
  (shared when the document already uses equal bytes and face; no font handles). `bk_img_doc_text` leaves out the
  font (`bk_img_doc_text_font` gives its bytes). Setting a text layer's offset through `bk_img_doc_layer_set_info`
  (Python's `Layer.offset`) changes nothing: its placement moves it (`bk_img_doc_translate`).
- 2e1: a filter changes only the canvas (with nothing selected the whole canvas, never the layer's parts outside
  it). Steps that measure the image (auto levels, auto contrast, equalize), diffusion dithers and wrapping edges
  run on all of `E` at once, so their cost is the layer's whole image however small the selection; others run in
  bands whose crops take the summed reach of the steps rounded out to `E`'s tile grid (up to about twice the band's
  area for large reaches). The banded crops match the whole image because 0.33's filters cut their input into
  tiles of the image's own grid; a filter that read across its tiles another way would need its reach rethought
  (the lib test compares every local step). A preview shows nothing until it is finished (no partial results),
  counts progress a band at a time, and runs on a thread of its own (no pool); it is stale once the target's tiles
  are copied, even to the same bytes. There is no `Document::filter` (filters are history commands, as the other
  tools are; C and Python use the handle's history). Scripts record filters as their steps, played by 0.33's code
  again (a later change to a step's results needs a script version, as for the tools).
- 2e2: C's `bk_img_doc_apply_preview` holds the document while it waits for the preview to finish (call
  `bk_img_preview_wait` first to keep the document free). Python's `FilterPreview.wait` gives the state only (its
  error comes when it is applied or drawn). A preview's progress is polled; there are no callbacks.
- 3a1: pass-through groups get no cached tiles (they draw onto what is below them), nor do groups of one layer;
  a group's tiles are kept only for whole canvas tiles a `Renderer` with a cache draws (`Document::render` and
  `flatten` keep nothing). The top stack is blended again on every changed canvas tile (only groups' insides are
  kept). Fingerprints hold a weak reference to each raster tile they name (its few bytes stay allocated until the
  entry goes) and compare an adjustment's step by value. `CacheStats` counts what the cache did, not per renderer
  (`Renderer::tiles_drawn` is the renderer's own). The `.bkimage` preview at save still flattens the document (no
  cache: 1b1). Levels are halved on the stored values (linear light with 4a), one thread per level tile; a level
  tile over many changed canvas tiles is made again whole.
- 3a2: no rotation (3c1 added it); guides belonged to the view (5a1 moved them to the document); the bounds outline a layer's rectangle as
  `extent` gives it (none for an adjustment, or a group holding one). The outline is found on the selection's value
  under each pixel's centre, so below 100% parts thinner than a screen pixel can vanish from it; ants march only as
  the caller moves the phase. Every `update` with something to draw starts a thread (no pool); chunks off the view
  and its next two rings are dropped, the zoom before's kept only until the current is complete. While a chunk is
  missing, the one before (another document) or the zoom before's scaled by nearest shows; a canvas size change
  shows the old chunks until new ones come. `show` copies the whole view into the UI image; the software path
  composes the whole view each call (no dirty rectangles). On a GPU error, `draw_gpu` returns early leaving the
  canvas's clip set to the view. The 16-bit colour of the box average is rounded to 8 bits from the exact sum
  (u128 per pixel), the 8-bit nearest path in integers.
- 3a3a: a C or Python wait ends when the drawing it waited on ends, which a newer update also does (it then gives
  `working`); a render whose drawing was cancelled or replaced meanwhile fails as cancelled rather than waiting for
  the newer one. `bk_img_view_show` copies the view into the UI image under the UI's lock after letting go of the
  view's; `draw_gpu` keeps the canvas's clip as Rust's does (left set to the view on a GPU error). A document
  handle's clone (`bk_img_doc_clone`) gets a cache of its own. Views from C cannot fit a rectangle reaching past the
  canvas's left or top edge (`BkImgRect` is unsigned). The view's settings text writes whole numbers given as
  floats with a `.0` (`"checker_size": 5.0`).
- 3b1: menus draw with the toolkit's draw list only (rectangles, text, images): the check mark is a filled square
  and the radio dot a square with its corners cut (bk_sans has no check or dot glyph), the submenu mark is "→".
  Submenus open as soon as the pointer is on their row (no delay, as there is no wall time; a diagonal move to a
  submenu over other rows switches it). A long menu scrolls by the wheel, the keys and presses on its arrow strips
  (no autoscroll while hovering them). Shortcut labels are words ("Ctrl", "Cmd", "Option"), not symbols. A scope is a
  widget the focus must be inside (a viewport under the pointer but not focused does not count); shortcuts in unnamed
  scopes and of unnamed commands are left out of the shortcuts text. Commands cannot be removed (a `Ui` holds up to
  2²⁰). The menus' popups are drawn after the tree, so an animation's offset or opacity on a widget does not move or
  fade its context menu. `Ui::text` of a menu is its title with its `&` marks.
- 3b2a: dialogs are centred and not movable, without Alt mnemonics on their buttons; a dialog's buttons sit in one
  right-aligned row (no other layouts) and its body is one scroll box (vertical). A hidden open dialog still holds
  input (nothing can be pressed until it shows or closes). `Ui::focus` refuses widgets outside the top dialog. Text with line breaks in
  built-in dialogs becomes one label per line (no wrapping). The dim is one colour over the whole viewport (no blur),
  drawn under the top dialog only. Opening a dialog closes open menus and drops a press held on a widget (its release
  clicks nothing).
- 3b2b: the picker's square is 160 logical pixels and its strips 16 (no option to size them); there is no wheel and no
  eyedropper (5a1: `Tools::sample_once` samples the canvas for an app's eyedropper button). The picker shows sRGB codes as they are (no display transform until 4a).
  Swatches take the pointer but not the focus; presets are 8-bit colours. Fields take text on Enter or when the focus
  leaves (not as typed). A colour dialog adds to the recent colours only on its OK (not `close_dialog(d, 1)` from
  code). The C and Python APIs have no call for the swatch widgets (`Ui::color_picker_swatch_widgets` is Rust's;
  `bk_ui_children` of the rows reaches them).
- 3b3: the grid keeps no original pictures, so a scale or size change asks again for every shown item (an app
  keeps its own cache, as 4b's browser will); copies are shrunk in the stored sRGB values (no linear light) and
  never enlarged; there is no rubber-band selection, no dragging items out (for later) and no type-ahead find;
  Right at a row's end goes on to the next row's first item (the items are one sequence); labels are one line only. A hidden grid keeps the copies that showed when it was last laid out until the budget
  next drops copies. `thumbnail_rect` gives a box for any cached row, also one cut off by the grid's edge.
- 3c1: a turned view samples its plane bilinearly (the selection's outline turns with it and softens; the bounds
  and guides are drawn as overlay lines instead), and on the GPU a turned view is put together on the CPU and
  uploaded whole each frame, as is the box an overlay draws on (no GPU drawing of turned chunks or shapes). Resizing a
  turned view keeps the canvas point at its centre; a new device scale while turned may move it a little. Overlays
  are drawn after the view is put together on every call (no cache). Moving what is selected twice composites twice
  (no floating selection, as 2d2), each arrow press a step of its own. Guides are dragged but not made (rulers, 5a),
  and nothing snaps to them or to the canvas (both done in 5a1). Gestures of two pointers (pinch to zoom or turn) cancel what is under
  way rather than doing anything. 3c2: a free transform's preview maps the whole layer again on every pointer move
  (no low-resolution or partial preview, no thread); there are no numeric fields (width, height, angle by number:
  5a's options bar; 5a1 added `TransformNumbers`), no warp, skew by edges or flip handles; a crop box has no fixed
  ratio or size option (5a1 added both) and a
  straightened canvas box keeps the transparent corners (no largest inner box); the crop is not previewed turned (the
  box turns on the screen). Left open for 3c and later (not built): clone and heal, smudge, warp and liquify,
  quick mask, editing text in place with an IME, rulers and snapping to guides (5a1), pinch and two-finger gestures
  (zoom and turn), image brush tips in the controller.
- 3c3: the controller paints round tips only (image tips need a brush library: 5a); pressure changes size and
  opacity only, tilt and speed are not read. The stabiliser has no catch-up over time (nothing reads the clock), so a
  pointer at rest leaves the string's length undrawn until it moves or lifts. A stroke's points are recorded as
  given (a long smoothed stroke makes a long script, as in 2c1). The eyedropper reads `Document::pick` once per
  move (the merged image through the render cache); it does not pick from outside the canvas or the app's other
  windows. A gradient's stops come from the two colours only (no gradient editor), and an open gradient holds a step
  open: the app finishes or cancels it before changing the history itself. Text is placed, edited as a whole string
  through the app's field and moved; editing in place (a caret, IME) waits for 0.35. Shift+click lines join strokes
  on one layer only and only from the last stroke this controller made. The bench's 500-pixel rows place a dab only
  every 125 pixels, so most of their events paint nothing (read their mean).
- 3c4: C and Python tools need the document's history on (no painting into an untracked document through the
  controller; the document's own calls still work). C has no call listing the commands with their shortcuts
  (`Tools::commands` is Rust's; `bk_img_tools_install` binds them on a `BkUi`, which lists them). Python events
  are polled one C call each (`events` loops). The C fuzz target compares event counts and the final documents,
  not each event's fields (the C test does, on a scripted session).
- 4a1: one intent (relative colorimetric: matrix/TRC profiles have no perceptual tables; absolute colorimetric
  and black-point compensation are not done); profiles built on lookup tables (`A2B` / `B2A`, `mAB` / `mft`),
  CMYK, Lab, device links, named colours and ICC version 5 are refused (CMYK rasters keep the plain ink formula);
  `chad` and `wtpt` are not read (colorants are taken as adapted to D50, as both versions require); a sampled
  output curve is inverted through its rising envelope (flat or falling parts give the first code reaching the
  value). 8-bit transforms go through float64 matrices and a bisection of 255 thresholds per sample (no 3D lookup
  table); 16-bit tables take about 2 MB per transform and are built once on first use. TIFF's own colour tags
  (`WhitePoint`, `PrimaryChromaticities`, `TransferFunction`) and BMP's calibrated endpoints are not read into
  `ImageMeta`, so `Profile::from_meta` sees only what it holds. A `convert_profile` step's warnings have no
  place in a batch report (an unsupported profile fails the step, or is kept silently with `keep_unsupported`).
- 4a2: the view's display transform runs per chunk on the job's thread (8-bit tables per transform, kept while the
  two profiles stay); the UI's own colours (checkerboard, chrome, overlays) are not colour-managed; between pyramid
  levels the view averages transformed pixels; the monitor's profile is the app's to give (no OS query). Converting
  a document converts each layer on its own (blending in the new profile can differ from converting the flattened
  image); masks are coverage and are left alone, as are adjustment layers' settings (their effect in the new
  profile differs). A grey profile kept on import is stored as an RGB profile of its curve, so exporting writes
  that RGB profile, not the grey one. A TIFF file's pages with other profiles keep page 1's unless converted.
- 4a3a: the view's mix between pyramid levels (below 100% between levels) stays on stored values, as does the
  display transform's; text layers are drawn (anti-aliased) on stored values and composited in linear light (0.35
  redraws text); a filter's `Light::Linear` decodes sRGB's curve, not the working profile's; an adjustment layer
  rounds what is below it to the document's depth; OpenRaster and PSD keep no linear option (and their readers
  give stored documents); a document in linear light flattens about 2 to 3 times slower than on stored values
  (floats throughout; the bench rows are reported, not tuned); a profile whose curve is flat or falls somewhere
  does not give every code back after decoding and encoding (the first code of a flat run is given).
- 4a3b: fills, shapes and strokes round their colour to the document's codes before decoding it (gradients decode
  their stops unrounded); the fill matches colours, the wand selects and the eyedropper picks on stored values; the
  clone stamp's merged source is the encoded merged image decoded again; resampled pixel layers in linear light
  are encoded once per operation (repeated transforms round each time, as on stored values); a filter's selection
  mix stays on stored values.
- 4a4: the monitor's profile is the app's to read (brightkiln asks no system); the Mac advice in docs/editor.md
  comes from wgpu 30's and softbuffer 0.4.6's sources and Apple's documentation (device RGB treated as sRGB is
  observed, not documented): not checked on a Mac's screen here. Python's `Curve` has no `from_bytes`; C has no
  call writing a profile into metadata (`bk_img_meta_set_icc` with `bk_img_profile_icc` and `_name` does it); the
  picker's display map in C and Python takes a transform only (Rust takes any `ColorMap`).
- 3a3b: the demo's view lines count chunks as `progress` does (a chunk's base and its outline are drawn apart, so
  a change of settings that leaves the outline alone redraws only bases); the guide's examples poll with short
  waits rather than a frame loop.
- 4b1a: folders are watched by reading them again (every second by default), so a file changed twice within the
  interval, or changed without its size or date changing, may be missed; native watchers, the local time zone and
  dragging files out to other apps are 0.36's platform services. A folder over `max_entries` lists the first
  entries the system gives (not the first by the sort). Keys are FNV-1a hashes of names: two names whose hashes
  collide get keys by name-byte order, so a collision met while watching may give a name another key than a fresh
  listing would. `file_info` reads a file's first 256 KiB (more only for headers that go past it, up to 16 MiB);
  a PSD's EXIF orientation is not applied (as its reader does not), and TIFF's is its first directory's. A hanging
  worker stays a blocked thread until the system answers (at most 4 at once; more hanging files wait their turn).
  Dimensions sort by area only. Python and C reach the browser with 4b3; until 0.36, paths that are not UTF-8 are
  reached from C and Python by entry, not by name.
- 4b1b: previews (`.bkimage`'s, OpenRaster's thumbnail, PSD's, EXIF's) carry no profile and are taken as sRGB, so
  a document in another profile shows unconverted colours in the buckets its preview serves. Thumbnails are 8-bit,
  shrunk on stored values (no linear light) and converted after shrinking (a code away, at most, from converting
  first). A decode cannot be stopped once started (a cancel waits for the file to finish), and each worker may
  hold a large image decoded whole (JPEG is decoded scaled; other formats up to the 100-megapixel limit, on up to
  4 workers at once). Animations give their first frame, TIFF its first page. The disk cache is keyed by the path
  as given (one file reached by two paths is kept twice); on Windows, entries for paths that are not UTF-8 are
  pruned for room only. `file_info` (4b1a) sees a PNG's `eXIf` only within the first 256 KiB. Video and audio
  thumbnails wait for 0.53; an encrypted cache for 0.49.
- 4b2a: type-ahead compares the first cell only, as typed (no search across columns, no accents folded beyond
  `char::to_lowercase`), and a large source without `find_prefix` (all of C and Python's) fills its rows in turn
  on each key; the search resets only by time when the app calls `Ui::step`. A band starts from empty space or a
  row past its first cell's text (other columns of a table count as past it), selects by whole rows in lists and
  tables, and computes the keys of every row it covers on each move (a band over a million rows is slow). A row
  moves among its own siblings only (not into another parent, not between views); the dragged row is not drawn
  under the pointer (only the line). Rows are not dragged out to other apps (0.36).
- 4b2b: a dialog's size is fixed (the user cannot resize it, as 3b2a's dialogs do not move); the path bar's
  parts are buttons of the theme's style (no separators), the "..." menu holds at most 64 parts; folders show an
  icon (thumbnails of folders: 4b2c); the table's columns other than the name have fixed widths; dimensions come
  from `file_info` (the stored size turned by EXIF), a file that cannot be read shows none; the save dialog lists
  images and documents whatever format is chosen; the options shown are each format's main ones (the rest kept as
  the app gave them); the watcher reads the folder every second unless told otherwise, and F5 reads it whole again;
  a typed path is cleaned without asking the system (`a/../b` is `b` even when `a` is a link).
- 4b2c: a folder's thumbnail is kept in memory only, by the folder's own date, so a picture inside it written again
  (which leaves the folder's date alone) shows the old one until F5 or the memory cache drops it; it holds images
  only (no documents) and tries at most 12 files. Renaming moves within the folder only (a slash is refused); there
  is no delete (0.36's Trash) and no undo of a rename. Completion lists one folder level per Tab, ignores names that
  are not UTF-8, and its menu shows at most 32 matches. `BrowserState` holds no dialog size (the dialogs are of a
  fixed size) and no bookmarks (`UserPlaces` has its own text).
- 4b3a: C and Python get the dialogs' and panel's results and events after the fact (no callbacks); a folder
  handle's sort by dimensions uses only the sizes given with `bk_img_folder_set_dims`; paths not UTF-8 work on Unix
  only (elsewhere they are refused or come back with replacements); the disk cache handle and a thumbnailer may use
  the same folder at once (each writes whole files through a temporary name). `bk_img_browser_event_path` gives the
  last event's paths only.
- 4b3b: the guide's browser section is kept lean for 0.36's documentation pass, which also writes the tutorial's
  "File dialogs" and ends with a review by CI tests on GitHub; the guide's dialog examples drive the dialogs by keys
  headless (no window), and its Rust examples are doctests of `EditorGuide`. editor_lab's `browser` section is
  POSIX in C (chdir, getcwd, utime, as the demo's mkdir and opendir), and on Windows its paths would be written
  with `\`, so the disk cache's names (and the lines naming them) would differ there; it changes the process's
  current folder for the section, so a program running it beside other threads that use relative paths would see
  them move (the test runs it alone).
- 5a1: guides are positions only (no colour, lock or name of their own; the view's `guide_color` for all); a turn by
  an angle that is not a quarter leaves them where they are; PSD keeps them to 1/32 pixel and writes Photoshop's
  default grid (`576`), OpenRaster drops them. Rulers are marks for the app to draw (the view draws none) and have
  none on a turned view; their units come from the density alone (no percent, points or picas). Snapping reaches
  guides and the canvas only (not layers' edges, the grid or the selection), stays off while Shift holds a move to
  an axis, snaps a turned crop box or a turned or distorted free transform's handles not at all (a moved box's
  bounds still snap), and a gradient's ends, lassos and a text layer's place never; nothing shows which line it
  snapped to. `set_transform_numbers` always makes a rectangle (no skew fields), a crop's ratio keeps whole pixels
  (so it holds to within a pixel), and a crop box has no fixed-size option beyond `set_crop_box`. `sample_once`
  samples on the canvas only (not from the app's other windows or the screen).
- 5a3: merging draws the layers given over transparency, so a layer that blended in another mode with layers not
  merged may look different afterwards, and merged pixels are stored at the document's depth (drawn again, they
  may differ from before by one level); pixels outside the canvas are dropped; groups holding a layer merged (but
  not merged themselves) do not apply their opacity, blend mode or mask to it. Ungrouping drops the group's
  opacity, blend mode and mask. The layers panel's thumbnails are square, drawn at the row's text size (no mask
  thumbnail: the row's text says "mask"); they show the layer's own pixels, not its opacity, mask or blend mode.
  The navigator ignores the display profile. The history panel cannot go past the oldest step kept ("Start" is
  then that step's state). Filter dialogs offer no convolution kernel; Curves edits points only (no pencil, no
  presets); Levels edits the master channel only; a dialog's OK waits for the filter to finish (no progress
  then). The info panel's colour is the merged image's stored codes (no display transform), and samples one pixel.
  The toolbox is text buttons (icons with 0.36).
- 5b1: the window runs the software renderer only (no GPU path for the app yet) and redraws every frame at 60 a
  second; the window's position is not kept. App scripts set fields without the events a user's typing makes (use
  `type` for that), answer file dialogs by path (the dialog's own browsing is not driven), and cannot drive
  native windows; `wait` gives up after `max_frames`. A script's `open` paths are relative to its base folder and
  `answer file` paths to the output folder. `bk_editor_run` and `editor.run` block until the app quits.

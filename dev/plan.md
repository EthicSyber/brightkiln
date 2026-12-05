# The current version: 0.35.0, Type I

The versions after this one are in [ROADMAP.md](../ROADMAP.md). Each piece is one chat; its CHANGELOG bullet says what
it did.

0.34.0 (image editor) is released and tagged v0.34.0; its pieces are in the CHANGELOG's 0.34.0 section, grouped by
area, and its open points are below.

## Pieces

To be agreed at 0.35's start, from the v0.34.0 commit: a proposal first (pieces, splits, choices), code only after
approval. 0.35 is brightkiln's own text engine (ROADMAP): an in-house TrueType/OpenType reader and rasterizer
replacing the outside one, kerning, line breaking and wrapping, rich text, the same pixels on the software and GPU
renderers, and bk_sans with accented Latin, Greek, Cyrillic and symbols. The proposal must cover:

- the rich-text style model, aligned one to one with CSS properties (font, size, weight, style, colour,
  decoration), so Web Kiln II's computed values and Web Kiln III's rendering plug straight in;
- what moves onto the new engine: the UI's text, `Surface` and GPU text, and the editor's text layers (one font at
  a size and colour in 0.34, drawn from bk_sans's outlines; `.bkimage` keeps their settings, so they are drawn again
  by the new engine), with every result that changes on purpose said so;
- the tutorial's and guides' screenshots and golden images that new glyphs redraw (`tests/editor_guide.rs` compares
  the tutorial's byte for byte: `BK_BLESS=1` after looking at them).
- grapheme clusters (UAX #29) and East Asian cell widths (UAX #11), which 0.40's terminal (cells, cursor moves,
  the UI's cell mode) and 0.41's embedded terminal build on.

0.36 (consolidation) comes right after: the full documentation and library pass, platform services, and the
tutorial's "File dialogs", ending with a review by CI tests on GitHub.

Roadmap reordered (after 3c2): Web Kiln is divided into I to V; Web Kiln I (HTML, CSS and URLs as data, HTML a
data format behind an `html` feature, the rest in `brightkiln::web`) and II (pages and sites from code) are 0.37 and
0.38, every later version moves up by two (III and IV at 0.57 and 0.58, V under "Then"). 0.35's proposal must cover
the rich-text style model aligned one to one with CSS properties (font, size, weight, style, colour, decoration).

Roadmap reordered (after 4a4): numerics is 0.39 (n-dimensional arrays, linear algebra, the FFT, statistics and
random generators, numerical methods, charts; NumPy and SciPy as test-only references), placed before the curves
(now 0.40) and the 3D math (now in 0.42's 3D core) that build on it; every later version moves up by one
(compression, encryption and signatures 0.49, Web Kiln III and IV 0.58 and 0.59). Type III (now 0.56) gains maths
typesetting (TeX-style layout, TeX-like text or MathML), which Web Kiln III uses to draw MathML.

Roadmap reordered (from v0.34.0): the terminal is 0.40 (Terminal I: brightkiln's own low-level terminal layer, and
the UI toolkit drawing to a terminal in a cell mode with the same code and app scripts) and 0.41 (Terminal II: an
embedded terminal emulator with a pseudo-terminal, shown as a widget; bk_mono's regular weight comes with it), after
numerics; every later version moves up by two (curves 0.42, Type II 0.43, 3D core 0.44, compression, encryption and
signatures 0.51, Type III 0.58, Web Kiln III and IV 0.60 and 0.61). macOS and Linux first, the platform part in one
module for Windows later. A mobile dev kit (I to III: iOS/iPadOS, Android, touch UI and editor) is last under
"Then" and stays last: versions added later go before it. Whether Python apps on devices bundle a CPython runtime is
decided when it starts.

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
  deflated, and encryption, are for 0.51 (entries keep what they need). The option text of `EntryOptions` and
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
  thumbnails wait for 0.55; an encrypted cache for 0.51.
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
- 5b2: the tutorial's screenshots are compared byte for byte, so a change to what the app draws (a theme, a font, a
  panel's layout) fails `tests/editor_guide.rs` until they are written again with `BK_BLESS=1` (and the change
  looked at). The options bar's Blend field shows its text cut at the left (the screenshots show "ormal"
  for "normal"), left for 0.36's pass.

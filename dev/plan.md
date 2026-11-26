# The current version: 0.33.0, image processing

The versions after this one are in [ROADMAP.md](../ROADMAP.md). Each piece is one chat; its CHANGELOG bullet says what
it did.

## Done

- 1a raster core · 1b threads, edges, palettes
- 2 codecs I: inflate (2a1), deflate (2a2), PNG decode (2b1) and encode (2b2), JPEG decode in every
  non-hierarchical process (2c1 to 2c3b), faster arithmetic JPEG and no `image` crate in the library (2d)
- 3a filters (and 3a-perf) · 3b1 resizing · 3b2 affine transforms · 3c1 colour adjustments and histograms ·
  3c2 blend modes and compositing
- 4a one way in and out (`Format`), BMP, QOI · 4b LZW, TIFF decode, CCITT, JPEG-in-TIFF · 4c TIFF encode, QOI decode
  rework · 4d1 lossless WebP decode · 4d2 lossy WebP decode with ALPH · 4e1 lossless WebP encode · 4e2 VP8L decode
  fast paths (and a faster lossy loop filter) · 4f1 the animation type (`AnimatedRaster`), composing, GIF read and
  write · 4f2 APNG and animated WebP read and write (4f done)
- 4g1 pipelines (`imaging::batch`: `Pipeline`, `Step`, `apply` / `apply_animated`, `Size` / `Region` / `Anchor` /
  `Overlay`), `auto_orient`, `probe`
- 4g2a batch runs, planned and run one item after another (`Batch`, `Input`, `Output`, `Template`, `OutputFormat`,
  `Existing`, `AnimationIn` / `AnimationOut`, `RunOptions`, `DryRun`, `Progress`, `Report`), `OpenOptions::threads`
- 4g2b batch runs in parallel: workers, admission in order under the memory budget, ordered commit of temporary
  files, panics caught, the Pillow folder cross-check and the `batch_speed` bench (4g2 done)
- 4g3 the text form: `brightkiln_pipeline` / `brightkiln_batch` version 1 through `brightkiln::data`, strict
  reading with the operations' ranges, `Sources` for step pictures, the golden batch document, the `batch_text`
  fuzz target (4g done)
- 4h the JPEG encoder (`jpeg::encode`: baseline and progressive, every colour and subsampling, optimized tables,
  restarts, metadata), with the YCCK decoding fix
- 4i1 lossy WebP stills (`webp::EncodeOptions::lossy`, `LossyOptions`, `AlphaOptions`): our VP8 encoder and the
  `ALPH` plane, near libwebp's sizes and quality
- 4i2 lossy WebP targets (`Target`: size or PSNR, `passes`) and lossy frames in animations (`FrameCoding`)
  (4i done)
- 4j1 the inflater's bytes before an error (the PNG error no longer depends on how the data is fed), the WebP
  writer composing as libwebp does, zero-sized PNM files an error, the lossy bench's alpha PSNR, and the profiling
  kit
- 4j2a the GIF quantizer and nearest-colour search (cells of candidates), byte shortcuts in `convert`, lossy WebP
  token reading and transforms (all bit-identical)
- 4j2b1 the lossy WebP encoder's kernels: vector forward and inverse transforms, quantization, squared errors,
  rate sums and trellis by coding position (bytes unchanged; on the M4, one thread: quality 90 32% faster,
  efforts 4 and 6 7 to 9%)
- 4j2b2 the lossy WebP encoder on all threads, bytes the same for every thread count: the macroblock loop as a
  wavefront, token counting in row bands, the auto filter's levels and the colour conversion on the Runner
  (4j2b done; on the M4 Pro, all threads against 4j2a: quality 75 effort 4 325 to 56 ms, effort 6 839 to 100,
  quality 90 785 to 121)
- 4j3a smaller animations, APNG: `imaging::FrameLayout` (`Optimized`, the default; `AsGiven`, today's bytes) on
  `png::EncodeOptions`, text form `"frame_layout"`; frames rebuilt from the composed canvases (`layout::rebuild`:
  the frame as given or the changed rectangle, `Source` or `Over` with clear unchanged pixels, after each disposal
  of the frame before, chosen by a DEFLATE level 1 estimate), the as-given file kept when smaller
- 4j3b smaller animations, WebP: `webp::EncodeOptions::frame_layout`; the same rebuild with even offsets, no
  Previous, frame 0 cropped, candidates drawn as libwebp draws them (key frames, unblended pixels in a cleared
  frame), lossless or lossy effort 0 estimates, the rebuilt animation compared once more before writing (4j3
  done, and with it piece 4)
- 4k1 TIFF writes JPEG compression (`tiff::JpegOptions` on `tiff::EncodeOptions::jpeg`, text form `"jpeg"`):
  baseline strips and tiles of whole MCUs, the page's tables (optimized from every unit's counts) in JPEGTables,
  YCbCr with its subsampling tags, RGB, grey and CMYK ink as stored
- 4k2a JPEG writes 12-bit files (`jpeg::EncodeOptions::precision`, text form `"precision"`): extended (SOF1) and
  progressive, 16-bit tables where a value passes 255, Huffman tables always optimized
- 4k2b JPEG writes lossless files (`jpeg::EncodeOptions::lossless`, `jpeg::Lossless`, text form `"lossless"`): SOF3,
  2 to 16 bits, the seven predictors and the point transform, grey, RGB and CMYK coded exactly, a Huffman table per
  component, restarts of whole rows
- 4k3a arithmetic coding (`jpeg::EncodeOptions::coding`, text form `"coding"`): every process (SOF9 / SOF10 /
  SOF11) at every precision, default conditioning; the scan data is byte for byte `jpegtran -arithmetic`'s
- 4k3b progressive scan scripts (`jpeg::EncodeOptions::scans`, `ScanScript` of up to 32 `Scan`s, text form
  `"scans"`) and extended XMP, written (a long packet, or the `XML:com.adobe.xmp.extended` entry) and read (that
  entry, after its GUID and MD5 check out) (4k3a and 4k3b came as one tarball; 4k3 done)
- 4k3c cross-check gap closed: the JPEG committee's reference decoder reads our arithmetic-coded lossless files
  (as their Huffman twins), and the `coding` docs say which readers take arithmetic-coded files
- 4k4a lossy WebP decode speed (pixels unchanged): a pipeline on `DecodeOptions::threads` for frames of 1 024
  macroblocks or more (tokens on the calling thread, reconstruction, loop filter and conversion behind it, the
  `ALPH` plane beside; 4k4a1 the pipeline, 4k4a2 the reconstruction as its own stage), U and V filtered in one
  16-lane kernel, the conversion straight into the tiles
- 4k4b the lossy encoder's serial parts (files unchanged): the alpha plane's filter tries and the VP8L encoder's
  cache choice, candidate costs and symbol writing on the Runner's threads, the colour conversion reading the
  raster's rows (no RGBA copy) (4k4b1); the boolean writer renormalizing in one shift, the tokens walked on
  threads and each partition coded on its own thread (4k4b2)
- 4k4c `FrameLayout::Optimized` on animations already small (files unchanged): the rebuild's diffs and comparisons
  only inside the rectangles that change, states and candidates drawn on one scratch canvas and taken back, the
  composed canvas lent rather than copied, and no estimate when every candidate is one raster (4k4 done)
- 5a1 imaging from C: rasters, metadata, decode / open / encode / save / probe, formats, controls, option text
  (`OpenOptions`, `EncodeOptions`, `ConvertOptions` `from_text` / `to_text`), `BK_ERR_LIMIT` / `BK_ERR_CANCELLED`,
  `tests/ffi_imaging.rs`, `tests/c/imaging_smoke.c`, the `options_text` fuzz target
- 5a2 imaging from Python: `brightkiln.imaging` (`Raster`, `PixelFormat`, `Meta`, `Format`, `Control`, `decode` /
  `open` / `encode` / `save` / `probe`, keyword arguments as option text, numpy copies), `test_imaging.py`,
  `test_imaging_rust.py` with `examples/imaging_ffi_reference.rs` (5a done)
- 5b animations, TIFF pages and metadata entries from C and Python (`bk_img_anim_*`, animated files, `bk_img_tiff_*`,
  text entries, raw PNG chunks and JPEG segments; `ComposeOptions` text; Python `Animation`, `Frame`,
  `tiff_pages`, `encode_pages`, `Meta.text` / `png_chunks` / `jpeg_segments`)
- 5c1 single-image operations from C and Python: new steps `transform`, `resize_by`, `crop_subpixel`,
  `alpha_to_grey`, `alpha_from_grey`; `Step::from_text` / `to_text`; cancel inside convert and quantize;
  `bk_img_apply`, `bk_img_sources_*`, `bk_img_step_*`, `bk_img_orient`, `bk_img_auto_orient`; Python step methods
  from one table, `Raster.apply`, `index`, `dither`
- 5c2 two images and data out from C and Python: `bk_img_blend`, `bk_img_composite`, `bk_img_histogram*`,
  `bk_img_auto_levels_settings` / `_auto_contrast_settings`, `bk_img_edges`, `bk_img_quantize`, fixed palettes; the
  `imaging_ffi_calls` fuzz target; resizing no longer panics on large upscales of tiny images (5c done)
- 5d1 pipelines and batch runs from C: run, apply and report text (`brightkiln_report`); `bk_img_pipeline_*`,
  custom steps (`BkImgCustomStep`), `bk_img_batch_*`, `bk_img_report_*`, `bk_img_control_progress`
- 5d2 pipelines and batch runs from Python: `Pipeline`, `Batch`, `Report`, `Item`, `Output`, custom steps of Python
  code, `Control.progress` (5d done, and with it piece 5)
- 6a the imaging docs: `docs/imaging.md` (Rust, C and Python side by side; its Rust examples are the
  `ImagingGuide` doctests), the C part of `docs/c-api.md`'s imaging section, `docs/reference.md`'s `imaging`
  section (checked by `test_docs.py`), tutorial chapter 20; fixed on the way: PNG writes inch densities as pixels
  per metre
- 6b the image_lab demo: `examples/image_lab.rs`, `examples/image_lab.c`, `python/image_lab.py`, the same files
  from all three (`tests/image_lab.rs`, `python/tests/test_image_lab.py`)

## Next, in order

Piece 5 is pushed (3ab2150). Piece 6 (docs, the image_lab demo, the 0.33.0 release) comes as one tarball per
sub-piece (6a, 6b, 6c; each on top of the one before), each checked on the Mac with `scripts/test_quick.sh` and
committed locally; after 6c, `scripts/test_all.sh` once, then push and tag v0.33.0. Rules agreed for piece 6: the
Rust results stay byte for byte as they are (a bug found on the way is fixed with a test and its own CHANGELOG
bullet); docs and demos change no library behaviour; tests use temporary folders only, and no two names differ only
in case.

The 5c / 5d proposal (agreed):

- 5c1 single-image steps (done, see "Done"). No `grow` step (`grow` is a `Rect` helper; `pad` grows an image with
  any edge); indexing and dithering with a palette given are the `convert` step (`palette`, `dither`), with Python
  shortcuts `index` / `dither`. One-off calls take pictures only from a sources handle (a name not there is an
  error naming it), never from files; pipeline and batch documents still read files.
- 5c2 two images and data out (done): `bk_img_blend`, `bk_img_composite` (mask through sources), `bk_img_histogram`
  (`BkImgHistogram` handle: bins, channels, pixels, counts, `BK_IMG_HIST_LUMA`), `bk_img_auto_levels_settings` /
  `_auto_contrast_settings` (`{"levels": ...}` step text out), `bk_img_edges` (magnitude and direction),
  `bk_img_quantize` (one palette over n rasters), `bk_img_uniform_palette`, `bk_img_grey_palette`; Python
  `blend`, `composite`, `histogram`, `auto_levels_settings`, `edges`, `quantize`, palettes; the
  `imaging_ffi_calls` fuzz target (bytes as a sequence of C calls on a pool of small handles, results equal to
  Rust, live handle counts back where they started).
- 5d1 from C (done): `RunOptions` text (`in_flight`, `max_in_flight_bytes`, `stop_on_error`, `dry_run`; threads, cancel and
  progress from the control), `ApplyOptions` text (`limits`, `compose`), `Report::to_text` / `save` (a
  `brightkiln_report` version 1 document: header, `to_data`'s fields, `error_kind`; `to_data` unchanged);
  `BkImgPipeline`, `BkImgBatch`, `BkImgReport`; custom steps as a `BkImgCustomStep { run, release, user }` struct
  (inputs live only during the call, outputs taken over, `bk_img_set_error`, run on worker threads in batch
  runs); `on_item` in item order on the calling thread (non-zero return cancels); `bk_img_control_progress`;
  `bk_img_report_take_output_bytes` beside the copying call. `Output::Sink` stays Rust-only.
- 5d2 Python (done): `Pipeline`, `Batch`, `Report`, custom steps (each call on worker threads takes the GIL; the ctypes
  callback objects kept alive by every pipeline, batch and clone holding them; an exception fails the step), an
  exception in `on_item` cancels the run and is raised again with `.report`; `Control.progress`.

Piece 5's agreed shape (the 5a proposal):

- C: `bk_img_*`, types `BkImg*`; handles are checked table entries (`*_free`, `*_live_handles`), operations give
  new handles, encoded bytes are freed with `bk_buffer_free`. Errors: `BK_ERR_LIMIT` (-11) and `BK_ERR_CANCELLED`
  (-12) are new; `bk_img_error` gives the kind (`BK_IMG_E_*`) and byte; option text errors are `BK_IMG_E_TEXT`,
  placed through `bk_data_error_*`. `BkImgControl` carries the threads and a cancel flag (threads are not in the
  option text, which keeps the batch documents' schema).
- Option text is the text form's own schema; standalone option sets add only what a batch run sets itself
  (`apply_orientation` in the open options).
- Python `brightkiln.imaging` over ctypes: keyword arguments build the option text; pixel views are copies into
  memory Python owns (`to_numpy`, `from_numpy`, `with raster.edit() as a:`), as rasters are copy-on-write tiles.
  Exceptions: `ImagingError(BrightkilnError)` with `LimitError`, `FormatError`, `ImagingIOError` (an `OSError`),
  `InvalidError` (a `ValueError`) and `Cancelled`; option errors are `brightkiln.data.DataError`.
- 5c adds the single-image operations missing from `Step` as new steps (affine transform, `resize_by`,
  `crop_subpixel`, alpha to and from grey, `grow`, dithering and indexing with a palette given); two-image
  operations (blend, composite with a mask) and data out (histograms, palettes) get their own calls.
- 5d: custom steps from C and Python (run on worker threads in batch runs), `RunOptions` text, a written
  `brightkiln_report` document.
- Each tarball adds its functions to the reference list in `docs/c-api.md` (`test_docs.py` checks every `bk_`
  name); the guide is 6a.

- **Pieces 5 and 6**, delivered in stages, each tested and committed before the next; `test_all.sh` after 5d and
  after 6c. Option sets go through the text form (strict, with ranges, one schema everywhere); Python keyword
  arguments build it.
  - **5a** rasters (create, from bytes, formats, pixels, convert), the metadata handle, errors (kind, message,
    offset), limits and threads, `decode` / `encode` / `probe` / `Format` with options as text; Python
    `brightkiln.imaging` with buffer and numpy views. Done (5a1, 5a2: see "Done").
  - **5b** animations (frames, compose, decode / encode animated), TIFF pages, metadata entries. Done (see
    "Done").
  - **5c** operations: filters, resampling, transforms, adjustments and histograms, compositing, convert /
    quantize / dither, orientation. Done (5c1, 5c2: see "Done").
  - **5d** pipelines and batch runs (text in and out, progress callback, cancel, reports). Done (5d1, 5d2: see
    "Done").
  - **6a** docs (`docs/imaging.md`, reference, C API, tutorial). Done (see "Done").
  - **6b** the image_lab demo (the prompt replaced the windowed Python app planned earlier): headless, in Rust,
    C and Python, the same files from all three. Done (see "Done"). A windowed image browser is left to 0.34's
    image editor.
  - **6c** the 0.33.0 release: version, CHANGELOG section (dated the day 6c is delivered), ROADMAP, README, docs,
    this plan closed with "Left open" carried into 0.34's notes.

All Rust and in-house from the published format descriptions (RFC 9649 for WebP, RFC 6386 for VP8, and so on);
`image` is a dev-dependency for cross-checks only.

## Left open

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

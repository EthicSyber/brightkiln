# The current version: 0.34.0, image editor

The versions after this one are in [ROADMAP.md](../ROADMAP.md). Each piece is one chat; its CHANGELOG bullet says what
it did.

0.33.0 (image processing) is released: its pieces are in the CHANGELOG's 0.33.0 section, and it is tagged v0.33.0
once 6c passes `scripts/test_all.sh` and is pushed.

## Pieces

To be agreed in 0.34's first chat, from the ROADMAP: an image editing app in its own window, built on the UI
(layers, selections, brushes and shapes, the filters of 0.33, history, export). Start with a proposal of about five
pieces and their sub-pieces, and write code only after it is approved. The windowed image browser that 0.33's plan
once gave image_lab is left to this editor.

## How pieces go (from 0.33)

- One tarball per sub-piece, each on top of the one before, applied with `tar xmf`; each checked on the Mac with
  `scripts/test_quick.sh` (what `dev/quick.txt` lists) and committed locally; `scripts/test_all.sh` once when a
  piece is complete, then push.
- Library results stay byte for byte as they are unless a piece changes them on purpose; a bug found on the way is
  fixed with a test and its own CHANGELOG bullet. Tests use temporary folders only, and no two names differ only in
  case.

## Left open from 0.33

Carried as they were at the release; the imaging points are where the editor may run into them.

- Colour management stops at tags (0.33): ICC profiles, gamma and chromaticities are kept and written, not applied.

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

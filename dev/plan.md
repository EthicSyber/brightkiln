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

## Next, in order

- **4j** open issues (4j1 and 4j2a done), in this order:
  - **4j2b** the lossy WebP encoder's speed, bytes the same for every thread count. The Mac profile (`sample`, 6 MP,
    one thread) at quality 75 effort 4: `fdct` 22%, `luma4` 16%, `encode_mb` 12%, `block_rate` 10%, `luma16` 6%,
    the decoder's `transform` 5%; at quality 90 `block_rate` 29% and `luma4` 21%; at effort 6 `trellis` 46%; the
    filter-level search does not show (dropped from the plan). Work: SIMD-friendly integer `fdct`, transforms,
    quantization, SSE and rate sums (`block_rate`, `trellis`), and the macroblock loop as a wavefront (row r
    encodes x once row r - 1 has done x + 1; neighbour data passed between rows as messages, safe Rust; tokens
    still written in order afterwards). Checked by the lossy bench's files byte for byte, the same bytes for 1 to
    8 threads at every effort, and a test counter for the wavefront.
  - **4j3** smaller animations, agreed design: `png::EncodeOptions::frame_layout` and
    `webp::EncodeOptions::frame_layout` (a shared `imaging::FrameLayout`: `Optimized`, the default, rebuilds frames
    from the composed canvases, `Libwebp` rounding for WebP and `Exact` for APNG; `AsGiven` keeps today's bytes),
    text form `"frame_layout"`. Each frame after the first tries the previous frame's disposal (None, Background, and
    Previous for APNG) by its own blending (`Source`, or `Over` with unchanged pixels clear, only where every changed
    pixel is opaque and the colour type already has a clear value) and the frame as given; candidates are ranked by a
    quick estimate (fast deflate, lossless WebP effort 0) and only the winner is encoded at the requested settings (a
    fixed order on ties); a shared indexed palette is kept; an unchanged frame becomes a minimal one (frame count and
    delays kept). Lossy frames get the same candidates. Existing tests that inspect the written frames get `AsGiven`.
    Text form `"optimized" | "as_given"` (not `Smaller`: webp's `FrameCoding` has one). Cross-checks: Pillow,
    anim_dump and apngdis give the input's canvases; bench rows of size and time, plus an animation given as whole
    canvases.
- **Pieces 5 and 6** in one chat at the end, delivered in stages 5a, 5b, ... then 6, each tested and committed
  before the next:
  - **Piece 5**: the C API and Python for all of imaging.
  - **Piece 6**: docs, an image_lab demo, the 0.33.0 release.

All Rust and in-house from the published format descriptions (RFC 9649 for WebP, RFC 6386 for VP8, and so on);
`image` is a dev-dependency for cross-checks only.

## Left open

- TIFF still writes no JPEG compression (`tiff::Compression::Jpeg`); the JPEG encoder could now provide it.
- JPEG writing has no 12-bit, arithmetic-coded or lossless files, no extended XMP and no custom progressive scripts.

- Lossy WebP token decoding is about half of a decode with many tokens; 4j2a took 3 to 6% of the instructions (the
  bit reader is libwebp's own scalar form); the loop filter and the YUV conversion are next.
- 4e2's instruction counts (callgrind, x86) fell 15 to 28%, but the M4 times only 1 to 16%: the next speed work
  should be profiled on the Mac (Instruments). See `dev/sandbox.md`.
- The APNG and WebP animation writers keep frames as given (no cropping to what changed, no choice of blending or
  disposal for size, as apngasm and libwebp's encoder do); `AnimatedRaster::from_canvases(.., true)` crops before
  writing (4j3).

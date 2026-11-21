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

## Next, in order

- **4i** lossy WebP encoding, as approved in the 4h/4i proposal (see the 4h chat): **4i1** the VP8 encoder for
  stills (`webp::EncodeOptions::lossy: Option<LossyOptions>`, quality `f32`, effort 0 to 6, filter strength and
  sharpness, segments, SNS, partitions, the ALPH alpha plane with `AlphaOptions`), its tests, fuzz target, bench
  rows (in `tests/imaging_lossy_bench.rs`), Pillow cross-check and text-form keys; **4i2** `Target` (size or PSNR,
  `passes`) and lossy frames in `webp::encode_animated` (`frames: FrameCoding` `AsStill`, `Smaller`, `Each`), with
  their text keys. One chat, two tarballs, if they fit. `webp::EncodeOptions` loses `Eq` (approved). Defaults:
  quality 75, effort 4, `filter_strength` 60, `strong_filter` true, `sharpness` 0, `auto_filter` false, `segments`
  4, `sns` 50, `partitions` 0, alpha quality 100 / filter `Fast` / effort 1, no target, `passes` 6; `lossy: None`
  keeps today's lossless output bit-identical. Checks: Pillow (libwebp) decodes our files to exactly our pixels;
  sizes 0.8 to 1.25 times and PSNR within 1 dB of Pillow's encoder at the same quality and method.
- **4j** open issues, in this order:
  - **4j1** the two bugs under "Left open": the PNG error that depends on how the data is fed (the inflater
    reporting a later DEFLATE error before bytes it had produced), and the WebP composed-canvas rounding
    (`OverMath::Exact` against players' rounding). They change error results and output bytes, so they land before
    the C API and Python describe them.
  - **4j2** speed, profiled on the Mac (Instruments), results bit-identical: lossy WebP token decoding, the GIF
    quantizer and the nearest-colour search (`to_indexed` too).
  - **4j3** smaller animations: the APNG and WebP writers crop frames to what changed and choose blending and
    disposal for size.
- **Pieces 5 and 6** in one chat at the end, delivered in stages 5a, 5b, ... then 6, each tested and committed
  before the next:
  - **Piece 5**: the C API and Python for all of imaging.
  - **Piece 6**: docs, an image_lab demo, the 0.33.0 release.

All Rust and in-house from the published format descriptions (RFC 9649 for WebP, RFC 6386 for VP8, and so on);
`image` is a dev-dependency for cross-checks only.

## Left open

- TIFF still writes no JPEG compression (`tiff::Compression::Jpeg`); the JPEG encoder could now provide it.
- JPEG writing has no 12-bit, arithmetic-coded or lossless files, no extended XMP and no custom progressive scripts.

- Lossy WebP token decoding (about 20% of a 6 MP lossy decode) was not sped up in 4e2.
- 4e2's instruction counts (callgrind, x86) fell 15 to 28%, but the M4 times only 1 to 16%: the next speed work
  should be profiled on the Mac (Instruments). See `dev/sandbox.md`.
- GIF encoding of photos is dominated by the quantizer and the existing palette mapping in `convert` (about 0.7 s
  and 1.2 to 1.5 s per 6 MP on the sandbox): 5.9 s for the bench's 8-frame photo animation. A faster nearest-colour
  search (results unchanged) would speed `to_indexed` too.
- The APNG and WebP animation writers keep frames as given (no cropping to what changed, no choice of blending or
  disposal for size, as apngasm and libwebp's encoder do); `AnimatedRaster::from_canvases(.., true)` crops before
  writing. The WebP writer's composed-canvas path composes with `OverMath::Exact`, so a player's canvases (libwebp's
  rounding) can differ by one level there where partly clear pixels were drawn over others.
- Found by 4f2's `decode_png` fuzzing, older than 4f2 (the base commit fails the same way): a PNG whose image data
  holds both a bad row (a bad filter type, a palette index past the palette) and, later, a DEFLATE error (a
  distance too far back, a bad zlib checksum) gives the row error when fed in small pieces but the DEFLATE error
  when fed whole (both errors; only the message and offset differ), so
  the target's whole-versus-pieces check fails. The inflater seems to report the later stream error before the
  bytes it had already produced when given more input at once. Not changed in 4f2 (it would change error results).

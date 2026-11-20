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

## Next, in order

- **4g3** the text form: `brightkiln_pipeline` / `brightkiln_batch` version 1 through `brightkiln::data`, one-key
  step objects, defaults left out, unknown keys errors with line and column, images by path, the batch_text fuzz
  target; then 4g done.
- **4h** JPEG encoder, and **4i** lossy WebP encode with lossy frames in `webp::encode_animated` (4f2 writes
  every frame lossless): one chat if they fit, with one proposal covering both up front; split 4h / 4i (or further)
  if not.
- **4j** open issues, in this order:
  - **4j1** the two bugs under "Left open": the PNG error that depends on how the data is fed (the inflater
    reporting a later DEFLATE error before bytes it had produced), and the WebP composed-canvas rounding
    (`OverMath::Exact` against players' rounding). They change error results and output bytes, so they land before
    the C API and Python describe them.
  - **4j2** speed, profiled on the Mac (Instruments), results bit-identical: lossy WebP token decoding, the GIF
    quantizer and the nearest-colour search (`to_indexed` too).
  - **4j3** smaller animations: the APNG and WebP writers crop frames to what changed and choose blending and
    disposal for size.
- **Piece 5**: the C API and Python for all of imaging.
- **Piece 6**: docs, an image_lab demo, the 0.33.0 release.

All Rust and in-house from the published format descriptions (RFC 9649 for WebP, RFC 6386 for VP8, and so on);
`image` is a dev-dependency for cross-checks only.

## Left open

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

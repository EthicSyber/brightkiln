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

## Next, in order

Each sub-piece until piece 4 is complete: the Mac runs `scripts/test_quick.sh` (what `dev/quick.txt` lists) and
commits locally; `scripts/test_all.sh` runs once after 4j3, then the commits are pushed (see `dev/checks.md`).

- **4j** open issues (4j1 and 4j2 done):
  - **4j3b** smaller animations, WebP (4j3a did the shared core and APNG): `webp::EncodeOptions::frame_layout`
    and its text form; the same candidates through `layout::rebuild` with even offsets, no Previous, `Libwebp`
    composition (libwebp's key frames and its unblended pixels inside a cleared frame followed when drawing a
    candidate), estimates by lossless effort 0 (lossy frames: lossy effort 0 at their quality; `Smaller`: the
    smaller of both), `Over` for lossy frames only with lossless alpha (alpha quality 100); frame 0 cropped to
    its non-clear box; the existing `plays_the_same` check as the last guard; the as-given file kept when smaller.
    Existing tests that inspect the written frames get `AsGiven`. Cross-checks: anim_dump and Pillow give the
    input's canvases; bench rows of size and time (lossless and lossy, and the photo animation as whole
    canvases). Then `scripts/test_all.sh` (piece 4 done) and the push.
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
- The lossy encoder's serial parts after 4j2b: writing the tokens (one partition by default; a file with
  partitions could write them in parallel), the RGBA copy, the alpha cleanup and padding, and the alpha plane's
  VP8L encode (beside the frame, on its own thread) for pictures with alpha: on the M4 the quality 75 effort 4
  alpha row is 198 ms against 56 without alpha, so the alpha encode is the next thing to speed up there. In the
  all-thread profile the serial parts are the token writing (about 5% of the samples), the RGBA copy (2%) and
  the probability fitting's context pass.
- 4e2's instruction counts (callgrind, x86) fell 15 to 28%, but the M4 times only 1 to 16%: speed work is judged
  by the Mac's `sample` profiles and bench (`dev/checks.md`); the sandbox cannot build for aarch64. See
  `dev/sandbox.md`.
- The animated WebP writer keeps frames as given (no cropping to what changed, no choice of blending or disposal
  for size, as libwebp's encoder does); 4j3b. APNG got `FrameLayout::Optimized` in 4j3a: it chooses frame by
  frame (greedy), can reach a dead end in formats without a clear value (then writes the frames as given), writes
  animations not in sRGB as given, and spends the estimates plus, when the rebuilt file is not much smaller,
  part or all of a second (as-given) encode.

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

## Next, in order

Piece 4 is pushed (f5890de). Piece 4k finishes imaging before pieces 5 and 6; each sub-piece is one tarball (each on
top of the one before), checked on the Mac with `scripts/test_quick.sh` and committed locally; `scripts/test_all.sh`
once after 4k4, then push. Planned chats: 4k1 to 4k3 in one, 4k4 in the next, then piece 5, then piece 6.

- **4k4a** lossy WebP decode speed: a pipeline on `DecodeOptions::threads` (modes and tokens, then reconstruction,
  loop filter and YUV conversion behind), then the filter and the conversion in lanes, then the token reader.
- **4k4b** the lossy encoder's serial parts: the alpha plane's encode on the Runner's threads (its filter trials
  in parallel), token partitions written in parallel, no RGBA copy for RGB8 / RGBA8, a tighter boolean writer.
- **4k4c** `FrameLayout::Optimized` on animations already small: the diff and candidates only inside the frame's
  and the disposal's rectangles, and no second encode when every frame comes out as given.
- 4k1's `dev/quick.txt` also records the "before" profiles and bench rows for 4k4 (4k1 touches no WebP code).

- **Pieces 5 and 6**, delivered in stages, each tested and committed before the next; `test_all.sh` after 5d and
  after 6c. Option sets go through the text form (strict, with ranges, one schema everywhere); Python keyword
  arguments build it.
  - **5a** rasters (create, from bytes, formats, pixels, convert), the metadata handle, errors (kind, message,
    offset), limits and threads, `decode` / `encode` / `probe` / `Format` with options as text; Python
    `brightkiln.imaging` with buffer and numpy views.
  - **5b** animations (frames, compose, decode / encode animated), TIFF pages, metadata entries.
  - **5c** operations: filters, resampling, transforms, adjustments and histograms, compositing, convert /
    quantize / dither, orientation.
  - **5d** pipelines and batch runs (text in and out, progress callback, cancel, reports).
  - **6a** docs (`docs/imaging.md`, reference, C API, tutorial); **6b** the image_lab demo (Python, our window and
    UI: open, pipeline, compare, save); **6c** the 0.33.0 release.

All Rust and in-house from the published format descriptions (RFC 9649 for WebP, RFC 6386 for VP8, and so on);
`image` is a dev-dependency for cross-checks only.

## Left open

- TIFF JPEG (4k1) is written at 8 bits only and baseline only: our TIFF reader, default libtiff builds and Pillow
  read no 12-bit JPEG pages, and progressive or arithmetic strips are poorly supported by readers.
- JPEG writing: no DAC segment is written (the default conditioning only); scan scripts hold up to 32 scans; a
  long XMP packet goes whole into extended XMP (properties are not split between the main and extended packets).
  Pillow cannot read arithmetic-coded files over about 64 KB (its own limit, jpegtran's files too); the reference
  decoder (pylibjpeg-libjpeg) predicts the first sample differently from the standard when there is a point
  transform (its issue, noted in `dev/internals.md`).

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
- `FrameLayout::Optimized` (4j3) chooses frame by frame (greedy, no look-ahead: a choice that helps one frame can
  cost the next), from a quick estimate (sampled rows, DEFLATE level 1 or effort 0), and keeps exact equality of
  pixels (no near-equal pixels as libwebp's lossy `-min_size` tolerates, no merging of frames that change nothing:
  the frame count is kept). APNG writes animations not in sRGB as given, and can reach a dead end in formats
  without a clear value (then writes the frames as given). The rebuild is whole-canvas work per frame: on the M4
  Pro, frames already small cost 28 to 54% more to write for the same bytes (APNG); a second, as-given encode
  runs until it passes the rebuilt file's size. WebP `Over` frames need the frames as given to already make the
  file say it has alpha. GIF keeps its own writer (its frames are cropped by `needs_canvases` only).

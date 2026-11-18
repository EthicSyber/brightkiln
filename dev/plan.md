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
  write

## Next, in order

- **4f2** APNG and animated WebP, read and write, on the 4f1 type: `png::decode_animated` / `encode_animated`
  (`acTL`, `fcTL`, `fdAT`, the default image as frame 0 or `AnimatedRaster::still`, sequence numbers `soft`),
  `webp::decode_animated` / `encode_animated` (every `ANMF` frame, lossless and lossy with `ALPH`; written lossless;
  odd offsets widened from the composed canvas, `Previous` disposal through composed canvases), both in
  `imaging::decode_animated` / `encode_animated` and `Format::can_animate`; first frames through `decode` stay
  bit-identical. Check WebP canvases bit for bit with `OverMath::Libwebp` (against `anim_dump` or Pillow) and APNG
  against Pillow (±1 on partial-alpha over); add APNG and WebP to the `decode_animation` and `animation_roundtrip`
  fuzz targets, and animated bench rows.
- **4g** batch pipelines over folders.
- **4h** JPEG encoder.
- **4i** lossy WebP encode.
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

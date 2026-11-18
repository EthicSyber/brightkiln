# Internals worth reusing

Where things are, so a piece builds on what exists instead of writing it again. Update this when a piece adds a
module others will reuse.

## Shared pieces

- `compress`: inflate / deflate, zlib and gzip, Huffman tables (`compress::huffman::canon` is the shared
  canonical-code count, used by `Table::build` and VP8L), `Limits`.
- `png`: `ImageMeta`, `Decoded`, the decoder and encoder conventions, palette and grey handling.
- `jpeg`: EXIF orientation and density (`jpeg::meta` helpers), `soft` warnings.
- `bmp`, `qoi`, `tiff`: the encoder shape and options, `soft` warnings, partial decoding.
- `imaging::file`: `Format` (`detect`, `can_decode`, `can_encode`), `decode` / `encode` dispatch, `OpenOptions`.
- `imaging::meta`, `orient`.
- `Raster`: `shell`, `with_tiles`, `put_row`, `from_bytes`, `set_palette`, `convert`, `read_rect`, `write_rect`;
  `raster::alloc_zeroed` for fallible buffers.
- `Runner`: `bands`, crate-private `items`.
- LZW (`imaging/lzw.rs`): one string table, for TIFF now and GIF later.

## WebP

- `webp/mod.rs`: `parse` sorts the chunks into a `File` (image chunk, the last `ALPH` before a `VP8 ` image, first
  ANMF frame, VP8X alpha flag, ICCP / EXIF / XMP, trailing bytes); VP8X flags that disagree with the chunks are
  `soft` warnings; `metadata` reads EXIF (orientation applied and density read with `jpeg::meta`'s helpers),
  ICC and XMP; `lossless` / `lossy` build the raster, `damaged` handles partial data; animated first frames go
  on a transparent RGBA canvas when they don't cover it.
- `vp8l::stream(data, at, width, height, limits, strict, warnings)` returns an `Image` (ARGB `px`, `steps` in
  stream order, complete `rows`, `damage`); `transform::render(img, Out, &Runner)` undoes the steps into tiles
  (`undo_whole` up to the last predictor, then `undo_row` by bands), `Out::Indexed` for palette images;
  `transform::plane` for alpha.
- `compress::huffman::canon` is the shared canonical-code count (`Table::build` and VP8L use it).
- 4e1's encoder: `webp/encode.rs` (`EncodeOptions`, `EncodeStats`, `TransformKind`, hidden `Force`, raster to
  ARGB or indices, container and metadata), `webp/vp8l_enc.rs` (bit writer, prefix codes with run-friendly
  smoothing, histograms, hash-chain `Finder` with `find_from` hints and `all(runner)` in fixed spans, greedy and
  cost-model `parse`, cache choice, `cluster`, `entropy_image`, transforms, `analyze` / `candidates`,
  `encode_kind`, `stream`); `transform::predict_any` is the decoder's predictors by runtime mode, which the encoder
  uses. `webp::encode_forced` + `Force` let tests force each feature; `EncodeStats` says what was written.
- The VP8L test writer (`webp_fix.rs`): `Img`, `Rng` (`next_u32`, `below`), `photo`, `palette_art`,
  `vp8l(&Img, &Opts) -> (stream, Stats)` (stream with its 5-byte header), `vp8l_indexed`, `Opts` / `T` / `Modes`
  / `Entropy` / `Lz` / `Groups` / `Form`, `BitW`, `write_code`, `put_lengths`, `riff`, `simple`, `vp8x`, `anmf`,
  `anim`, flag constants. In `decode_robust.rs` import names explicitly (it has its own `Rng`).
  `webp_libwebp.rs` holds `FILES` (lossless) and `LOSSY` (`#[allow(dead_code)]`): name, bytes, size, mode,
  FNV-1a of dwebp's RGBA with alpha 255 for RGB images, pulled in with `include!`.
- The VP8 test writer (`webp_vp8_fix.rs`, needs `mod webp_fix;` in the including crate): `BoolEnc`, `Frame` /
  `Mb` / `Luma` / `Segs` / `Filt` / `Deltas` / `Probs`, `write(&Frame) -> (payload, Recon, Stats)`, `rgb`,
  `rgb_rows`, `with_alpha`, `encode(&Img, &EncOpts)`, `alph`, `lossy`, `lossy_alpha`.
- 4e2's fast paths: `vp8l.rs` has per-group `root` (all codes fit the 8-bit root table) and `packed` (a 64-entry
  table of whole literal pixels in `Codes::packed`) flags, `leaf` / `sym::<ROOT_ONLY>`, and the test-only `fast`
  module (`PACKED` / `ROOT` / `GENERAL` counters, `set_slow`). `transform.rs` has the byte-lane predictors
  (`spread` / `gather` / `clamp_lanes` / `sad`, `run_lanes` for modes 11 to 13 with `Lanes` scratch), and a
  `reference` module (test-only) with the scalar predictors. `vp8_filter.rs` skips unchanged edges and transposes
  vertical edges with `transpose8`.
- The lib unit tests reach the VP8L test writer as `crate::imaging::webp::webp_fix` (`#[cfg(test)]`, `#[path]` in
  `webp/mod.rs`).

## Reference material

- libwebp's C sources (for exact behaviour where the RFC leaves room, and its tables): see the setup job in
  `dev/checks.md`. `enc/vp8l_enc.c`, `enc/backward_references_enc.c`, `enc/histogram_enc.c`, `enc/predictor_enc.c`
  and `utils/huffman_encode_utils.c` show what cwebp does; `dec/` and `dsp/` what dwebp does. Ours is written
  in-house; tables are copied from them by script.

# Checks before delivery, and the sandbox setup

## Checks (every piece)

Check jobs record each step's real exit code. All of these must pass:

- `cargo test --no-default-features --no-fail-fast`: the new tests and every existing target (imaging, codecs,
  `decode_robust`, `ffi`, `imageio`, `compress`, the lib unit tests and the doc tests), with every bench compiled.
  Read the whole log for every `FAILED`, not only the targets the piece touched.
- The fuzz targets the piece touches built and run for a while (say how long), and the other image fuzz targets
  built (`cargo fuzz build -O` builds them all): tiff_roundtrip, decode_tiff, decode_bmp, decode_qoi, decode_image,
  decode_png, decode_jpeg, png_roundtrip, decode_pnm, decode_webp, webp_roundtrip, decode_gif,
  decode_animation, animation_roundtrip, probe_image, jpeg_roundtrip.
- pytest `python/tests/test_adjust_reference.py`, `test_composite_reference.py`, `test_resample_reference.py`,
  `test_batch_reference.py` and `test_encode_reference.py`.
- `cargo rustdoc --no-default-features --lib -- -D warnings -W missing_docs`.
- rustfmt `--check` on the changed files.
- clippy `--all-targets -- -D warnings -W clippy::type_complexity -W clippy::vec_init_then_push` in four
  configurations: `--no-default-features`, `--no-default-features --features gpu`, default, `--features gpu`, on both
  sandbox toolchains (say which ran).
- `scripts/check_header.sh`: the cbindgen 0.26.0 header unchanged.
- Codec pieces: the regenerated reference corpora decode bit-identically to the reference tools, before and after
  (see `dev/sandbox.md` for how they are made and compared).
- Speed pieces: the bench rows run on the sandbox and reported, with callgrind instruction counts of the decode (or
  encode) alone, old and new code in one job.

## Setup job (background, rerunnable)

- apt: `libasound2-dev libx11-xcb-dev libxcb1-dev xdotool xvfb valgrind libtiff-tools webp giflib-tools gifsicle
  apngasm apngdis pngcheck libjpeg-turbo-progs libjpeg-turbo8-dev rustc-1.91 cargo-1.91 rust-1.91-clippy rustfmt-1.91`; link `/usr/lib/rust-1.91/bin/*` into `/usr/local/bin`. `webp` gives `cwebp`,
  `dwebp`, `webpinfo`, `webpmux`, `img2webp`.
- pip (`--break-system-packages`): `pytest numpy scipy hypothesis pillow tifffile imagecodecs scikit-image`.
- `cargo install cargo-fuzz` (stable, used with `RUSTC_BOOTSTRAP=1`); `cargo install cbindgen --version 0.26.0
  --locked` (to `/root/.cargo/bin`; put that on PATH).
- `cargo check --no-default-features --lib --tests`.
- For reference reading: a scratch crate outside the repo with `libwebp-sys = "0.9"` under `[dependencies]`, then
  `cargo fetch`; the vendored C sources land under `~/.cargo/registry/src/*/libwebp-sys-*/vendor/src`.
- After extracting the tarball: strip `._*` and `.DS_Store`, `git init` and commit as the base.

## Bench

`cargo test --release --no-default-features --test imaging_codecs_bench -- --ignored --nocapture` prints the codec
rows (6 MP, best of 3, ms). Sandbox ms run about 1.8 to 2.1x the M4's for WebP (2.4x for QOI) and are noisy.

`cargo test --release --no-default-features --test imaging_lossy_bench -- --ignored --nocapture` prints the lossy
encoders' rows (6 MP, ms on one thread and on all, bytes, PSNR).

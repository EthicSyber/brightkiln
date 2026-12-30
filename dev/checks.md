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

## On the Mac: the focused check, and `test_all.sh` once per piece

Until a piece is complete (its last sub-piece says so), each sub-piece is checked on the Mac with
`scripts/test_quick.sh` only, then committed locally; `scripts/test_all.sh` runs once when the piece is complete,
and the commits are pushed after it passes. The sandbox still runs every check above for every tarball, so the
focused check covers what only the Mac shows (NEON code, Metal, timings).

`scripts/test_all.sh` cannot stall (0.36, after 3b2): on a Mac it runs under `caffeinate -dims`, and each step
prints the minutes so far. It stops a run, naming the step and the processes it was waiting on, when one process (a
test binary, a C test, pytest; not cargo, compilers or shells) runs longer than `BK_STALL_MINUTES` (20 by default),
or no new process has started for `BK_QUIET_MINUTES` (30: a compiler or cargo hung). Steps have no time limit unless
`BK_STEP_MINUTES` is set. Since 0.36 4x it builds the doc tests together (`scripts/rustdoc_merged.sh`; an example
that does not compile then fails them all, and `cargo test --doc <a part of its path>` names it; `BK_DOC_TESTS=single`
builds them one by one) and tests at `opt-level` 1 with debug assertions and overflow checks, in `target/debug` beside
the files of plain `cargo` runs; before, a run took 307 minutes on the Mac, most of it doc tests compiled on their own.
It ends with its longest steps. Fuzzing
on the Mac needs `cargo +nightly fuzz run -O <target> ...` (stable refuses `-Z`; the sandbox uses
`RUSTC_BOOTSTRAP=1` instead), and is not run beside `test_all.sh`, whose slow tests it would push past their limits.

macOS scans each newly built program before its first run: about 40 s for each of our test programs, waited for
outside the tests' own times, which made a `test_all.sh` run take 408 minutes; with the scan off it took 52. Off for
programs run from a terminal: System Settings > Privacy & Security > Developer Tools, the terminal app turned on
(`sudo spctl developer-mode enable-terminal` makes Terminal show there), then quit and reopen it. Both scripts start
with `scripts/mac_scan_check.sh`, which times a new program's first run against its second and warns, with those
steps, when the first takes `BK_SCAN_SECONDS` (1) longer.

`scripts/test_quick.sh` runs `cargo fmt --check`, clippy without default features, and what `dev/quick.txt` lists
for the sub-piece: system declarations (`decls platform` runs `scripts/check_platform_decls.sh`), lib test filters, doc test filters (`doc ImagingGuide`), integration tests, C tests, pytest
files, bench rows with the FNV-1a each file must show, and `tests/imaging_profile.rs` workloads sampled with `sample`. It writes one report, `~/prof/quick.txt` (to send back),
and ends with `QUICK OK` or what failed. Each tarball rewrites `dev/quick.txt` for its own changes. A piece that changes README.md or `docs/`
lists `test_docs.py`, `test_site.py` and `test_wheel.py`: all three read them. A `features default`
(or `features gpu`, ...) line builds the lib, doc and integration tests with those features instead of none,
and the release library for the C tests and pytest with them: the audio and window tests are compiled out without
them, and `run_smoke.c -DBK_GPU` needs the `gpu` feature (0.36 1c2a).

## Setup job (background, rerunnable)

- apt: `libasound2-dev libx11-xcb-dev libxcb1-dev xdotool xvfb valgrind libtiff-tools webp giflib-tools gifsicle
  apngasm apngdis pngcheck libjpeg-turbo-progs libjpeg-turbo8-dev rustc-1.91 cargo-1.91 rust-1.91-clippy rustfmt-1.91`; link `/usr/lib/rust-1.91/bin/*` into `/usr/local/bin`. `webp` gives `cwebp`,
  `dwebp`, `webpinfo`, `webpmux`, `img2webp`.
- pip (`--break-system-packages`): `pytest numpy scipy hypothesis pillow tifffile imagecodecs scikit-image
  python-xlib`.
- `cargo install cargo-fuzz` (stable, used with `RUSTC_BOOTSTRAP=1`); `cargo install cbindgen --version 0.26.0
  --locked` (to `/root/.cargo/bin`; put that on PATH).
- An 8 GB swap file (`fallocate -l 8G /swapfile && chmod 600 /swapfile && mkswap /swapfile && swapon /swapfile`):
  `cargo fuzz build -O` needs more than the sandbox's 7 GB for the lib since 0.35.
- `cargo check --no-default-features --lib --tests`.
- For reference reading: a scratch crate outside the repo with `libwebp-sys = "0.9"` under `[dependencies]`, then
  `cargo fetch`; the vendored C sources land under `~/.cargo/registry/src/*/libwebp-sys-*/vendor/src`.
- After extracting the tarball: strip `._*` and `.DS_Store`, `git init` and commit as the base.

## Bench

`cargo test --release --no-default-features --test imaging_codecs_bench -- --ignored --nocapture` prints the codec
rows (6 MP, best of 3, ms). Sandbox ms run about 1.8 to 2.1x the M4's for WebP (2.4x for QOI) and are noisy.

`-- --ignored --nocapture animation_layouts` (same test file) prints only the animation rows: each animation written
with `FrameLayout::AsGiven` and `Optimized` (4j3), with sizes in bytes and each file's FNV-1a.

`cargo test --release --no-default-features --test imaging_lossy_bench -- --ignored --nocapture` prints the lossy
encoders' rows (6 MP, ms on one thread and on all, bytes, PSNR; the WebP rows also each file's FNV-1a, to compare
files across machines and versions) and `lossy_webp_threads` (quality 75 at efforts 4 and 6 on 1, 2, 4, 8 and all
threads, each run checked to give the one-thread file).

## Profiling on the Mac (`sample`)

`tests/imaging_profile.rs` holds ignored workloads (an untimed setup, then about `BK_PROFILE_SECS` seconds of work,
10 by default; one thread where the operation has a thread option, unless the name says otherwise): `lossy_decode`
(the codec bench's lossy file) and `lossy_decode_ours` (our encoder's, quality 75), both on all threads (the
decoder's default), `lossy_decode_ours_1t` (one thread), `lossy_decode_alpha` (our file of the alpha picture, all
threads), `gif_quantize`, `to_indexed_mapping` (the mapping alone), `gif_animation` (the bench's 8-frame photo GIF),
`lossy_encode_q75e4`, `lossy_encode_q90e4`, `lossy_encode_q75e6`, and on all threads `lossy_encode_q75e4_all` and
`lossy_encode_alpha_q75e4_all`; `apng_layout_photo` and `webp_lossy_layout_photo` (the codec bench's photo animation
written with the optimized frame layout, APNG and lossy WebP). `scripts/test_quick.sh` samples the ones
`dev/quick.txt` lists.
`xctrace` needs the full Xcode; macOS's own `sample` needs nothing, and must finish before the program does (else
it writes nothing), so it starts after the setup and stops well before the end:

```
cd ~/Developer/brightkiln
cargo test --release --no-default-features --test imaging_profile --no-run
B="$PWD/$(ls -t target/release/deps/imaging_profile-* | grep -v '\.d$' | head -1)"
mkdir -p ~/prof
for t in lossy_decode lossy_decode_ours gif_quantize to_indexed_mapping gif_animation \
         lossy_encode_q75e4 lossy_encode_q90e4 lossy_encode_q75e6; do
  "$B" $t --ignored --exact --nocapture > ~/prof/$t.run.txt 2>&1 &
  pid=$!
  sleep 3
  sample $pid 5 -file ~/prof/$t.sample.txt > /dev/null 2>&1
  wait $pid
  { echo "=== $t"; cat ~/prof/$t.run.txt; sed -n '/Sort by top of stack/,/^$/p' ~/prof/$t.sample.txt; } > ~/prof/$t.txt
done
for t in lossy_decode lossy_decode_ours gif_quantize to_indexed_mapping gif_animation \
         lossy_encode_q75e4 lossy_encode_q90e4 lossy_encode_q75e6; do cat ~/prof/$t.txt; done > ~/prof/all.txt
```

Send `~/prof/all.txt`: each workload's "Sort by top of stack" list (self samples per function;
`semaphore_timedwait_trap` is idle threads). The full call trees stay in `~/prof/<name>.sample.txt`.

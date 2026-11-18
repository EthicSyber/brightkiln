# Working in the build sandbox

Notes for Claude's Linux build sandbox (1 to 2 shared x86 cores, small disk, no network beyond package registries and
GitHub). None of this applies on the maintainer's Mac.

## Jobs

- Start background jobs with `setsid nohup bash script.sh > log 2>&1 < /dev/null &`, scripts kept outside the repo.
  Start each job on its own line: `a && setsid nohup … &` sends the whole chain to the background.
- Jobs die when the chat turn ends: finish long jobs within one turn, or make them resumable.
- A foreground command times out after 300 s by default. Wait on jobs with an `until` loop in a foreground call with
  the tool timeout set to 600000 ms (a leading sleep as long as the limit is refused).
- Never edit a script, or the sources a job is building (fuzz builds and clippy `--all-targets` included), while it
  runs. Running already-built binaries is fine: once a fuzz binary is built, run it directly
  (`fuzz/target/x86_64-unknown-linux-gnu/release/<target>`) so source edits don't trigger a rebuild.
- In check scripts, don't pipe a step through `grep` that drops its own `== EXIT` line. When reading logs, match
  `^== ` (a bare `==` also matches rustfmt diff lines).
- Never `pkill -f` a pattern that appears in your own command line. To stop a job, kill the process group of the
  `bash script.sh` process (with `setsid` its PID is its PGID).
- Run rustfmt only when no job is compiling the sources, and re-run the format check after any later edit.

## Builds and disk

- Set `CARGO_INCREMENTAL=0 CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0` for checks.
- Delete `target/release`, `fuzz/target` and any second build's target dir when done; check `df` before long jobs.
- `cargo fuzz build -O` (about 6 minutes for all targets) can be killed for lack of memory when other builds run at
  the same time: run it alone.
- `cargo test` with several `--test` targets stops at the first failing binary: use `--no-fail-fast`. A test-name
  filter applies to every target given (don't mix `--lib <filter>` with `--test` targets).
- clippy: `cargo clippy` runs the first `cargo-clippy` on PATH, so the apt 1.91 needs `PATH=/usr/local/bin:$PATH`
  (and its own `CARGO_TARGET_DIR`); `/root/.cargo/bin` is a newer stable (1.97 in 4e2). Clippy stops at the first
  target with errors, so after fixing, re-run all configurations.

## Fuzzing

- No nightly could be downloaded: `cargo-fuzz` runs on stable with `RUSTC_BOOTSTRAP=1`.
- Run with `<corpus> <seeds> -max_total_time=600 -artifact_prefix=<dir>/`. `decode_webp` did about 135 runs/s on
  264 lossless and lossy seeds (up to 12 KB) and about 240 runs/s with `-max_len=2048` in 4e2; do one run of each.
- 4f1: `decode_gif` did about 50 runs/s and `decode_animation` about 100 runs/s on 120 GIF seeds (Pillow, gifsicle
  and our encoder's files, up to 56 KB); `animation_roundtrip` about 1 200 runs/s from an empty corpus with
  `-max_len=4096`. Round-trip harnesses compare canvases with RGB zeroed under alpha 0 (a `Blend::Source` frame keeps
  the colour of clear pixels; GIF cannot).

## Corpora (outside the repo; regenerate each chat)

- Source images with Pillow/numpy (`python3 -I`): photos from `scikit-image` (`skimage.data` astronaut, coffee,
  chelsea, rocket, camera need no download), palette art, quantized photos as RGB and `P`, a screenshot drawn with
  `ImageDraw`, alpha gradients and cut-outs with garbage RGB under alpha 0, `LA`, `P` with tRNS, tiny and odd sizes,
  16-bit grey, noise; and a 6 MP photo and 6 MP palette art for profiling.
- WebP decode corpus per source: `cwebp -lossless -z 0/3/6/9`, `-exact`, `-near_lossless 60`, `-q 5/50/90/100`,
  `-sns 0 -f 0 -segments 1`, `-m 6 -f 60 -sharpness 5 -strong -partition_limit 50`, `-alpha_q 50 -alpha_filter
  best`, plus animated files through `img2webp`. 4e2: 232 lossless and 270 lossy files from 38 sources.
- Compare FNV-1a of our RGBA (`raster.convert(RGBA8).to_bytes()`) with `dwebp -pam` (dwebp 1.3.2 from apt;
  `-nofancy` for point upsampling), through a temporary example (deleted before delivery).
- dwebp can't decode animated files: compare their first frame through `webpmux -get frame 1`. Make the first frame
  cover the whole canvas (an opaque photo first): `img2webp` crops a first frame with a transparent border, and our
  decoder then composites it on the canvas, which the extracted frame can't be compared with.
- `img2webp` has no `-exact` and no partition option; cwebp has no partition-count option either.
- image-webp 0.1.3's lossless and ALPH decodes match libwebp; its lossy colour does not (up to 126 levels off). Use it
  only for lossless and alpha checks.
- Encode corpus: our encoder at efforts 0, 6 and 9 over the sources, decoded by dwebp and by us.
- GIF corpus (4f1): Pillow-made animations (a sprite moving over a photo, quantized frames, transparent frames with
  each disposal 0 to 3, loop counts), stills (RGB, interlaced, 1 x 1, cut-out, grey, bilevel, noise), each animation
  through gifsicle 1.94 (`-O1/-O2/-O3`, `--colors 16 -O2`, `-i`, `--colors 64 -f`, `-O3 --lossy=60`), and a
  local-table file joined by gifsicle: 72 files. Compare per-frame FNV-1a of our transparent-background canvases with
  Pillow's frames (`seek(i)`, `convert('RGBA')`, RGB zeroed where alpha is 0), and with `gifsicle -U --explode`.
  gifsicle cannot unoptimize files with local tables or complex transparency ("GIF too complex to unoptimize") and
  leaves them as they are: only Pillow is a reference for those.
- Our GIF encoder over that corpus (Auto, Global, Local tables, interlaced): Pillow reads every frame of every file
  as we do; `giftext` (giflib-tools) parses them all; Auto and Local are exact for every file.
- apt `webp` 1.3.2 also ships `anim_dump` (whole composed frames of animated WebP) and `gif2webp`; apt
  `giflib-tools` has `giftext`, `gifbuild`, `gif2rgb`, `giffix`.

## Profiling

- valgrind/callgrind (apt), with `CARGO_PROFILE_RELEASE_DEBUG=true` and a separate `--target-dir`, on a temporary
  example. Build old (a `git worktree` of the base) and new, and compare them in one job.
- Count the decode alone: run the example with 0 and with 1 decode and subtract the totals.
- Profile the bench's own files too (dump them from a temporary test with the bench's options); cwebp files and the
  test writer's files behave differently.
- On x86, `f32::round` is a software call (it inflates counts; one instruction on the M4). `memset` / `memcpy` counts
  are inflated by `rep stos` / `rep movs` (each iteration counts): don't chase them.
- `objdump -d` on the profiled binary shows whether SSE ops appear. The sandbox target is baseline x86-64 (SSE2): no
  `pmulld`, so 16-bit multiplies (`pmullw`) vectorize where 32-bit ones don't.
- Instruction counts overstate M4 gains. In 4e2, 15 to 28% fewer instructions gave 1 to 16% on the M4: the wide core
  already overlapped much of the removed work, and dependency chains (bit reader into table lookup, the left pixel
  in predictors) set its time. Shortening those chains matters more there than counting instructions.

## Speed lessons

- The general converter (`read_rect` into another format) is slow per pixel. For hot paths build per-code tables
  by running the slow path itself over every input (exact by construction), and skip work for tiles with nothing to
  do.
- Decoders writing straight into tile storage (`Raster::shell` + `with_tiles`) beat building a full buffer and
  copying. Doing several per-pixel steps row by row while the row is in cache beats whole-buffer passes.
- A `u32` pixel with byte-lane (SWAR) adds and averages is cheap; `[i16; 16]` lane loops with masks instead of
  branches vectorize partly. Per-pixel byte arithmetic with clamps fits 16-bit lanes in a `u64` with a bias.
- Don't zero scratch arrays inside short loops: hoist them out (once per row).
- Tiny copies (a few elements) are cheaper through `copy_within` than an element loop when they don't overlap.
- Skip a filter's write-back when nothing changed.

# Working in the build sandbox

Notes for Claude's Linux build sandbox (1 to 2 shared x86 cores, small disk, no network beyond package registries and
GitHub). None of this applies on the maintainer's Mac.

## Jobs

- Start background jobs with `setsid nohup bash script.sh > log 2>&1 < /dev/null &`, scripts kept outside the repo.
  Start each job on its own line: `a && setsid nohup … &` sends the whole chain to the background.
- The shell reports such a job `Done` at once (`setsid` forks and its first process exits): the job is still
  running. Check with `ps -eo pid,pgid,etime,cmd` before starting it again (4f2 ran two fuzz builds at once).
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
- 4f2: `decode_animation` did about 1 200 runs/s on 219 APNG, WebP and GIF seeds (corpora and our encoders'
  files, `-max_len=65536`); `animation_roundtrip` (GIF, APNG and WebP) about 220 runs/s, its inputs growing slowly
  from an empty corpus (33 bytes after 10 minutes): give it random seeds of a few hundred bytes too;
  `decode_png` about 420 runs/s, `decode_webp` about 640. `decode_png` stops at once on a crash that is older than
  4f2 (see `dev/plan.md`): run it with `-fork=1 -ignore_crashes=1` to go on.
- 4g1: `probe_image` did about 1 270 runs/s on 243 Pillow-made seeds (every format, a few modes and sizes,
  animated GIF, APNG and WebP; `-max_len=65536`), with no crash in 10 minutes.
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
- Animation corpora (4f2): APNG from Pillow (`save_all`, every `disposal` 0 to 2 and `blend` 0 and 1, lists of
  each, `default_image=True`, RGB / RGBA / P with transparency / L / LA, 1 x 1, odd sizes, noise) and from
  `apngasm out.png frame*.png [num den] [-l2] [-z1] [-f]`; WebP from `img2webp` (`-lossless`, `-lossy -q`,
  `-mixed`, `-min_size`, `-d`, `-loop`), `gif2webp` over Pillow GIFs (lossless by default: it has no `-lossless`;
  `-lossy`, `-mixed`, `-min_size`, `-kmax 1`) and `webpmux -frame f.webp +ms+x+y+dispose[+b|-b] -loop n -bgcolor
  a,r,g,b` (even offsets) with cwebp-made lossless and lossy-with-alpha parts: 27 APNG and 40 WebP files. Our
  writers over those and the GIFs: 146 files. A temporary example printed each canvas's FNV-1a (RGB zeroed under
  alpha 0) with `OverMath::Exact` and `Libwebp` and dumped the raw canvases for a Python script to compare.
- `anim_dump -pam -folder DIR -prefix p file.webp` writes `p0000.pam`, ...; Pillow cannot read PAM (parse the
  header up to `ENDHDR`). `apngdis in.png fr` writes `fr0.png`, `fr1.png`, ... (and `.txt` delays) beside its
  input, not in the current directory: copy the file into a temporary directory first.
- Pillow 12.3 reads APNG with its own composition: `blend_op` OVER is paste-with-mask (partial alpha squared),
  and in a file whose IHDR has no alpha, disposed areas become opaque black. Pillow counts a default image that is
  not part of the animation as frame 0 (`n_frames` one more). apngdis composes properly (its rounding differs from
  ours by 1 per blend of partial alpha). `pngcheck` (apt) checks APNG chunks; `webpinfo` animated WebP.

## Reference tools (4g1)

- Pillow 12.3 is the reference for whole pipelines (`python/tests/test_batch_reference.py`): set every step's light
  to stored first. Its `ROTATE_90` is anticlockwise (our `Orientation::Rotate90` is Pillow's `ROTATE_270`);
  `ImageOps.autocontrast` is per channel (our `AutoLevels`, not `AutoContrast`) and truncates its mapping (mean
  difference about 0.5); `convert("L")` uses Rec. 601 weights (give `ConvertOptions::luma_weights`); `BOX` and
  `alpha_composite` match exactly, `LANCZOS` within one code.
- The setup job's `cargo install cargo-fuzz` may be missing from an earlier run: check `~/.cargo/bin` first.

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

## Batch tests (4g2a)

- PNG can hold animations (APNG): a test that wants an animation written as its first image must use a format
  that cannot (QOI, BMP, PNM, TIFF).
- The Mac's disk ignores letter case: a test must never make two files or folders whose names differ only in case
  (4g2a's `folder_listing` made `b` and `B`, which passed on the sandbox and failed on the Mac).
- `cargo test` integration tests run in parallel threads of one process: give every temporary folder a counter
  as well as the process id (`tests/imaging_batch_run.rs` has `Tmp`).

## Parallel batch tests (4g2b)

- Out-of-order finishing is forced with a `Step::Custom` that sleeps by image width; a custom step that records
  `Progress::snapshot` and a concurrent counter checks admission (how many at once, bytes charged).
- Comparing runs: run every configuration into the same output folder (removed first), so error messages holding
  paths are equal; compare the report, the folder listing with FNV-1a of each file, and the `on_item` / sink calls.
- A test that panics on purpose (custom step, sink, `on_item`) prints the panic message to stderr through the
  default hook; that is expected and the test still passes.
- The sandbox has 2 cores: the tests use up to 8 threads to force interleaving anyway; they ran 15 times in a row
  without a failure.


## The text form (4g3)

- Strings holding `#` (custom shape rows like `"###"`) end a `r#"..."#` raw string early: use `r####"..."####`
  in tests and doc examples.
- Expected error columns in tests: run once and read them off the output rather than counting by hand (the
  position is the value's first character; an object's errors sit at its `{`).
- A check must never build what it checks: `Window::new` for a morphology radius of 4096 builds 67 M cells (half a
  second in a debug build, per call); the text form uses `Window::check`.
- Per-test times on stable: `RUSTC_BOOTSTRAP=1 cargo test ... -- --report-time -Zunstable-options`.
- Fuzz seeds for `batch_text` were dumped by a temporary ignored lib test writing every sample pipeline and batch
  as JSON and as the binary form, each behind its first byte (bit 0: batch, bit 1: binary); delete the test
  before delivery.
- `batch_text` did about 8 900 runs/s on 2 496 such seeds (`-max_len=65536`): 5.3 M runs in 10 minutes, no
  crash; its files are served from memory (a 3 x 2 QOI for any path, paths holding `missing` not found).

## The JPEG encoder (4h)

- apt `libjpeg-turbo-progs` gives `cjpeg` / `djpeg` / `jpegtran`; `libjpeg-turbo8-dev` lets a small C program
  call libjpeg itself (`gcc x.c -ljpeg`), the only easy way to make reference files cjpeg cannot (YCCK:
  `jpeg_set_colorspace(&c, JCS_YCCK)` with `write_Adobe_marker`). Pillow writes CMYK JPEGs with Adobe transform 0,
  never YCCK.
- The YCCK convention was wrong in both our decoder and the test-side JPEG writer's reference (they agreed with
  each other); only an independent file showed it. Check colour conventions against a file another program made.
- A release build of a temporary example is the quick way to compare with Pillow and to time the encoder (a few
  ms per 0.3 MP photo on the sandbox); delete the examples before delivery.
- `jpeg_roundtrip` (fuzz) did about 100 runs/s on 207 seeds (our and libjpeg's files behind a 10-byte header with
  its first byte odd, and random rasters; `-max_len=65536`): 62 000 runs in 10 minutes, no crash. It encodes twice
  per input (baseline and progressive, to compare pixels); with `Restart::Rows` the second may refuse the interval
  (a one-component scan counts blocks per row). `decode_jpeg` on 512 x 512 photos runs under 1 per second: give it
  seeds under 12 KB (about 15 runs/s with `-max_len=16384`).


## The lossy WebP encoder (4i1)

- libwebp's encoder sources (for behaviour and tables) are in the setup job's `libwebp-sys` vendor tree:
  `enc/quant_enc.c` (matrices, lambdas, mode decisions, trellis), `enc/analysis_enc.c` (susceptibility,
  k-means segments, the effort 0 / 1 texture test), `enc/frame_enc.c` (probabilities, skip, stats loop),
  `enc/filter_enc.c`, `enc/picture_csp_enc.c` (RGB to YUV, gamma tables), `enc/picture_tools_enc.c` (clean-up of
  clear areas), `enc/alpha_enc.c` and `utils/filters_utils.c` (alpha filters and their estimate). Tables computed
  at run time there (the gamma tables) are computed by script the same way; `kInvAlpha` is `(1 << 19) / a`.
- Pillow 12.3's wheel bundles libwebp 1.6.0 (`PIL.features.version("webp")`); apt's cwebp is 1.3.2. Both gave the
  same picture of our sizes and PSNR. `Image.save(..., "WEBP", quality=q, method=m)` is the reference at our
  `quality` / `effort`; Pillow decodes our files exactly as our decoder (fancy upsampling, RGBA for alpha).
- There is no `/usr/bin/time` in the sandbox: time a command with `date +%s%N` before and after.
- A quick comparison loop: a temporary example writing our file for `q=.. m=..`, and a Python script running
  `cwebp -q -m` on the same PNG and comparing sizes and PSNR (both decoded by Pillow). Delete the example before
  delivery.
- rustfmt reflows long lines, so edits by exact string must match the formatted text: re-read the lines first
  (a replacement that silently matched nothing left an override in place once).
- Our VP8L encoder is slow on large alpha planes at high efforts (effort 5: 2.3 s, effort 9: 230 s for a 1.2 MP
  disc on the sandbox): the alpha plane uses lossless efforts up to 5.
- `webp_lossy_roundtrip` did about 27 runs/s (16 000 runs in 10 minutes) from 240 random seeds of 50 to 2 000
  bytes behind a 12-byte header (`-max_len=4096`), with no crash; `decode_webp` about 16 runs/s on our 64 lossy
  files (up to 85 KB, `-max_len=16384`), 9 700 runs, no crash. The full `cargo test` took about 25 minutes with a
  fuzzer running beside it (the batch tests over 5 minutes).
- 4i2: Pillow composes our lossy animations (VP8 and VP8L frames mixed, alpha frames over others) exactly as our
  canvases with `OverMath::Libwebp`, with RGB zeroed where alpha is 0.
- 4i2's `webp_lossy_roundtrip` (targets and two-frame animations too) did about 17 runs/s: 10 000 in 10 minutes,
  no crash; `animation_roundtrip` 49 000 runs in 10 minutes from 120 random seeds of 60 to 500 bytes, no crash.

## Bugs and profiling (4j1)

- The repo tarball holds its own `.git` at the base commit: no `git init` is needed, but git refuses it ("dubious
  ownership") until `git config --global --add safe.directory <repo>`. `git stash push <file>` then a test run is
  the quick way to show a new test fails on the old code.
- A tiny temporary example reproduces a whole-versus-pieces bug faster than the fuzz target: build the file by
  hand (chunks with `crc32_update`), decode with `png::decode` and with `PngDecoder` in pieces of several sizes.
- WebP animation cross-check: Pillow makes APNGs with partly clear sprites (`save_all`, every `disposal` and
  `blend`, half-clear backgrounds; it crops frames to their changes, giving odd offsets); a temporary example
  decodes them, writes WebP and dumps the input's canvases composed with `Libwebp` (width, height, count as `u32`
  LE, then RGBA with RGB zeroed under alpha 0); a script compares `anim_dump -pam` and Pillow's frames with them.
  28 files (174 frames) matched exactly after 4j1.
- libwebp's key-frame rule can be hit by a frame after the first: frame 0 is a key frame whatever it is, so a test
  of the "after a cleared frame that covered the canvas" rule needs the covering frame at index 1 or later.
- `tests/imaging_profile.rs` workloads run on the sandbox too (one release binary,
  `target/release/deps/imaging_profile-*`, each test about 5 s): quantize about 1.2 s and convert to indexed
  about 3.2 s per 6 MP there, lossy decode 85 ms (ours, q75) to 142 ms (the test writer's file).
- Changing when a streaming layer reports errors moves the race to the next layer: the inflater's held error let
  the PNG chunk CRC check win when fed whole. Run the whole-versus-pieces fuzz target (`decode_png`) after any such
  change; it found this within minutes.
- `decode_animation` seeded with PNGs mutates into other formats' headers too: within minutes it found that a
  `P5 5 0 255` PNM decoded to a 5 x 0 image (now an error). Give image fuzz targets a few seeds of every format.
- 4j1 fuzz rates (no crash after the fixes): `decode_png` about 185 runs/s on 24 Pillow APNGs, 40 small Pillow
  PNGs and 30 PNM seeds (`-max_len=65536`); `animation_roundtrip` about 60 runs/s from 60 random seeds of 60 to
  500 bytes (36 000 runs in 10 minutes); `inflate` about 2 450 runs/s on 60 zlib streams; `decode_animation`,
  `decode_pnm` and `probe_image` run 3 to 5 minutes each.

## Speed work (4j2a)

- Before touching code, record outputs as FNV-1a lines from a temporary example (decoded pixels of a cwebp corpus at
  many settings, our encodes at every effort and thread count, palettes and indexed conversions with every dither,
  GIF files) and `diff` them after each change: about 2 minutes, and it catches any drift at once.
- On the Mac, `xcrun xctrace` needs the full Xcode; `sample <pid> <secs> -file out.txt` needs nothing but writes
  nothing if the program ends before it does (three of eight workloads came back empty): start it after the setup
  and give the workload more time (`BK_PROFILE_SECS`).
- A `HashMap<u32, _>` with a multiply-only hasher on packed RGBA keys collided badly (hashbrown uses the low bits):
  folding the high half down made the quantizer 3 to 12 times faster. Check custom hashers' low bits.
- A per-row `Cache` that is born cold each row hides a slow search: the real cost was `nearest` scanning 256 entries
  on most misses. Exact candidate lists per colour cell took the mapping from 2.9 s to 0.13 s per 6 MP here.
- Sandbox decode timings swing by 15% between runs (two cores, other work); compare instruction counts
  (callgrind) of old and new on the same file, and leave the wall-clock verdict to the Mac.

## Speed work (4j2b1)

- The golden check: a temporary example (kept outside the repo, copied into `examples/` for a run) writes FNV-1a
  lines of our lossy encodes of 22 sources (skimage crops, a screenshot, cut-outs with garbage under clear
  pixels, an alpha gradient, noise from 1 x 1 to 300 x 1) at 90 settings (every effort at 7 qualities; segments,
  SNS, filters, sharpness, auto filter, partitions, alpha options, size and PSNR targets; two lossy animations),
  each on 1 to 8 threads (flagging any difference), the lossy bench's 7 files and 153 cwebp decodes. Built from a
  `git worktree` of the base and from the work tree into separate target dirs: about 2 minutes per run.
- The sandbox's baseline x86-64 has no 32-bit vector multiply: build with `RUSTFLAGS="-C target-cpu=x86-64-v2"`
  (SSE4.1, like NEON's 32-bit lanes) in its own target dir as a rough stand-in for the Mac's vectors, and time the
  old and new binaries in alternation (runs swing 10 to 25%).
- A temporary `#[ignore]` lib test timing each kernel alone (20 000 blocks, `std::hint::black_box` inputs) shows
  which form vectorizes. Lanes over 16 blocks (one lane per block) gained nothing for the forward transform; four
  lanes per block (its rows, transposed between the passes) were 2 to 3 times faster than scalar; quantization in
  sixteen raster lanes 7 to 14 times.
- `std::array::from_fn` nested inside another `from_fn` was left as a call (`core::array::try_from_fn` showed in
  callgrind with 10% of the instructions): build four-lane arrays as literals and use loops for sixteen.
- A kernel faster alone can make the whole slower: compare whole encodes before moving on (the full inverse
  transform for blocks of code 0 and 1 cost 25%).
- No aarch64 standard library can be installed here (`rustup target add` fails), so NEON code cannot be looked at;
  the Mac's `sample` profile is the judge.
- 4j2b1 fuzz rates (no crash): `webp_lossy_roundtrip` 8 168 runs in 10 minutes (about 14 per second, beside the
  full `cargo test`) from 240 random seeds; `animation_roundtrip` 26 614 runs in 5 minutes from 120.
- Callgrind of the encode alone: run the example once with 0 encodes and once with 1 of the bench's 6 MP photo
  (about 1 minute each at effort 4 under valgrind) and subtract.

## 4j2b2

- The sandbox has 2 cores, so the wavefront's scaling shows only on the Mac (`lossy_webp_threads`,
  `lossy_encode_q75e4_all`); 2 threads here gave about 1.6 times.
- Disk: a `tgt_dev` built with incremental compilation grew to 18 GB and filled the disk mid-build (a linker bus
  error, then "No space left on device"). Build every extra target dir with `CARGO_INCREMENTAL=0`, and remove
  callgrind and micro-bench target dirs once read.


## Smaller animations (4j3a)

- Editing files with Python's `str.replace`: an empty search string inserts the replacement between every
  character (a slice that came out empty did this to a whole test file). Assert the search text occurs exactly
  once before replacing.
- `: (cd dir && cmd)` is a syntax error in bash; comment a script line out with `#`.
- The golden check for "as given is unchanged": a temporary example (kept outside the repo) decodes a corpus of
  Pillow, apngasm, img2webp and gif2webp animations (and each as whole canvases) and prints the FNV-1a of every
  `png::encode_animated` file under 7 option sets; the base build (a `git worktree` of the base commit) gets the
  same source with the new field removed by `sed` (and the new modes cut between marker lines). Its `opt` mode
  writes both layouts, checks canvases, frame counts, delays and sizes, and dumps the optimized and as-given files
  with the input's canvases for a Python script (apngdis and Pillow on both files).
- External readers have their own blending quirks (see 4f2), so the cross-check asks: does the tool show the
  input's canvas, or exactly what it shows for the as-given file? apngdis also gives the default image as a frame
  when it is not part of the animation.
- `cargo test --no-default-features --no-fail-fast` took about 10 minutes here (1 802 tests).

## Smaller animations, WebP (4j3b)

- The golden check for a sub-piece on top of another: build the previous sub-piece's sandbox commit in its own
  `git worktree` and compare all its outputs (here APNG optimized and WebP as given) with the new code's.
- `anim_dump -pam` writes RGB PAMs (depth 3) for frames without alpha and RGBA ones (depth 4) otherwise: read the
  `DEPTH` header.
- Rebuilt frames that are always RGBA set the WebP file's alpha flag, and a reader then gives every VP8L frame as
  RGBA (a test of the probed header caught it): write opaque rebuilt frames as RGB, and allow `Over` with clear
  pixels only when the frames as given set the flag anyway.
- The bench rows' names must be unique for `test_quick.sh`'s FNV check (it greps the row name): prefix them with
  the format.

## TIFF JPEG writing (4k1)

- `tiffcp -c none` on a YCbCr JPEG page keeps the subsampled YCbCr samples (tifffile cannot read them); libtiff's
  own colour conversion is `tiff2rgba -c none in.tif out.tif` (RGBA, uncompressed).
- Our PNG writer reduces equal channels to grey by default, so a reference PNG of a grey picture stored as RGB comes
  back with another shape: compare channels after broadcasting, or save with `reduce: false`.
- The golden check for "existing encoders unchanged": a temporary example (`/home/claude/golden/golden.rs`, copied
  into `examples/` of the work tree and of a `git worktree` of the base) prints the FNV-1a of `jpeg::encode` over
  formats, qualities, subsamplings, progression, tables, colours and restarts, and of `tiff::encode` over every
  other compression and layout: 2 191 lines, about 6 minutes for both builds on the two cores.
- A strong test of abbreviated streams: each strip or tile decodes to exactly the pixels of a standalone JPEG file
  of the same rectangle (padded as the tile is) with the same tables, decoded with linear upsampling as the TIFF
  reader does (not for CMYK, which the standalone file stores inverted).

## 12-bit JPEG (4k2a)

- apt's libjpeg-turbo is 2.1.5 (no 12-bit or lossless programs); pip's imagecodecs bundles libjpeg-turbo 3.2.1:
  `imagecodecs.jpeg8_decode` reads 12-bit and lossless files (12-bit samples as `uint16` 0 to 4095) and
  `jpeg8_encode(a, level=q, bitspersample=12, optimize=True, subsampling='420')` (and `lossless=True,
  predictor=k`) writes the reference files. `imagecodecs.jpegsof3_decode` is a second lossless reader.
- The cross-check kit (outside the repo): `/home/claude/golden/xc12.rs` (skimage photos widened to 16 bits with a
  light blur, six option sets, our decode saved raw) and `/home/claude/scripts/xc12.py`.
- `jpeg::DecodeOptions::default()` gives CMYK files as RGB (`CmykOutput::Rgb`): tests of CMYK or YCCK pixels need
  `cmyk: CmykOutput::Keep`.
- Disk: the work tree's `target/debug` grew to 25 GB (16 GB of deps, 6.5 GB incremental) and the disk filled
  during the checks (pytest's batch reference build failed with "No space left on device"). Remove
  `target/debug/incremental` before the checks, and run them with `CARGO_INCREMENTAL=0`.

## Lossless JPEG (4k2b)

- libjpeg-turbo refuses lossless files whose restart interval is not a whole number of MCU rows ("must be an
  integer multiple of the number of MCUs in an MCU row"); `imagecodecs.jpegsof3_decode` reads no restart markers
  at all. Our decoder reads both.
- The cross-check kit: `/home/claude/golden/xcll.rs` (the 4k2a photos at 8, 12 and 16 bits, seven option sets) and
  `/home/claude/scripts/xcll.py` (both decoders, the source, sizes against `jpeg8_encode(lossless=True)`).

## Arithmetic-coded JPEG (4k3a)

- jpegtran (and libjpeg's transcoder generally) replaces the padding blocks past the right and bottom edges with
  blocks of the last block's DC and no AC, even Huffman to Huffman: compare scan data byte for byte only for
  pictures of whole MCUs (crop to multiples of 16).
- `jpegtran -arithmetic` writes sequential output unless given `-progressive` (libjpeg's simple progression, the
  one our encoder uses for YCbCr and grey) and keeps no restart interval unless given `-restart nB`.
- Pillow 12.3 cannot decode arithmetic-coded files of more than about 64 KB, jpegtran's own included ("broken data
  stream"): its data source suspends, which libjpeg's arithmetic decoder does not allow. djpeg and imagecodecs read
  them.
- imagecodecs' libjpeg-turbo 3.2.1 is built without arithmetic-coded lossless decoding ("Requested feature was
  omitted at compile time"); only our decoder reads those files here.
- The kit: `/home/claude/golden/xcar.rs` (11 option sets per photo, cropped to whole MCUs) and
  `/home/claude/scripts/xcar.py`. The safety check refuses `rm` of a glob in the working directory; write a new
  folder instead of clearing one.

## Scan scripts and extended XMP (4k3b)

- A `Vec` field in an options struct that has `Default` breaks callers' struct update syntax (`..o` moves it, and
  a later `o` fails to compile): our own tests did this. Keep option structs' fields `Copy` (a fixed array and a
  length for lists).
- `jpegtran -scans file` takes the cjpeg script syntax (`0,1,2: 0-0, 0, 2;` per scan) and with `-optimize` writes
  Huffman tables built as ours are, so the scan data can be compared byte for byte too.
- exiftool stops at 1 000 list items with a minor warning; `-m` reads them all. `exiftool -v2` shows the GUID.

## The reference decoder (4k3c)

- `pip install --break-system-packages pylibjpeg pylibjpeg-libjpeg` gives Thomas Richter's libjpeg (the JPEG
  committee's reference implementation): `libjpeg.decode(bytes)` reads every process, arithmetic lossless included
  (which imagecodecs' libjpeg-turbo build refuses). Pass the file's bytes, not a numpy array. It returns the coded
  samples (CMYK as stored, inverted with an Adobe segment); with a point transform its first-sample prediction is
  2^(P - 1) rather than the standard's 2^(P - Pt - 1), so compare such files against their Huffman twins through
  it, and against libjpeg-turbo for the samples.
- The sweep: a temporary example (not kept) wrote 630 lossless files (predictors 1 to 7, point transforms 0, 1
  and 3, precisions 2 to 16, grey / RGB / CMYK, restarts none, rows of 1 and 3, two rows of MCUs; both codings) and
  24 DCT pairs with a list of their settings; `/home/claude/scripts/xcref.py` and two short scripts compared them.

## Applying tarballs (found in 4k)

- `tar xf` restores the sandbox's modification times. When a tarball is applied after a build on the Mac that is
  newer than its files, cargo's mtime check keeps the old build: 4k2a, 4k2b and 4k3's focused checks compiled
  their tests against the 4k1 library ("no field named `precision`") while the release benches had rebuilt. The
  apply command is `tar xmf` (CLAUDE.md); after an `xf`, `touch` the sources (`find src tests fuzz/fuzz_targets
  -name '*.rs' -exec touch {} +`) or `cargo clean`.

## The lossy decode pipeline (4k4a1)

- The golden decode kit: `/home/claude/scripts/mkcorpus.py` (skimage photos at several sizes, odd and tiny sizes,
  noise, an alpha disc with garbage under clear pixels, a gradient alpha; 10 cwebp settings each, and 3 img2webp
  animations: 123 files) and `/home/claude/golden/gdec.rs` (every file whole and cut at 30, 60 and 90%, fancy and
  point upsampling, partial or not, on 1, 2, 3, 4 and 8 threads, flagging any thread count that differs; plus our
  encoder's files with 0 to 3 partitions): 2 064 lines, the same for the base and the new build.
- On the sandbox's 2 cores the pipeline gave 130 to 99 ms (test writer's file) and 78 to 64 ms (ours, q75): the
  Mac's cores decide the real gain.
- A closure returning two `&mut` parts of its argument hits lifetime errors (`split_at_mut` inside a closure): use
  a small `fn` instead.
- The full `cargo test` caught what the golden check could not: `decode_robust`'s huge-header test (a
  16 383 x 16 383 frame with no data) timed out, because the pipeline converted every band before the damage
  error came back. Speed tests of error paths matter as much as the bytes.
- 4k4a fuzz rates (no crash): `decode_webp` (now decoding on 1 and 3 threads and comparing everything) about 10
  runs/s on 101 corpus seeds under 64 KB (6 173 in 10 minutes); `decode_animation` about 28 runs/s; `decode_image`
  about 11 500 runs/s.
- The golden encode kit for 4k4b: `/home/claude/golden/genc.rs` (the corpus sources cropped to 400 x 300, the full
  disc, the astronaut as grey, RGB16, RGBA16 and RGBA8: every quality 5 to 100 at efforts 0 to 6, 20 option sets
  (segments, SNS, filter strengths, sharpness, simple filter, auto filter, partitions, alpha quality, filter and
  effort, size and PSNR targets), exact, and lossless efforts 0 to 9 (7 to 9 on small sources only), each on 1 and
  3 threads): 848 lines.

## The encoder's serial parts (4k4b1)

- The golden encode kit (`/home/claude/golden/genc.rs`, 848 lines) gave the same lines for 1bcd36f and 4k4b1 on 1
  and 3 threads; lossless efforts 7 to 9 only on sources under 20 000 pixels (our VP8L encoder is slow there).
- Thread-sharing inside nested `Runner::items` calls is fine (each call starts its own scoped threads), but a
  runner given to tries as `single()` hid all the encoder's parallel parts: profile the threads' call trees, not
  only the totals (`__ulock_wait` was 40% of the alpha profile: idle threads joining).

## Frame layout inside rectangles (4k4c)

- The golden animation kit: `/home/claude/golden/gani.rs` (made animations in RGB8, RGBA8 and RGB16: sprites cut
  from another picture with every disposal and blend, whole canvases and the same cropped by `from_canvases`,
  noise frames, odd offsets and a first frame not covering the canvas; a palette animation; three img2webp files)
  written as APNG and as WebP (efforts 6 and 0, lossy, lossy with alpha quality 50, `Smaller`) with both layouts.
- A narrow comparison that must give the whole-canvas answer is best checked by asserting it inside the code under
  `cfg(test)`: every lib test that writes an animation then checks it, at no cost to release builds.
- The shortcut "one raster among the candidates, no estimate" rarely fires for APNG and WebP frames already
  small (the Background state's diff is another raster); it fires for frames that change everywhere.
- 4k4 fuzz rates (no crash): `webp_lossy_roundtrip` 5 458 runs in 10 minutes from 240 random seeds,
  `webp_roundtrip` 18 159 in 10 minutes, `animation_roundtrip` 11 120 in 10 minutes (120 seeds each),
  `decode_animation` 13 757 in 5 minutes, `decode_webp` 3 565 in 5 minutes.
- A test's own arithmetic overflows in debug builds too: 4k4b1's `threads_give_the_one_thread_stream` multiplied a
  `u32` index by a large odd constant and passed the release QUICK check, then failed the debug `cargo test`. Use
  `wrapping_mul` in test-data generators.
- 4k4c gave nothing on the Mac: callgrind of the bench's animation scaled down (`/home/claude/golden/glay.rs`,
  optimized against as given) showed WebP writing every frame twice (`direct` for the rebuilt and the as-given
  animation, each a full encode) and APNG spending its extra third in `fit` and the estimates. Profile the
  whole operation, old against new, before choosing what to speed up.

## The imaging C API (5a1)

- Option text error columns: an option set checked as a whole (`jpeg::check_options`, `tiff::check_options`, ...)
  places its error at the object's `{` with the format as the path (`jpeg`), not at the key; a bad name sits at
  the value (`png.filter`). Read the column off a first run, as in 4g3.
- The C smoke test builds against the debug library in the sandbox (`cargo build --no-default-features --lib`,
  then `cc ... -Ltarget/debug`, `LD_LIBRARY_PATH=target/debug`): the release build with LTO takes many minutes.
- `tests/ffi_imaging.rs` takes one mutex in every test (`serial()`), so the live handle counts it checks are its
  own while the tests run on parallel threads.
- `options_text` fuzz seeds: one file per option text, its first byte the kind (0 open, 1 encode, 2 convert). It did
  about 5 500 runs/s on 23 seeds (`-max_len=4096`): 3.3 M runs in 10 minutes, no crash.

## Python imaging (5a2)

- A pytest fixture that runs a Rust example must not use `--release` with `--no-default-features`: it rebuilds
  `target/release/libbrightkiln` without the default features, and later pytest runs load that library (no window,
  no audio). `test_imaging_rust.py` runs the example in the debug profile.
- `Raster.get_pixel` gives float32 values widened to Python floats: compare pixels as bytes (`tobytes`), not with
  `128 / 255`.
- Formats keep a density differently (some give back metres or an unknown unit for inches set): compare densities
  with what the Rust decoder gives, not with what was set.

## Animations from C and Python (5b)

- GIF has no `frame_layout` key (only APNG and WebP do), and PNG's `default_image` is a name (`auto`,
  `first_frame`), not a bool: check option texts against the visitors in `text/batch.rs` before using them.
- `tests/ffi_imaging_anim.rs` builds every animation through C field by field (`c_anim`) and reads it back
  (`rust_anim`), so the round trip itself is checked before any encode.


## Operations from C and Python (5c1)

- Fuzz targets that run what they read (`options_text` applies a step to a tiny picture) can sit on one input for
  minutes when a value only costs time (an unsharp mask with sigma 1110 on a 5 x 3 image): skip such values in the
  harness (blur sigmas over 32, box radii over 64, large pads and resizes), and run fuzzers with `-timeout=20` so a
  slow input is reported as a `timeout-*` artifact instead of holding the job past `-max_total_time`.
- `cargo run --example adjust_reference` (and the other reference examples) write into an existing folder: create
  it first. The reference pytests run them with default features (`cargo run --example`), which builds the whole
  default-feature examples set once (several minutes on the sandbox).
- The `tests/ffi_imaging_ops.rs` cancel test sets the flag 30 ms after the call starts; its steps are sized to run
  for well over that in release builds on the M4 (a 1200 x 1200 exact blur of sigma 60, Stucki diffusion and a
  200-colour quantize with 50 passes on 3000 x 3000).
- `docs/c-api.md`'s reference list is checked by `scripts/check_c_docs.py`, which expands a short `_name` with the
  prefix of the full name before it up to that name's last `_`: after `` `bk_img_histogram` `` a `` `_free` `` means
  `bk_img_free`. Start such a list with a name that has the shared prefix (`` `bk_img_histogram_free`, `_info` ``).
- Python's garbage collector runs `__del__` at any allocation, between any two ctypes calls: a C call that clears
  the thread's error record (every `irun` body) must not run while Python is still reading an error. Frees keep
  the record (`free_keep`, 5d1); the Mac's collector timing showed the bug, the sandbox's did not.

## The imaging docs (6a)

- `docs/imaging.md`'s Rust blocks are doctests (`ImagingGuide` in `src/lib.rs`, `#[cfg(doctest)]`): run them with
  `cargo test --no-default-features --doc ImagingGuide` (a debug build, about two minutes on the sandbox). The
  Python and C blocks run in `test_docs.py`, the C ones against `target/release` (build it first, or they skip).
  `-k imaging.md` runs only that file's.
- To see what an example prints, extract the block and run it by hand (a scratch script outside the repo): the
  comments in the guide give real output (`print(back.density)` showed the PNG inch bug).
- Option text found while writing them: an encode text with options is an object (`{"png": {}}`); only `"qoi"`,
  `"pnm"` and `"pfm"` are names. A batch document needs `"output"` (`"memory"` is one). `existing` is `error`,
  `skip`, `replace` or `skip_up_to_date`; `output_format` is `{"fixed": format}`, `same_as_input` or `by_input`;
  `levels` keys sit under `master` / `red` / ...; a key left out takes the options struct's `Default`
  (`gaussian_blur`'s `sigma_y` is 1, not "the same as `sigma_x`"). Error columns: read them off a run.

## The image_lab demo (6b)

- The three demos write the same files byte for byte only if every option matches its text form: the Rust one
  builds structs (`GaussianBlur::new(1.5)` is `{"sigma_x": 1.5, "sigma_y": 1.5}`; `Resize { sampler: Lanczos3 }`
  with `resample::resize(48, 32)` is `{"long_edge": 48, "sampler": "lanczos3"}` on 96 x 64), and
  `test_image_lab.py` names the file that differs. Run a demo into a scratch folder and `diff -r` two of them
  while changing one.
- `test_image_lab.py` runs the Rust demo with `cargo run --no-default-features` in the debug profile (as
  `test_imaging_rust.py` does), about a minute and a half on the sandbox with the build.

## The release (6c)

- `bk_version()` is written by hand in `src/lib.rs` (`0x00MMmmpp`): bump it with `Cargo.toml`, `Cargo.lock` and
  `python/brightkiln/__init__.py`'s `__version__` (`tests/ffi.rs` and `test_core.py` check they agree). The
  header has no version in it, so `scripts/check_header.sh` is unchanged by a release.

## Layered documents (0.34, 1a)

- The sandbox had no Python test packages or cbindgen at first: the setup job (`dev/checks.md`) with only the
  packages 1a needs (pytest, numpy, scipy, pillow; apt `libasound2-dev libx11-xcb-dev libxcb1-dev xvfb`) took about
  6 minutes. Build the release library (default features) before pytest, and run pytest before any
  `cargo test --release --no-default-features`, which rebuilds the library without the window and audio.
- A new Python module that needs `imaging`'s private helpers is imported at the end of `imaging.py`, not from
  `__init__.py` (a circular import otherwise).
- Checking a definition: a reference that applies the documented rules to the whole canvas with plain public calls,
  compared with the real code on random inputs, found nothing in 1a but is cheap to keep for later pieces.

## A document's files (0.34, 1b1)

- The sandbox's setup job (apt, pip, cbindgen, cargo-fuzz, `cargo check`) took about 2 minutes this time: much was
  already installed. `psd-tools` and `pyora` install from pip (for 1b2 and 1b3).
- The PNG encoder reduces a preview of few colours to a palette: `read_preview` converts to RGBA8 (a Python test
  of a flat colour document showed it; the Rust tests' noisy pictures did not).
- A test that flips every byte of a file must expect either an error, a different document or a warning: a byte
  of an optional chunk (the preview) only warns. The `END` chunk's CRC needs checking too (the byte-flip test
  found it unchecked).
- Random documents need valid step values: a step's own checks (white balance temperatures, say) are not the
  document's, and 1a let a bad step in (fixed: `check_step` runs the step on one pixel).

- Fuzzing 1b1 (`cargo fuzz build -O` for all targets took about 8.5 minutes): `decode_bkimage` did about 500 runs/s
  on 30 Python-made `.bkimage` seeds (`-max_len=65536`): 302 000 runs in 10 minutes, no crash.
  `bkimage_roundtrip` builds a random document from 12 bytes and saves it on 1 and 3 threads: about 6 runs/s
  (3 900 in 10 minutes, no failure) with canvases up to 160 pixels; at up to 511 pixels a run took over 20 s
  (a `timeout-*` artifact, not a bug).

## Zip archives (0.34, 1b2a)

- apt `zip unzip` give Info-ZIP's tools for the interop tests (`unzip -t`, `zip -fz`); `python/tests/test_compress.py`
  skips them when missing. Python's `zipfile` writes data descriptors when its file cannot seek (a `RawIOBase`
  with only `write`), and `force_zip64=True` puts the ZIP64 field in the local header only (the central sizes are
  small), so a test of "ZIP64 forced" must look at `local_extra`, not the central `zip64` flag.
- Byte-for-byte checks between C and Rust found a wrong test value at once (external attributes given as the mode
  instead of the mode shifted 16 bits): build the expected archive with the Rust writer and compare whole files,
  then print the first differing byte.
- The test of an entry past 4 GiB (`zip64_past_4_gib`, ignored) deflates about 4.3 GB of zeros at level 1 into
  memory (a few MB of output) and inflates it back.
- Fuzzing 1b2a (`cargo fuzz build -O` of the two targets took about 8 minutes, then seconds each): `zip_read` did
  about 2 400 runs/s on 20 seeds (`zipfile` archives stored, deflated, bzip2 and LZMA, ZIP64 forced, with and
  without data descriptors, and Info-ZIP's, `-max_len=65536`): 1.46 million runs in 10 minutes, no crash.
  `zip_roundtrip` (entries built from the input, written whole and streamed, read back, copied raw) about 400
  runs/s from 40 random seeds (`-max_len=4096`): 245 000 runs, no failure. Both ran at once, one core each.
- macOS's `unzip` prints non-ASCII entry names in bytes that are not UTF-8 (the Japanese test name failed
  `text=True` decoding on the Mac, not on Linux): read a tool's output as bytes and decode it with `"replace"`.

## OpenRaster (0.34, 1b2b)

- The sandbox lacked the window and audio packages at first (`cargo build --release` failed on `x11-xcb.pc`):
  `apt-get update` first, then `libasound2-dev libx11-xcb-dev libxcb1-dev`. The apt Rust 1.91 toolchain
  (`rustc-1.91 cargo-1.91 rust-1.91-clippy`) is under `/usr/lib/rust-1.91/bin`: run its clippy with
  `env PATH=/usr/lib/rust-1.91/bin:$PATH` and its own `CARGO_TARGET_DIR` rather than linking it into
  `/usr/local/bin`. `pyora` installs from pip; its `Project.iter_layers` is a property (a generator), not a
  method.
- Never print `scripts/gen_header.sh`'s output: cbindgen writes some 30 KB of skip warnings; read
  `git diff include/` instead.
- `doc_fix::random_doc`'s `full_meta` is not what PNG keeps (the sRGB intent hides the ICC profile, the profile's
  name is not Latin-1, the background does not fit 8 bits, the EXIF of odd seeds has no orientation tag, JPEG
  segments): `png_meta` is the version that round-trips through `mergedimage.png`. A PNG written with reduction
  changes the form of significant bits and the background, so `mergedimage.png` is written RGBA unreduced, and
  without an added sRGB chunk (it would read back as an sRGB intent the document never had).
- Python builds documents layer by layer, so a group added before its layers has a smaller id than they do;
  OpenRaster reading gives ids in `push` order (the layers inside a group first): compare Python documents by
  their layers' settings and pixels, not with `==`.
- Fuzzing 1b2b (`cargo fuzz build -O` of all targets took about 7 minutes, run alone): `decode_ora` did about
  790 runs/s on 15 seeds (our files from Python at every level, two `zipfile` archives with warnings to give,
  one from pyora; `-max_len=65536`): 472 000 runs in 10 minutes, no crash. `ora_roundtrip` (an OpenRaster-exact
  document or any document baked, from 12 bytes, canvases up to 96 pixels, 1 and 3 threads) about 12 runs/s:
  7 300 runs in 10 minutes, no failure. Both ran at once, one core each.

## PSD (0.34, 1b3a)

- psd-tools (pip) writes layered files (`PixelLayer.frompil`, `Group.new`, `clipping`, `blend_mode`, 16 bits)
  and is a good reference for the format's corners: its sources (`psd_tools/psd/layer_and_mask.py`,
  `api/utils.py` `has_transparency`, `api/numpy_io.py` the white matte, `composite/adjustments.py` its reading of
  levels, curves, posterize and threshold) were read for the facts, not copied. It encodes Pascal names as
  MacRoman and refuses characters outside it, so test names written through it must be MacRoman.
- A cut test must cut where the reader looks: a document reads the layer section and never needs the flattened
  image's data at the end, so cutting there loads fine.
- Fuzzing 1b3a (`cargo fuzz build -O` of all targets took about 9 minutes, run alone): `decode_psd` did about
  230 runs/s on 28 psd-tools seeds (RGB, RGBA, grey, grey and alpha, CMYK; 8 and 16 bits; every compression;
  layers and a group; `-max_len=65536`): 137 000 runs in 10 minutes, no crash. `probe_image` on the same seeds
  hit libFuzzer's 2 GB memory limit on a GIF whose 13 312 x 18 754 screen the default limits allow (a 1 GB
  canvas, older than 1b3a, not a leak: it runs in 2 s under `-rss_limit_mb=8000`); run it with
  `-fork=1 -ignore_ooms=1` to go on (1 million runs in 5 minutes, no crash). `decode_image` on the PSD corpus:
  4.2 million runs in 5 minutes, no crash.
- Fuzzing 1b3b: `psd_roundtrip` is slow (8 to 10 runs/s: each run builds, writes, reads and flattens documents up
  to 96 x 96, and bakes): 11 000 runs in 7 minutes found a clipped pass-through group's lost blend mode, then
  transparent pixels compared by colour (fixed in the target); with both inputs as seeds, 3 700 more runs in 10
  minutes found nothing. `decode_psd`, which now writes what it reads as PSD again, ran 11 000 runs in 7 minutes
  with no crash.

## History (0.34, 2a1)

- A whole-canvas check of the marks (flatten before and after a change, every tile whose bytes differ must be in
  `changed_since`) found a 1a bug within minutes of the history tests: run it over random documents for any piece
  that changes how layers mark the canvas (`document_changes_mark_every_tile_they_change`).
- The random undo and redo test flattens the document around every step: about 140 s in a debug build on the
  sandbox for 12 seeds of 24 steps. Keep such counts small; a failing seed is easiest to find with a temporary
  environment variable choosing it and the commands printed (removed before delivery).
- Never `git stash` a file to try a test without a fix: it stashes every change in the file (1a's history wiring
  went with it, popped back at once). Copy the file aside, change the one line, run, copy it back.

## Session scripts (0.34, 2a2)

- Recording and playing back random sessions found two bugs of 2a1's history before delivery (a cancelled step
  lost what was left to redo; `replace` could keep an id the document had not given): compare the steps (names,
  counts to undo and redo), not only the documents, and run a few hundred seeds once (300 seeds took about 70 s).
- Text structs are read from their `Default`: a field left out when it equals a default other than the type's
  (`enabled: true`) reads back wrong unless `Default` gives that value.
- The sandbox has 7 GB: a test build next to a check job's build was killed (SIGKILL). Build with `-j 1` while a
  job compiles, or wait. A check job started twice wrote one log: kill a job by the PGID of its own `bash`.
- Fuzzing 2a2 (`cargo fuzz build -O` of all targets took about 7 minutes, run alone): `session_script` did about
  31 runs/s on 32 seeds (12 scripts recorded from Python sessions behind a 0 byte, 20 random session seeds behind
  a 1 byte; `-max_len=65536`): 18 845 runs in 10 minutes, no failure. `bkimage_roundtrip` (`doc_fix` grew):
  1 747 runs in 2 minutes, no failure.


## Selections (0.34, 2b)

- The setup job (apt, pip, cbindgen, cargo-fuzz, `cargo check`) took about 5 minutes from a fresh sandbox.
- A `pub` field added to a struct the tests build with a literal (`PlayOptions { cancel }`) breaks those tests
  (`missing field`): settings that may grow belong elsewhere (the tools' threads went on `History`). Likewise a
  `#[non_exhaustive]` struct cannot be built with a literal from `tests/` or the fuzz targets: start from its
  `Default` and set fields.
- Python: a `Raster`'s bytes are `tobytes()`; option text from a dict is `imaging._text` (`_encode_text` is the
  codecs' own, keyed by format).
- Demo and example steps that change nothing make no step (a wand intersected with a canvas of one colour, a
  feather of an all-selected mask with its edges extended): check the step names an example lists by running it.
- `rustfmt` given `src/lib.rs` formats every module under it: give it only the files the piece changed.
- The whole-canvas reference test of every op (40 documents x 12 ops at both depths) passed on its first run,
  as did the random sessions mixing selections with every other command: the checks are cheap, keep them for
  painting.

## Painting (0.34, 2c1)

- The whole-canvas reference of the stroke rule (dab placing, tip values and coverage written again from the
  documented definition, then one `composite` over the canvas) passed on its first run, as did the random sessions
  with strokes (undo all the way, redo, marks): keep writing the reference before the tests that use it.
- Keeping every dab of a stroke in a `Vec` would cost up to 400 MB at the 2²⁴-dab limit: dabs are counted in one
  pass (checking the limits), then placed in batches by a resumable generator; the 2²⁴-dab test takes about a
  second in a debug build.
- The demo found a 2a2 bug the random tests did not: a script holding a 0 x 0 raster (an empty layer pushed, the
  natural start of a paint layer) could not be written. Random documents never make empty rasters: try one by hand
  when a piece adds layers.
- Python's option text errors (a brush's size out of range) come as `brightkiln.data.DataError`, not
  `ImagingError`: a test of bad values through text must accept either.
- A layer's lock toggled with `History::edit` is a step of its own: count steps by name, not by number, around it.
- Debug-build timings on the sandbox: `imaging_doc_paint` about 90 s (24 live-stroke seeds, 8 sessions), the history
  tests about 115 s.
- Fuzzing 2c1 (`cargo fuzz build -O` of all targets took about 7 minutes, run alone): `session_script`, now also
  painting live strokes and recording with hashes, did about 6 runs/s on 27 seeds (24 random sessions behind a 1
  byte, the demo's three scripts behind a 0 byte; `-max_len=65536`): 3 872 runs in 10 minutes, no failure (2a2's
  sessions ran 31 runs/s: strokes composite tiles). Clippy 1.91 flags `!(a && !b)` (`nonminimal_bool`) where 1.97
  does not: run both toolchains.

## Fills, gradients and shapes (0.34, 2c2)

- The stroker passed its exact-area tests (mitered rectangles as rings, rotated lines with every cap) and the
  distance reference (round joins and caps) on its first run, and the whole-canvas references of the fill, the
  gradient and the shapes did too: the shared `Painter` meant only the coverage and the source were new.
- A reference of a shape's coverage must take it tile by tile, as the tool does: the rasterizer works in a
  rectangle's own coordinates, so a whole-canvas coverage can differ in the last bit and flip a rounded code.
- A raster grows by tiles of its own grid: a small layer at (2, 2) painted over a 16 x 8 canvas becomes 512 x 512
  (from -254 to 258), not 256 x 256. Tests that read a grown layer's rows must use its width.
- `#[non_exhaustive]` structs (`Fill`, `Gradient`, `Shape`) cannot take struct update syntax in `tests/`: a small
  `with(value, |v| ...)` helper keeps the tests short.
- Fuzzing `stroke_outline` found within a minute that a lone point's dot and a line's round cap over it wound
  opposite ways and cancelled (a hole well inside the stroke): every outline loop is now turned to wind positively
  (a closed path's two loops kept opposite). A fuzz target that checks "well inside is fully covered" against the
  stroke's own definition (distance to the lines) is what caught it; the hand-written tests had one subpath each.
- Fuzzing 2c2 (`cargo fuzz build -O` of all targets took about 6 minutes, run alone; one target alone a few once the
  library is built): `stroke_outline` did about 1 700 runs/s on 34 seeds (random bytes of 16 to 160, and its two
  findings): 1 013 175 runs in 10 minutes, no failure after the fix above and a second finding that was only
  rounding (a coverage of 5.6e-17 outside the stroke's reach, which the target now ignores below 1e-6).
  `session_script` with fills, gradients and shapes in its sessions did about 6 runs/s: 3 718 runs in 10
  minutes, no failure.
- `pkill -g $(pgrep -f 'bash job.sh')` fails ("only one pattern") when the job was started twice, and a check job
  started again while the first still ran left two of them building the fuzz targets at once (one was killed for
  memory): list them with `ps -eo pid,pgid,cmd` and `kill -- -PGID` each.
- Clippy 1.99 (the Mac's) adds `chunks_exact_to_as_chunks`, unknown to the sandbox's 1.91 and 1.97: the library
  allows it crate-wide (`src/lib.rs`), but every test file is its own crate. New tests use `as_chunks::<N>()` for a
  constant N (as `dev/rules.md` says), never `chunks_exact(N)`.

## Geometry (0.34, 2d1)

- The setup job (git, apt, pip, cbindgen, cargo-fuzz, `cargo check`) took about 6 minutes from a fresh sandbox.
- `bool::then_some(x)` evaluates `x` first: `(x1 > x0).then_some(Rect { w: x1 - x0, .. })` overflowed in a debug
  build when nothing was found (clippy's `unnecessary_lazy_evaluations` pushes towards it). Use `if` when the value
  is only valid under the condition.
- "A crop shows the old canvas's part" holds only for a rectangle inside the old canvas: layers kept outside it
  (or reaching past it) show where the new canvas grows. Write a reference's extra checks for the case they hold.
- cbindgen renames a parameter named `delete` to `delete_` (a C++ keyword): name it otherwise
  (`delete_outside`).
- Mixing geometry into `doc_fix::command` changed every older random session; they found a 2a bug (an
  `edit_pixels` changing nothing kept a step a script lacked) through an empty raster a deleting crop made. The
  older tests' mark checks compared flattenings of one format only: they now also need one size.
- Debug-build timings: `imaging_doc_geom` about 65 s (the random sessions most of it), the history tests about
  150 s, the paint and fill tests about 150 s each.
- New Python methods need a line in `docs/reference.md`
  (`test_docs.py::test_the_reference_describes_every_public_name`): run the whole of `test_docs.py`, not
  `-k editor` (2d1's first tarball missed it).
- Fuzzing 2d1 (`cargo fuzz build -O` of all targets took about 8 minutes, run alone): `session_script`, its
  sessions now crossed with crops, canvas and image sizes, orientations and rotations, did about 4 runs/s on 27
  seeds (24 random sessions behind a 1 byte, the demo's geometry, painting and selection scripts behind a 0 byte;
  `-max_len=65536`): 2 497 runs in 10 minutes, no failure.


## Layer transforms (0.34, 2d2)

- The setup job (git, apt, pip, cbindgen, cargo-fuzz, `cargo check`) took about 2 minutes from a fresh sandbox
  (packages cached).
- The perspective sampler's first form (the Jacobian's window, capped) failed the reference example at once: near
  the horizon a pixel a few pixels outside a steep quad got a window thousands of source pixels wide, which both
  reaches the image and passes the window cap. A numeric probe in Python (the window's size and the singular values
  per pixel of the failing frame) showed it in a minute: write one before changing the rule. Two rules fixed it: the
  window mapped back to the output (the linear model's own picture of the pixel) tested against the quad of mapped
  pixel centres, and singular values held at 1/128.
- numpy's SVD of a map that shrinks nothing gives `V·I·Vᵀ` a rounding away from the identity, which flipped a box
  kernel's half-way tap in the reference: a footprint whose clamped values are all 1 is the identity exactly.
- The whole-canvas references and the random sessions (moves, transforms, turns, the selection's contents mixed into
  every other command) passed on their first run; the hand-written cases caught wrong expectations only (a turn back
  lands a pixel away when the box's sides differ by an odd number; floats in script text are written `0.0`).
- Mixing the new commands into `doc_fix::command` and `select_op` broke two older tests that were not about 2d2:
  `imaging_doc_select`'s reference panics on ops it does not know (it needs every new `SelectOp`), and
  `hostile_scripts_fail_cleanly` counted a cut of only the closing newline as a damaged script. Adding a batch step
  breaks `ffi_imaging_ops::every_step_through_c_is_the_rust_step` (every step needs a sample text) and the step
  counts in `batch/text/tests.rs`; grep for `STEP_NAMES` and `bk_img_step_count` when adding one.
- A test file edited while a check job compiles runs as it was (`ffi_imaging_ops` failed on the old list): finish
  edits, then start the job, and run `rustfmt --check` before starting it, not after.
- Clippy 1.97 and 1.91 flag `!(w > 0.0)` (`neg_cmp_op_on_partial_ord`): a small `front(w)` reads better anyway;
  `bool::then(|| (a as i32, b as i32))` is `unnecessary_lazy_evaluations` (casts are cheap: `then_some`), and an
  enum holding a `Layer` next to small variants is `large_enum_variant` (box it).
- Fuzzing 2d2 (`cargo fuzz build -O` of all targets took about 6.5 minutes, run alone): `projective_transform` did
  about 84 runs/s on 32 random seeds of 80 to 160 bytes: 54 288 runs in 11 minutes, no failure; its two slow units
  (up to 61 s) were affine maps (the `transform` route) shrinking a 1 x 1 image some 6 000 times with a clamped
  edge, so every pixel reads a window near the 2²² cap: `transform`'s own cost, unchanged, not the perspective
  sampler's. `session_script`, its sessions now crossed with moves, free transforms, turns and the selection's
  contents, did about 4.5 runs/s on 27 seeds (24 random sessions behind a 1 byte, the demo's transform, geometry and
  painting scripts behind a 0 byte): 2 707 runs in 10 minutes, no failure.
- The Mac's `test_quick.sh` found that the nearest-pick reference of `project` was too strict: with whole-number quad
  corners some mapped centres land on a pixel border, and numpy's inverse (Accelerate's LAPACK on the Mac) rounds
  apart from the library's, so `floor` picks the neighbour. The x86 sandbox happened to agree. Picks whose centre
  lies within 1e-7 of a border may take either side; compare exactly everywhere else.

## Text layers (0.34, 2d3a)

- The slow reference of the drawing rule (swash's outlines flattened by `Path`'s formulas written again, each
  contour clipped to each pixel, the colour's alpha times the capped sum) passed on its first run at both depths;
  writing it before the tests that use it again paid off. Its tolerance: a code apart only where `A·c` lies within
  `A·1e-7` of a rounding tie (the rasterizer's coverage is an f32).
- Mixing text into `doc_fix` (a layer kind and two commands) changed every random document again: the 2a to 2d2
  references needed text placements (`walk`/`each` learned a text map), a few hand-written checks that leaned on
  one random document's ids or offsets needed another seed or a check that does not depend on them, and the
  random sessions found a 2a2 bug (a replace's kept ids lost when a script is read from text). Run the doc suites
  with `CARGO_PROFILE_RELEASE_OVERFLOW_CHECKS=true CARGO_PROFILE_RELEASE_DEBUG_ASSERTIONS=true
  CARGO_PROFILE_RELEASE_LTO=false cargo test --release` while working: minutes instead of the debug build's tens.
- An inverse map does not undo a floating placement to the last bit, so a history must keep the text layers a
  mapping step changed (`Rec::Texts`), and checks of `orient` then its inverse outside a history compare
  placements within 1e-9. Text redrawn after a turn of the canvas can round a pixel a code apart from turning its
  old pixels: compare flattenings of documents with text within two codes.
- `.bkimage`'s header version is the first body byte of the first chunk: bytes 20 and 21 (signature 8, then type,
  flags, length), not 12.
- `cargo fuzz build -O` was killed for memory (SIGKILL, the library's one codegen unit with ASAN passing 7 GB) even
  alone and with `CARGO_BUILD_JOBS=1`: an 8 GB swap file (`fallocate -l 8G /swapfile`, `mkswap`, `swapon`) let it
  finish in about 8 minutes. Make one before the first fuzz build of a chat.
- Fuzzing `text_layer` found within minutes that damaged fonts can give huge, finely flattened glyphs: one input
  used 2 GB (a drawing of up to 2²⁸ pixels and 2²⁴ points was allowed) and two ran 115 s (every tile scanning a
  glyph of a million points). The limits are now 2²⁶ pixels, 2²² points and 2²⁶ points visited by the tiles' fills;
  the three inputs then take milliseconds. `text_layer` did about 4 runs/s on 32 seeds (random settings bytes, some
  with ASCII text; `-max_len=512`): 2 574 runs in 10 minutes; `session_script`, with text layers and commands in its
  sessions, about 3.7 runs/s (1 804 runs in 8 minutes), `bkimage_roundtrip` 1 719 runs in 3 minutes, no failure.

## Filters and previews (0.34, 2e1)

- The slow reference of the filter rule (the layer's whole image built with public calls, the pipeline run on it
  by 0.33's `Pipeline::apply`, a `Source` composite under the selection over the canvas, top codes copied) passed
  at both depths on its first run, as did the lib test comparing bands with the whole image for every local step:
  0.33's filters cut their input into tiles of the image's own grid and restart their box sums per tile, so crops
  whose corner lies on that grid give the same bytes. A crop off the grid would not (the f64 running sums start
  elsewhere), which is why the crops are moved down onto it.
- A box blur of radius 0 is not the identity on semi-transparent pixels (premultiplying and dividing again rounds
  their colour), so a test of "a filter changing nothing makes no step" uses invert twice.
- A preview's staleness check must not depend on it having finished: the key (target, selection, canvas) is taken
  when it starts, so `is_current` answers while it runs.
- Debug-free timings (release with overflow checks and debug assertions): `imaging_doc_filter` about 7 s (48
  random documents, four filters each, plus 120 hand-picked steps), `imaging_doc_preview` about 2 s, the lib
  band test about 10 s.

## Filters and previews from C and Python (0.34, 2e2)

- The 8 GB swap file the fuzz build needs (2d3a) and a full debug `cargo test` filled the sandbox's disk mid-run
  (the tool's own temporary folder then failed too). Run the debug suite with `CARGO_PROFILE_DEV_DEBUG=0
  CARGO_INCREMENTAL=0`, `cargo clean --profile dev` before the release builds, and make the swap file only for the
  fuzz build. The Python tests need a default-features release build (`audio`): a `--no-default-features` one makes
  `test_docs.py` fail at import.
- The default-features clippy runs need `libx11-dev libx11-xcb-dev libxcb1-dev libasound2-dev pkg-config` (the
  setup job's apt list): without them tiny-xlib's build script fails, which reads like a lint failure.
- `paint::grow_to` rounds a raster's sides out to its own tile grid whenever it is called, so a filter calling it for
  every changed tile grew a canvas-sized layer to 256 x 256 (the Python test compared raw layer bytes; the Rust
  reference reads the layer over its whole image and could not see it). Deciding growth against the target as it
  was (not as grown so far) keeps the result independent of the order tiles come in, which a region's preview
  applied later needs: checking against the grown raster made `apply_preview` of a region differ from the filter.
- Counts of canvas tiles in examples need the canvas's tile grid worked out (a 300-pixel-wide canvas is two tile
  columns; an ellipse ending at x = 250 meets one).
- Fuzzing 2e (`cargo fuzz build -O` of all targets took about 9 minutes with the swap file on): `filter_preview` did
  about 2 runs/s on 32 random seeds of 14 to 40 bytes (`-max_len=64`): 1 131 runs in 10 minutes, no failure;
  `session_script`, its sessions now with filters applied and previewed, did about 2 runs/s on 24 random sessions
  behind a 1 byte: 1 117 runs in 10 minutes, no failure.

## Render caches (0.34, 3a1)

- A cache keeping one entry per (group, canvas tile) loses the earlier state on undo; keying group tiles by a hash
  of their fingerprint keeps both (the undo test caught it). A 600 x 300 canvas is 3 x 2 tiles, not 3: work out the
  grid before writing counts.
- Tests reading a history's cache must not put a command between two reads they expect to share tiles: a command
  can mark the whole canvas (an adjustment, a group's settings).
- Debug timings (`--no-default-features`, debug 0): `imaging_doc_cache` about 100 s, most of it the random
  sessions (every level checked after each step against the slow reference); the 2²⁸-pixel canvas test is
  ignored in debug builds (it draws 4096 canvas tiles) and runs in release.
- Fuzzing 3a1 (`cargo fuzz build -O` of all targets took about 8 minutes with the swap file on): `render_cache` did
  about 0.4 runs/s on 32 random seeds of 14 to 40 bytes (`-max_len=64`; every run flattens the document and
  halves it by the slow reference after each check): 228 runs in 10 minutes, no failure (two slow units).

## The canvas view (0.34, 3a2)

- Fuzzing 3a2: `canvas_view` did about 2 runs/s on 32 random seeds of 14 to 40 bytes (`-max_len=64`): 1 329 runs in
  10 minutes, no failure (one slow unit). Debug timings: `imaging_doc_view` about 95 s (the per-pixel reference at
  14 zooms on six documents is most of it), 5 s in release.
- The sandbox has no Vulkan driver (no `/usr/share/vulkan/icd.d`), so the view's GPU test skips here; it runs on
  the Mac through the `test_all.sh` step added for it (`--features gpu --test imaging_doc_view the_gpu`).
- `View`'s settings structs are `#[non_exhaustive]`: tests set fields on a default (`let mut s =
  ViewSettings::default(); s.x = ...`) and build grids with `Grid::new`; a `#[non_exhaustive]` enum of two
  complete kinds (`Guide`) would make every match need a wildcard, so it is not marked.

## Canvas views from C and Python (0.34, 3a3a)

- `bk_img_error` returns 1 when an error is recorded (0 when none): never wrap it in `ok(...)` in tests.
- A view's `progress` after a render depends on how much the update before it had finished (its chunks are kept),
  so tests compare `done == total`, not two views' counts. Views are compared by zoom bits, origin and pixels.
- The option text writes floats with a fraction (`5.0`), so expected settings text in tests reads back what the
  view wrote rather than spelling it by hand; error columns were read off a first run (an unknown key sits at its
  value).
- This chat's sandbox had 2 cores and 30 GB free: the default-features release library for pytest built in about
  3 minutes with `CARGO_PROFILE_RELEASE_LTO=false CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16`; `ffi_imaging_doc_view`
  takes about 70 s in debug (debug 0), most of it the 2400 x 1800 16-bit document of the thread tests.
- Fuzzing 3a3a (`cargo fuzz build -O` of all targets took about 7.5 minutes on 2 cores with the 8 GB swap file):
  `view_ffi_calls` did about 0.6 runs/s on 32 random seeds of 16 to 64 bytes (`-max_len=96`, `-timeout=20`): 363
  runs in 10 minutes, no failure (a few slow units: large views rendered twice under ASAN).

## The canvas view's guide and demo (0.34, 3a3b)

- `demos/editor/editor_lab.rs`'s `run` has a local `view` (a `Renderer`): a section function named `view` is shadowed
  there, hence `canvas_view`. The C demo is built by `test_editor_lab.py` with `-Wall -Wextra -Werror` and no `-std`
  (with `-std=c11` `strdup` is undeclared); its summary buffer is now 32 KiB.
- Running the three demos into scratch folders and `diff -r` found them byte for byte the same on the first run of
  the view section; the doc blocks run with `pytest python/tests/test_docs.py -k "editor.md:16"` (block ids are the
  file and line).


## Menus and shortcuts (0.34, 3b1)

- The Python key constants for letters are lower case (`keys.K_a`, `bk.K_v`); `Ui.focused` is a property.
- `ui_demo.py`'s tests in `test_demos.py` skip without a display: run them with `xvfb-run -a python3 -m pytest`.
- Tests that count live handles (`bk_ui_live_handles`) race with the other tests of their file creating handles:
  `tests/ffi_ui_menus.rs` runs its tests one at a time behind a mutex.
- Rectangles of menus (`menu_title_rect`) are as of the last layout: C tests call `bk_ui_layout` first;
  `open_menu` lays its popup out at once.
- The three editor_lab demos were byte for byte the same on the first run of the ui section (widget ids line up
  when the UIs are built in the same order; commands made by items without one count too).
- Fuzzing 3b1 (`cargo fuzz build -O` of all targets took about 10 minutes with the 8 GB swap file; one target
  alone about 9): `ui_events` found within seconds two ways an open menu could end outside the viewport (a context
  menu flipped left of a point that a new scale had put outside it, and a bar's menu at scale 16 with the bar taller
  than the viewport); with the placement clamped, it did about 140 runs/s on 33 random seeds of 23 to 116 bytes
  (`-max_len=512`): 83 029 runs in 10 minutes, no failure. `shortcut_text` did about 10 000 runs/s: 6.1 million runs
  in 10 minutes, no failure.
- Debug timings (no default features, debug 0): the whole `cargo test` about 30 minutes on 2 cores; `ui_menus`,
  `ui_shortcuts` and `ffi_ui_menus` a few seconds each.

## Modal dialogs (0.34, 3b2a)

- An owned-image store with no caller yet fails `-D warnings` (dead code) in a tarball of its own: a crate-private
  helper ships with its first user (here 3b2b's picker), not before it.
- `bk_ui_focused` returns 1 when something has focus (0 when nothing does), not `BK_OK`: tests compare it with 1.
- The three editor_lab demos were byte for byte the same on the first run of the dialogs section; the C summary
  lines take a `%llu` for an event's `data` (a `uint64_t`).
- A demo whose button now asks first (ui_demo's Reset) breaks older tests that clicked it: grep `tests/test_demos.py`
  for the widget before changing what it does.
- Fuzzing 3b2a (`cargo fuzz build -O` of all targets took about 10 minutes with the 8 GB swap file): `ui_events` with
  the dialog ops did about 90 runs/s on 33 random seeds of 23 to 116 bytes (`-max_len=512`): 53 878 runs in 10
  minutes, no failure. Debug timings: `ui_dialogs` and `ffi_ui_dialogs` a few seconds each; the whole `cargo test`
  about 37 minutes on 2 cores (another build running beside it).
- `tests/editor_lab.rs` slices the summary lines by position (`lines[n + 111..n + 129]` for 3b1's): a section added
  after it needs the slice before it closed, or the earlier assertion sees the new lines.

## Colour pickers (0.34, 3b2b)

- 3b2b was written in a git worktree of the sandbox's own repository (`git worktree add ../bk2`) while 3b2a's checks
  ran in the first tree, so their builds never touched the sources being edited; the worktree's target dir is its
  own (a second full build).
- A colour dialog's Enter in a field takes the field's text and then presses OK, which closes the dialog: a demo that
  fills two fields moves the focus between them (the first takes its text then) and presses Enter once.
- The full 8-bit cube through the HSV fields (16.7 million colours, each formatted and read back) takes a few seconds
  in release; debug runs every third value of each channel.
- Fuzzing 3b2b (`cargo fuzz build -O` of all targets took about 11 minutes): `color_text` did about 280 runs/s on 40
  seeds (colour text, field text and recent-colours text; `-max_len=128`): 170 165 runs in 10 minutes, no failure.
  `ui_events` with two pickers did about 4 runs/s (`-max_len=512`, the same 33 seeds as 3b2a's): 2 507 runs in 10
  minutes, no failure; its scale op reaches 16, where a picker's square is 2560 pixels a side and every hue change
  redraws it, which is most of the time (rss stayed near 500 MB). Debug timings: `ui_picker` and `ffi_ui_picker` a few
  seconds each; the whole `cargo test` about 30 minutes.
- A second clippy 1.91 run must not share `CARGO_TARGET_DIR` with a run on another checkout of the same crate: the
  dir from the first tree (`../bk`) made the worktree's tests build against the first tree's library. Give each
  checkout its own (`t191`, `t191b`); clippy 1.91 checks a configuration in about 1.5 minutes once its dependencies
  are built.

## Thumbnail grids (0.34, 3b3)

- A child module of a module kept in one file goes beside it (`src/ui/views.rs` with `src/ui/views/thumbs.rs`), and
  `use super::*;` there reaches the parent's private items and its imports.
- Events queued in the middle of `layout::run` meet `push_event`'s hooks (pickers, inspectors) halfway through a
  layout: the grid collects the keys it wants and `Ui::layout` queues them after the layout.
- Tests that drain the events (a `focused` helper, `wanted`) consume the `ThumbnailWanted` ones too: answer before
  draining, or `forget_thumbnail(grid, None)` to be asked again.
- An item scrolled partly off the top has a `thumbnail_rect` whose centre is outside the grid: press items in the
  rows that fully show (the first editor_lab run pressed one off the view and opened no menu).
- The three editor_lab demos were byte for byte the same on the first run of the thumbs section (pictures from
  integer arithmetic; Python builds them as bytes, 40 small pictures in well under a second).
- Fuzzing 3b3 (`cargo fuzz build -O ui_events` alone took about 9 minutes): `ui_events` with the grid did about 7
  runs/s on 33 random seeds of 23 to 116 bytes (`-max_len=512`): 4 280 runs in 10 minutes, no failure (the pickers'
  redraws at scale 16 still take most of the time).

## The tool controller (0.34, 3c1)

- Tests driving the controller compare the document with a second history given the commands the gesture should
  make (`Rig` in `tests/imaging_doc_tools.rs`); `#[track_caller]` on the shared `check` makes a failure name the
  test's line, not the helper's. Points are sent where `view.to_screen` puts canvas points, so expectations that
  round (marquee corners, moves) must keep away from halves: `to_canvas(to_screen(p))` can come back a hair off.
- A handle or pivot within `handle_hit` (6 logical pixels) of the point a test presses wins over "inside": at zoom
  1 points a few canvas pixels from a handle hit it. Work out the distances at the smallest zoom of the looks.
- A box zoom's canvas box from screen corners must floor and ceil with a little slack (`+ 1e-6`), or rounding error
  takes a pixel more on one side and moves the centre.
- Solid overlay lines end square (a line from point a to b covers the pixels of both); ants are butt-ended dashes
  measured from the line's start pushed out half a width, so dashes start on pixel corners.
- Debug timings (no default features, debug 0, 2 cores): `imaging_doc_tools` about 30 s; the whole `cargo test`
  about 36 minutes; clippy in eight configurations about 13 minutes; pytest of the reference, docs, view and
  editor_lab files about 8 minutes (test_docs.py needs `xvfb-run -a` for its 21 display blocks; 9 GPU blocks skip).
- 3c2 was written in a git worktree (`git worktree add ../bk2`, its own `CARGO_TARGET_DIR`) while 3c1's checks ran;
  a lint found in the shared test file was fixed in both trees (the running job had built its tests already).
- Fuzzing 3c1 (`cargo fuzz build -O` of all targets took about 9 minutes, killed for lack of memory until the 8 GB
  swap file was on): `tool_events` did about 7 runs/s on 32 random seeds of 40 to 400 bytes (`-max_len=1024`,
  `-timeout=30`): 4 363 runs in 10 minutes, no failure, the corpus still growing (1 206 units); every run plays its
  script back and undoes every step, which is most of the time.

## Free transform and crop (0.34, 3c2)

- A free transform's pivot sits at the box's centre and is hit before "inside": a test's double click to commit
  presses away from it (and from the edge handles), or it drags the pivot. The pivot is carried with the box when a
  corner or edge scales it.
- Crop expectations with Shift: the box keeps its proportions by the larger of the two factors, each side rounded
  to whole pixels; work the numbers out from the box as it is, not from the drag's end.
- Several commands of one gesture (a crop's turn and cut) make one step only inside `begin` / `end`: `change` wraps
  every call it runs.
- Debug timings: `imaging_doc_tools` about 34 s (27 tests); the whole `cargo test` about 38 minutes. pytest in a
  worktree whose library is in another target dir skips the C demo and some doc blocks unless `target/release`
  points at it (a symlink, removed before delivery).
- Fuzzing 3c2 (`cargo fuzz build -O` of all targets about 9 minutes, reusing 3c1's fuzz target dir): `tool_events`
  with crop and free transform did about 8 runs/s from 3c1's corpus (1 171 units) and the 32 seeds: 5 119 runs in 10
  minutes, no failure (corpus 1 502 units).
- The 8 GB swap file and two worktrees' build dirs filled the disk (252 GB shown, about 22 GB free at the start):
  delete a finished tree's `target` before the next big build.

## Painting in the tool controller (0.34, 3c3)

- An `f32` option checked through text against `f64` limits refused its own lower limit (`0.01 as f32` is below
  `0.01`): limits of `f32` fields are compared in `f32` (`number32`).
- `View::set_origin(x, y)` puts canvas (0, 0) at view pixel `(x, y)`: to show canvas point `(1200, 1000)` at the
  view's corner, the origin is `(-1200, -1000)` (the first bench run drew its stroke off the canvas, every event a
  few microseconds).
- The stroke latency bench (release, no LTO, 16 codegen units, 2 cores; ms per event, mean / median / p95):
  8-bit size 10: 3.6 / 3.4 / 4.4 to tiles, 5.0 / 4.6 / 6.3 to the view's chunks; size 100: 3.3 / 3.7 / 6.8 and 4.6 /
  5.1 / 9.5; size 500: 2.4 / 0 / 16.5 and 3.3 / 0 / 22.6 (a dab every 125 pixels); 16-bit about three times those.
- Comparing smoothed strokes: tests read the points through `Tools::last_stroke` and give them to the second history
  (so the documents compare exactly), and compare the points with a reference of the rule within 1e-3.
- Debug timings (no default features, debug 0, 2 cores): `imaging_doc_tools_paint` about 5 s (23 tests); the whole
  `cargo test` about 30 minutes; clippy in eight configurations about 14 minutes.
- Fuzzing 3c3 (`cargo fuzz build -O` of all targets about 8 minutes with the 8 GB swap file): `tool_events` with
  the painting tools, their commands and options did about 12 runs/s on 32 random seeds of 40 to 400 bytes
  (`-max_len=1024`, `-timeout=30`): 7 579 runs in 10 minutes, no failure (corpus 1 777 units, rss under 600 MB).
- 3c4 was written in a git worktree (`../bk2`, `CARGO_TARGET_DIR=/home/claude/t2`) while 3c3's checks ran; a test
  added to 3c3 afterwards (the crop preset) went into both trees.

## The tool controller from C and Python (0.34, 3c4)

- The disk filled during the fuzz build (252 GB shown, 14 GB free at 3c3's end): the first tree's `target` (4 GB)
  and `fuzz/target` (10 GB for every target) and a worktree's `target` (6 GB) together are too much. Delete a
  delivered tree's build dirs before the next fuzz build (`cargo fuzz build -O --target-dir DIR` puts it where
  wanted).
- clippy 1.97 flags `|c, n| Vec::<Overlay>::get(c, n)` as a redundant closure: pass `Vec::<Overlay>::get`.
- An untracked history (a C or Python document with its history off) keeps no records, so a step the controller
  cancels cannot be undone: the C calls refuse such a document, and the tests turn the history on first.
- `Mods`, `BK_MOD_*` and Python's `KMOD_*` are the same bits (since 0.37: Shift 1, Ctrl 2, Alt 4, Super 8).
- The C demo is built with `-Wall -Wextra -Werror` and no `-lm`: the demo's stroke uses integer arithmetic, not
  `sin`. Pressures are computed in `f32` in all three (`struct.pack("f", ...)` in Python).
- The three editor_lab demos were byte for byte the same on the first run of the tools section; the test files
  slice the summary by section (`lines[n + 158..n + 169]` for 3b3's now, the tools' after it).
- A free transform's pivot sits at the box's centre: tests that drag the box press away from it.
- Fuzzing 3c4 (`cargo fuzz build -O` of all targets about 8 minutes): `tools_ffi_calls` did about 10 runs/s on 32
  random seeds of 40 to 400 bytes (`-max_len=1024`, `-timeout=30`): 6 296 runs in 10 minutes, no failure (corpus 1 399
  units, rss about 600 MB).
- clippy 1.91 flags `info.undo_steps as usize` (already a `usize`) where 1.97 stopped earlier at another lint: after
  any fix, run all eight configurations again.
- Debug timings (no default features, debug 0, 2 cores): `ffi_imaging_doc_tools` about 6 s; the whole `cargo test`
  about 27 minutes; pytest of the docs, the resample reference, editor_lab, the tools and the view about 2 minutes.

## Colour management (0.34, 4a1)

- Pillow's ImageCms (Little CMS built in) is the test-only reference: `python/tests/test_color_reference.py` runs
  `examples/color_reference.rs` (about 2 minutes to build in the sandbox, most of the test's time). Little CMS
  agreed within one code on every pair; brightkiln's own rule is checked exactly by `tests/support/icc_ref.rs`.
- The transforms call `f64::powf` (the platform's `pow`), so an x86 and an M4 build could round a threshold a ulp
  apart: the bench's FNV-1a rows are printed to compare machines, not checked across them.
- A killed check job must be killed by its process group (`kill -- -PGID`) and checked with `ps` before starting it
  again: in 4a1 a first job left running wrote into the same log and deleted `target/debug` under the second.
- Fuzzing 4a1 (`cargo fuzz build -O` of all targets took about 12 minutes with the 8 GB swap file): `icc_profile`
  did about 265 runs/s on 9 seeds (Little CMS's sRGB, Lab and XYZ profiles and hand-written v2/v4 matrix/TRC and
  grey ones, `-max_len=8192`), its corpus growing to about 280 inputs in 10 minutes with no crash; `icc_roundtrip`
  did about 5 100 runs/s for 5 minutes from an empty corpus (`-max_len=512`).
- `python/tests/test_imaging_batch.py` asked that a version 2 pipeline be refused, true only before 2d2 made
  version 2: it now asks for version 4 (pipelines read versions 1 to 3 since 4a1).

## Documents with colour profiles (0.34, 4a2)

- 4a2 was written in a git worktree (`git worktree add ../bk2`, its own `CARGO_TARGET_DIR`) while 4a1's checks ran,
  then carried over as a patch (`git diff --cached` there, `git apply --3way` here), as in 3b2b.
- The view's display test compares at whole pyramid levels only (zoom 1, 3, 0.5, 0.25): between levels the view
  averages level pixels already transformed, so the plain view transformed afterwards is a few codes away there.
- Session scripts write their entries pretty-printed over several lines: tests look for a command in the text with
  the whitespace taken out.
- Fuzzing 4a2 (all targets built, about 12 minutes): `session_script`, `options_text`, `canvas_view` and
  `bkimage_roundtrip` ran 3 minutes each from empty corpora with no crash (`options_text` about 12 000 runs/s,
  `canvas_view` about 20, `bkimage_roundtrip` about 28).
- Start a check job only after confirming with `ps` that none is running: 4a2's job was started twice by mistake and
  the two shared one log (the second copy's kill took only the first process group found).

## Linear light (0.34, 4a3a)

- Test references that encode 16-bit values must search the 65 535 thresholds by bisection: counting them one by
  one made `tests/imaging_doc.rs` take over 8 minutes in a debug build (32 s with bisection).
- To find a key in a `.bkimage` file, search the bytes (`windows().position`): `String::from_utf8_lossy` turns
  each bad byte into three, so its offsets do not match the file's.
- A reference built on a document's layers must composite the bottom layer onto a transparent canvas too (a clear
  pixel of the layer keeps its colour as stored, the render's canvas does not).
- `tests/imaging_doc_file.rs` asked that a version 3 `.bkimage` header and manifest be refused, true only before
  4a3a made version 3: it now asks for version 4.
- Fuzzing 4a3a (`cargo fuzz build -O` of all targets took about 12 minutes with the 8 GB swap file):
  `render_cache` (documents may start in linear light, sessions toggle it) did about 9 runs/s,
  `bkimage_roundtrip` (linear light from a byte) about 19, `canvas_view` about 12 and `session_script` about 155,
  3 minutes each from empty corpora, with no crash.

## Editing in linear light (0.34, 4a3b)

- 4a3b was written in a worktree (`git worktree add ../bk2`, `CARGO_TARGET_DIR` of its own) while 4a3a's check
  job ran; a fix 4a3a's clippy asked for (a test support file) was copied into the worktree by hand.
- The references' linear modes (paint, fill, geometry, layer transforms) take minutes in debug builds: paint 2,
  fill 1, geometry 1.5, transforms 2.5.
- Fuzzing 4a3b (all targets built, about 10 minutes): `tool_events` (documents drawn in linear light from a byte)
  and `session_script` each about 146 runs/s for 3 minutes, with no crash. A check script made by joining two
  scripts lost the second one's `cd`: give each step's paths in full.

## Colour management from C and Python (0.34, 4a4)

- 4a4 was written in a third worktree (`../bk3`, `CARGO_TARGET_DIR=/home/claude/t3`) while 4a3b's checks ran;
  Python was tried against `t3/release` with `BRIGHTKILN_LIB`.
- cbindgen renames a struct field called `class` to `class_` (a C++ keyword): name such fields otherwise
  (`BkImgIccHeader::device_class`).
- A PNG the demos save may be RGB when the image is opaque (the encoder reduces): read pixels back with an
  explicit format (`tobytes(imaging.RGBA8)`) before indexing them by 4.
- `python/tests/test_docs.py`'s reference check lists a named tuple's `count` and `index` as public names: a
  class meant for the reference is better a small class with `__slots__`, `__eq__` and `__hash__`.
- `tests/editor_lab.rs` lists every file the demo writes and the summary's last lines: a new demo section adds its
  files there and its lines as a block of their own (the earlier last block gets an end index).
- Fuzzing 4a4 (all targets built, about 10 minutes): `profile_ffi_calls` did about 7 000 runs/s for 5 minutes from
  5 seeds (an ICC profile, four curves), `icc_profile` about 670, with no crash. The whole Python suite under
  xvfb-run fails only where this sandbox lacks a GPU build or python-xlib (window and input tests).

## The browser's folder model (0.34, 4b1a)

- The sandbox had no swap at first: `cargo fuzz build -O` was killed (SIGKILL, out of memory) while another build
  ran. Make the 8 GB swap file first (`fallocate -l 8G /swapfile`, `mkswap`, `swapon`); `cargo fuzz build -O
  browse_info` alone then took about 7 minutes, all targets about 7.5.
- 4b1b was written in a worktree (`git worktree add ../bk2`) while 4b1a's checks ran; 4b1a's fixes were carried
  over by committing them, then `git stash -u`, `git checkout --detach <new>` and `git stash pop` there.
- `md5::hex_upper` is the MD5 digest's hex, not plain hex: a first disk-cache test found paths written as digests.
- A file's details must find EXIF where each reader does: the first `browse_info` run found a JPEG whose APP0
  length was wrong (the reader looks for the next marker past stray bytes; the scan stopped). The JPEG walk is now
  the reader's `find_marker`, PNG skips `eXIf` chunks with a bad CRC, and every format checks `exif_ok`.
- Fuzzing 4b1a: `browse_info` (details against decoding and loading, and the places' text) did about 5 800 runs/s
  on 16 Pillow-made seeds (still and animated images of every format, EXIF orientation 6, a places text;
  `-max_len=65536`): 3.5 million runs in 10 minutes, no failure (corpus 6 208).
- `std::fs::File::set_modified` sets a file's date in tests (sorting by date, pruning by use).
- A Mac's APFS refuses file names that are not UTF-8 (`Illegal byte sequence`, os error 92) where Linux takes
  them: tests that make such names check whether the write worked and skip that part when it did not.

## Thumbnails (0.34, 4b1b)

- The disk was nearly full (4 GB free) with two trees' `target`s, a fuzz build and a second clippy dir: delete a
  delivered tree's `target`, `fuzz/target` once its runs end, and the old clippy dir, before the next check job.
- Fuzz seeds for documents and embedded previews came from a temporary integration test writing files when an
  environment variable is set (deleted before delivery).
- Fuzzing 4b1b (all targets built, about 9 minutes): `browse_thumbnail` did about 105 runs/s on 19 seeds (the
  `browse_info` seeds plus `.bkimage`, OpenRaster and PSD documents and a JPEG with an EXIF thumbnail;
  `-max_len=65536`, `-timeout=30`) while the check job ran beside it: 63 340 runs in 10 minutes, no failure
  (corpus 1 661).
- clippy flags an `if` whose body is only another `if` (`collapsible_if`, both toolchains), and `if d == 0 { 0 }
  else { n / d }` in test code (`manual_checked_div`): write `n.checked_div(d).map_or(0, ...)`.

## View gestures (0.34, 4b2a)

- A dialog given `Size::Fixed` by `set_size` already keeps that size (capped to the viewport less 16 per side), and
  turning its body's scroll axes off lets a `Fill` view inside fill it: no `ui` change was needed for the file dialog.
- Finding a list row's rectangle in tests by scanning `view_row_at_point` from the view's top meets the view's
  padding first (no row there): scan for the first row's key, then for where it ends.
- A band or a row move needs the press's `Drag` returned from `view_press` (the `capture` then holds the pointer);
  `pointer_left` drops the drag but not the view's `gesture`, which the next press replaces and the overlay ignores
  while `ui.drag` is not this view's.
- `bk_ui_type_text` returns 1 (taken), not `BK_OK`; a bogus C handle in a test must not be a small number (other
  tests' handles can be live in the same process): use something like `0x7654_3210`.
- The C `BkUiEvent` had no field for a second number besides `ascending`: `RowMoved`'s index rides there.
- The sandbox's disk holds about 43 GB in all (the filesystem says more): a debug `cargo test` of every target with
  full debug info and incremental files took 18 GB and filled it. Check jobs set `CARGO_INCREMENTAL=0` and
  `CARGO_PROFILE_DEV_DEBUG=0` / `CARGO_PROFILE_TEST_DEBUG=0` (about 4 GB); a second tree builds into its own
  `CARGO_TARGET_DIR`, deleted once delivered.

## The file dialogs (0.34, 4b2b)

- A `Command` event from a shortcut comes at the next poll: a test that presses Ctrl+L and types at once types into
  the list (type-ahead), not the path field. Pump the events between them.
- Enter in a dialog presses its default button only while the focus is not on another button: a test (or a user)
  whose last click was the format button presses that button again. The dialog gives the focus back to the name
  field after its options dialog closes.
- The dialogs' shortcuts use the platform's primary modifier (Cmd on the Mac): the tests press them through
  `shortcut`, which reads `Ui::platform`, so they pass on the Mac and here (both conventions were run here by setting
  `Platform::Mac`).
- The Mac's temporary folder (`/var/folders/../T/`) is long, so the path bar hides its first parts there and not
  here: run the dialog tests with `TMPDIR` set to a long folder too. The bar keeps 48 logical pixels empty after its
  parts (`MIN_EMPTY`) so there is always space to click for the path as text.
- Option text leaves out values equal to their defaults: a test of a JPEG quality edited to 75 sees `{}`.
- From C and Python (4b3a): `bk_img_thumbnail` takes the bucket's size, so a 64 px request is kept in the disk cache
  under bucket 128 (`browse::bucket`); a test of file names uses the bucket. A temporary folder on macOS is under a
  link (`/var` to `/private/var`): the tests take `realpath` first, as the dialogs show cleaned paths without
  resolving links. A thumbnail grid is filled only after layouts and its `thumbnail_wanted` events: pump the panel
  as the dialog is pumped before counting.
- Fuzz `browse_ffi_calls` with `-detect_leaks=0`: a freed thumbnailer's or dialog's worker threads finish on their
  own after the input, and LeakSanitizer counts their thread-local storage as leaked (128 bytes in 4 allocations,
  from `std::thread::spawnhook`). 32 000 runs in 9 minutes here, none failing.
- Goldens of the dialog need a folder at a fixed path (`/tmp/brightkiln-golden-dialog`, Unix only), fixed dates
  (`File::set_modified`, UTC) and `BrowserOptions::system_places`, so they draw the same on the Mac.

## The browser's guide and demo (0.34, 4b3b)

- A disk-cache name checked by hand in Python: `b"pictures/a.png\0128"` is an octal escape (`\012`, a line feed,
  then `8`), not a 0 byte and `128`; write `b"\x00"`. The demo's names looked wrong until that was seen.
- The disk cache keys by the path as given, so a demo that prints its file names must give the same path on every
  machine: editor_lab's browser section makes its folder the current one and asks by relative paths.
- `test_docs.py` imports every module, `audio` included, so it needs the default-features release library (a
  `--no-default-features` build fails its collection); the C and Python examples run with a temporary folder as the
  current one, so they can use relative paths (a dialog given `"folder": "."` works).
- The release build of the whole library took about 17 minutes from scratch here (7 for the default features after
  the other), the editor guide's doctests about 15 seconds once built (`CARGO_TARGET_DIR` of their own, beside a
  release build).

## Guides, rulers and snapping (0.34, 5a1)

- Snapping is off by default in the library: 3c's tool tests and the editor_lab sessions draw near the canvas's
  edges and would move otherwise; tests turn it on (`general.snap = true`).
- The build sandbox can restart mid-task (background jobs end): keep check jobs resumable, one target set each.
- `bk_img_tools_run_command` needs its `ran` pointer (null is refused).

## The editor app (0.34, 5a2)

- The second toolchain (apt `rustc-1.91` with its clippy and rustfmt) was not in this sandbox's apt sources: only
  the rustup stable (1.97) ran clippy and rustfmt.
- `pub const` anywhere in the crate goes into the C header (cbindgen scans every module): the app's `MAX_RECENT`
  is `pub(crate)`. Regenerate the header and read its diff after any new public item.
- A test that samples the canvas at a fitted small document meets the pixel grid (on from 800%): sample at a
  pixel's centre through `View::to_screen`, not the viewport's middle.
- A file dialog's start folder in a test: write `browser.txt` with `BrowserState { folder }` into the app's
  settings folder (the dialogs start at home otherwise); pass `system_places: Some(vec![])`.
- `Ui::dock_layout_text` already ends with a line feed (the settings file holds it as written).
- `Ui::style` gives the effective style (the theme's when none is set): compare colours, not `is_some`.
- Two trees for two tarballs: the first sub-piece's checks ran in a copy (`git ls-files -co` into its own folder,
  its own `CARGO_TARGET_DIR`) while the next was written in the main tree.
- `cargo fuzz build -O` was killed for memory here (the library in one codegen unit with ASAN took over 6 GB of a
  7 GB sandbox), even alone with `CARGO_BUILD_JOBS=1` (`cargo fuzz build` takes no `-j`) and with `-s none` (no
  sanitizer): 5a2 was not fuzzed here. A later chat could build one target with a smaller library (a feature set
  without `audio`) or ask the Mac to run `cargo fuzz` for the UI and browser targets.


## The editor app's panels (0.34, 5a3)

- Two clicks on one row with no `Ui::step` between them are a double click (`Submitted`): a test clicking along a
  row to find its check box opened the layer's properties dialog, which then took every click. Click once at a
  known place, with frames (which step the clock) between clicks.
- `Ui::view_row_at_point` reads the rows cached by the last layout: after the app sets a new source, frame once
  before looking for a row.
- Enter in a dialog's text field submits it and then presses the dialog's default button: tests type with
  `App::type_text` (which queues `Changed`) to change a value without closing the dialog.
- An empty group changes no canvas tile, so `Document::stamp` stays: key what shows the layer tree on
  `History::state` too.
- The 8 GB swap file could be made here (`fallocate`, `mkswap`, `swapon` all allowed).
- The app's tests run in about 2 s in debug once nothing waits on a dialog left open by mistake (a test that took
  300 s was clicking into a dialog it had opened).

## Entry points and the demo (0.34, 5b1)

- The sandbox's disk is about 73 GB however large `df` shows the volume: `cargo test --no-default-features` of every
  target in debug with debug info filled it (41 GB of test binaries) and the linker died with a bus error. Run the
  full test job with `CARGO_PROFILE_DEV_DEBUG=0 CARGO_PROFILE_TEST_DEBUG=0 CARGO_INCREMENTAL=0` and its own target
  folder, and watch `df` while it runs.
- An app script's `answer file` writes through `App::answer_file_dialog`, which picks the format from the
  extension among the dialog's own formats: Save As refuses an image extension (`.webp`), Export a layered one.
- `cargo fuzz build -O` of every target builds with an 8 GB swap file (about 10 minutes); `editor_app` runs about
  1 to 20 inputs a second (each builds an app), so it needs its seed corpus and minutes, not seconds. Run it with
  `-detect_leaks=0`, as `browse_ffi_calls`: a script's file dialog leaves browse workers finishing after the input.
- The window entry point cannot run here without a display: `xvfb-run` starts it (a smoke test: it keeps running
  until killed by `timeout`).

## The guide's app chapter and the tutorial's (0.34, 5b2)

- The menu tables were made with `BK_PRINT_MENUS=1 cargo test --no-default-features --test editor_guide
  the_guide_tables -- --nocapture` and pasted; the screenshots with `BK_BLESS=1` on the same test file.
- rustdoc runs no code block whose tag it does not know (`app-script`), and `test_docs.py` runs only `python` and
  `c`, so the scripts are run by `tests/editor_guide.rs` alone.
- An app script that changed a new document and ends with `quit` asks the unsaved question: answer it on the next
  line (`answer 2`, Don't Save), or the report's `quit` is false (the guide's first examples missed it).

## The 0.34.0 release (5c)

- The development plan's labels were taken out of user-facing text with one regular expression over the tracked
  sources, docs, examples and tests: `0.34 piece N`, `0.34 5a3` and lists like `0.34 5a2, 5a3` became `0.34`
  (bare labels in comments, such as editor_lab's "Then (2b) selections", stay, as 0.33's do). A label like
  `piece 3b` must be matched as a whole (`piece \d\w*`): the first pass left "0.34b". The header was regenerated
  after (`scripts/gen_header.sh`: comments only).
- The CHANGELOG's 0.34 bullets were regrouped by area with a short script keyed on each bullet's label (a bullet
  without one stops it), then the labels inside the text were replaced by hand.
- pip also needs `hypothesis` and `python-xlib` here (the full pytest stops at collection without the first, and
  the window tests fail without the second). `test_cursor_drop.py::test_gpu_window_cursor` fails in a build without
  the `gpu` feature (it raises `RuntimeError`, which the test does not skip on); the Mac's builds have it.
- `fuzz/seeds/` was made from the demo script, the guide's worked script and editor_lab's session scripts (run
  with Python against the release library), plus random bytes from a fixed seed.


## The font reader (0.35, 1a)

- swash 0.2.10 reads outlines through skrifa 0.44 (`~/.cargo/registry/src/*/skrifa-0.44.0/src/outline/`): its
  unhinted `glyf` path is FreeType's, and three details decide exact equality: contours start as
  `contour_to_path_freetype` starts them; composite transforms round each 16.16 product to a whole unit; and every
  outline moves in x by `lsb − x_min` (the first phantom point; `USE_MY_METRICS` components give theirs). DejaVu
  Sans showed the last one (glyph 1600's `hmtx` and header disagree by one unit).
- swash's `cmap` uses formats 4 and 12 only and picks a symbol subtable first; brightkiln's reader prefers Unicode
  ones, so parity on every character is checked only for fonts whose choice is the same (DejaVu, bk_sans, the
  format 4 and 12 fixtures).
- fontTools 4.67 is installed here (`python3 -I scripts/make_font_fixtures.py`); `font::` tests take about a second
  in a debug build (the 1.1 million character comparisons included).
- `cargo fuzz build -O font_face` was killed for lack of memory here (7 GB, 2 cores; with `-s none` and one job
  too): cargo-fuzz now installs (`cargo install cargo-fuzz --locked`), but the instrumented library is too big to
  build. The font fuzz runs were done on the Mac instead.

## CFF outlines and text layers (0.35, 1b)

- skrifa 0.44 reads CFF through read-fonts 0.41 (`~/.cargo/registry/src/*/read-fonts-0.41.0/src/ps/`: `cs.rs` the
  evaluator, `cff/stack.rs`, `cff/dict.rs`, `num.rs`, `transform.rs`; `skrifa-0.44.0/src/outline/cff/mod.rs` the
  subfonts and font matrices). What decides exact equality: the operand stack keeps its 513 slots (reads past the
  top give what an earlier operator left; a pop from an empty stack reads slot 0); integers and 16.16 values stay
  apart (`callsubr` with a fraction fails); unknown operators clear the stack; unscaled points go through
  `x · 1/64`, `>> 10`, the matrix, `<< 16`, so they are whole units; the font matrix is read with FreeType's
  dynamic scaling of real numbers and, when its em is not `head`'s, forces a scale even for unscaled outlines;
  degenerate moves and lines are filtered after that transform. DICT errors abort the Top, Font and Private DICTs
  but not the charset walk `seac` makes. The reader's tests compare all of this on damaged tables too
  (`damaged_cff_matches_swash`; 40 000 rounds in release passed once).
- fontTools cannot compile `seac` (12 6) again after decompiling it: `make_font_fixtures.py` writes charstrings as
  bytes it encodes itself, and sets `recalcBBoxes = False` (recomputing bounds decompiles every charstring). Its
  own small subroutinizer keeps the DejaVu conversion free of new packages (`cffsubr` would be one). Running the
  script rewrites the older fixtures too (their `head` dates change): restore them with
  `git checkout tests/assets/fonts` unless they are meant to change.
- Text layers now read fonts with `font::Face` (outlines) and `font::compat` (swash's acceptance, line metrics,
  `cmap` choice and advances). `imaging/doc/text_swash_parity.rs` compares both on 8 fonts and their damaged copies
  (`BK_FONT_ROUNDS`, default 150; 2000 took 18 s in a debug build): no file swash loaded is refused, metrics and
  characters match, and outlines match but for components placed by point numbers past the points loaded so far
  (skrifa reads whatever its buffer holds there; the reader fails): 7 in 432 000. swash's debug and release builds
  differ where it overflows: without `maxp`, its advances panicked in debug (0.34's text layers caught that and
  drew nothing) and wrapped in release (the advance of glyph 65 535 read past `hmtx`). `font::compat` follows the
  release build; the parity test skips those faces' characters when overflow is checked. `test_quick.sh` tests
  release builds, so run the parity test both ways (it passed 2000 rounds in each).
  Getting there needed skrifa's table lookup (binary search of a sorted
  directory, offset 0 is no table), its `loca` rules (a length that is not whole entries: no TrueType outlines;
  glyphs bounded by `loca`, not `maxp`), no side bearings when `hmtx` is cut short, components walked by id first,
  and a TTC face reached only through the faces before it (swash's `Fonts` iterator stops at the first bad one).
- A scratch crate outside the repo with `skrifa = "=0.44.0"` and `swash = "=0.2.10"` (offline, from the registry)
  shows what each says on one damaged file; dump the files from the parity test to look at them.
- `cargo fuzz build -O font_cff` is not tried here (font_face was too big for this sandbox).

## Kerning (0.35, 1c)

- fontTools is the reference: `make_font_fixtures.py`'s `kerning_reference` applies the reader's documented rules
  to fontTools' parse of GPOS and `kern` and writes `<font>.kerning.txt` (the glyphs compared, then each nonzero
  pair). feaLib (`addOpenTypeFeaturesFromString`) builds GPOS fixtures from feature text: `subtable;` splits a
  lookup, `useExtension` makes extension lookups, `[..] [..]` pairs become format 2, `pos A <..> E <..>` gives a
  second value record.
- DejaVu Sans's DFLT script has a `kern` feature listing only lookup 15 (not Latin); `latn` lists 14 and 15. So
  the script tried first is `latn`.

## Stored references (0.35, 2a)

- Stored outputs that stand in for a dependency are written by the tests themselves under an env variable of their
  own (`BK_BLESS_FONT_REFS`, not `BK_BLESS`: blessing goldens must never rewrite swash's readings), and checked
  against both the old reference and the new code in the same delivery, so the Mac run confirms them too.
- Hash the new code's output where it was checked equal to the reference, and store which cases the reference
  skipped or refused (a skip list, a bit mask per block): the stored files then say exactly what was compared.
  Random damage must be prefix-stable (each round from the rounds before it) for a smaller `BK_FONT_ROUNDS` to
  compare a prefix of the blocks.
- swash's release build panicked on none of the 1500 damaged CFF copies per font; its debug build may panic on more,
  so the stored skip list comes from the release build and debug runs may only skip more.
- Text layers' drawings were hashed by a temporary example (5 fonts, 2 texts, 4 sizes, 4 placements, both depths):
  `all 0eebe8f998e53704` before 2b; 2b must print the same.

## UI text off swash (0.35, 2b)

- Text layers' hashes after 2b: the same (`all 0eebe8f998e53704`).
- The goldens of UI text live in two places with two switches: `BRIGHTKILN_UPDATE_GOLDEN=1` rewrites
  `tests/golden/*.png` (golden, ui*, sprite, imaging_browse_dialog, fontgen), `BK_BLESS=1` rewrites
  `docs/images/editor/` (editor_guide). Run both on the files the run lists, then compare with `git show HEAD:` in a
  small PIL script (the window of the most difference, 4x, before and after side by side); 46 files changed in 2b.
- `export` in one Bash call does not reach the next: put `CARGO_PROFILE_RELEASE_LTO=false` in a job script, or a
  release build of the integration tests takes over 25 minutes (with LTO) instead of about 8.
- `cargo metadata` in `fuzz/` drops packages no longer used from `fuzz/Cargo.lock` without updating the rest.
- No GPU adapter here: `gpu_golden` runs no tests, so the atlas's new key is checked by clippy and on the Mac only.
- The disk filled (73 GB here) when 2b's dependency change rebuilt every test binary next to 2a's: `target/debug` held
  57 GB. Run the full debug tests with `CARGO_PROFILE_DEV_DEBUG=0 CARGO_INCREMENTAL=0` (about 15 GB), and clear
  `target/debug` between sub-pieces that change dependencies.
- `scripts/check_header.sh` regenerates `include/brightkiln.h` in place: after a failed check, `git checkout
  include/brightkiln.h`. A `Font` doc comment edit shows there (cbindgen copies the struct's doc into the header).

## Unicode tables (0.35, 3a)

- The UCD files the maintainer sends come from a Mac: the zip has `__MACOSX/` and `.DS_Store`, and a license saved
  from a browser may be RTF (`{\rtf1`): `gen_unicode.py` refuses anything not starting `UNICODE LICENSE V3`; get it
  with `curl -O https://www.unicode.org/license.txt`. Unpack the zip outside the repo and pass its `UCD/` folder.
- `python3 -I scripts/gen_unicode.py <UCD> <license.txt>` takes about 2 s; `--check` compares without writing (the
  inputs' SHA-256 are in tables.rs's header, so a different download shows there first).
- The test files go in gzipped (LineBreakTest.txt is 3.2 MB, 218 KB gzipped) and the tests read them with
  `compress::inflate`, so they cost no dependency.
  This sandbox's Python compresses with zlib-ng, the Mac's with Apple's zlib: the same text gives different gzip
  bytes, so `--check` compares contents (3a's check said DIFFERS for both files on the Mac before that).
- `rustfmt` skips `tables.rs` through `#[rustfmt::skip] mod tables;` in `unicode/mod.rs` (as `keys`), so its long
  lines need no wrapping.
- `cargo check --bin unicode_text` in `fuzz/` works here (a plain build); the instrumented `cargo fuzz build -O` is
  left to the Mac, as for the font targets.
- Bench on the sandbox (release without LTO): clusters 165 MB/s over the 1 MB mixed text, widths 66 MB/s (both
  passes), moving back by clusters 86 MB/s.

## Line breaking (0.35, 3b)

- `LineBreakTest.html` (in the UCD's `auxiliary/`) lists the rules as the test file numbers them (LB21a is 21.1,
  each part of a rule in hundredths) and the sets it uses (`QU_Pi`, `CPmEastAsian`, `DottedCircle`,
  `ExtPictUnassigned`): read it before UAX #14 itself when a case fails. Revision 55's Modifications list 17.0's
  changes (HH; LB20a with HL).
- Every case passed through both paths on the first run: writing each rule once, with `?` on whatever context it
  needs, gave the table and the slow path from one function.
- Bench on the sandbox (release without LTO): line breaks 92 MB/s over the 1 MB mixed text.


## CI fixes (0.35, after 3b)

- GitHub's stable clippy (1.100) runs ahead of the sandbox's (1.97) and the Mac's (1.99), and the sandbox cannot
  install another toolchain (static.rust-lang.org is not reachable). `needless_range_loop` grew to index through
  struct fields (`si.scfsi[ch]`, `self.rev[i]`); a rough scan (`for v in a..b` whose body uses `v` only as a whole
  index) found the 12 CI listed and one more in `tests/particle_presets.rs`. CI stops at the library, so tests and
  examples may still show some on the next run.
- `cargo install cargo-deny --locked` builds here (about 5 minutes) and `cargo deny --all-features check` runs as
  CI's supply-chain job does; `cargo update -p <crate>` reaches crates.io.
- A linker dying with signal 7 (SIGBUS) on GitHub's runners is a full disk (lld maps its output file).

## Styles, font sets and shaping (0.35, 4a)

- `scripts/gen_unicode.py --check` on the zip sent for 4a said "same" for every 3b output before the change: the
  maintainer's UCD files are the 3a ones. `make_font_fixtures.py` rewrites every fixture (new `head` dates):
  `git checkout tests/assets/fonts` and keep only the new files (`gpos_scripts.ttf`, `dejavu_<tag>.kerning.txt`).
- Faces of other weights, widths and styles for matching tests: bk_sans with its `OS/2` weight class, width class
  and fsSelection bits patched in memory (`rich_tests::variant`); the reader does not check table checksums.
- Stored outputs hash `f32` bits, so they must come from IEEE operations only: `font::shear` computes `tan` from
  series in `f64` rather than the platform's `tan`, whose last bit may differ between glibc and macOS.
  `BK_BLESS_FONT_SYNTH=1` writes `tests/assets/fonts/ref/synth.txt` (its own switch, as 2a's).
- A look at synthesized glyphs: dump outlines from a throwaway test and fill them with PIL (polygons XORed), as
  `/home/claude/tools/render_synth.py` did; bold at an em over 24 looks like FreeType's synthetic bold.
- `cargo check` in `fuzz/` builds the new `text_layout` target here; `cargo fuzz build -O` stays on the Mac.

## Lines (0.35, 4b1)

- bk_sans's advances are whole hundredths of an em (1000 units), ascent 900, descent 250 and no line gap: at 10 px
  layouts come out in round numbers, which makes hand-checked layout tests easy to write (compare with a small
  tolerance all the same: `580 · 0.01` is not 5.8 in f32). DejaVu Sans kerns hyphen-T (−188 units), a pair a line
  may wrap inside (after the hyphen), so it tests kerning taken back at a wrap.
- A face without a table, for fallback tests: change one letter of the table's tag in the directory
  (`layout_tests::without`); the reader takes `post` and `OS/2` as optional.
- The randomized invariants test ran 30 000 rounds clean in a debug build (about 6 s) before being set back to
  400; raise it the same way when changing the layout.
- Bench on the sandbox (release without LTO, 256 KB): shaping 33 ms, layout at 600 px 52 ms (shaping included),
  relayout at 300 px 7.7 ms.

## Drawing laid-out text (0.35, 4b2)

- The rasterizer moved out of `Font` unchanged, and `layouts_draw_plain_text_as_fonts_do` checks bk_sans text
  through a layout gives the same bytes as `Font::draw` (same baseline from the strut, same pens): a cheap guard
  that UI text did not move. `tests/golden` and `ui_text` passed without blessing.
- `rich_text.png` was looked at 2x (PIL `NEAREST`) before keeping it: justified paragraph with synthesized bold and
  oblique, fallback Greek and Cyrillic, the alignments, the five decoration styles, tabs and letter spacing.
- Decorations as wide as a layout can be (2048 bytes at 4096 px with 64k px letter spacing) made millions of dots;
  `decoration_shape` builds only what lies over the surface. Keep anything per-pixel or per-repeat in drawing
  bounded by the destination, not by the layout.
- No GPU adapter here: `layouts_match_software` (gpu_golden) skips; it runs on the Mac.
- The first Mac fuzz run of 4b found lines 2e-6 px tall near y = 3162, where f32 steps by 2.4e-4: a caret's middle
  rounded onto the line above's bottom. Float invariants in fuzz targets need "where representable" guards; a
  height above zero is not enough. Reproducing a crash here: turn the fuzz target into a test (`fuzz_target!` into
  `pub fn run`, the asset paths from `tests/`) with the base64 input libFuzzer prints.
- The second Mac run had no crash but two slow units (176 s and 255 s): one-line layouts about 100 000 px wide of
  500 px glyphs, drawn onto the target's 48 x 32 surface, rasterized (and thrashed the 16 MB cache with) every
  glyph. Replayed here as a test from the base64 libFuzzer can print (`base64 -i <unit>`), with timings around the
  layout, the checks and the draw: 0.74 s of drawing in release, 6 ms once off-surface glyphs are skipped. Slow
  units are worth replaying the same way as crashes.


## Words, editing by clusters, text layers' fonts (0.35, 4c1)

- A fresh sandbox's `apt-get install` fails (exit 100) until `apt-get update` has run; the libraries the default
  features need (`libasound2-dev`, `libudev-dev`, `libx11-xcb-dev`, `libxcb1-dev`) come only after it.
- `word.rs` passed every case of `WordBreakTest.txt` on its first run, rules written in UAX #29's order. The
  random test's real job is `safe_start`: it checks `next_`, `prev_` and `is_word_boundary` from every offset
  against the iterator from the start.
- Before removing `font::compat`, a throwaway test loaded the parity test's damaged copies (`BK_FONT_ROUNDS=1500`,
  a release build without LTO, about 3 minutes to build and under a second to run) through both readers and
  counted refusals and readings that differ, with an env switch for the reader's strict and lenient modes: numbers
  the maintainer chose from. Compare old and new stored records with a small Python script (the originals' hashes
  matched `text_parity.txt`'s).
- UI tests: double and triple clicks count only once the `Ui` has stepped since the last press, so a test's first
  click needs `ui.step(0.0)` before it.

## The UI's font set and labels on layouts (0.35, 4c2a)

- `DrawCmd` became `#[non_exhaustive]`: matches outside the crate (`tests/ffi_ui.rs`'s `ccmd`) need a `_` arm; inside
  the crate matches stay exhaustive, which is how every renderer and `apply_fx` got their `Layout` arm.
- C has no wrapping setters until piece 6, so C handles cannot make a `DrawCmd::Layout` yet: the line-by-line C
  expansion is tested inside the crate (`ffi_ui::tests`), on a Rust `Ui`.
- A quick look at a label: dump `Surface::as_bytes()` to a file from a throwaway test and open it with PIL
  (`Image.frombytes('RGBA', ...)`, 4x `NEAREST`); the default theme's label text is light, so use a white fill.
- A second measure-and-arrange pass must leave everything as one pass does: every `arrange` sets `parts` (none
  pushes onto them), and a thumbnail grid asks for a thumbnail once while it shows (`asked`), so the extra pass adds
  no events.

## Text fields on layouts (0.35, 4c2b1)

- The golden check: `BRIGHTKILN_UPDATE_GOLDEN=1 BK_BLESS=1` rewrites every golden its tests touch, re-encoding
  unchanged ones (`blit_alpha_sprite.png`, `shapes.png`): compare pixels with numpy against `git show HEAD:<file>`
  and `git checkout` the unchanged. PIL's `ImageChops.difference(...).getbbox()` on RGBA looks at alpha only and
  says "same" for opaque images that differ; compare channels with numpy. Crops: the 110 x 60 window with the most
  changed pixels (summed-area table), before, after and the mask at 4x (`/home/claude/tools/crops.py`).
- The full debug suite takes about 30 minutes here now; run the UI tests first (`--test ui --test ui_text
  --test ui_inspector --test editor_guide`) to see what moved.
- `editor_bench` on the sandbox (release, no LTO): typing into a 1 MB line 352 ms (378 ms wrapped), a 10 MB wrapped
  area taking a new width 7.1 s.
- The randomized rows test and the cache test shape a lot in a debug build (about a minute for `text_edit::geo`).

## The caret, placeholders and estimated rows (0.35, 4c2b2)

- Going back a word inside a very long word (thousands of letters, no space) walks back to the word's start each
  time (UAX #29 word boundaries are found from a safe start before the caret), about 0.1 ms per call in release on
  the Mac: fine for editing, not something to call per glyph.
- `text_arrange` started its scrollbar passes from no bars on every layout, so a text area showing a scrollbar was
  laid out at a trial width first and every line's rows went stale each time. The lib UI tests went from 48 s to
  8 s in a debug build once it started from the bars shown last; goldens did not move. A cheap sign of this kind of
  waste: count shapings in a test (`ROWED`) across a layout that should change nothing.
- Estimated rows are tested against the exact path with the threshold lowered per thread (`ESTIMATE_ABOVE`, read
  when the editor is made, so two areas in one test can differ): moves, edits and what shows around the caret must
  match; `TextEditor::check` runs after every random event. Thread-locals keep parallel tests apart.
- `cargo fuzz build -O` was killed (SIGKILL) building the lib alone, even with one job and without ASan: its
  single codegen unit no longer fits in 7 GB. An 8 GB swap file fixes it (`fallocate -l 8G /swapfile && chmod 600
  /swapfile && mkswap /swapfile && swapon /swapfile`; add it to the setup job).
- Fuzzing 4c2b2 (`cargo fuzz build -O` of `ui_events` and `editor_app` took about 7 minutes with the swap file):
  both ran at once, so about one run a second each: `ui_events` 1 723 runs in 25 minutes, `editor_app` 1 938 in 20,
  seeded with 12 new `text-fields-*` inputs each, no failure. Their slow units were not text: `ui_events`' (8 s
  alone) repaints colour pickers at scale 16, `editor_app`'s (114 s alone) composites documents a fuzzed canvas
  size made large. A few gdb backtraces of the running target (`gdb -p PID -batch -ex "thread 1" -ex bt`) find
  such a hot spot in a minute.
- `editor_bench` on the sandbox (release, no LTO): typing into a 1 MB line 214 ms (219 ms wrapped; hashes as on the
  Mac), a 10 MB wrapped area taking a new width 2.8 ms (7.1 s in 4c2b1), typing into it 0.14 ms, a blink frame a
  few microseconds. The C smoke test with `-DBK_GPU` needs a `--features gpu` release build (`test_quick.sh` builds
  the default features, so `dev/quick.txt` gives it `-DBK_WINDOW` only).
- The full release `cargo test` took about 2.5 hours here (compiling every test binary on 2 cores); the debug run
  about 35 minutes.

## Composite glyphs and bk_sans's Latin (0.35, 5a)

- Drawing glyphs: a throwaway example that builds `.glyphs` text into a `.ttf`, then PIL (`ImageFont.truetype`,
  FreeType) for quick grids on guide lines (baseline, x and cap heights) at 72 to 200 px; the specimen for review is
  drawn by brightkiln itself (a throwaway example with `Font::draw`). PIL's `getbbox` on RGBA images looks at alpha
  only: convert to RGB before diffing goldens.
- An arc stroke whose radius is under half its width collapses its inside onto the centre (a half disc): the small
  tildes needed `ry` above the half width (`ry 45`, `width 60`).
- Accents on ascender letters (ĺ) are what reach nearest the ascent: capital marks were drawn flat enough (ink 750
  to 885) to keep ĺ at 900 with a 14-unit lift.
- `make_font_fixtures.py bk_sans` writes only `bk_sans.fonttools.txt` (fontTools' `getCoordinates` places
  composites with exact −1 scales); run it after any change to the glyphs, with `BRIGHTKILN_UPDATE_GOLDEN=1 cargo test
  --test fontgen bk_sans_ttf` (twice: the first run writes the file, the second compiles it in),
  `BK_BLESS_FONT_SYNTH=1`, `BK_BLESS_BK_SANS_REF=1` and, in a release build, `BK_BLESS_FONT_TEXT=1`; only bk_sans's
  lines may change.
- `ui_menus`'s goldens now compare all six images (saving each mismatch to `target/golden-failures`) before failing.
- Fuzzing 5a (`cargo fuzz build -O` of the three font targets about 9 minutes with the 8 GB swap file; all targets
  built): `fontgen_source` about 1000 runs/s from its seeds (`-max_len=32768`, so bk_sans's whole source fits),
  882 000 runs in 15 minutes; `font_face` 171 000 and `font_raster` 340 000 runs in 5 minutes each with bk_sans
  seeds; no failures.
- The sandbox's environment restarted during the full debug test run (and the swap file was then off): long check
  jobs went into a script whose steps record their exit codes and are skipped once passed, so a restart resumes them.
- The Mac's 30-minute `fontgen_source` run found a glyph whose flattened points spanned 25350 to −13060: `glyf`'s
  16-bit point steps wrapped, so the flattened twin drew differently from the composite. Points are now limited to
  ±16383 (any two then differ by less than 32767). Its `font_face` and `font_raster` runs ended with slow units of
  about 1000 s over a 5000-file corpus (the Mac asleep, as in 4c1, if they replay fast).

## bk_sans's Greek and Cyrillic (0.35, 5b)

- Quick grids: a throwaway example building the `.glyphs` text into a `.ttf`, PIL grids on guide lines at 80 to 220
  px. FreeType (PIL) shows hairline seams where two strokes only abut (υ's stems on its arc, as u's); brightkiln's
  rasterizer does not, so judge joins on the specimen it draws.
- The twins test found 5a's Đ drawn as Ð; listing such pairs is what keeps an accidental copy from passing.
- Python's codecs give the code pages' characters (`bytes([i]).decode('cp1253')`); Mac Roman's 0xF0 is U+F8FF.
- `text_fonts.txt`'s test (`damaged_fonts_load_as_stored_or_stand_in`) needs default features: run the bless
  with `cargo test --release --lib` (no `--no-default-features`, which filters it out silently).
- `fontgen_source`'s bk_sans seed is now 37 KB: run it with `-max_len=65536`.
- Disk: a debug `cargo test` of everything with full debug info filled the sandbox's disk (about 50 GB of target):
  run it with `CARGO_PROFILE_DEV_DEBUG=line-tables-only CARGO_INCREMENTAL=0`, drop the second toolchain's clippy
  target after use, and remove `target/debug` before the release run.
- The release test run links each of the ~180 test binaries with fat LTO (`lto = true`), about a minute each on two
  cores: `CARGO_PROFILE_RELEASE_LTO=false` keeps opt-level 3 and takes about 20 minutes in all. Check that only one
  check job runs (`pgrep -fc checks.sh`): two at once rebuilt the rlib under the doc tests and starved the editor
  demo's frame budget.
- Fuzzing 5b (7 minutes each, `-max_len=65536`): `fontgen_source` 266 000 runs, `font_face` 208 000, `font_raster`
  342 000, no failures. `test_ui.py` needs a library with the window feature (`xvfb-run -a`).

## Rich text layers (0.35, 6a)

- Files an older brightkiln wrote, for compatibility tests: `git worktree add /home/claude/base <base commit>`,
  a throwaway example there writing the files and their flattened PNGs, run with its own `CARGO_TARGET_DIR` (about
  12 minutes on two cores for a debug build without default features); copy the outputs into `tests/assets/`
  and remove the worktree. `tests/assets/text_layers_034/` was made so.
- `Style::from_css` and `to_css` round trips are checked on random styles whose numbers are any f32 bits in range:
  Rust's `{}` for f32 is the shortest decimal that reads back, never in exponent form.
- A text layer drawn by 0.35 against 0.34's PNG: equal to 3/255 at most, with under 2% of pixels touched (glyph
  edges, from 32-bit layout positions), for bk_sans and the test font (neither kerns).
- clippy: `large_enum_variant` on the manifest's `KindRec` once a text record held a `TextLayer` with its fonts (it
  is boxed now); closures taking `&mut dyn FnMut(...) -> Result<...>` need a type alias.
- Fuzzing 6a (`cargo fuzz build -O` of every target about 9 minutes with the swap file): `text_layer` 4 085 runs in
  7 minutes (each input draws a layer and saves and reads a `.bkimage`), `text_style` 1.35 million in 5,
  `decode_bkimage` 1.09 million in 5, `bkimage_roundtrip` 4 153 in 4, `session_script` 665 in 5, `editor_app` 572
  in 10, all seeded, no failures. The check job ran them one at a time after the tests.
- pytest needs `hypothesis` (and `scipy`, `tifffile`, `imagecodecs`, `scikit-image` for the reference tests):
  install them with the setup job's pip line before the first run; a missing one stops `-x` at collection.
- Two check jobs started by a `cmd && nohup job &` chain and a second start ran at once (each `cargo test` then
  waiting on the other's lock and the log interleaved): start the job with `(setsid nohup job > log 2>&1 &)` and
  check `ps aux | grep [c]hecks.sh` shows one.
- A fuzz target's own checks hold memory too: `text_layer` copied a layer's pixels into bytes and then into a
  `Vec<u32>` (three times a 2^26-pixel 16-bit layer), and libFuzzer's 2 GB limit stopped it on the Mac (with
  ASAN's quarantine). It reads 64 rows at a time with `read_rect` now (peak 1252 MB → 328 MB on the input). An
  input's peak memory here: run the target on it under `python3 -I` with `resource.getrusage(RUSAGE_CHILDREN)`
  (no `/usr/bin/time` in the sandbox).

## The text engine from C (0.35, 6b1)

- The C API's own glyph drawing is checked by drawing `bk_layout_glyphs`' bitmaps with `Surface::set` (coverage
  times alpha through the same rounding `div255` does) against `bk_layout_draw`, in Rust (`tests/ffi_text.rs`), for
  UI lines (`tests/ffi_ui_text.rs`) and in C (`tests/c/text_smoke.c` with `bk_surface_set_pixel`): equal pixels.
- `ffi_gpu`'s functions are not re-exported at the crate root (`mod ffi_gpu` without `pub use`): Rust tests of a C
  call taking a canvas build the canvas with `gpu::Canvas` and pass `&mut canvas`.
- Option text's `Obj::some` clears its value when the key is left out: for options where "left out" means "keep"
  (`bk_layout_relayout`), check `node_of(key)` first and only `know` the key.
- `scripts/check_c_docs.py` counts `_suffix` names after the last full `bk_*` name; a backticked `bk_sans` in the
  same paragraph is such a name and breaks the chain (write the functions out in full there).
- A Rust test's `s(&format!(...))` or `s(&x.to_css())` hands C a pointer into a temporary dropped at the end of the
  statement: bind the string first.
- Doc text edited after `scripts/gen_header.sh` makes `check_header.sh` fail on the comment alone: regenerate last.
- Checks for 6b1: every test in debug (`line-tables-only`) and release (LTO off), clippy in four configurations on
  1.97 and 1.91, rustdoc, rustfmt, the header and C docs checks, the C smoke tests, pytest (reference tests,
  `test_docs.py`, `test_ui.py`, `test_imaging_doc_text.py`) all passed. A release library built with default
  features has no GPU symbols: `ui_smoke.c` links with `-DBK_WINDOW` only there (as `dev/quick.txt` now has it).
- Fuzzing 6b1 (`cargo fuzz build -O` of every target about 10 minutes with the swap file): `text_ffi_calls` 797 000
  runs in 15 minutes from its 14 seeds (3589 corpus files), no failures.

## The text engine from Python (0.35, 6b2)

- mypy (`pip install --break-system-packages mypy`; `python3 -m mypy --ignore-missing-imports
  --follow-imports=silent brightkiln/text.py brightkiln/unicode.py` from `python/`) checks the typed modules alone;
  attributes set on `__slots__` classes need class-level annotations, and a `__getattr__` typed `Optional[str]`
  makes mypy read every unannotated attribute through it.
- `test_docs.py`'s reference check walks `PUBLIC` and the modules' `__all__`: new modules go into both.
- 0.34's `Document.add_text` sent `size`, `color` and `line_spacing` always; they are applied after `style` (as 0.34
  shorthands), so with `style` they must be left out (None defaults now).
- The whole pytest suite under `xvfb-run -a`: 1166 passed once `python-xlib` was installed (the window and input
  tests import `Xlib`; add it to the setup job's pip line).

## The text guide (0.35, 6c1)

- The guide's examples found a gap: Rust had no public glyph bitmaps (C and Python had them since 6b). Writing every
  section in all three languages is the check that each language can do what the guide says.
- `text-decoration: underline wavy` normalizes with `text-decoration-thickness: auto`: the shorthand sets every
  longhand it has (`currentcolor` is left out as the initial colour). `replace_range` over a whole span removes it
  and moves an edge at the range's start to the new text's end; show editing with an insertion at a span's end.
- `test_docs.py -k text.md` runs the guide's C and Python blocks in about a second against `target/release`;
  the Rust blocks with `cargo test --no-default-features --doc TextGuide` (about four minutes from cold here).
- `tests/text_guide.rs` checks `docs/images/text/*.png` byte for byte and the coverage table between its markers in
  `docs/text.md`; `BK_BLESS=1` writes both. The table lists every block bk_sans maps a character in, and fails on a
  character outside its block list (add the block when a font piece adds one).
- Checks for 6c1 (one job, about 65 minutes): fmt, the header and C docs, rustdoc, the release library, the whole
  pytest under `xvfb-run -a` (10.5 minutes; its reference tests build release examples without default features),
  every test in debug (28 minutes) and release (LTO off, its own target folder, 13 minutes), clippy in four
  configurations on 1.97 and 1.91. `test_docs.py`'s link check failed on the guide's links to the demo files that
  6c2 adds; the links come with 6c2.

## The text_lab demo (0.35, 6c2)

- The demo was written and compared outside the repo while 6c1's checks ran (a scratch crate depending on the repo
  by path, its own `CARGO_TARGET_DIR`): a new example in `examples/` would have joined the running `cargo test`.
- Byte-identical text across languages: print lengths as integers of thousandths computed in doubles
  (`floor(v * 1000 + 0.5)`; Python's `round` is half-even, Rust's `round` half away, C's needs libm), colour channels
  the same way, and positions as UTF-8 byte offsets (Python converts its `str` indices). Rust's `{:?}` escapes
  differ from anything Python prints: list code points instead. The C demo avoids libm (`floor_of`), since the
  test compiles it without `-lm`.
- The three agreed on the first run once that was so; DejaVu Sans changes only the serif span, the text layers
  (`Brand`) and the summary (the other sections use characters bk_sans has).
- Checks for 6c2 (one job, 47 minutes, on top of 6c1's build): the whole pytest 9.5 minutes (`test_text_lab.py`
  builds the Rust demo in debug without default features), debug tests 28, release 5, clippy seconds each.

## The 0.35.0 release (6c3)

- Labels out of the sources: a regular expression over tracked `.rs`, `.c`, `.h`, `.py`, `.sh`, `.md`, `.toml` and
  `.txt` files (not `dev/`, the CHANGELOG, `assets/`, `tests/assets/` or the fontgen seeds) for `0.35 piece 5b`,
  `0.35 6b1`, `(0.35, piece 2)`, `(piece 0.35 4a)` and the like, then the bare `piece N` ones by hand. Three strings
  are written into or compared with stored files' headers (`make_font_fixtures.py`'s bk_sans header,
  `font/tests.rs`'s bk_sans reading, `text_fonts_tests.rs`'s header): they keep their labels with the files.
- The CHANGELOG's bullets were regrouped by a script keyed on each bullet's label (a bullet without one stops it),
  `Piece 4b fix (from fuzzing)` read as `Fixed (from fuzzing)`, and phrases like "until piece 4" replaced from a
  list (each must be found, or the script says so). Reflowing a bullet with a long line: only those without code
  spans ending in a space (`CFF `).
- `fuzz/Cargo.lock` holds brightkiln's version too: bump it with the others.
- The version bump rebuilds everything, and the old test binaries and incremental folders stay: the disk ran down to
  1 GB during the debug tests. Before a release's check job, remove `target/debug/incremental` and the test
  binaries older than the job (or the whole target folders); the release, clippy and 1.91 folders then fit.
- Checks for 6c3 (one job, 66 minutes): pytest 1196 passed, debug 28 minutes, release (from scratch) 14, clippy
  about a minute each.


## The library audit (0.36, 1a)

- `scripts/audit_api.py` finds leads, not answers: names are matched as words, so a crate-private `open` or `next`
  matches anything; compare against the public `pub fn` names first (what is left was about 35 names, a dozen real).
  Python builds the window calls from the `bk_display_` / `bk_gpu_window_` prefixes (`getattr(_L, prefix + name)`):
  the script counts a C call as named when a quoted prefix plus a quoted suffix make it.
- macOS code can be type-checked here: apt's `rust-1.91-src`, then `RUSTC_BOOTSTRAP=1 cargo-1.91 check
  -Zbuild-std=std,panic_abort --target aarch64-apple-darwin` (put `/usr/lib/rust-1.91/bin` first on PATH). Windows
  targets fail in std itself (Debian's sources lack `windows_targets`), so Windows code is checked by GitHub CI only.
  `static.rust-lang.org` is not reachable (`rustup target add` fails).
- The gamepad and audio backends already call each system through brightkiln's own declarations (IOKit and
  CoreFoundation, evdev and inotify with a fake `/dev/input` in the tests, XInput, ALSA, WASAPI), each checked by a
  `scripts/check_*_decls.sh`: the pattern for 0.36's platform services.
- `test_docs.py` imports every module, `audio` included: it needs the release library built with default features
  (a `--no-default-features` build fails its collection with "built without audio support").

## Paths as bytes, out_* names (0.36, 1b1)

- `/home/claude/jobs/rename_outs.py`-style renames: change the parameter in the signature, then only identifier
  uses in the body (skip strings, comments, `.field`, `path::`, and `name:` field keys), then let the compiler find
  the rest; all 97 compiled at the first try. The audit reads the header, so regenerate it before re-running.
- `scripts/check_header.sh` passes only after `scripts/gen_header.sh` when doc comments of C calls change
  (cbindgen copies them); run `cargo fmt` first, as it rewraps signatures cbindgen reads.
- Python's `os.fsencode` on Windows is UTF-8 with `surrogatepass`: the WTF-8 `ffi_path` reads there, so Python
  needs no Windows branch. `_os.fsdecode(path).encode("utf-8")` (the old pattern) raised `UnicodeEncodeError` on a
  name holding a surrogate escape.
- Batch inputs reach C as JSON (`{"file": path}`), so a name that is not UTF-8 cannot be one; a folder input lists
  such names, and `Template` refuses them ("the file name of ... is not UTF-8").
- `browse_ffi_calls` on random seeds (no `fuzz/seeds/browse_ffi_calls`) went up from its temporary folder with
  `..` and clicks, made "New folder"s and renamed folders across `/home` (the repo's `docs`, `dev`, `examples`,
  `fuzz`, `assets` and the jobs folder among them, under names like `o.` and `w.pg`): the files were whole, only
  moved, and came back from the moved folders and git. Since then the browsers in fuzz targets have a `root`, and
  fuzz binaries run here with the system read-only except `/tmp`: `unshare -m bash -c 'for d in /home /root /etc
  /usr /var /opt; do mount --bind -o ro $d $d; done; exec fuzz/target/x86_64-unknown-linux-gnu/release/<target>
  /tmp/fz/<target> <seeds> -max_total_time=300 -artifact_prefix=/tmp/fz/art-<target>/'` (build first with
  `cargo fuzz build -O`; running the binary needs no cargo).
- The swap file was off after the session came back (`swapon --show` empty though the setup step was done):
  check it before `cargo fuzz build -O`, else the build is killed for memory.
- macOS (APFS, HFS+) refuses file names that are not UTF-8 (`EILSEQ`, "Illegal byte sequence", os error 92):
  the 1b1 path tests first try such a name in a temporary folder and fall back to UTF-8 names that are not ASCII.
  Linux's file systems take any bytes, so the sandbox runs the raw-byte form.
- A browser's root is checked with links followed but shown as given: macOS's temporary folders are under `/var`,
  a link to `/private/var`, and showing the followed form failed `a_root_keeps_the_dialog_inside_it` there. The
  test now goes through a link of its own, so Linux checks it too.
- `editor_app` under the fuzzer's instrumentation (ASan, coverage, debug assertions) is about 40 times slower
  than a release build: the New dialog's default 1920 by 1080 picture took 1 s to make and 1.4 s to flatten
  without ASan, 2.5 s and 5 s with it, and a 349-byte input took 26 s (a release build: 31 ms and 27 ms). The
  harness now writes a settings folder whose New dialog starts at 64 by 48 (the slow input: 2.5 s), and both browse
  harnesses empty their folders for every input (inputs made hundreds of "New folder"s over a run). Time a slow
  unit by steps with an `eprintln!` timer per chunk in a copy of the target, built with `-s none`.
- The Mac's next `editor_app` run went out of memory (2 GB) on an old corpus input: digits typed into the New
  dialog made an 8000-pixel picture (16 s and 250 MB to make without ASan), then window resizes and three
  flattens took it past 1 GB. The harness now types at most 3 digits into a dialog's field; the input takes 6 s
  under ASan and a 5-minute run stays near 560 MB. Find such steps with a copy of the target that prints each
  step's time and `/proc/self/statm` RSS, built with `-s none`.

## One control for long calls (0.36, 1b2)

- cbindgen's `trailer` goes after the include guard's `#endif`: the deprecated `#define`s sit outside the guard
  (identical redefinitions are allowed in C, so including the header twice is fine). A `#define` alias of a
  function cannot carry a deprecation warning; the header comment and the CHANGELOG say so.
- Stepping a streaming codec to check a flag must not change its bytes: the inflater and deflater are streaming,
  so smaller output windows give the same bytes (`tests/control.rs` compares). Cutting the inflater's input has
  one trap: a gzip member that ends exactly where an input step ends reports `Done` (more members may follow), so
  `inflate_on` reads on when the step ended there and input is left (the test makes a stored member of exactly
  1 MiB with a binary search on its length).
- `#[non_exhaustive]` on a struct with public fields stops struct literals outside the crate, tests included:
  `tests/ecs_prefab.rs` builds `WorldTextError`s with `WorldTextError::new` now.
- Cancelling from another thread in a test: a thread sleeping 2 ms then setting the flag, on work that takes far
  longer even in release (48 MiB of deflate at level 9, 400 000 JSON objects), stops it every time.


## Checked handles for the game layer (0.36, 1c1)

- Rust tests that passed a Rust `Surface` (`&mut s`) or `Canvas` to a C call compiled and ran before; with handles
  they get `BK_ERR_HANDLE` (a lookup, never a dereference), so run the ABI tests and fix what fails. Mechanical
  help: `tests/support/old_api.rs` has the old shapes and `via_handle(&mut s, |h| call(h))` (copy in, call, copy
  back); a dereference of a handle (`&*d`, `*got == want`) compiles too and would crash: grep for them.
- Handle numbers come from one counter for every kind, so tests that used small numbers (5, 8, 12345) as dead
  handles can hit a live one once surfaces take numbers too: use `1 << 40`.
- C files: `T *v = bk_ctor(args);` became `T *v = NULL; bk_ctor(args, &v);` by script (later `if (!v)` checks keep
  working); multi-declarations, getters used as values and lists were fixed from `cc -fsyntax-only` errors. Run every
  `tests/c/*_smoke.c` against the release library with the windowed ones under `xvfb-run -a`.
- Run `scripts/gen_header.sh` after `cargo fmt`, never before: fmt rewraps the signatures cbindgen copies.
- This sandbox's GPU (software) cannot always present to an Xvfb window: `test_gpu_windows_share_a_context_unless_
  given_one` fails the same on the base commit, and `gpu_display_smoke` skips ("no GPU adapter available").
- `python/tests/test_input.py`, `test_window.py` and `test_run_many.py` need `python-xlib`
  (`pip install --break-system-packages python-xlib`), else they fail collecting `screen_helpers`.
- The handle bench (`tests/ffi_handles_bench.rs`) is many tiny calls: the before row comes from a git worktree of
  the base commit with the bench's old-shape copy, built and run while nothing else builds (2 cores).
- Where GPU windows cannot open, `test_run_many.py`'s `[gpu]` cases opened the software main window and then
  skipped before their `try`, leaving it open until collected: a later `test_window.py` test then found a window
  open. They open the second window with `_open_beside` now (closing the first). A live-handle count taken without
  `gc.collect()` first can drop mid-test as earlier tests' objects are collected (`test_tiles.py` collects first).
- The disk filled during the check job (the linker died with a bus error): `target/debug/incremental` held 23 GB.
  Remove it (and `target191`'s) before long jobs; `df -h /` first.
- 1c1's fuzz runs (3 minutes each, sandbox): `text_ffi_calls`, `tools_ffi_calls`, `imaging_ffi_calls`,
  `profile_ffi_calls` clean; `browse_ffi_calls` once reported 128 bytes "leaked" in `__cxa_thread_atexit_impl`
  (the C library's record of a thread-local destructor for browse pool threads still alive at exit), which the
  input does not repeat (3 replays clean): timing, not our memory. `view_ffi_calls` wrote two slow units (12 bytes,
  26 and 29 s under ASan) that take the same time on the base commit (d7ea23a): older than 1c1, left for later.
- `tests/ffi_handles.rs` failed on the Mac (more cores) where it passed here: its two threaded tests made surfaces
  without the lock the counting tests hold, so a count could include theirs. In a test file that compares
  `*_live_handles`, every test that makes handles of that kind takes the same lock.

## Typed errors and audio's control (0.36, 1c2a)

- Changing ~130 `Result<_, String>` signatures went fastest with scripts driven by rustc's JSON diagnostics
  (`cargo build --message-format=json`), run until they change nothing: "expected `XError`, found `String`" at
  an `Err(...)` argument gets `.into()` after it; `Result<_, XError>` where `Result<_, String>` was expected gets
  `.map_err(XError::from)` (or the other way, `.map_err(|e| e.message)`); "`?` couldn't convert" gets
  `.map_err(|e| e.message)` before the `?`; a `format!` inside `Err(...)` is reported in the macro's own file,
  so follow the span's `expansion` back to `src/` and add `.into()` after the call's closing parenthesis. In the
  C files, `.map_err(invalid)` / `.map_err(|e| fail(BK_ERR_X, e))` on those lines became `.map_err(XError::fail)`.
  Then review each kind by hand: the scripts make everything `Invalid`.
- Tests asserting on the old `String` (`unwrap_err().contains(..)`, `assert_eq!(err, "...")`) get `.message`
  inserted by the same kind of script ("no method named `contains` found for struct `...Error`"). `cargo test
  --no-run` stops at the first target that fails: use `--keep-going` to see every target's errors.
- Cancel checks inside decoders without threading a flag through them: a thread-local holding the `_on` call's
  flag (`audio::cancel::on`, restored by a drop guard), checked with `cancel::check()?` between frames. Test each
  decoder's own check by calling it inside `cancel::on` with the flag already set (the `_on` call's first check
  would otherwise answer before the decoder runs); test "under way" with a 400-times repeated MP3 (MP3 frames stand
  alone) and a thread setting the flag after 5 ms.
- An MP3 test file with junk before its first frame needs an ID3 tag first (`ID3\x04\0\0\0\0\0\0`): without one,
  format detection refuses the bytes before the decoder's search for a frame runs.
- `python/tests/test_actions.py::test_handles_are_freed` failed when run after other test files: its `before`
  count included earlier tests' objects collected mid-test. It calls `gc.collect()` first now.
- Disk: the debug integration-test binaries of one feature set take about 45 GB (each of the ~190 test binaries
  links the library), so debug tests with and without default features one after the other filled the disk.
  Remove `target/debug` between the two runs and build them with `CARGO_INCREMENTAL=0`.
- 1c2a's fuzz runs (4 minutes each, sandbox, read-only outside `/tmp`): `decode_audio` (now also checking that
  `decode_on` with an unset flag gives `decode`'s result, errors included; no seeds folder, so random inputs),
  `decode_image` and `shortcut_text` clean; every target built with `cargo fuzz build -O`.

## Modes, option text and the convention check (0.36, 1c2b)

- cbindgen writes a `#[repr(u32)]` enum into the header only when an exported function uses it: the Rust-only mode
  enums (`SurfaceMode`, ...) stay out of it, and `check_header.sh` showed only the new calls and fields.
- The option texts' writer gives every `f32` with a point (`"scale": [2.0, 2.0]`, `"friction": 0.0`) even when the
  text read had `2`: doc examples that compare written text expect the point.
- clippy 1.97 flags `|c, n| Vec::<T>::get(c, n)` as a redundant closure (pass `Vec::<T>::get`). Never edit sources
  while the check job's clippy runs: kill its process group, fix, check that configuration by hand, restart.
- Python: the defaults of keyword arguments can come from C at import (`_WD = _L.bk_window_options(1, 1)`, then
  `follow=_WD.surface == 1` in the signature), so `inspect.signature` shows C's values and a test compares them.
- Debug tests in batches: `cargo test` over 40 `--test` targets at a time, deleting `target/debug/deps/<name>-*`
  after each batch, then `--lib`, `--doc` and `--no-run --benches --examples` (`/home/claude/jobs/check.sh`'s
  `tests_batched`), so a feature set never holds every test binary at once (the 48 GB this sandbox had free was
  about one set's worth).
- `tests/image_editor.rs`'s demo script ("still busy after the most frames", line 95) failed once in the release
  `--features gpu` batch, where its 40 neighbours ran at the same time on 2 cores (20 s against 1.3 s alone), and
  passed alone and in the other three runs: the script waits a fixed number of frames for background work. Rerun
  such a test alone before suspecting the piece.

## Setters, batch settings and the game fuzz target (0.36, 1c3)

- A read-modify-write setter loses changes when two threads set different fields; the fix is a masked update under
  the handle's own lock (`bk_*_update*` with `BK_*_SET_*` bits), with every named field checked before any is set.
  The Python properties then fill a fresh struct with only their field (the others zero, never read): a test of it
  sets three properties from three threads (`threading.Barrier`, 300 rounds) and checks each ends at its last value.
- Finding the pattern in the bindings: look for a C getter and a C setter of the same struct in one Python function
  (`_info()` / `_settings()` then `_set_info` / `_set_settings`); 1c3 found `collide.World`'s settings this way.
- `Obj::opt` leaves a value as it is when its key is missing, so `read_obj(text, current, visit)` gives "keys left
  out keep their values"; for a getter that writes every key (defaults too), use a second visitor with `o.req`.
- The batch document's `output_format.fixed` takes `"png"`-style names only for formats without options:
  `{"fixed": "webp"}` is refused ("is written as an object"); write `{"fixed": {"webp": {}}}`.
- `game_ffi_calls` (sandbox, 3 minutes): about 2 100 runs/s from an empty corpus (no seeds), 374 000 runs clean
  after three harness fixes found in the first seconds: a 0 x 0 surface does not encode as PNG; `bk_timers_cancel`
  gives 1 or 0 (a yes/no, not a status); the "is it still live" probe must not change what it probes (it filled the
  surface, so the Rust shadow differed). `imaging_ffi_calls` (3 minutes, quantizing up to three rasters) clean.
- The fuzz crate builds brightkiln with `window` since 1c3 (display calls for `game_ffi_calls`): winit and softbuffer
  load X11 at run time, so nothing new is needed to build. The first `cargo fuzz build -O` after the session
  came back was killed for memory with the swap file off again: check `swapon --show` right before each fuzz build.
- `cargo fuzz build` takes one target (or none for all): build two with a loop.
- The full pytest run failed 22 input tests (`test_input.py`, `test_keys.py`, `test_window.py`) that passed alone
  and in every smaller group, and the base commit's full run passed: `test_gpu_window_options_are_checked`
  expected `vsync="fifo"` to raise, so with mode words it opened a GPU window that stayed open for the rest of the
  run. A test that fails with "DID NOT RAISE" on a window call leaves a window behind: fix it first, then rerun the
  full suite before suspecting later failures. Bisecting by groups of files (each group plus `test_input.py`) and
  one full run on a `git worktree` of the base commit (its own target dir) found it in about 40 minutes.

## Byte offsets in the UI (0.36, 2a)

- Turning the editor's positions from characters into bytes was mostly deleting code: with bytes, `byte_of` and
  `col_of` are identities, so the `Mark` cache went and each `byte_of(l, c)` became `c`; moves by cluster use the
  grapheme boundaries' byte offsets directly. Keeping a second prefix array (`cstarts`, characters before each
  line) updated beside `starts` costs the same per edit and makes Python's conversions a lookup plus one line.
- Tests that pick random positions in non-ASCII text must move them to a character boundary first (`while
  !t.is_char_boundary(b) { b -= 1 }`): the UI now refuses offsets inside a character. Every test asserting
  character offsets on non-ASCII text (`ui_text`'s word stops, cluster moves, clicks in an emoji family, the IME
  commit's caret) failed loudly and was rewritten in bytes; ASCII tests passed unchanged.
- Callers inside the crate that counted characters for the UI (`text.chars().count()` passed to
  `set_text_selection`, in the browser's dialogs) compile unchanged and are wrong only on non-ASCII text: grep for
  `chars().count()` near every UI text call when the unit changes.
- C struct initializers: `BkUiTheme t = {sizeof t};` trips `-Wextra`'s `missing-field-initializers` (the smoke tests
  build with `-Werror`); `{.struct_size = sizeof t}` (a designated initializer) does not.
- rustdoc's intra-doc links are checked only by the `rustdoc -D warnings` step: `[`UiError::Invalid`]` (a variant that
  does not exist) compiled and passed every test. clippy flags `field_reassign_with_default` for
  `let mut c = T::default(); c.x = ..;` in library code too: use `T { x, ..T::default() }`.
- Comments are not wrapped by rustfmt: check new doc lines for the 120-column limit by hand (`awk 'length > 120'`),
  and rewrap a paragraph with `/home/claude/tools/reflow.py FILE FIRST LAST` (it keeps the comment prefix).
- Checks for 2a (sandbox): fmt, header, audit, C docs, rustdoc; every test in debug without default features (32
  minutes) and with them (32), release with `--features gpu` and LTO off (18); clippy in four configurations on 1.97
  and 1.91; the C smoke tests; pytest under `xvfb-run -a` (1321 passed, 99 skipped, 15 minutes; the one failure,
  `test_gpu_windows_share_a_context_unless_given_one`, fails the same on the base commit: no GPU here).
- The repo tracks some `tests/*.proptest-regressions` (`collide`, `ffi`, `physics`): delete only new, untracked ones
  (`git status --short`), never by a glob (2a's first check job ran without the tracked three; rerun those targets
  after restoring them).
- Fuzzing 2a (sandbox, read-only outside `/tmp`, 5 minutes each from the seeds): `ui_events` 592 runs (its new
  byte-offset steps refuse exactly the offsets inside characters; the converters agree with counting), `editor_app`
  334 runs, both clean.

## Span tags and links (0.36, 2b1)

- Developing the next sub-piece while a check job runs: a `git worktree` of the last commit (its own `target`),
  `cargo check` and single test targets there under `nice -n 19`; afterwards commit both and `git rebase` the new
  work onto the checked one (identical fixups made in both resolve to the newer side). Never edit the tree the job
  builds.
- C compares structs with `memcmp`: a `#[repr(C)]` struct written by copying a Rust value's bytes carries whatever
  is in its padding. `BkUiTheme` gained trailing padding with `link` and `link_hover`, and `ui_smoke.c`'s theme text
  round trip (`memcmp` of two themes) failed though every field matched (find such bytes with a small C program
  printing the offsets that differ). `write_theme` now copies up to the last field (`offset_of!`) and zeroes the
  rest.
- Python's UI takes points as tuples (`pointer_moved((x, y))`, `pointer_button(1, True, (x, y))`) and `focused` is a
  property; the hovered link is found by moving the pointer across the label's rectangle.
- A UI link is hit tested against the layout the label last drew (kept with its origin); tests draw first
  (`ui.draw_list()`), then point at a cluster with the layout's caret: `x + caret.x + 1`, the line's middle.
- Checks for 2b1 (sandbox): fmt, header, audit, C docs, rustdoc; every test in debug without and with default
  features (30 and 33 minutes) and release with `--features gpu` (25); clippy in four configurations on 1.97 and
  1.91; the C smoke tests; pytest (1324 passed, 99 skipped; the GPU-window test fails as on the base commit).
  Fuzzing (5 minutes each, read-only outside `/tmp`): `ui_events` 343 runs, `text_ffi_calls` 298 403,
  `editor_app` 439, all clean.


## Rich text areas (0.36, 2b2a1)

- Folding nested spans into flat styles is checked against nesting itself: `text::check_same_look` compares two rich
  texts byte by byte through `style_runs` (sizes within 1e-4, decorations by line, colour and style while one
  decorates), and `text::flatten` folds under the root alone. Give a test's root a size in pixels when the area's
  root (over the UI's font and size) and `RichText::style_runs`'s (over CSS's 16 px) must agree: a length in `em` of
  an outer span's size meeting an inner size in pixels falls back to pixels at the root's computed size.
- The differential target's model keeps one flat style per byte with property-by-property replacement, written
  apart from `text::flat` (absolute values only, so "relative to the root" needs no resolving), and its inheritance
  rule written out again from the plan's words: the two agreeing is the check. Styling an empty range at the caret
  styles the next typed text, which the model leaves out, so the target styles only non-empty ranges.
- `rich_area` (sandbox, 5 minutes from 24 random seeds): 132 630 runs, clean; `ui_events` 693 runs and
  `text_ffi_calls` 173 165 runs in 5 minutes each, clean (all run read-only outside `/tmp` through `unshare -m`:
  `mount --make-rprivate / && mount --bind /tmp /tmp && mount -o remount,bind,ro /`).
- `cargo fuzz build -O` of one target took about 12 minutes with the swap file (the lib's one codegen unit); a second
  target right after reuses the lib (under a minute). A harness error found after the long build costs only the
  short one: build the target whose harness changed last.
- C has no `BK_ERR_WRONG_KIND`: `UiError::WrongKind` is `BK_ERR_INVALID` with its message.

## Rows of their own heights (0.36, 2b2a2)

- Plain text areas skip the heights entirely (`Lines::hts` stays `None`), so every plain-area test and golden stays
  as it was without being touched: the uneven path is only for rich areas. Measuring a non-wrapping plain area keeps
  its old first and last line formula too (one more line measured would change a scrollbar).
- The fuzz runs' corpora and artifacts written inside `ro.sh`'s namespace did not show under `/tmp` afterwards here:
  take a crash from the log's `Base64:` line (`base64 -d`). To replay one with a backtrace and prints, turn the
  target into a temporary example (drop `#![no_main]` and the `fuzz_target!` wrapper, add a `main` reading files),
  built in debug in a worktree with its own target folder (about a minute), and delete it before delivery.
- `rich_area` found that its own check was too strong: styling from code makes the caret's row taller without
  scrolling (no call that leaves the caret alone scrolls), so "the caret shows" holds only after steps that move it.
- `rich_area` (2b2a2, sandbox) found three harness checks too strong before it ran clean: a click outside the area or
  a wrap switch to what it already was moves nothing, and a row taller than the view shows its top only. With those,
  139 854 runs in 10 minutes (beside the check job), clean; `ui_events` 818 runs in 5 minutes, clean.
- Rust 1.99's clippy (on the Mac) has `manual_isolate_lowest_one`, which the sandbox's 1.97 and 1.91 lack: a
  Fenwick tree's `i & i.wrapping_neg()` fails it, and `isolate_lowest_one()` would not build on 1.91, so write
  `1 << i.trailing_zeros()`. A fuzz harness step on one widget checks it still exists (`ui_events`' 2b2a1 step on
  `ws[4]` unwrapped `NoSuchWidget` on the Mac after a step had removed it).

## Links in text areas and the rich clipboard (0.36, 2b2b)

- A check job's log can say "no failures" while a step failed: read every `== EXIT` line's code
  (`grep '^== EXIT' log | awk '$4 != 0'`), not only `FAILED` and `panicked` (2b2a2's first run had a failing fmt
  step that only showed as a diff).
- Area links are hit tested on the lines' cached layouts without laying anything out (`TextEditor::link_at` takes
  `&self`), so `hovered_link` checks them again on each call as it checks a label's.
- `ui_events` with 2b2b (sandbox, 5 minutes): 465 runs, clean. The environment restarted twice during these
  checks: `checks.sh` resumes from its `done/` markers, but the swap file is off again afterwards.
- The check job's C smoke step ran each `test_all.sh` line in a loop that kept only the last exit code, so a C test
  that failed to compile (`BK_MOD_CTRL` needed `-DBK_WINDOW` before 0.37) passed the step: read
  the step's output for each test's "ok" line. Python's letter keys are lowercase (`bk.K_c`, `bk.K_v`).

## Long lines in chunks (0.36, 2b3a)

- A differential test against the line laid out whole finds the whole path's own habits as differences, and they
  must be copied or fixed, not guessed at: while composing, a whole line lays out only the composed line, never
  notes its height and (a bug, fixed) never measured its width; a new width lays cached layouts out again at once
  (so their heights stay known) and leaves the others guessed. Each showed as a scrolling or row-height difference
  many steps after its cause: trace both areas' scroll offsets before and after `layout()`, then each height note
  (line, value, the line at the scrolling's top), to find the step where the two first part.
- Lines that do not wrap sum their widths in another order in chunks (f64 offsets plus each part's f32 advances,
  against the whole line's f32 pen): widths and the scrolling clamped by them can differ by a pixel either way, so
  the differential test compares glyphs and rectangles well inside the view (each side's inner band found in the
  other), and clicks at the same place in the text (each area's own scrolling taken off), not the same pixel.
- `unicode::context_end` must count the text's end as reaching past it: the rules look at the end of the text
  (`eot`), so an edit appending at a line's end changes opportunities before it (`"❗«"`, then `"\u{3000}x"`).
  `restart_before` returns 0 when it finds no restart point: that 0 is the text's start, not a restart, so a
  chunk kept after an edit needs a restart point after the edit and above 0.
- Parts kept after an edit are taken one at a time where one starts: a line edited twice before it was laid out
  again keeps two runs of parts with a gap between them, and taking every kept part from the first met lost the gap's
  text (the composed line drew 100 bytes short).
- `BK_CHUNK_SEEDS=600 cargo test --no-default-features --lib -- ui::text_edit::geo::tests::chunked` runs the
  differential test on 600 seeds (about 6 minutes, debug); the default 6 run in a few seconds.
- The environment restarted once during this piece (the swap file was off again afterwards), and the worker
  process once more later; a `nohup` check job survived the second.
- `rich_area` with its new chunk bit failed in seconds (a line height of 0.58 at 33 px: the baseline sits below the
  row's box, so the part below it is negative, and a maximum folded from 0 made the chunked line taller). The
  differential unit test never sets a line height; the fuzz targets' styles do. Replay a crash by turning the
  target into a temporary example (`#![no_main]` and `fuzz_target!` replaced by a `main` reading the file) that
  prints the area's rich text and wrapping on failure, then rebuild the case in a unit test.
- The first `text_chunks` harness hung on an input whose words were all line breaks (skipped, so its line never
  grew): fuzz harness loops that build text need a word that always adds something.
- `tests_batched` must leave out targets with `required-features` the run lacks (`gpu_window` needs `gpu` and
  `window`): cargo refuses the whole `--test` list, so 39 other targets of that batch silently did not run.
- Some C smoke lines of `test_all.sh` set only `DYLD_LIBRARY_PATH` (the Mac's): on Linux run them with
  `LD_LIBRARY_PATH=target/release` (`data_smoke`, `display_smoke`, `gpu_display_smoke` "failed" to load the
  library otherwise). `cargo-1.91 clippy` with `/root/.cargo/bin` first on PATH runs 1.97's clippy driver against
  1.91's build: put `/usr/lib/rust-1.91/bin` first.

## A new width without shaping (0.36, 2b3b)

- Developed in a `git worktree` of the 2b3a commit (its own `CARGO_TARGET_DIR`, `nice -n 19`) while 2b3a's check
  job ran: the differential test (150 seeds) and the new tests ran there at about half speed.
- `Shaped` derives `PartialEq` through `Arc<Computed>` (compared by value), so a test can compare a joined shaping
  with the whole one directly; style runs from separate shapings hold different `Arc`s for the same style, so the
  join compares them by value too.
- Pieces shaped on their own lose the kerning at their ends, so a test of joining needs a font that kerns (DejaVu
  Sans kerns "AV"; bk_sans has no kerning) and pieces that run on past their cuts, as chunks do.
- `text_chunks` (sandbox) found a line a tab stop wider in chunks: a tab's width is a step function of the pen
  (`TabStops::width`, with a minimum gap), so positions "within a pixel" are not enough where a tab follows; only
  the whole line's own float sum, in its own order and type, gives the same stops. Its first find was the harness's
  (the horizontal scroll bar's thumb, a pixel apart with the widths, was compared as a selection rectangle).
- A differential target is also a fuzzer for the code both sides share: `text_chunks`' third find was an old bug in
  the editor (an undo while composing), which the area laid out whole had too. Run the check on the whole side in
  the replay example (`WHOLE` failing as well says the bug predates the piece). To find a stale row's cause, check
  every line's rows after every step (not only the caret's) and print the step and the line where they first part;
  then a print in the suspect call (`caret_line_change`) gives the mechanism.
- 0.36 2x (picker painting by rows): `ui_events`' slowest sandbox input (`145161e6…`, a picker at scale 16 whose
  hue keeps changing) ran 20 s in the fuzz build before, 9.3 s painting by rows, 8.2 s mixing a checker cell at a
  time and reusing the last pixel's mix; what is left is the square's own colour a pixel (2 560 × 2 560 at scale
  16). An opaque pixel's shortcut (it mixes to itself) measured slower under coverage (9.7 s) and was dropped.
  Release (`tests/ui_bench.rs`): a picker at scale 16 painted in 114 ms before, 92 ms after; optimized code
  inlines `Surface::set`, so the gain is mostly in instrumented and debug builds.
- A wait on a build's log (`grep -q EXIT`) right after starting it again sees the last build's EXIT line: truncate
  the log first.
- `ui_events`' 30-minute run on 2x found an old bug (the old build fails the same): copies kept by a grid that is
  not laid out. Its input is the seed `hidden-grid-new-scale`.
  With the fix, `ui_events` ran 5 866 runs in 30 minutes alone (3 a second), no failure.

## Normalization (0.36, 3a0)

- The UCD from the sandbox: `https://raw.githubusercontent.com/unicode-org/unicodetools/main/unicodetools/data/ucd/
  17.0.0/<file>` (with `emoji/` and `auxiliary/`), checked against the SHA-256s in `tables.rs`'s header; the
  committed `LICENSE-Unicode.txt` is the license argument. Writing (not `--check`) rewrites the old gzip test files
  with this machine's zlib: `git checkout tests/assets/unicode` after it.
- NFC_Quick_Check=Maybe is wider than "second of a composition pair": a few characters (U+16121 to U+16128, U+113C5,
  ...) decompose to one that composes with what comes before. The generator asserts both.
- A separator in a "every case joined" test must compose with nothing: `x` takes a diaeresis (`ẍ`), `日` nothing.
- `NORM1` in `u8` needs at most 256 blocks: 259 at 32 code points a block, 188 at 64.

## Case folding and finding text (0.36, 3a1)

- Search invariants worth a test of their own: every cluster's key joined is the text's key (`find_random_against_plain`
  checks it on marks of several classes, U+0345, which folds to a letter, and the Tibetan vowels that decompose to
  two marks). Performance tests use inputs a quadratic version would not finish (`find_takes_linear_time`).
- `fold_case` can triple a text's bytes (`ΐ`, 2 bytes, gives three characters of 2 each), as NFD can; Python's buffers
  are sized by it.

## Find and replace in text fields (0.36, 3a2)

- `BkUiTheme`'s trailing padding (after `link_hover`) is now `find_match`: fields added at the end may fill padding
  without changing `sizeof`. `THEME_FIELDS_END` names the last field.
- A proptest failure writes `tests/<name>.proptest-regressions`: `ui_theme_text`'s flat inputs count the colours and
  lengths (321 and 117 now), so a new theme field fails there first. Delete the new file before committing.
- A theme field reaches: `theme.rs`, `theme_text.rs` (read and write), `ffi_ui.rs` (struct, both conversions,
  `THEME_FIELDS_END`), `ui.py` (fields, slots, both conversions, docstring), `docs/reference.md`, `docs/c-api.md`,
  `tests/ui_theme_text.rs`.
- Tests that redo what they undid count the undo steps first: a random run can end with steps already undone.
- `text_chunks` compares a search's rectangles only while wrapping: lines that do not wrap may sit a pixel apart, and
  a narrow match at the view's edge then falls in on one side only.

## The find bar (0.36, 3a3)

- A new composite widget touches: `Content`, `WidgetKind`, `kind()`, `add` and `remove` (parts refused),
  `remove_raw` (forget), `layout`, `push_event`, `key`, `layout.rs` (three places), `draw.rs` (`holds`),
  `theme.rs`'s `for_kind`, `ffi_ui.rs`'s kinds, `ui.py`'s `KINDS`.
- To look at a widget: a throwaway example drawing to a PPM, converted with Pillow (delete it before committing).
- A check job over several commits in `git worktree`s sharing one target folder: cargo goes by file times, so `touch` the
  worktree's sources first, or it reuses the other commit's build (tests then miss functions that are there).
- pytest needs `python-xlib` for six window tests, and `display_smoke.c` a display (`xvfb-run -a`): both failed for
  that alone in 3a0's first run.
- Fuzzing piece 3's code (sandbox, beside the check jobs, read from 3a3's tree): `text_find` 1.45 million runs in 10
  minutes, `unicode_text` 251 000 and `text_ffi_calls` 217 000 in 5, `ui_events` 1 799 and `rich_area` 366 000 in 10,
  `text_chunks` 2 191 in 7, all clean.
- A layout's bytes are not its line's while composing: compare a layout's end with the line's length plus the
  composition's (`composing().2`), as `lay_byte` does for other places.
- To replay a fuzz input without a fuzz build: copy the target to `examples/`, its `fuzz_target!` closure as a function
  run on files, and delete it after. libFuzzer prints the input's bytes; the artifact's name is its SHA-1.

## Rich text in the tools (0.36, 3b1)

- `scripts/gen_header.sh` prints several hundred cbindgen warnings: send its output to a file (`> /dev/null 2>&1`) and
  read the header's diff.
- `python/brightkiln/_imaging_doc.py` has a `_text` of its own (from `imaging`): the text module is `_textmod` there, as
  in `ui.py`.
- The setup job (apt, Rust 1.91, pip, swap, cbindgen, cargo-fuzz) took about 8 minutes, all of it reachable.

## The Text dialog (0.36, 3b2)

- A rich text area takes a style's pixel sizes as physical pixels: `em` of the root's size follows the UI's scale.
- `flat::flat_spans` drops a decoration set to none (nothing to draw), so an area's runs are read from its spans
  themselves where "no lines here" must be kept; the runs between the spans have to be cut at the links' edges, or a
  span pushed back crosses a link and is refused (found by the random test in `text_dialog.rs`).
- A dialog kept between openings keeps its fields' texts: the size field's old text was taken for one just typed at the
  next opening. Clear every field when it opens.
- An app script run twice into one output folder starts from the first run's settings (the tools' colours with them):
  empty the folder first when looking at screenshots.
- `clippy` (1.97, 1.91) flags `1usize as *mut T` (`manual_dangling_ptr`): `std::ptr::dangling_mut`.
- `rich_area` failed once here on its own model, not the area: replacing every line break of `"\n\n\n"`, the model took
  each match's style after replacing the later ones, the area (one edit) from the text as it was. The model now takes
  every style first.
- Fuzzing 3b (sandbox, 7 minutes each, beside the check jobs): `tool_events` 4 727 runs, `tools_ffi_calls` 6 348,
  `session_script` 1 811, `ui_events` 1 267; `editor_app` 513, then 912 in 10 minutes from its new `text-*` seeds;
  `rich_area` 69 666 in 10 minutes with its model fixed; all clean.
- The whole check job (one resumable script: each step leaves a marker once it exits 0) took about 3 hours on 2 cores
  beside fuzzing and another tree's builds.

## test_all.sh's watchdog (0.36, after 3b2)

- Tried here with a copy of its prelude and a stuck pipeline (1-minute limit), a failing step, a passing run and
  Ctrl+C, under dash and bash: each ends with its line, no processes or state folder left behind.
- Under `set -e` an EXIT trap stops at its first failing command (a `kill` of a watcher already gone): the trap
  starts with `set +e`. The watcher must leave its own subshells out of what it stops (they are under the script too).
- The watcher runs under the script's `set -e`: a `grep` that finds nothing (no processes yet) ended it silently.
  It starts with `set +e`. Tried again: a process held past a 1-minute stall limit is stopped, three 40-second
  processes in one step are not, a step past its limit is stopped, and failing and passing runs end as before.
- Fixed on the way: `tool_events` (3b1's styled text) pushed a span at byte offsets inside a character (the Mac found
  it after 279 000 runs): its offsets now move back to a character's start.
- Third version: no step limit by default; "no new process for 30 minutes" instead. Tried with 1-minute limits: a
  lone `sleep` and a lone long process are stopped, eight 20-second processes in a step are not.
- Fixed on the way, again in `tool_events`: its fuzzed span could cross one of the layer's own spans (the Mac found
  it in 18 000 runs), which rich text refuses. A refused span is now left out, and the text is checked unchanged. The
  Mac's input passes here; 15 minutes from it clean (35 474 runs).

## A faster test_all.sh (0.36, 4x)

- `rustdoc --test --merge-doctests=yes -Zunstable-options` with `RUSTC_BOOTSTRAP=1`: 690 headless doc tests in about
  10 s
  after the lib is built (one by one: hours). Each still runs in its own process (checked by their pids).
- `opt-level` 1 for the lib and tests: 7 of the slowest test files ran 186 s unoptimized (60 s to build), 42 s at 1
  (394 s to build, once).
- A whole run here (2 cores, other builds beside it): headless tests 22 minutes, the window feature's 23, both sets of
  doc tests under 20 s. `test_gpu_windows_share_a_context_unless_given_one` fails here (no GPU) and stops the script;
  the steps after it were run by hand.

## Time zones, and Windows and macOS code checked here (0.36, 4a1)

- Windows code builds and runs here: `rust-1.91-src`'s library lacks `windows_targets`, so copy it, put back the
  `windows-targets` dependency of `std/Cargo.toml` (and its `Cargo.lock` entry), take `windows_sys.rs` from Rust
  1.91.1's sources on GitHub, change `backtrace`'s `windows_link::link!` to `windows_targets::link!`, build
  `rsbegin.o` and `rsend.o` into the target's `lib` folder, then `cargo-1.91 test --target x86_64-pc-windows-gnu
  -Zbuild-std` with `__CARGO_TESTS_ONLY_SRC_ROOT` at the copy, mingw-w64 as the linker and Wine as the runner. Run
  Wine with a clean environment (`env -i`, passing `DISPLAY` and `XAUTHORITY`): with the shell's it dies in `free()`.
- macOS code type-checks with the `window` and `gpu` features too.
- cbindgen 0.26 stops at a `c""` literal ("Unrecognized literal") and leaves the header as it was: watch
  `scripts/gen_header.sh`'s exit code. `platform::c_text("...\0")` stands in for one.
- The rule's overflow at the ends of `i64` was found under Wine, where the local zone is a rule without a table.

## Folder watchers (0.36, 4a2)

- Wine does not report that a watched folder was removed: `a_folder_removed_ends_its_watch` and
  `a_folder_that_comes_back_is_watched_again` fail there and are for CI's Windows to judge.
- `scripts/check_platform_decls.sh` compiles the declarations against mingw's, Linux's and (on the Mac) macOS's
  headers; `decls platform` in `dev/quick.txt` runs it, so the macOS numbers are first checked on the Mac.

## The monitor's profile (0.36, 4b)

- Under Xvfb a profile is set by writing `_ICC_PROFILE` on the root window (`python/tests/test_monitor_profile.py`
  does, with python-xlib); Wine gives its own sRGB file.
- cbindgen exports the `extern` blocks of every module it reads, whatever its `cfg`: a module declaring system calls
  needs `/// cbindgen:ignore` on its `mod` line (4a2 shipped a header with `poll` and FSEvents in it; found by 4c1's
  header, which declared `PollFd` twice and did not compile). `audit_api.py --check` catches it now.

## Files dragged out (0.36, 4c1)

- `python/tests/test_drag_files.py` plays the other program under Xvfb: its own XDND target windows with python-xlib,
  the pointer moved by XTEST. A drag between two of our own windows also ran under Wine.
- Closing an X connection right after a last `XdndLeave` loses the message: make a round trip first.
- The macOS session cannot be run by a test: try it by hand on the Mac.

## Piece 4's checks and fuzzing (0.36, 4c2)

- Fuzzing piece 4's tip (sandbox, beside the check jobs, read-only outside `/tmp`): `time_zone` 19.2 million runs and
  `platform_events` 1.13 million in 5 minutes, `option_text` 7.2 million in 4, `game_ffi_calls` 530 000,
  `browse_ffi_calls` 43 000 and `ui_events` 1 185 in 7, `editor_app` 789 in 10, all clean.
- `browse_ffi_calls` once stopped with a leak of 32 bytes in `__cxa_thread_atexit_impl`: a thumbnail worker just
  ending while the leak check looked, not a leak (the input passes alone, four times out of four). `-detect_leaks=0`.
- `cargo test --release` links every test file with the profile's `lto = true`: about 2 minutes each here, hours for
  them all. With `CARGO_PROFILE_RELEASE_LTO=off CARGO_PROFILE_RELEASE_CODEGEN_UNITS=16` the whole headless set took 25
  minutes.
- pytest takes over 20 minutes beside other jobs on 2 cores, which `test_all.sh`'s watchdog takes for a stall: give it
  `BK_STALL_MINUTES=90` here.
- The sandbox's clippy is 1.97 (and 1.91); the Mac's 1.99 has lints these lack (`chunks_exact_to_as_chunks` found a test
  of 4b's), and static.rust-lang.org is not reachable from here. macOS code gets clippy here too:
  `cargo-1.91 clippy -Zbuild-std=std,panic_abort --target aarch64-apple-darwin`, which found 4a2's `b"...\0"` in
  `fsevents.rs`.

- macOS code that hangs can be seen on the Mac with `sample <pid> 3 -file out.txt` (each thread's stack): that is how
  `FSEventStreamStart` waiting in `fseventsd` was found.
- FSEvents is no good for many short-lived watches: `fseventsd` answered `FSEventStreamStart` late, then refused,
  after a run of tests making and dropping hundreds of streams. kqueue (EVFILT_VNODE) asks the kernel only; it is
  type-checked and linted here like the rest of the macOS code. Do not go back to FSEvents for the browser's or
  `FolderWatch`'s watches: under load the call that starts a stream waits in `register_with_server` for `fseventsd`,
  a process shared with the whole Mac, so our code can neither time it out nor cancel it, and moving it to a queue of
  its own only turned the hang into refused watches. What FSEvents would add (whole trees in one watch) is not used.

## Clippy 1.99, which the sandbox cannot install

- The Mac lints with 1.99, the sandbox with 1.97 and 1.91. Look for these by hand in new code (tests, examples, demos
  and doc examples too; each test file is a crate of its own, so `src/lib.rs`'s allows do not reach it):
  - `chunks_exact(4)` or any constant length, and `chunks_exact_mut`: `as_chunks::<4>().0` / `as_chunks_mut::<4>().0`
    (`chunks_exact_to_as_chunks`).
  - `AtomicUsize::fetch_update` (every atomic's) is deprecated, and its new name is not in 1.91: use `fetch_add` and
    undo it when over the limit (`src/platform/watch/kqueue.rs`'s `take_one`), or a `compare_exchange_weak` loop.
  - `x & x.wrapping_neg()`: `manual_isolate_lowest_one`.
- `git diff <base> | grep -nE '^\+.*(chunks_exact(_mut)?\([0-9]|fetch_update|wrapping_neg\(\))'` before each delivery.

## Documentation tooling (0.36, 5a1)

- `scripts/mac_scan_check.sh` is tried here with stand-ins for `uname` and `cc` on PATH (a "program" that sleeps the
  first time); its assembly builds with `clang -target arm64-apple-macos14 -c`. Its limit is a guess until it has run
  on the Mac with the setting off and on.
- C examples in the docs that open windows are tagged like Python's (```` ```c window ````, `gpu`) and built with
  `tests/c/doc_budget.h` in front, which ends their loops: polling sees `BK_EV_QUIT` at every sixth empty poll, a run
  loop stops after six frames.
- `test_docs.py` checks that a guide's section with an example has all three languages (`NOT_IN_EVERY_LANGUAGE` lists
  the rest and must shrink with them), that `#anchors` exist as GitHub makes them, and that renamed C names are gone.

## The audio guide (0.36, 5a2)

- Doc examples tagged `sound` (```` ```python sound ````, ```` ```c sound ````) find `jump.wav` and `song.ogg` beside them (two of
  the test files) and get a silent output for the default one (`docs_runner.py`, `tests/c/doc_budget.h`): they show the
  real call and still run anywhere. Rust's have no such stand-in and are `no_run`.
- C examples read no input: `getchar()` ("press Enter") returns at once under the tests, which give them an empty stdin.

## The guides and references (0.36, 5a3)

- A guide's Rust example that does not compile fails the whole merged doc test run without saying where: run
  `cargo test --doc -- ImagingGuide` (one by one, about a second each) while writing.
- apt's `mesa-vulkan-drivers` gives a software Vulkan here: GPU doc examples and `test_docs.py`'s `gpu` ones run with
  a library built with `--features gpu` (under Xvfb for the windows).
- Prose drifts where compiled examples cannot: signatures in the text and in plain code blocks are now compared with
  the header by argument count, strings and comments taken out first. It does not see a changed type or meaning.
- cbindgen copies the docs of a type C sees into the header, Rust examples included (`Surface`, `Display`): put an
  example on a method (`Surface::new`) or the module instead. `check_header.sh` catches it.

## The Rust and C tutorials (0.36, 5a4)

- The Rust tutorial is included for doc tests only with both `window` and `gpu` (one file, so one `cfg`): run
  `cargo test --features gpu --doc -- RustTutorial`. Headless and default runs do not see it; `test_all.sh`'s and CI's
  `gpu` doc step does.
- While writing, extract the examples into a scratch crate's `src/bin/` (a path dependency on the repo, its own
  `[workspace]`, the repo's `Cargo.lock` copied) and run clippy there: every error at once, with its line, and lints that
  doc tests do not show. The same binaries run the windowed examples under Xvfb for a few seconds each, which the
  tests never do.
- Rust doc tests run in the repository's root: examples save into `std::env::temp_dir()`. C's and Python's run in a
  temporary folder, so they save beside themselves.
- C examples build here with gcc and clang (`-Wextra`, `-Wpedantic`), since the Mac's `cc` is clang.
- `doc_budget.h` gives `BK_EV_QUIT` at every sixth empty poll, not once: an example polling two windows needs one for
  each.
- 5a5: write a chapter to a file of its own, splice it in before the closing paragraph, then clippy on the scratch crate
  and `test_docs.py`. When only `docs/`, `test_docs.py` and `dev/` change, the checks are the `gpu` doc tests in debug and
  release, all of `test_docs.py`, and gcc and clang over the C examples; the rest was checked with 5a4.
- 5a6: extract the Rust examples into a new folder each time and point `CARGO_TARGET_DIR` at the old scratch target, so
  nothing has to be deleted. `rustfmt --check` on the extracted files keeps them in the repository's style.
- 5a7: Rust examples that open the default sound output exit with an error here (no sound card): they are `no_run`, and
  only the compile counts. C's get a silent output from `tests/c/doc_budget.h`. A change to `tests/editor_guide.rs`
  adds clippy (tests included) and that test, debug and release, to the documentation checks.

## File dialogs and the demo folders (0.36, 5b1)

- A script moving files: `git mv` each, then one pass over every tracked text file replacing the old paths (CHANGELOG and
  the plan's history left as they were), then a rewrap of only the Markdown paragraphs whose changed lines pass 120. The
  fuzz seeds hold copies of the demo script: leave them alone.
- Rust demos live outside `examples/`, so Cargo does not find them by itself: each needs its `[[example]]` with a `path`.
- A save dialog driven by keys: the name's stem is selected when it opens; `primary+a` before typing a name with its
  extension.
- While checks run on one tree, write the next piece in a `git worktree` with its own `CARGO_TARGET_DIR`.

## The demos in three languages (0.36, 5b2)

- Write the Python version's run without a window first, then Rust (clippy finds the rest), then C (built with
  `-fsanitize=address,undefined` while writing); `diff` the three `log.txt` before looking at pictures. A small script that
  builds, runs and compares one demo takes about a minute a round.
- What makes three languages differ: `math.hypot` (Python's rounds its own way: `length` is a square root everywhere),
  `round` (halves to even: `half_up`), `repr` of text (`quoted`), `random` (use brightkiln's `Rng`), `%g` (Rust has none:
  `short`), and positions kept in `f32` (the demos work in `f64` and round when they call the library).
- In C, `BkBlitOptions`' area counts only with `BK_BLIT_AREA` in `flags`.
- A script is a text file played by all three, so the input cannot differ; a word of a demo's own (`pad`, `drop`) goes to
  the demo. Printed paths and the system's error texts stay out of logs.
- The sandbox cannot see a Mac's debug-only panics (objc2 checks messages when its own `debug_assertions` are on). What a
  profile gives each crate on a Mac shows without its toolchain: `RUSTC_BOOTSTRAP=1 cargo build --unit-graph -Z
  unstable-options --target aarch64-apple-darwin` (5b2).
- A colour in C is `0xRRGGBBAA`: hashing or writing its bytes needs them taken from the top, red first (5b3).
- `clang-format` with Google's style, 120 columns and pointers to the right (`*p`) gives the C demos' layout (5b3).
- The UI's immediate style answers until the next draw: a script that only steps sees a button pressed for many frames, so
  such a demo draws after every step (`draw_every_frame`, 5b4).
- In C, set `BkUiTheme.struct_size` before loading a theme; `bk_ui_style`, `bk_ui_parent` and `bk_ui_imm_last` give `BK_OK`,
  while `bk_ui_rect`, `bk_ui_focused` and `bk_ui_poll` give 1 or 0 (5b4).
- An entity's bits are `generation << 32 | (index + 1)`; Rust's `Entity::index` is one less than the low half (5b4).
- A tuple of two `lock(&x)` calls in one Rust statement deadlocks (both guards live to its end); it showed only in the
  windowed runs, after the loop. A hanging `test_demo_versions` run is worth a look at `ps` (5b4).
- `bk_sound_board_press_key` needs its `count`, and `bk_sound_board_add_pad` its `index`, though `pads` may be null (5b5).
- An output's block is silent when the program holds the mixer just then: `sound_demo --silent` loses one in some runs (of
  850), in release too, so a test must allow a few. `AudioOutput::load` prepares a sound before it locks; `with_mixer(|m|
  m.load(..))` holds the mixer all the while (5b5).
- `mixer.render` by hand replaces a sound card: 800 frames per 1/60 s tick at 48 kHz (5b5).
- `target/release/libbrightkiln.so` can be a link into another worktree's `target` while no library code changes.

## The CI docs job (0.36, 5c1)

- `pip install actionlint-py` (with apt's `shellcheck`) checks the workflow here; its SC2086 notes about `$LINUX_DEPS` are
  meant (the list has to split).
- Windows cannot start `scripts/rustdoc_merged.sh` as `RUSTDOC`: CI gives its flags in `RUSTDOCFLAGS`, with
  `RUSTC_BOOTSTRAP=1` for the whole step (tried here, headless and with `--features gpu`).
- A `run:` of several lines needs `shell: bash` on Windows: PowerShell goes on after a program that fails and reports only
  the last one's result.
- Rust doc tests run in the repository's root, so the README's example that saves `hello.png` is `no_run`.

## The 0.36.0 release (0.36, 5c2)

- Plan labels (`0.36 2b3`, `(5c2)`) in comments come off with one pass over every tracked source, each language's comments
  read afterwards; `src/font/tests.rs` and `src/imaging/doc/text_fonts_tests.rs` hold them inside stored text, and
  editor_lab's zip comment too: leave those. The header is regenerated by the same edit, so run `check_header.sh`.
- The CHANGELOG section is regrouped by a script (each bullet's label says its area), then read once for sentences that
  still speak of pieces. Read the README's "Known limits" against the changelog: two limits had ended in 1b1 and 1c3.
- Version numbers: `Cargo.toml`, `Cargo.lock`, `src/lib.rs` (`bk_version`), `python/brightkiln/__init__.py`; `tests/ffi.rs` holds
  the first and third together. `fuzz/Cargo.lock` follows by itself at the next fuzz build.
- All of pytest took 43 minutes here alone: ten of its files build a release example of their own, 200 s each, so CI's
  `python` job is the one to watch. The other checks of the release, one after another, took about 2.5 hours.
- `pip install psd-tools pyora` and a debug `bounce_gpu` (built with `--features gpu`) let the Python tests skipped here run.

## The website (the pre-site)

- Chrome and Playwright are in the sandbox: serve the site (`build_site.py --serve --port 8123`) and take pictures at 1440 and
  390 pixels wide, dark and light (`color_scheme`), checking `scrollWidth - innerWidth` is 0 and the console is empty.
- `site/images/first.png` is what the tutorial's chapter 1 saves: run its Python program again if it changes.
- Frames of the demos, for the home page later: `demos/<area>/<name>.py --out FOLDER` with the default features. Good ones:
  tilemap_demo `bridge`, editor_demo `start`, particles_demo `explosions`, ui_demo `light`, the editor guide's `05-adjusted`.
- The Mac's own Python is 3.9: no backslash or reused quote inside an f-string's braces. `uv run --python 3.9` checks it.
- `build_site.py --rust` runs `cargo doc` in `target/site-doc` (30 s here): it needs the X11 packages. The site is then about 150 MB,
  nearly all of it cargo doc's.
- Markdown traps the site showed (until 0.38 they stopped the build), all wrong on GitHub too: a wrapped line that starts with `>`, `+` or `-` (a quotation or a list,
  even inside code), and `2**32` outside code (bold).
- `Swatinem/rust-cache` saves all of `target/`, with most files that are not cargo's taken out: the second `pages` run got back a
  `target/site` without its `search.json`, which `build_site.py` refused to empty. That workflow uses no cache.

## CI's first run (0.36.1, 1a)

- CI's clippy is newer than the Mac's (1.101 against 1.99) and cannot be installed here. `extend(x.drain(..))` between two
  `VecDeque`s is `extend_with_drain`: use `append`. An index loop over a part of a list: `(a..).zip(&v[a..=b])`.
- `cargo clippy --all-targets --keep-going --message-format short` without `-D warnings` lists every lint, tests and demos too,
  where CI stops at the library.
- Python at exit: only modules something still holds have their names set to None, the last imported first, and
  `sys.stderr` goes last, taking later complaints with it. To see a `__del__` fail there, keep the object in a module older
  than the library and hold both modules from `sys` (`test_handles.py`). A `__del__`, or the `close` it calls, takes the
  library's function as a default argument (`_free=_L.bk_..._free`); the test finds a class that does not.
- Rust 1.100's `char` methods are Unicode 18.0 (`char::UNICODE_VERSION`), our tables 17.0: a test that compares the two has to
  treat what 17.0 leaves unassigned on its own.
- Both Rust suites in debug, as CI's `rust` job runs them: 27 minutes headless and 28 with the default features, on two cores.

## CI's second run (0.36.1, 1b and 1c)

- `cargo test` with `CARGO_PROFILE_DEV_OPT_LEVEL=1` and `CARGO_PROFILE_DEV_DEBUG=line-tables-only`: the headless suite took
  12.5 minutes (7.5 building, 5 running) against 27 on two cores, but `target` passed 35 GB for both suites: use
  `CARGO_PROFILE_DEV_DEBUG=0`, as the `rust` job does.
- "still busy after the most frames" from an editor script was not a slow machine but a lost result: 1 run in 120 with four
  at once. A job that hands over pieces and then an end is read end first (`View::install`), and the end stays for others.
- Windows cannot be built here. What its tests leave unused shows with `cfg(unix)` made `cfg(any())` in a copy of `tests/`
  and clippy run on that.
- On Windows: `File::open` of a folder fails (Access is denied); `SystemTime` steps by 100 ns; `Path::join` writes `\`, and
  paths compare and hash by their parts, so key a map by `PathBuf`, not by text.
- A test that needs a worker to have taken its job waits for the job to say so, not for 50 ms (`hold` in browse's tests).

## Sound dropouts (0.36.1, item 3)

- Blocks lost of 750 in 4 seconds of silent output (release, two cores), before and after: 2 us held every 200 us, 11 and 0;
  5 us held without a pause, 747 and 0; 100 us every 1 ms, 92 and 0; 500 us every 2 ms, 145 and 0; 1 ms every 5 ms, 150
  and 0; 10 ms every 50 ms, 150 and 125; a pad of another rate added every 30 ms, 245 and 0 (prepared first).
- `sound_demo` under load hardly shows it (1 block in 15,000 before): measure with a program that calls all the time.
- Hold times: `play` 0.2 us, `press` 0.2 us, a 0.3 s pad of another rate 14 ms, freeing 5 s of sound up to 5 ms.
- `AudioOutput`'s mutex is not fair: a program calling without a pause kept the audio thread out, so `lock_mixer` lets it go
  first (`Shared::wanted`).

## CI's third run (0.36.1, 1d)

- Tests on Windows: a name starting with `.` is not hidden there (`hide` in the browse tests sets the attribute); a folder
  opens only with `FILE_FLAG_BACKUP_SEMANTICS`, and setting a date wants `FILE_WRITE_ATTRIBUTES` (`open_for_date`); a path in
  JSON needs its `\` escaped (`{:?}` does it); Python's `open` without `encoding` reads cp1252.
- Real times: `rust` 24 (Linux), 31 (Mac) and 32 minutes (Windows), Python 12 to 21, docs 7 to 10, `gpu` 9, header 9.

## The weekly jobs' first run (0.36.1, 1e)

- `gh run view --log-failed` leaves out jobs that ran out of time: get those with `gh run view --job <id> --log`.
- The fuzz crate has the `window` feature, so a Linux machine needs the X11 packages (`LINUX_DEPS` in `ci.yml`) to build it.
- The library's 714 headless tests take 171 s on one thread here (`RUSTC_BOOTSTRAP=1 <test program> -Zunstable-options
  --report-time --test-threads=1`); 593 of them take 0.5 s together. The longest: `bands_give_the_whole_images_pixels` 62 s.
- A test that cancels work from another thread needs work of seconds: that thread woke about 150 ms late on a Mac runner.
- "The job was not acquired by Runner of type hosted" is GitHub having no machine: run the job again.
- Miri has no nightly here to run on; `BK_MIRI=cargo sh scripts/miri.sh` tries its list and choice of tests.
- Miri takes 37 s to start on GitHub, whatever the test: never a process for each test (cargo-nextest does that).

## The weekly jobs' second run (0.36.1, 1g)

- Leaks can be found here without nightly: `RUSTC_BOOTSTRAP=1 RUSTFLAGS="-Zsanitizer=leak" cargo test -j1 --target
  x86_64-unknown-linux-gnu --target-dir /tmp/lsan --test ...` (the standard library is not instrumented, which leaks do not need).
  The library's own test program does not fit in memory that way with two compiles at once.
- A `fuzz` job takes 13 to 17 minutes at 60 s a target; the weekly 300 s make that about 40.
- A vector from two that nearly cancel has no direction left: use the difference of the two, not the unit of their sum.
- CI sets `CARGO_TERM_COLOR=always`: a script that reads what cargo prints asks for `--color never`, and is tried here with
  that variable set. (`miri.sh` found none of its names on GitHub.)

## The weekly jobs' fourth run (0.36.1, 1j)

- A fuzz target's inputs can be replayed here without nightly or cargo-fuzz: `cd fuzz && RUSTC_BOOTSTRAP=1 cargo build --bin
  <target>`, then run the program with the files' names. The log has each crash's input as Base64.
- A fuzz target that decodes pictures sets `Limits { max_pixels: 1 << 22, .. }`: libFuzzer stops at 2 GB.
- Compare colours with straight alpha by what shows (colour times alpha) where alpha may differ by rounding.

## The wheel (0.36.1, 2a)

- `python3 scripts/build_wheel.py` takes 5 minutes here (its own folder, `target/wheel-build`: 23 MB stripped, a 9.9 MB
  wheel). `--lib target/release/libbrightkiln.so` packs a library built already, in a second.
- To see what a window says without one of X11's libraries, move `/usr/lib/x86_64-linux-gnu/libxkbcommon-x11.so*` away for a
  moment and run under `xvfb-run`.
- Crates without a licence file: `spirv` and `profiling`, and on the Mac all of objc2's and `dispatch`. `cargo metadata
  --filter-platform <target>` lists another system's crates, and fetches them.
- Built on Ubuntu 24.04 the library asks for glibc 2.35; pip there takes the wheel, an older system's pip does not.
- `apt-get update` first: without it `libxkbcommon-dev` is not found.

## The release workflow (0.36.1, 2b)

- No container image can be pulled here (Docker's and quay's registries are out of reach), so the `manylinux_2_28` build and
  the Linux tests in containers run for the first time on GitHub. The wheel does build here with the X11 development packages
  removed, as that image has none.
- `scripts/check_wheel.py` in a venv (`uv venv -p 3.9 --seed`) is the workflow's test: 2 minutes with a screen, 20 s
  without. For Linux without X11, move `libX11*`, `libxcb*` and `libxkbcommon*` away for a moment.
- `pypa/gh-action-pypi-publish` is pinned to a commit, as it handles PyPI's token; the other actions follow their major version.
  It has to be the commit itself: the action fetches an image named for it, and `git ls-remote --tags` gives a tag's own ID
  first, the commit's on the line ending in `^{}` (the first run's upload stopped on that).
- Time zone files differ by system: AlmaLinux 8's put a summer time first in `EST5EDT`. `zic -b fat -d OUT
  /usr/share/zoneinfo/tzdata.zi`, old `tzdata` wheels from PyPI and `PYTHONTZPATH` give `test_platform.py` others to read.
- `gh run view --job <id> --log-failed` lists the failed tests at its end since `check_wheel.py` passes pytest `-rsfE`.
- `test_memory_batches_on_item_and_custom_steps_on_threads` failed 1 run in 10 here: one thread could take all six small
  images before a second woke. Its step holds the first thread until a second is there: the same check, always met.

## Small gaps between languages (0.36.1, item 4)

- Check a gap in the code before writing it down as one: two of this list's were there already (drawing an emitter in one call
  from C, the pad names in Rust), and only the demos did not use them.
- A guide section that has its last language is taken off `NOT_IN_EVERY_LANGUAGE` in `python/tests/test_docs.py`, which says so.
- A doc comment line starting with `+ ` or `- ` is a list to rustdoc and clippy, also in the middle of a formula: break the line
  elsewhere, or keep the formula in one pair of backticks.
- What the user did to a text field can be told from `Changed` with the caret's place: text typed in front of something leaves the
  caret in front of it (`OfferedExt` in the save dialog).
- `sh scripts/check_header.sh` prints cbindgen's hundreds of warnings: look at its exit code, not its output.
- `browse_ffi_calls` on the Mac stops after about 137,000 inputs at libFuzzer's 2 GB limit. That is no leak of ours:
  AddressSanitizer keeps about 6 KB for every thread ever started, and this target's scripts start threads (about 11 KB an
  input, here as there); without the sanitizer 13,440 long scripts stayed at 49 MB. So it is fuzzed for long without it, on the Mac with
  `RUSTFLAGS="-Clink-arg=-Wl,-undefined,dynamic_lookup" cargo +nightly fuzz run -s none browse_ffi_calls ...` (brightkiln's dylib
  does not link there otherwise): 255,450 inputs in 30 minutes, clean, 60 MB after loading the corpus and 78 MB at the end, flat from
  about 180,000 on.

## A newer winit (0.36.1's try, then 0.37's piece 2)

- Read winit's source for the systems that cannot run here: its changelog has one line for "`run_app_on_demand` returning
  without closing open windows" (0.30.10), which meant every window of a program closed when a `run()` ended.
- `sample <program> 3 -file out.txt` in a second Terminal, while a window misbehaves, tells a program that is stuck from one that is
  busy or waiting. It says nothing of what macOS itself is waiting for.
- A GPU window that macOS counts as hidden gets no image to draw into, at once (`Occluded`), so nothing paces a loop with `fps`
  0: 3 seconds of drawing without one `nextDrawable`, 3,500 frames a second in the demo. `unshown_wait` paces it now.
- A loop (or a pump without a time limit) waits for ever when nothing is waiting and the control flow is `Wait`: set `Poll` before
  it starts, not in its first callback.
- winit 0.30 on macOS hands an event over at once, queues it if a handler is running, and drops it if there is no handler (between
  two pumps). 0.29 queued it. Windows buffers it and X11 has it on the wire, where a window's size can be ahead of its events.
- To see the Mac's losses here: in a copy, make `route` leave out `Resized` and `Focused` (`tests/window_loop.rs` fails), then set
  `DROPS_EVENTS` to `true` as well (it passes).
- On macOS each pump starts and stops the whole application loop, and winit's exit closes every window the application lists.
  winit counts polling as a loop still running until it is told to exit, and starting `run()` then stops a debug build:
  `end_polling` exits it with the windows unlisted for that one pump. `-[NSApplication stop:]` and an event of our own end a
  `run()` without winit's exit, so its exit flag is never left set for the next pump.
- `ControlFlow::Poll` outlives a `run()`, on 0.29 as on 0.30, and on macOS it keeps a timer always due. Polling after a `run()`
  then never finished leaving exclusive fullscreen (`scripts/mac_check_5b2.py`, 2026-12-28), nor did 0.36.1's try, which pumped
  with `Poll`, finish the title bar's switch, while polling that never set it does both. Read from winit's source: a pump
  takes one wakeup from the system, and the timer is always there first. `run_loop` sets `Wait` again when it ends.
- On a Retina screen winit gives a new window a `ScaleFactorChanged` and a `Resized` that say the same: told once
  (`Input::size_told`).
- Windows a test counts frames of get sizes that cannot cover each other (one wide, one tall): a covered one is not drawn.
- The window code of every system type-checks here: `cargo check --features gpu` with `--target aarch64-apple-darwin` or
  `x86_64-pc-windows-gnu`, and `--features wayland` (`libwayland-dev`). Only Linux's runs.
- The window tests need `libx11-dev libx11-xcb-dev libxcb1-dev libxkbcommon-dev libxkbcommon-x11-dev xvfb xdotool
  mesa-vulkan-drivers` and python-xlib. Listing a system's crates before and after: `cargo metadata --filter-platform`.

- Windows' window tests run here with Wine: `apt-get install gcc-mingw-w64-x86-64 wine wine64 xvfb`, `mkdir -p /run/user/0`
  (wineserver crashes without it), build with `--target x86_64-pc-windows-gnu`, run the .exe with `xvfb-run -a wine`. Wine's
  video modes trip an assertion in winit: leave `video_modes` out of the test in a throwaway copy.
- winit 0.30 hands out one redraw a turn on Windows, and the window drawn last kept getting it: `tests/window_loop.rs` hung in
  CI there alone (2c).

## Web Kiln (0.37 3)

- The `html` feature is not in `--no-default-features` runs: the headless test step of CI and `test_all.sh`, the sanitizer and
  the coverage jobs add `--features html`. Miri runs only the lib's tests and `tests/ffi.rs`, and the web code has no `unsafe`.
- The standards' sites are blocked here; `scripts/fetch_web_data.sh` is run on the Mac and its tarball attached.
- A test over all 1.1 million characters in all 40 encodings took 67 s unoptimized: past U+2FFFF only gb18030 has any, so the
  others see a few there, and the encodings are shared out over threads (12 s).
- html5lib-tests' tokenizer cases need a start state and a last start tag, which the public reader does not take: they run as
  the lib's own tests (`data::html`), the rest in `tests/web_html.rs`.
- html5lib's tree-construction tests are web-platform-tests' now (`html/syntax/parsing/resources/*.dat`), without the option to
  say how many errors are right: the counts there disagree with the standard's own names, so only trees are compared.
- PyPI's source packages of article extractors (newspaper4k, trafilatura, w3lib, lxml) and npm's `htmlparser-benchmark` hold
  real saved pages, to measure on; none is copied into the repo.
- `encoding_rs` in a scratch crate outside the repo is a third opinion on the encodings.
- web-platform-tests' selector and CSS pages are JavaScript that asks a live page. `scripts/gen_css_fixtures.js` runs them in Node on
  a document that only records what is asked and what the page expects; `SHOW=1` lists the pages it took. Their tentative pages are
  left out, as they are ahead of the standard.
- css-parsing-tests follow the CSS Syntax draft of 2021: what has changed since is listed in `tests/web_css.rs` (`CHANGED`).
- web-platform-tests make their host names from the newest Unicode, 18 by now: 7 cases have characters that 17 lacks.
- cbindgen moves whole parts of the header when a file is added: `git diff --patience` shows what really changed.
- 3f's `tests/ffi_web.rs` compares documents in C with Rust's by way of the binary form with places (`binary_positions`).
- `web_ffi_calls` (3f) ran 695,711 times in 4 minutes, clean, from 130 seeds made of one call each.
- A fuzz target takes over 8 minutes to build after a change in the library here, so both of a piece are built with one command.
- `tests/web_bench.rs` (3g), here, for a page of 1 MB: tokens 63 MB/s, the tree 20, tags left open 8, writing 185, selectors 114 to
  489; CSS 23 read and 117 written; decoding 220 to 519 (UTF-8 1,500), encoding 43 to 77; 20,000 URLs joined in 12 ms.
- An `<i>` left open in every item of a page nests one level deeper each time, by the standard, so HTML has a depth of its own by
  default (4,096, in `Limits::html_depth`). At 4,000 levels and 1 MB the slowest page made to be slow reads in 0.7 s, and no
  search takes over 60 ms: `:lang()`, `:dir()`, `:disabled`, `:read-write` and `:checked` took up to 9 s before `Search::nearest`.
- The Mac's `cc` is clang, which refuses what gcc takes: two strings side by side in an array (`"\xBC" "cher"`, where octal
  `\274` needs no second string). Before a piece with C goes out, run its tests with clang as well: a folder with a link `cc`
  to `clang`, first in `PATH`. That also found an example that printed `bk_last_error_message` with no length: it has no zero
  at the end.
- `tests/web_html_tree.rs` does everything with the deepest page on a stack of 128 KB, which any recursion overflows.

## Pages made in code (0.38 2)

- A nightly installs here now (`rustup toolchain install nightly --profile minimal`), and `cargo install cargo-fuzz --locked` works:
  `cargo +nightly fuzz build -O web_template` took 9 minutes, most of it one core. It writes `fuzz/Cargo.lock`: put that back.
- What the tests found that looked right: a `<!--` before a selector is skipped, so what is after it comes first in the sheet;
  `--x:` starts a declaration there, not a rule; `</scr` and `ipt>` are two harmless texts side by side in a script; an unquoted
  `href={{x}}/>` takes the `/` into the address.
- `web_template` found in 3 minutes that the value `x` could change a site: `https://a.org{{x}}` was compared with the same address with
  an `x` in it. Now with a `y` too.

## The sanitizer (0.38 3)

- web-platform-tests' folder `sanitizer-api/` has the tests; `fetch_web_data.sh` takes it since this piece. Pages of theirs with settings that
  say what goes, not what stays, are turned into lists of what is in the text (`configured` in `tests/web_sanitize.rs`).
- A second parser as referee: a scratch crate that cleans DOMPurify's 223 test payloads and 150,000 mixes of their pieces with four
  settings, and a Node script that reads each result with parse5 (from npm) in a fragment and in a page, scripts on and off, and once more
  after parse5 wrote it: 600,892 texts, nothing harmful. DOMPurify's payloads are not in the repository.
- It showed `java\u{3}script:`: a path to browsers, as only tabs and line ends are dropped inside an address, but refused now anyway.
- Written and read until nothing is taken out is not enough: `<tbody>` with no table around, or a `<div>` left in an `<svg>`, has nothing to
  take out but is read as something else. The text has to be what it is written as again.
- `web_sanitize` ran 280,000 times in 7 minutes on three cores, clean, from those payloads and its seeds.
- `target/debug` had grown to 57 GB and filled the disk here: the linker's `No space left on device` looks like failed doc tests.
- `tests/gpu_window.rs` failed once on the Mac with piece 2 (a nested run gave nothing), then passed three times: its handler ended the
  loop at the first event of any kind, and one from the window can come before the first frame. A handler in a test has to wait for its frame.
- `test_grid_agrees_with_testing_every_shape` failed on the Mac by chance (Hypothesis): `contains_point` said that a rectangle one
  denormal high held a point half a unit beside it, as a product underflowed to 0. The grid was right. `shapes_too_thin_...` in
  `src/collide/tests.rs` tries such sizes on every test of two shapes.
- `test_slides_never_end_inside_anything` failed there by chance too, 4e-22 from a wall: the way to it was the difference of two rounded
  points. After two such failures, a scratch program compared 2 million cases of the worst kinds (whole numbers and a hair beside, denormals,
  triangles all but flat) with the same geometry in `f64`: 549 slides through something and some 2,000 other wrong answers. The cure was
  to take differences in `f64` first (`src/collide/exact.rs`) and to let the box of a shape say where it ends. 16 million cases showed two
  more, now fixed; `extreme` in `tests/collide.rs` does 15,000 of them. When a random test fails by chance, look for its whole kind at once.

## Markdown (0.38 4)

- `tests/web_markdown.rs` fetches CommonMark's `spec.txt` with `curl` and keeps it in the target directory (`BK_COMMONMARK_SPEC` gives
  a path instead). It is CC-BY-SA 4.0, so never put it, or examples from it, in the repository.
- Referees, from npm: commonmark (commonmark.js), micromark and micromark-extension-gfm. 400,000 mixes of the examples' pieces: 9
  differ from both. Those looked at were a `<p></p>` that commonmark.js alone writes where micromark alone drops a line end, and
  `[a][    ]`, which they do not link. The mixes found what the 652 examples do not: a list that is loose by the gap before a definition,
  an item whose only line is a definition, tags in a picture's text, the spaces at the end of an HTML block.
- cmark-gfm's `test/` has more: `extensions.txt`, `regression.txt`, `pathological_tests.py`. GitHub's specification is older than 0.31.2,
  so 13 of its 672 examples differ by the core or by bare links in it, and one by the tags it filters.
- `web_markdown` ran 274,000 times in 7 minutes on two cores, clean, from its seeds and the examples. The code is about 77 KB.

## Sites (0.38 5)

- A scratch crate built brightkiln's own docs with `Site` (16 pages, sources, `elsewhere` for the repository's files): 2,836 links, no problem,
  and a short Python script with `html.parser` and `urllib` that followed them again in the folder found none either. Pillow opens
  `favicon.ico` with its three sizes.
- `web_site` ran 88,000 times in 5 minutes on two cores, clean, after its own check was put right: it had looked for `href="site:` in the
  page's text, which can also be part of an attribute's name. It now looks at the links of the page as read.
- `test_relative_links_resolve` leaves out blocks of code: the guide's example writes Markdown with links of its own.

## C and Python for making web documents (0.38 6)

- brightkiln's docs built with `web.Site` from Python and with `Site` from the scratch crate: the same 32 files, byte for byte.
- `cc -fsanitize=address` on `tests/c/web_smoke.c` works against the release library, and finds leaks of the test's own.
- `web_make_ffi_calls` ran 430,000 times in 8 minutes on two cores, clean, after it found that `Declaration::new` took a name with
  U+0000, which CSS cannot write. Its build takes 9 minutes: compile the target against the C calls' types before starting it.
- The code for making web documents, which the library has only since C calls it, is about 650 KB (`nm -CS`), of 24.8 MB.

## brightkiln's site on `brightkiln.web` (0.38 7)

- Old and new site compared with a scratch script (Python's `html.parser`: ids, links, text, code, colours, `<head>`, pictures' sizes) and in
  Chrome (16 pages at 1440 and 390 pixels). The same 255 pages, text, code and colours, all old places, the same sitemap, and the same
  2,195 search entries. The differences: a description that is cut ends at a word, with `…`, and pages with no paragraph have none
  (they had their title); headings of the home page and of lists have ids; a link to the section that starts a page of the Python reference
  keeps its `#`; links are shorter (`conventions/`, not `../../reference/python/conventions/`); search texts have no list marks.
- `diff -r` of two builds is the quick check when the script changes. With Python 3.9: `uv run --no-project --python 3.9 python scripts/build_site.py`.
- Building it found that templates refused a value in `<link rel="canonical" href="{{url}}">`, as if it were a style sheet.
- A file added with `Site.copy` is also where links to its source lead. Files of the look are added with `add_file`, so that a link to
  `assets/fonts/bk_sans.ttf` in the docs still leads to GitHub.

## Reports (0.38 8)

- `scripts/report.py bench` reads what benches print, which has no one form. A row's numbers are those with a decimal point (all with a
  unit, if any has one), its name is the text before them, and a table's column is found by where it ends. A new bench that prints
  `name  12.3 ms  45.6 MB/s`, or right-aligned columns under a heading, is read as it is. PSNR, sizes and ratios are not judged.
- Two runs of the same build here differed by 10% and more in 49 of 200 times: close other programs, or give a larger `--noise`.
- `target/golden-failures` keeps old failures. The report says of one whose stored picture has changed since that the two are the same.
- CI attaches the pages with `archive: false` (upload-artifact 7), so they open in the browser; the file's name is then the artifact's
  name, and has to differ between a matrix's jobs.

## The cascade (0.38 9a)

- `scripts/gen_cascade_fixtures.py` makes `tests/assets/web/css_cascade.json.gz` in 3.5 minutes with Chrome and Playwright. It runs
  web-platform-tests' pages, keeps the page as it is at each `getComputedStyle`, and asks for the values again with the root
  hidden, as Chrome answers with laid-out sizes otherwise. The file is Chrome 159's.
- `OTHERS` in `tests/web_cascade.rs` counts by page the values that differ, with the reason. A page that is right now fails the test too.
- Chrome's own habits, not copied: ratios in `@media` read leniently, no `match-parent`, its own form-control fonts and borders, tables
  that scroll. The script leaves these out.
- A fuzz target built with the cascade in the library took over 15 minutes here, on one core with 8 GB in use: start it early.
- `web_cascade_ffi_calls` (9b) ran 474,000 times in 8 minutes on two cores, clean. C and Python add about 0.9 MB to the library
  (24.7 to 25.6 MB here), as before them nothing in it used the cascade.

## The guide, the demo and the benches (0.38 10a)

- `tests/web_bench.rs`, here, for a page of 1 MB with 57,600 elements (the machine half as fast as when 0.37's rows were noted): all styles
  with 150 rules that match much 459 ms (2,375 before 10a), with 1 MB of rules that match nothing 324 ms (745), the page's text
  84, the sanitizer 297, Markdown to HTML 46 and to a document 255, templates 208, a site of 200 pages checked 361.
- Nearly all of the cascade's time went into matching, not into values: only 20 different styles came out of 57,600 elements. The slow
  ones were HTML's own rules for attributes, such as `[hidden]`, each of which went over the whole page.
- `rules_match_what_their_selectors_find` in `tests/web_cascade.rs` holds the shortcut to `Selector::matches` on odd pages.
- In a Rust example in the docs, a line that starts with `# ` is hidden and `##` becomes `#`, in strings too: Markdown in one needs
  its headings behind a quote mark.
- `cargo test --doc -- "RustTutorial (line 5"` takes the words as separate filters and runs all 984.

## The basic functions of `num` (0.39 1)

- Inside `num`, never call `f64::sin`, `exp`, `ln`, `powf` and so on: they are the system's. `sqrt`, `mul_add`, `%`, `floor` and `trunc` are exact, so
  they are fine; `mul_add` is slow where the processor has none.
- `Dd` (`src/num/dd.rs`) carries about 32 digits. Its products are exact by Dekker's splitting on Intel and by the fused multiply-add on Arm; both
  give the same pair while products stay from 2^-960 to 2^990. Compared here on 600,000 numbers of every kind for each function, by building with
  `-C target-feature=+fma` and the Arm branch: no difference.
- `tests/assets/num/checksums.txt` holds one checksum for each function. If one differs on another system, a system function got in, or a product
  left that range. `BK_BLESS_NUM=1 cargo test --test num_functions -- --nocapture the_same_bits` prints them after a change that is meant.
- To work on `num` alone, a small crate elsewhere with `#[path = ".../src/num/mod.rs"] pub mod num;` builds in seconds.
- Speed here, one call: `exp` 16 ns (the system's 6), `ln` 18 (6), `sin` 23 (9), `tan` 45 (10), `atan` 38 (6), `pow` 59 (13), `gamma` 250, `gamma_p` 1,100.
- Where a function subtracts from 1 and little is left, or a series starts beside its answer, it goes on with `Dd`: `gamma_series`,
  `beta_fraction_dd`. The usual continued fraction of the incomplete beta function loses its digits when `x` is next to 1; DiDonato and Morris's,
  which takes `x` and `1 - x`, does not.

## Arrays (0.39 2)

- `runs` in `src/num/array/mod.rs` is the one loop under everything: it goes through up to three arrays of one shape, a run at a time, joining axes
  that lie one after the other. An array with a 0 in its shape can have any strides: never multiply those without `wrapping_mul`, and leave early.
- `count` is asked before anything is allocated or repeated. No axis is longer than `isize::MAX`.
- Checked arithmetic goes through a buffer of 256 elements (`Array::checked`), and what went wrong is one byte (`Trouble`). With three `bool`s, or
  straight into the `Vec`, the compiler does one element at a time: 2.7 ms for a million `i32` instead of 0.4.
- A line is always summed in the same order (`pairwise`), whatever its stride; that is what makes sums the same for every layout.
- `tests/support/num_model.rs` runs programs from bytes for both `tests/num_array.rs` and the fuzz target `num_array`: 206,695 programs in 45
  seconds, clean. The target builds in under a minute against the small crate of the section above, with cargo-fuzz's flags given by hand.
- A million elements here (NumPy 2.6 in brackets), ms: `f64` sum of two arrays 0.6 (0.8), checked `i32` 0.4 (0.3, unchecked), `sum` 0.4 (0.3), `sum` over
  axis 0 1.1 (0.3), `sin` 36 (9), sorting columns about 40 (9). `cargo test --release --test num_array -- --ignored --nocapture`.

## NumPy's files, C and Python for arrays (0.39 3)

- `AnyArray` (`src/num/any.rs`) does everything C and Python need; `ffi_num.rs` only checks pointers and numbers. A new operation is a case in
  `Binary`, `Unary` or `Reduction` there, a constant in `ffi_num.rs`, and a line in `num.py`.
- In `num.py` pass the `Array` itself to a C call, never `a._h`: a temporary array would be freed before the call. Its `argtypes` entry `_A`
  takes the handle out while the call holds the array.
- `tests/support/num_calls.rs` drives the C API from bytes for `tests/ffi_num.rs` and the fuzz target `num_ffi_calls`.
  About 111,000 programs in 90 seconds on four cores, clean, and 1.5 million files for `num_npy` in 60. The programs keep away from shapes with a 0
  beside a huge number: their sums ask the system for that much memory, which AddressSanitizer reports and a Mac might even give.
- The small crate of the section "The basic functions of `num`" no longer builds alone, as `npy.rs` needs `crate::compress`: depend on the whole crate with
  `--no-default-features`.

## Linear algebra (0.39 4)

- One Rust source for every processor: `fast` in `src/num/linalg/product.rs` calls a closure from a function compiled for AVX2, into which the compiler inlines it. No
  fused multiplication (`mul_add`) anywhere in `num`: it rounds in another way.
- The same bits can be checked here for ARM and for processors without AVX2: `apt-get update && apt-get install qemu-user gcc-aarch64-linux-gnu`, `rustup target add
  aarch64-unknown-linux-gnu`, the linker and the runner (`qemu-aarch64 -L /usr/aarch64-linux-gnu`) in `CARGO_TARGET_AARCH64_UNKNOWN_LINUX_GNU_*`; and
  `qemu-x86_64 -cpu Nehalem` on a test's program. `num_functions`, `num_array` and `num_linalg` pass on both.
- A small crate that builds `num` in 20 s again: `#[path]` to `error.rs`, `num`, `compress` and `rng.rs`, with `Runner` copied less its two calls for rasters.
- Balancing can make eigenvectors worse (random small matrices found it): `eig` multiplies out, and goes without if what is left is too large. LU is not scaled as a
  whole, because small numbers beside large ones would be lost.
- 500 x 500 here, ms (NumPy 2.6 in brackets): `inv` 26 (9), `qr` 41 (15), `eigh` 105 to 120 (25), `svd` 250 to 340 (57), `eig` 390 to 480 (198). A product of 1000 x 1000: 87 on
  one thread, 40 on four, 200 without AVX2 (NumPy 30).

## Fourier transforms (0.39 5)

- Compiled for AVX2 the transforms were no quicker here, and powers of 2 slower: the compiler takes the lanes apart. So they are plain Rust, and `fast` is for
  products and for `convolve` alone. (`fast` compiles a large closure for AVX2 only if the compiler puts it into the function, which it did not here.)
- Measured beside another build, us (NumPy 2.6 in brackets): 1024 numbers 24 (13), 65,536: 1,900 (1,200), 65,537, a prime: 11,400 (8,100), 1,048,576: 56,000 (32,000). The
  transform itself takes 7, 930, 5,000 and 30,000; the rest is mostly the plan, worked out anew for each call, where NumPy keeps some.
- `scripts/test_quick.sh` tests the tree it is in: do not change that tree while it runs. A copy (`git archive HEAD | tar x -C`, then `git init`) can be tested meanwhile.

## Random numbers and statistics (0.39 6)

- Chances far out are a thousand times as sensitive as their arguments: `x / scale` and `(x - mean) / sd` have to keep the digits that an `f64` drops (`Dd`), or a chance of 1e-50
  has 12 right digits, not 15.
- Where our results and SciPy's differ, ours were the right ones by exact fractions or its own slower ways: `f_oneway` for samples far from 0 (six digits), Kolmogorov-Smirnov over 140 numbers
  (five digits), `linregress`'s errors for a nearly perfect line. Compare with exact values before changing ours.
- A random check that fails for one seed says little. Repeat it with another seed and ten times the draws: a mistake grows, chance does not.
- To find what random bytes break, loop over them with `catch_unwind` and group the messages (a small example program): quicker than proptest, which stops at the first and shrinks it.
- ns per draw here: uniform 5, normal 10, gamma 19 to 100, binomial 25 to 770, Poisson 50 to 160. Noise: 24, 70 and 200 in one to three dimensions, for each layer.

## Numerical methods, and what the Mac and CI found in pieces 3 and 5 (0.39 7)

- Linux refuses an allocation larger than its memory, macOS hands it out and kills the program when it is filled. So check a size, and reserve the room for the result, before anything is worked out: `fft` filled 16 GB
  of tables for a length that it refused later. To see it here: preload a `malloc` that answers large requests with `mmap(..., MAP_NORESERVE)`, run each test by itself, and stop at 2.5 GB.
- CI has the newest Rust, whose clippy knows more than the Mac's: `rustup toolchain install <newest> -c clippy`, then `cargo +<newest> clippy` for each of CI's setups, also with `--target` for Windows and macOS.
- CI's oldest Python is 3.9 (`uv python install 3.9`): its `complex` has a `__float__` that raises. Run `test_num.py` on it.
- Two release builds of the whole library at once are all that 16 GB of memory allow (`lto`); `test_all.sh` needs some 45 GB of disk with debug information, much less with `CARGO_PROFILE_DEV_DEBUG=0`.
- An adaptive integral stops too early if only one of two equal halves has found the peak: fold them together. Near an infinite end, count from that end, not towards it, or the last places have no digits.
- The roots of a polynomial whose coefficients are far apart in size: cut it at the corners of Newton's polygon, solve each part by itself, and polish with the whole.
- A cubic piece is best kept by its part from 0 to 1: with its own powers of the distance, wide ones underflow.
- A random test of the physics failed in CI, about 1 run in 10: a circle stopped by the sweep a hair above the floor never touched it, so the contact solver
  never had it. A bug seen once in CI: run that test with 10,000 cases or more, on the old code first, and compare old and new scene by scene.
  Seeds in `*.proptest-regressions` give other inputs with another version of proptest, so pin the input in a fixed test too.
- Clippy: lint with the Mac's Rust as well as CI's. A newer version can drop a lint that the older one has (`manual_is_multiple_of`: 1.99.1, not 1.101).
- Light bodies ended inside tiled walls when a fast, heavy one squeezed them: the solver had not converged, and position pushes went on into the wall. Rough
  scenes (8 times the usual speeds, walls of tiles) show such faults in thousands of scenes a minute with only `collide` in a crate of its own.

## Numerics in C and Python, and a search that stood still (0.39 8)

- `root` stopped a number early among the smallest numbers: `(b / 2 - a / 2) * 2` rounds there. Halfway between two bit patterns is `min + (max - min) / 2`: `a / 2 + b / 2` is the
  lower one if both are odd, and the search stood still. `any_numbers` found the first after hundreds of runs, and hid the second behind an error, which it takes for an answer: test a
  search also with functions whose root is known, at places of every size, and count the calls.
- A C function that calls back: the Python side keeps an exception, answers NaN from then on without asking again, and raises it after the call. A callback without a result (`bk_root_system`,
  `bk_quad_2`'s sides) has to write the NaN itself.
- NumPy's `cov` has a row for each thing measured, and so has ours.
- `tests/support/num_method_calls.rs` drives the calls of piece 8 from bytes; the fuzz target `num_ffi_calls` picks one of the two programs by its first byte.

## Characters that stuck to the floor (0.39 8b)

- `Shape::cast` reports a hit within a tolerance (4e-6 of the coordinates), also for motion along the surface if rounding gives it a direction of 1e-15 into it. `move_and_slide` then took all
  its steps on the spot. It now leaves out hits that the motion goes into by less than 1e-6 of its length: shapes are convex, so it cannot go in deeper.
- `skin` along the motion is nothing above the floor at a shallow angle. Test characters frame by frame on tiles with gravity, and far from the origin: single moves showed 10%, walks 18% to 62%.

## Charts (0.39 9)

- `plan.rs` makes a list of marks for a size, and both `draw.rs` and `svg.rs` draw that list, so a PNG and an SVG differ only in the font. Look at a change
  in both: `chart.save("a.png")`, and the SVG with `google-chrome --headless=new --screenshot=a.png --window-size=800,500 file:///a.svg`.
- Everything that decides where a mark goes uses `num`'s own functions, never the system's `ln` and `powf`, so the layout is the same on every system.
- Colours were checked for colour-blind readers with numbers, not by eye (lightness, chroma, and the distance between neighbours as three kinds of colour-blind readers see them).
- `tests/api_conventions.rs` was in no `quick.txt`, and piece 8 went out with two calls it refuses (8c). A piece that changes the C API lists `test api_conventions`.
- The GPU tests need a Vulkan driver in the sandbox: `apt-get install mesa-vulkan-drivers`, then `BRIGHTKILN_REQUIRE_GPU=1`.

## The numerics guide, demo and benches (0.39 10a)

- `tests/num_bench.rs` in release takes 4 to 8 minutes to build here and 9 seconds to run. Two runs of the same program differ by up to
  twice for rows under 5 ms while other builds run: compare on a quiet machine.
- A demo in three languages: try the C one with `-O2 -mfma -ffp-contract=fast` too. That is what clang does by itself on ARM, and x86 hides it.
- `test_all.sh` on a busy machine found a test that counted on two threads each getting a picture of eight small ones
  (`tests/ffi_imaging_batch.rs`): one thread did all of them. A test of what threads share must make the first wait for the second.
- A new chapter before "When something goes wrong" moves that one up: its table names sections by number (three tutorials), as did 0.38's,
  where the numbers from 20 on were left one too low (corrected in 10a).

## Other last digits on Windows (0.39 10c)

- Rust's `powi` becomes the system's `pow` on Windows when the power is not known while compiling (`rustc --target x86_64-pc-windows-msvc --emit asm`
  shows it, without a linker). Only CI's Windows job could see it. To make its number here: put `powf(f64::from(k))` in place of `powi(k)` on Linux.
- Wine with the `-gnu` target runs the tests, but has MinGW's `pow`, and an optimized build knows the power: both hid this fault.
- `no_function_of_the_system_is_used` in `tests/num_functions.rs` now looks for such calls in `src/num`.

## Particles that left through corners (0.39 10d)

- CI's `never_tunnels` found it by chance, once in many thousand runs: a bounce off one wall put the particle on the other, where the next
  cast began inside, and a particle inside moves freely. In triangles with sharp corners 31% of random scenes leaked, so
  `never_leaves_sharp_corners` tries those. A test of walls should aim at where they meet.
- The collision tests work in `f32`: at 500 units from the origin they are off by up to about 6e-5, so "closer than" such a distance cannot be asked.

## Sparse matrices (0.40 1)

- A solver with its own idea of what is left can be wrong about it: `rounds` in `src/num/sparse/iterate.rs` works it out anew from the equations, goes on from there, and gives up after rounds
  that get no nearer. So a test need not ask whether an answer is right, only whether there is one.
- `bicgstab` gave up on a grid of 300 x 300 with wind, and never on one of 100 x 100: it lost what it began with (`r0`) on the way. It now begins anew in place when `r0` and what is left are
  within 1e-12 of right angles. Measured on eight kinds of grid: 1e-16 took up to 1.8 times as many steps, 1e-8 and 1e-5 up to 6 times. Test solvers on large problems too.
- A test with a singular matrix needs a right side that contradicts it: for one that does not, `gmres` finds an answer, rightly.
- Fuzzing `num` against the whole library takes over 12 minutes and 11 GB to build. A small crate named `brightkiln` with links to `src/num`, `src/compress`, `src/error.rs` and `src/rng.rs`
  (without `num::chart`), and `Runner` with `ImagingError` in an `imaging` module of its own, builds the same targets in 90 seconds.
- The repository is public: `git clone --depth 1 -b <tag>` works without signing in. A release build of one test with `CARGO_PROFILE_RELEASE_LTO=false` takes 2.5 minutes on four cores.

## Sparse equations at once (0.40 2)

- Columns of a triangle with the same rows are worked on together (`within`, `below` in `src/num/sparse/direct/mod.rs`): that made LU of a grid of 600 x 600 3.5 times quicker, Cholesky twice. The order has to put such
  columns next to each other (`families`), or there are none. SciPy 1.18.1's `splu` takes 2.3 s there, or 1.6 s with `MMD_AT_PLUS_A` and a low pivot threshold; ours 2.8 s, Cholesky 1.4 s.
- Keeping the order for a second matrix saves only a tenth of the time, so there is no call for it.
- Dividing each row and then each column by its largest number is not enough when units are mixed: a good matrix looked singular. `scales` in `lu.rs` evens out the averages of the exponents first.
- The small crate of the section before builds `num`'s examples and tests in 20 seconds, where a test of the whole library takes 2.5 minutes.

## Automatic differentiation (0.40 3)

- Each function's slope is written once, in `functions!` in `src/num/autodiff/mod.rs`, in terms of `Scalar`; so second slopes come by themselves, and a formula that loses digits shows in those first (`1 - x²` as
  `(1 - x)(1 + x)` did for a small `x`).
- Slopes are multiplied with `times`, for which 0 times infinity is 0: what does not depend on an unknown has the slope 0 also beside an infinite one. Forward and backward can still differ where slopes are infinite.
- A generic function given by its name does not fit `for<'t> Fn(&[Var<'t>]) -> Var<'t>` ("not general enough"); `|x| f(x)` does. The documentation says so at `gradient`.
- The 50-digit slopes in `tests/num_autodiff.rs` are mpmath's `diff`.

## Fitting and limits (0.40 4)

- NIST's 27 nonlinear problems are `tests/assets/num/nist-nonlinear.txt` (from lmfit's repository, by raw.githubusercontent.com). What it took to get them from both starts: the last steps go by the slopes alone, as the sum of
  squares shows a change only to half its digits; and if a parameter ends where it has no effect any more, the search begins again with shorter steps. MGH10 from its far start is the one that is not found.
- SciPy 1.18.1's `least_squares` ended above our sum for Kirby2 with a limit (4.016073 for 4.016009), so that case is not among the comparisons.
- Differences for a slope need a distance, and an unknown near 0 says nothing about its own size. `Sizes` in `fit.rs` is what it was before, at most 1 or its start: with the largest it ever was, a search that had once gone far
  out took slopes over distances of 10^17, and the random checks found conditions that "held" by rounding beside such slopes.
- The step within limits is Goldfarb and Idnani's method, which needs no place to begin and proves that there is none. Its tolerances go by the longest that the step has been (`far`): at a corner where more
  lines meet than there are unknowns, rounding alone made limits look as if they were against each other.

## Differential equations (0.40 5)

- The ordinary method is Hairer's DOP853 and the stiff one his Radau of order 5; `numbers.rs` is generated from SciPy's `dop853_coefficients.py`. `motion` is Kahan and Li's composition of order 6 with nine parts, its sums kept
  with what rounding took from them.
- The values between DOP853's steps are of order 7 but can be 80 times less exact than its steps when those are long, which its error does not show. So a step also asks the function in the middle of the curve and
  compares the slopes (`BETWEEN` in `steps.rs`), for some 2 to 10% more calls.
- Differences for the stiff method's slopes: Robertson's second value is 1e-13 at the end, and a distance that goes by `least / within` went far over it. The distance begins as small as `least` allows and grows until a change shows.
- The published ends of the stiff problems are from the test set of Bari and Amsterdam; Lorenz's and the pendulum's are mpmath's, to 30 digits.

## Sparse matrices in C and Python (0.40 6a)

- `ffi_num_sparse.rs` keeps each matrix behind an `Arc`, so that no lock is held while something long is worked out and `a + a` does not wait for itself.
- `tests/support/num_sparse_calls.rs` drives the calls from bytes; the fuzz target `num_ffi_calls` takes it for first bytes from 100 to 169.
- `Array @ Sparse` only works because `Array.__matmul__` gives `NotImplemented` for a `Sparse`: a new kind of matrix needs the same.

## Slopes, fitting and differential equations in C and Python (0.40 6b)

- C's functions give their slopes themselves, which Rust's public calls have no form for: `least_squares_given`, `root_system_given`, `minimize_within_given`, `Limits::condition_given` and `solve_given` are for the C API only.
- `_num_autodiff.py` works out slopes of slopes with one tape above the other (`level`): the numbers of the inner tape are `Var`s of the outer one. Every rule is written with `num`'s own functions, so it works on both.
- `_back` takes 0 times infinity as 0, as Rust's `Scalar::times` does: what does not matter does not matter times infinity either.
- A `Var` and its tape hold each other, so `_Unknowns` empties the tape at the end; without that, arrays would wait for Python's garbage collector.
- `num.optimize.fit` gives the model all places at once and goes by `bk_least_squares`: 100,000 values and three parameters take 0.2 s.
- `tests/support/num_solve_calls.rs` drives the calls from bytes; the fuzz target `num_ffi_calls` takes it for first bytes from 170 to 209.
- `test_handles.py` reads every class: a `__del__` takes the library's call from a default argument. It is in `dev/quick.txt` for every piece with a new class.

## Points (0.40 7)

- `exact.rs` asks with `f64`s first, and goes to whole numbers when the sum is within its rounding. That bound has a part for products that fell below the smallest `f64` (`factors` in `sure`): such a product can be multiplied with something
  huge afterwards, and the random checks found a side that was wrong for it.
- `hull_3` is quickhull with exact sides: points in the plane of a face are not outside it, so nothing has to be given up or nudged, and `flat` puts the triangles of one plane together at the end.
- The tree of `near.rs` holds its points scaled to about 2^400, so that neither squares of large distances overflow nor those of small ones vanish. The distance to a box is added up in the order of a point's own distance, so
  rounding cannot hide a point.
- `scatter` counts only tries that are in the ring around a point. With those outside it counted too, a whole side stayed empty now and then (on a line, one in some thousand points).
- Against SciPy 1.18.1, a million points: hulls take 0.53 s on a plane (0.11) and 0.43 s in space (0.20), the tree 0.63 s (0.52), 100,000 nearest ones 0.16 s (0.21).

## Triangles, cells, surfaces and contours (0.40 8)

- `triangulate.rs` has a ring of triangles to a point that is not there around all others, so no edge is special. Points go in by rounds, each along Hilbert's curve, so the way to the next one is short and no order is bad: 100,000 points
  on a parabola take 0.04 s. Of points at one place the first is the one in the triangles, whichever went in first.
- A million random points take 0.75 s, those of a grid 2.8 s, as there every question is a tie and is answered with whole numbers. SciPy 1.18.1 takes 8.4 s.
- A walk from triangle to triangle can go round in a circle when edges had to be there, so `find_from` looks at all after a while.
- `voronoi` cuts the rectangle by the line in the middle to each neighbour, so the corners that cells share can differ in the last digit.
- `Surface::smooth` is SciPy's `CloughTocher2DInterpolator` with its slopes worked out to the end (`tol=1e-15`). To compare the two, take points of which no four are on a circle: SciPy's triangles can differ there.
- Contour lines are joined by the edges of the grid that they go over, not by their places, so equal places do no harm.

## Outlines (0.40 9)

- `outline.rs` rounds all corners and crossings to a grid and takes each side over every grid square with something in it that it runs through; after that nothing crosses, which is Hobby's theorem, and the exact edges of
  `triangulate.rs` can take it over. Which triangles count is found by going from outside inwards, so holes and parts within holes need nothing of their own.
- Corners get their own numbers back only if all triangles stay as they are with them (exact `turn`), and points on straight sides go only if nothing crosses without them; so `triangulate_outlines` takes every result.
- `grow` is one line around each outline: its sides moved out, arcs where a corner opens, and back to the corner where it does not. That is the shape's own line plus strips and wedges that all go the same way, so what it goes around
  more than 0 times is right, also for holes and for shrinking.
- Curves with sides much shorter than the distance made that line cross itself millions of times: 200,000 corners took minutes. `grow` leaves out corners that are off by less than a ten-thousandth of the distance first, and it takes 0.7 s.

## Signals (0.40 10)

- All filters, windows, spectra and peaks were put beside SciPy 1.18.1: 126 designs agree to about 1e-12 in their response. Where the two differ by more, 60 digits (mpmath) say that ours is the nearer one: SciPy's `savgol_filter` over 51
  numbers with degree 9 is off by 4e-8 (it solves with powers), ours by 1e-16 (polynomials at right angles).
- SciPy's first-order section in an odd high pass or stop is with another pair of zeros than ours; the products are the same.
- Of two peaks as high as each other and nearer than `distance`, SciPy keeps either, by its sorting; we keep the later one.
- `Kalman::update` uses Joseph's form: the shorter one loses the covariance when it starts very unsure.

## Points, shapes and signals in C and Python (0.40 11)

- `tests/support/num_point_calls.rs` drives the C calls with random bytes (`tests/ffi_num.rs`, and the first bytes 200 to 234 of the fuzz target `num_ffi_calls`). It found `istft` adding 1 to the largest `usize`.
- In C outlines are two arrays: all corners, and how many each outline has. Python makes them from lists, and splits what comes back.
- `BkSurface` and `BK_WINDOW_*` were taken, so a surface through values is a `BkScattered`, and a window for spectra a `BkTaper`.
- Beside SciPy 1.18.1, from Python: the same triangles, neighbours, pairs, hulls, filters, spectra and peaks.

## Formulas (0.40 12)

- `src/web/formula.rs` reads TeX's notation in one pass and writes MathML at once; TeX's classes (`Class`) say what a `-` is and where a function's name needs space. `SIGNS` and the other lists at its top are all that is known.
- Everything it writes is on the HTML Standard's list for sanitizers, but for `mathvariant="normal"`, `linethickness="0"` and the styles that move a table's cells: `is_own` names those, and `Sanitizer::for_formulas` keeps just them.
  `tests/web_sanitize.rs` holds our list against the standard's, so they must not go on that.
- Looked at in Chrome with Latin Modern Math and STIX (from Ubuntu's `fonts-lmodern` and `fonts-stix`, unpacked, as `@font-face`). What that showed: `text-align: right` does nothing to a cell there without `-webkit-right`; a wide line is
  U+0332 above and below, a wide hat U+0302, a wide tilde U+02DC, as the fonts have others in one size only. Firefox and Safari were not at hand.
- In Markdown, `$$` at the start of a line opens a block (`Kind::Formula`) that turns into a paragraph if nothing ends it or if there is text after its end.
- `tests/support/formula_checks.rs` is for the test and the fuzz target `web_formula`: `BK_FORMULAS=300000 BK_SEED=1 cargo test --no-default-features --features html --test web_formula any_formula` runs many random ones.

## The second numerics guide, demo and benches (0.40 13a)

- The numerics guide's formulas go through `web.Markdown(formulas=True)` on the website and through GitHub's own typesetting there: keep to commands that both know, and look at both.
  rustdoc shows the guide nowhere, it only runs its examples.
- The demo's cost chart showed that contours with a colour of their own stretched the colours of the heat map below: now only contours that show their levels by colour have a say in them (`by_level` in `src/num/chart/plan.rs`).
- Python and C run `target/release`'s library and the Rust demo a debug build of its own: after a change in `src/`, build the release library before comparing the three.

## Releases (0.36.1, 0.37.0, 0.38.0, 0.39.0, 0.40.0)

- The version number is in `Cargo.toml`, `Cargo.lock`, `python/brightkiln/__init__.py` and `bk_version` in `src/lib.rs` (`test_core.py`
  and `test_wheel.py` compare them).
- Before a release: `scripts/build_wheel.py --lib target/release/libbrightkiln.so`, the wheel in a new venv with pytest and
  hypothesis, and `scripts/check_wheel.py` with its Python (22 s here).
- The version numbers were 0.36.1 since item 2, as the tag has to match `Cargo.toml`: a release after an rc changes only text.
- `site/home.html` names versions as `{{release["X.Y.Z"]}}`, which takes the name from ROADMAP.md: add the version there first.
- A file on PyPI cannot be replaced: what is found after the approval goes into the next version.

## Terminals (0.41)

- Two signal handlers at once do not fit on the 8 KB stack that Rust keeps for them: the registers saved for one take up to 11 KB on processors with AVX-512 or AMX (Ctrl+Z, then SIGCONT on top of it, was a crash). So only the handlers of
  crashes have `SA_ONSTACK`.
- `tests/term_session.rs` is the test, a small shell with job control, and the programs, all in one file without a harness: a program whose parent is no such shell cannot be stopped (the system drops SIGTSTP for it), and one in
  libtest's threads cannot end as it should. `cargo test --test term_session -- <part of a case's name>` runs some of them.
- In the sandbox, killing the shell of a pseudo-terminal does not close it for the program; letting go of its main side does, as when a window is closed.
- macOS does not wake a program that waits in `select` when it goes on after `kill -STOP`, though it has a handler for SIGCONT (the Mac's first run of piece 1: "Resumed" never came). So there the
  wait is cut in halves of a second, and each time the terminal's modes are looked at: a shell that took over has changed them.
- On macOS `poll` refuses `/dev/tty`; `select` takes it. `tcgetattr` there shows `PENDIN`, which the system sets by itself.

#!/usr/bin/env sh
# Everything that can run locally in one go. Optional tools are skipped with a notice.
# A run that stops moving is stopped and named, with the processes it was waiting on, so it fails instead of
# stalling: one process (a test binary, a C test, pytest; compilers and cargo aside) running longer than
# BK_STALL_MINUTES (default 20), or no new process started for BK_QUIET_MINUTES (default 30; a compiler or cargo
# hung). Steps may take as long as they take (BK_STEP_MINUTES limits each, if set). On a Mac the run keeps the
# machine awake (caffeinate).
if [ "$(uname)" = "Darwin" ] && [ -z "$BK_AWAKE" ] && command -v caffeinate >/dev/null; then
  BK_AWAKE=1 exec caffeinate -dims sh "$0" "$@"
fi
set -e
cd "$(dirname "$0")/.."
BK_STEP_MINUTES=${BK_STEP_MINUTES:-0}
BK_QUIET_MINUTES=${BK_QUIET_MINUTES:-30}
BK_STALL_MINUTES=${BK_STALL_MINUTES:-20}
# The time went into doc tests built one by one and unoptimized test binaries: the doc tests are built together
# (scripts/rustdoc_merged.sh; BK_DOC_TESTS=single for the old way), and everything built for testing gets opt-level 1,
# with debug assertions and overflow checks as in any debug build. No incremental builds and only line tables: a run
# builds everything once, and its files (beside those of plain `cargo` runs, in target/debug) stay small.
RUSTDOC_TESTS="$PWD/scripts/rustdoc_merged.sh"
export CARGO_PROFILE_DEV_OPT_LEVEL="${CARGO_PROFILE_DEV_OPT_LEVEL:-1}" CARGO_PROFILE_DEV_OVERFLOW_CHECKS=true \
  CARGO_PROFILE_DEV_DEBUG_ASSERTIONS=true CARGO_PROFILE_DEV_DEBUG="${CARGO_PROFILE_DEV_DEBUG:-line-tables-only}" \
  CARGO_INCREMENTAL="${CARGO_INCREMENTAL:-0}"
bk_state=$(mktemp -d "${TMPDIR:-/tmp}/bk_test_all.XXXXXX")
bk_start=$(date +%s); : > "$bk_state/started"
# Notes how long the step now ending took, for the list of the longest at the end.
bk_step_done() {
  [ -f "$bk_state/step" ] || return 0
  printf '%s %s\n' $(( $(date +%s) - $(sed -n 1p "$bk_state/step") )) "$(sed -n 2p "$bk_state/step")" >> "$bk_state/times"
}
step() {
  bk_step_done
  printf '%s\n%s\n' "$(date +%s)" "$1" > "$bk_state/step"
  printf '\n== %s == (%s min in)\n' "$1" $(( ($(date +%s) - bk_start) / 60 ))
}
# The processes under `$1`, the deepest last.
bk_under() {
  ps -A -o pid= -o ppid= | awk -v root="$1" '{ up[$1] = $2 } END {
    d[root] = 1; more = 1
    while (more) { more = 0; for (k in up) if (!(k in d) && (up[k] in d)) { d[k] = 1; more = 1 } }
    for (k in d) if (k != root) print k }'
}
# The seconds since the newest of the processes listed in `$1` started (none: 0).
bk_newest() {
  for p in $(cat "$1"); do ps -o etime= -p "$p" 2>/dev/null; done | awk 'BEGIN { least = -1 } {
    n = split($1, dt, "-"); hms = dt[n]; days = (n > 1) ? dt[1] : 0
    k = split(hms, f, ":"); s = 0; for (i = 1; i <= k; i++) s = s * 60 + f[i]; s += days * 86400
    if (least < 0 || s < least) least = s } END { print (least < 0) ? 0 : least }'
}
# Of the processes listed in `$1`, those that are no compiler, cargo or shell and have run longer than `$2` seconds.
bk_stuck() {
  for p in $(cat "$1"); do ps -o pid= -o etime= -o comm= -p "$p" 2>/dev/null; done | awk -v most="$2" '{
    n = split($2, dt, "-"); hms = dt[n]; days = (n > 1) ? dt[1] : 0
    k = split(hms, f, ":"); s = 0; for (i = 1; i <= k; i++) s = s * 60 + f[i]; s += days * 86400
    m = split($3, path, "/"); name = path[m]
    if (name ~ /^(cargo|rustc|clippy-driver|rustdoc|cc|clang|ld|caffeinate|sh|bash|zsh|dash|xvfb-run|Xvfb|sleep|ps|awk)$/) next
    if (s > most) print $1 }'
}
bk_watch() {
  set +e  # (a grep that finds nothing must not end the watcher)
  while sleep 20; do
    kill -0 "$1" 2>/dev/null || exit 0
    [ -f "$bk_state/step" ] || continue
    t=$(sed -n 1p "$bk_state/step"); name=$(sed -n 2p "$bk_state/step")
    me=$(cat "$bk_state/watcher")
    bk_under "$me" > "$bk_state/mine"; echo "$me" >> "$bk_state/mine"
    bk_under "$1" | grep -vxF -f "$bk_state/mine" > "$bk_state/pids"
    if [ "$BK_STEP_MINUTES" -gt 0 ] && [ $(( $(date +%s) - t )) -gt $(( BK_STEP_MINUTES * 60 )) ]; then
      why="the step ran over $BK_STEP_MINUTES minutes (BK_STEP_MINUTES)"
    elif [ "$(bk_newest "$bk_state/pids")" -gt $(( BK_QUIET_MINUTES * 60 )) ]; then
      why="no new process started for $BK_QUIET_MINUTES minutes (BK_QUIET_MINUTES)"
    elif [ -n "$(bk_stuck "$bk_state/pids" $(( BK_STALL_MINUTES * 60 )))" ]; then
      why="a process ran over $BK_STALL_MINUTES minutes (BK_STALL_MINUTES)"
    else
      continue
    fi
    printf '%s\n' "$name" > "$bk_state/stalled"
    printf '\nSTALLED: in "%s", %s; stopping it. Waiting were:\n' "$name" "$why" >&2
    pids=$(cat "$bk_state/pids")
    for p in $pids; do ps -o pid= -o etime= -o command= -p "$p" 2>/dev/null | cut -c1-200 >&2; done
    kill -TERM $pids 2>/dev/null; sleep 5; kill -KILL $pids 2>/dev/null
    exit 0
  done
}
bk_watch $$ &
echo $! > "$bk_state/watcher"
bk_done() {
  c=$?; set +e
  kill "$(cat "$bk_state/watcher")" 2>/dev/null
  if [ -f "$bk_state/stalled" ]; then printf '\ntest_all.sh STALLED in "%s"\n' "$(cat "$bk_state/stalled")" >&2; c=1
  elif [ $c = 0 ]; then
    bk_step_done
    printf '\nThe longest steps (seconds):\n'; sort -rn "$bk_state/times" | head -8
    printf '\ntest_all.sh OK (%s min)\n' $(( ($(date +%s) - bk_start) / 60 ))
  else printf '\ntest_all.sh FAILED in "%s" (exit %s)\n' "$(sed -n 2p "$bk_state/step")" "$c" >&2
    if [ -n "$(find target/golden-failures -name '*.png' -newer "$bk_state/started" 2>/dev/null)" ]; then
      printf 'Pictures were not as expected. To see them: python3 scripts/report.py golden\n' >&2
    fi
  fi
  rm -rf "$bk_state"
  exit $c
}
trap bk_done EXIT
trap 'exit 130' INT TERM
sh scripts/mac_scan_check.sh  # (on a Mac: warns when macOS scans every new program, which takes hours)
step "format";  cargo fmt --check
step "clippy (default features)"; cargo clippy --all-targets -- -D warnings
step "clippy (no window)"; cargo clippy --all-targets --no-default-features -- -D warnings
step "macOS build of the audio and gamepad code (cross-check; skips if the target is not installed)"
if [ -d "$(rustc --print sysroot)/lib/rustlib/aarch64-apple-darwin/lib" ]; then
  cargo clippy --lib --tests --target aarch64-apple-darwin --no-default-features --features audio -- -D warnings
else
  echo "skipped: rustup target add aarch64-apple-darwin"
fi
step "Windows build of the audio and gamepad code (cross-check; skips if the target is not installed)"
if [ -d "$(rustc --print sysroot)/lib/rustlib/x86_64-pc-windows-gnu/lib" ]; then
  cargo clippy --lib --tests --target x86_64-pc-windows-gnu --no-default-features --features audio -- -D warnings
else
  echo "skipped: rustup target add x86_64-pc-windows-gnu"
fi
step "system API declarations vs the system headers (each skips without its headers)"
sh scripts/check_alsa_decls.sh
sh scripts/check_wasapi_decls.sh
sh scripts/check_iokit_decls.sh
sh scripts/check_evdev_decls.sh
sh scripts/check_xinput_decls.sh
sh scripts/check_platform_decls.sh
step "rust tests (headless)"; RUSTDOC="$RUSTDOC_TESTS" cargo test --no-default-features --features html
step "data formats (release)"; cargo test --release --no-default-features --test data_json --test data_xml
step "rust tests (with window feature)"; RUSTDOC="$RUSTDOC_TESTS" cargo test
step "rustdoc, no window (no warnings)"; RUSTDOCFLAGS="-D warnings" cargo doc --no-default-features --no-deps
step "rustdoc, gpu + window (no warnings)"; RUSTDOCFLAGS="-D warnings" cargo doc --features gpu --no-deps
step "release build (with GPU support)"; cargo build --release --features gpu
if command -v cbindgen >/dev/null; then step "C header up to date"; sh scripts/check_header.sh
  step "C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/abi_smoke.c -Ltarget/release -lbrightkiln -o /tmp/bk_abi_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_abi_smoke
  step "audio C ABI smoke test (uses a silent output; no sound card needed)"; cc -Wall -Wextra -Werror -DBK_AUDIO -Iinclude tests/c/audio_smoke.c -Ltarget/release -lbrightkiln -lpthread -lm -o /tmp/bk_audio_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_audio_smoke
  step "gamepad C ABI smoke test (virtual pads; no gamepad needed)"; cc -Wall -Wextra -Werror -DBK_AUDIO -Iinclude tests/c/gamepad_smoke.c -Ltarget/release -lbrightkiln -lpthread -lm -o /tmp/bk_gamepad_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_gamepad_smoke
  step "actions C ABI smoke test (no window or gamepad needed)"; cc -Wall -Wextra -Werror -DBK_WINDOW -Iinclude tests/c/actions_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_actions_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_actions_smoke
  step "collide C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/collide_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_collide_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_collide_smoke
  step "physics C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/physics_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_physics_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_physics_smoke
  step "camera C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/camera_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_camera_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_camera_smoke
  step "tile layer C ABI smoke test (GPU part skips if no GPU)"; cc -Wall -Wextra -Werror -DBK_GPU -Iinclude tests/c/tiles_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_tiles_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_tiles_smoke
  step "tile collision C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/tilecollide_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_tilecollide_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_tilecollide_smoke
  step "particles C ABI smoke test (GPU part skips if no GPU)"; cc -Wall -Wextra -Werror -DBK_GPU -Iinclude tests/c/particles_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_particles_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_particles_smoke
  step "Data C smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/data_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/data_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/data_smoke
  step "numerics C smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/num_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/num_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/num_smoke
  step "web documents C smoke test"; cc -Wall -Wextra -Werror -DBK_HTML -Iinclude tests/c/web_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/web_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/web_smoke
  step "compress C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/compress_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_compress_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_compress_smoke
  step "imaging C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/imaging_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_imaging_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_imaging_smoke
  step "imaging operations C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/imaging_ops_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_imaging_ops_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_imaging_ops_smoke
  step "imaging documents C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/imaging_doc_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_imaging_doc_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_imaging_doc_smoke
  step "text engine C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/text_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_text_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_text_smoke
  step "imaging batch C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/imaging_batch_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_imaging_batch_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_imaging_batch_smoke
  step "platform C ABI smoke test (time zones, a folder watched)"; cc -Wall -Wextra -Werror -Iinclude tests/c/platform_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_platform_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_platform_smoke
  step "ECS C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/ecs_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_ecs_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_ecs_smoke
  step "ECS sync C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/ecs_sync_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_ecs_sync_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_ecs_sync_smoke
  step "UI C ABI smoke test (GPU part skips if no GPU)"; cc -Wall -Wextra -Werror -DBK_GPU -DBK_WINDOW -Iinclude tests/c/ui_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_ui_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_ui_smoke
  step "UI menus and shortcuts C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/ui_menus_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_ui_menus_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_ui_menus_smoke
  step "UI dialogs C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/ui_dialogs_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_ui_dialogs_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_ui_dialogs_smoke
  step "UI colour picker C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/ui_picker_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_ui_picker_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_ui_picker_smoke
  step "UI thumbnail grid C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/ui_thumbs_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_ui_thumbs_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_ui_thumbs_smoke
  step "image browser C ABI smoke test (a temporary folder)"; cc -Wall -Wextra -Werror -Iinclude tests/c/imaging_browse_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_imaging_browse_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_imaging_browse_smoke
  step "callback main loop C smoke test (opens windows; skips if none)"; cc -Wall -Wextra -Werror -DBK_GPU -DBK_WINDOW -Iinclude tests/c/run_smoke.c -Ltarget/release -lbrightkiln -o /tmp/bk_run_smoke && if [ -n "$DISPLAY" ] || [ "$(uname)" = "Darwin" ] || ! command -v xvfb-run >/dev/null; then LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_run_smoke; else LD_LIBRARY_PATH=target/release xvfb-run -a /tmp/bk_run_smoke; fi
  step "Window C API display"; cc -Wall -Wextra -Werror -DBK_WINDOW -Iinclude tests/c/display_smoke.c -Ltarget/release -lbrightkiln -o /tmp/display_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/display_smoke | tee /tmp/display_smoke.txt && grep -q "display smoke ok" /tmp/display_smoke.txt
  step "GPU Window C API display "; cc -Wall -Wextra -Werror -DBK_GPU -DBK_WINDOW -Iinclude tests/c/gpu_display_smoke.c -Ltarget/release -lbrightkiln -o /tmp/gpu_display_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/gpu_display_smoke
  step "GPU C ABI smoke test (skips if no GPU)"; cc -Wall -Wextra -Werror -DBK_GPU -Iinclude tests/c/gpu_smoke.c -Ltarget/release -lbrightkiln -o /tmp/bk_gpu_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_gpu_smoke
else echo "(skip) cbindgen not installed: cargo install cbindgen --version 0.26.0 --locked"; fi
step "GPU demo build (used by the Python screen test)"; cargo build --features gpu --example bounce_gpu
step "python tests"
if [ -n "$DISPLAY" ] || ! command -v xvfb-run >/dev/null; then python3 -m pytest python/tests -q; else xvfb-run -a python3 -m pytest python/tests -q; fi
step "clippy (gpu, headless)"; cargo clippy --no-default-features --features gpu --all-targets -- -D warnings
step "clippy (gpu + window)"; cargo clippy --features gpu --all-targets -- -D warnings
step "GPU renderer vs software renderer (skips if no GPU adapter)"; cargo test --no-default-features --features gpu --test gpu_golden
step "canvas view on the GPU vs software (skips if no GPU adapter)"; cargo test --no-default-features --features gpu --test imaging_doc_view the_gpu
step "canvas view from C on the GPU vs software (skips if no GPU adapter)"; cargo test --no-default-features --features gpu --test ffi_imaging_doc_view the_gpu
step "doc tests with the gpu feature (the gpu module, the Rust tutorial; windows are only compiled)"
RUSTDOC="$RUSTDOC_TESTS" cargo test --features gpu --doc
step "window tests: the GPU window, polling and run() (opens a window briefly; skips if there is no display)"
if [ -n "$DISPLAY" ] || [ "$(uname)" = "Darwin" ] || ! command -v xvfb-run >/dev/null; then
  cargo test --features gpu --test gpu_window --test window_loop
else
  xvfb-run -a cargo test --features gpu --test gpu_window --test window_loop
fi

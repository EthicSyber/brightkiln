#!/bin/sh
# Builds and runs the C smoke tests (tests/c/*_smoke.c) against target/release's library, as CI does:
#   sh scripts/c_smoke.sh headless   needs `cargo build --release --no-default-features --features audio,html`
#   sh scripts/c_smoke.sh gpu        needs `cargo build --release --features gpu`, a GPU (software Vulkan will do) and a display
# Every test runs even after a failure. A smoke test that neither list names is a failure too, so none is forgotten.
cd "$(dirname "$0")/.." || exit 1
# name, then its flags, one test a line
HEADLESS="abi
actions
audio -DBK_AUDIO
camera
collide
compress
data
ecs
ecs_sync
gamepad -DBK_AUDIO
imaging
imaging_batch
imaging_browse
imaging_doc
imaging_ops
num
physics
platform
text
tilecollide
ui_dialogs
ui_menus
ui_picker
ui_thumbs
web -DBK_HTML"
GPU="display -DBK_WINDOW
gpu -DBK_GPU
gpu_display -DBK_GPU -DBK_WINDOW
particles -DBK_GPU
run -DBK_GPU -DBK_WINDOW
tiles -DBK_GPU
ui -DBK_GPU -DBK_WINDOW"
case "$1" in
    headless) LIST="$HEADLESS" ;;
    gpu) LIST="$GPU" ;;
    *) echo "usage: sh scripts/c_smoke.sh headless|gpu"; exit 2 ;;
esac
OUT="$(mktemp -d)" || exit 1
trap 'rm -rf "$OUT"' EXIT
FAILED=""
for f in tests/c/*_smoke.c; do
    n="$(basename "$f" _smoke.c)"
    [ "$(printf '%s\n%s\n' "$HEADLESS" "$GPU" | cut -d' ' -f1 | grep -cx "$n")" = 1 ] || FAILED="$FAILED $n(not-in-one-list)"
done
while read -r name flags; do
    echo "== $name"
    # shellcheck disable=SC2086
    if ! ${CC:-cc} -Wall -Wextra -Werror $flags -Iinclude "tests/c/${name}_smoke.c" -Ltarget/release -lbrightkiln \
        -lpthread -lm -o "$OUT/$name"; then
        FAILED="$FAILED $name(build)"
        continue
    fi
    LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release "$OUT/$name" > "$OUT/$name.txt" 2>&1 < /dev/null
    code=$?
    cat "$OUT/$name.txt"
    [ $code = 0 ] || FAILED="$FAILED $name(exit-$code)"
    # These tests pass over what a machine has no GPU or display for; here that is a failure.
    if [ "$1" = gpu ] && grep -qi skip "$OUT/$name.txt"; then FAILED="$FAILED $name(skipped)"; fi
done <<EOF
$LIST
EOF
if [ -n "$FAILED" ]; then echo "C SMOKE FAILED:$FAILED"; exit 1; fi
echo "C SMOKE OK ($1)"

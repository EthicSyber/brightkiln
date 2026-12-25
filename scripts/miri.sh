#!/bin/sh
# Runs the library's headless tests and the C interface's (tests/ffi.rs) under Miri, which finds undefined behaviour, but for
# the slow ones that scripts/miri_slow.txt names. Each test is a process of its own, so one run shows every failure.
#   rustup +nightly component add miri; cargo install cargo-nextest --locked; cargo +nightly miri setup
#   RUSTUP_TOOLCHAIN=nightly sh scripts/miri.sh
# BK_MIRI="cargo nextest" runs the same tests without Miri, to try the list.
cd "$(dirname "$0")/.." || exit 1
RUN="${BK_MIRI:-cargo miri nextest}"
export MIRIFLAGS="${MIRIFLAGS:--Zmiri-disable-isolation}"   # files, clocks and the environment are the real ones
SLOW=$(grep -v '^#' scripts/miri_slow.txt)
# A name that no test has any more is a failure, so the list stays true. (No colour, which CI turns on: its codes are in the names.)
ALL=$($RUN list --no-default-features --lib --test ffi --ignore-default-filter --message-format oneline --color never) || exit 1
FILTER="none()"
stale=""
for t in $SLOW; do
    printf '%s\n' "$ALL" | grep -q " $t\$" || stale="$stale $t"
    FILTER="$FILTER + test(=$t)"
done
if [ -n "$stale" ]; then echo "scripts/miri_slow.txt names tests there are not:$stale"; exit 1; fi
exec $RUN run --no-default-features --lib --test ffi --no-fail-fast -E "all() - ($FILTER)"

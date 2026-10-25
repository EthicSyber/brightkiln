#!/usr/bin/env sh
# Compiles tests/c/evdev_decls.c against the kernel's linux/input.h and the C library's headers, with an assertion for
# every numeric constant src/gamepad/evdev.rs declares, and checks that evdev.rs's tests expect the same request numbers:
# fails if a declaration drifts. Needs the Linux headers (linux-libc-dev); skips without them.
set -e
cd "$(dirname "$0")/.."
if ! printf '#include <linux/input.h>\n' | cc -fsyntax-only -x c - 2>/dev/null; then
  echo "skipped: Linux input headers not installed (linux-libc-dev)"; exit 0
fi
sh scripts/rust_consts_to_c.sh src/gamepad/evdev.rs "FF_LONGEST_MS" > /tmp/bk_evdev_consts.h
cc -std=gnu11 -fsyntax-only -Wall -Wextra -Werror '-DBK_RUST_CONSTS="/tmp/bk_evdev_consts.h"' tests/c/evdev_decls.c
for n in 0x8008_4502 0x8100_4506 0x8060_4518 0x8004_4520 0x8060_4521 0x8008_4523 0x8010_4535 0x8018_4541 0x4030_4580; do
  grep -q "$n" src/gamepad/evdev/tests.rs || { echo "evdev tests do not check request $n"; exit 1; }
done
echo "evdev declarations match linux/input.h ($(grep -c _Static_assert /tmp/bk_evdev_consts.h) constants)"

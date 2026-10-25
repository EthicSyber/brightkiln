#!/usr/bin/env sh
# Compiles tests/c/xinput_decls.c against the MinGW-w64 headers, with an assertion for every numeric constant
# src/gamepad/xinput.rs declares, and checks it names the libraries and functions the headers' documentation does: fails
# if a declaration drifts. Needs x86_64-w64-mingw32-gcc (apt: gcc-mingw-w64-x86-64); skips without it.
set -e
cd "$(dirname "$0")/.."
CC=x86_64-w64-mingw32-gcc
if ! command -v $CC >/dev/null; then echo "skipped: $CC not installed"; exit 0; fi
sh scripts/rust_consts_to_c.sh src/gamepad/xinput.rs "" > /tmp/bk_xinput_consts.h
$CC -std=gnu11 -fsyntax-only -Wall -Wextra -Werror '-DBK_RUST_CONSTS="/tmp/bk_xinput_consts.h"' tests/c/xinput_decls.c
for s in xinput1_4.dll xinput1_3.dll xinput9_1_0.dll 'c"XInputGetState"' 'c"XInputSetState"'; do
  grep -q "$s" src/gamepad/xinput.rs || { echo "xinput.rs does not use $s"; exit 1; }
done
echo "XInput declarations match the MinGW-w64 headers ($(grep -c _Static_assert /tmp/bk_xinput_consts.h) constants)"

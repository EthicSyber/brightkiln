#!/usr/bin/env sh
# Checks the system declarations of src/platform against each system's own headers: Windows' (MinGW-w64's, needs
# x86_64-w64-mingw32-gcc, apt: gcc-mingw-w64-x86-64), with an assertion for every numeric constant the Rust files declare
# and each function's name found in the headers. Fails if a declaration drifts; each part skips without its headers.
set -e
cd "$(dirname "$0")/.."
tmp=$(mktemp -d "${TMPDIR:-/tmp}/bk_platform_decls.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
# the constants of a file's part between two lines, without their indentation
part() { sed -n "/$2/,/$3/p" "$1" | sed 's/^ *//; s/^pub const/const/' > "$tmp/part.rs"; }

CC=x86_64-w64-mingw32-gcc
if command -v $CC >/dev/null; then
  part src/platform/system_tz.rs '^#\[cfg(windows)\]' '^#\[cfg(not(windows))\]'
  sh scripts/rust_consts_to_c.sh "$tmp/part.rs" "" > "$tmp/win.h"
  $CC -std=gnu11 -fsyntax-only -Wall -Wextra -Werror "-DBK_RUST_CONSTS=\"$tmp/win.h\"" tests/c/platform_win_decls.c
  echo "platform: Windows' declarations match the MinGW-w64 headers ($(grep -c _Static_assert "$tmp/win.h") constants)"
else
  echo "platform: Windows skipped ($CC not installed)"
fi

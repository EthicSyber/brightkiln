#!/usr/bin/env sh
# Checks the system declarations of src/platform against each system's own headers, with an assertion for every
# numeric constant the Rust files declare: Windows' (MinGW-w64's, needs x86_64-w64-mingw32-gcc, apt:
# gcc-mingw-w64-x86-64), Linux's (the C library's) and, on a Mac, Apple's SDK. Fails if a declaration drifts; each part skips without its headers.
set -e
cd "$(dirname "$0")/.."
tmp=$(mktemp -d "${TMPDIR:-/tmp}/bk_platform_decls.XXXXXX")
trap 'rm -rf "$tmp"' EXIT
# the constants of a file's part between two lines, without their indentation
part() { sed -n "/$2/,/$3/p" "$1" | sed 's/^ *//; s/^pub const/const/' > "$tmp/part.rs"; }
consts() { sh scripts/rust_consts_to_c.sh "$1" "$2"; }

CC=x86_64-w64-mingw32-gcc
if command -v $CC >/dev/null; then
  part src/platform/system_tz.rs '^#\[cfg(windows)\]' '^#\[cfg(not(windows))\]'
  { consts "$tmp/part.rs" ""; consts src/platform/watch/windows.rs ""; consts src/platform/drag/windows.rs "TYMED_HGLOBAL DVASPECT_CONTENT DATADIR_GET"; } > "$tmp/win.h"
  $CC -std=gnu11 -fsyntax-only -Wall -Wextra -Werror "-DBK_RUST_CONSTS=\"$tmp/win.h\"" tests/c/platform_win_decls.c
  echo "platform: Windows' declarations match the MinGW-w64 headers ($(grep -c _Static_assert "$tmp/win.h") constants)"
else
  echo "platform: Windows skipped ($CC not installed)"
fi

if [ "$(uname)" = "Linux" ] && ! printf '#include <xcb/xcb.h>\n#include <X11/Xlib.h>\n' | cc -fsyntax-only -x c - 2>/dev/null; then
  echo "platform: Linux skipped (libxcb1-dev and libx11-dev are not installed)"
elif [ "$(uname)" = "Linux" ]; then
  { consts src/platform/watch/inotify.rs ""; consts src/platform/xcb.rs "BUTTON_RELEASE_AND_MOTION";
    sed 's/^pub const/const/; s/: usize/: u32/' src/platform/terminal/linux.rs > "$tmp/term.rs"; consts "$tmp/term.rs" ""; } > "$tmp/linux.h"
  cc -std=gnu11 -fsyntax-only -Wall -Wextra -Werror "-DBK_RUST_CONSTS=\"$tmp/linux.h\"" tests/c/platform_linux_decls.c
  echo "platform: Linux's declarations match the C library's headers ($(grep -c _Static_assert "$tmp/linux.h") constants)"
else
  echo "platform: Linux skipped (needs Linux)"
fi

if [ "$(uname)" = "Darwin" ]; then
  sed 's/^pub const/const/; s/: usize/: u32/' src/platform/terminal/macos.rs > "$tmp/term.rs"
  consts "$tmp/term.rs" "" > "$tmp/mac.h"
  cc -std=gnu11 -Wall -Wextra -Werror "-DBK_RUST_CONSTS=\"$tmp/mac.h\"" tests/c/platform_mac_decls.c -framework CoreServices -framework CoreGraphics -framework CoreFoundation \
    -o "$tmp/mac"
  "$tmp/mac"
  cc -Wall -Wextra -Werror -fobjc-arc tests/c/platform_mac_decls.m -framework AppKit -o "$tmp/mac_m"
  "$tmp/mac_m"
  # each constant the Rust file declares is one the C file checks
  for v in $(sed -n 's/^const [A-Z0-9_]*: [iu][0-9]* = \(0x[0-9a-f_]*\);.*/\1/p' src/platform/watch/kqueue.rs | tr -d _); do
    grep -qi "$v" tests/c/platform_mac_decls.c || grep -q "0x0*${v#0x0}" tests/c/platform_mac_decls.c ||
      { echo "kqueue.rs has a constant the check does not: $v"; exit 1; }
  done
  echo "platform: macOS's declarations match Apple's headers"
else
  echo "platform: macOS skipped (needs macOS)"
fi

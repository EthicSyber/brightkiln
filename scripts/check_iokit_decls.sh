#!/usr/bin/env sh
# Compiles and runs tests/c/iokit_decls.c against Apple's SDK headers, and checks that src/gamepad/iokit.rs uses the key
# strings it checks: fails if a declaration drifts. macOS only; skips elsewhere.
set -e
cd "$(dirname "$0")/.."
if [ "$(uname)" != "Darwin" ]; then echo "skipped: needs macOS"; exit 0; fi
for k in VendorID ProductID Product DeviceUsagePage DeviceUsage; do
  grep -q "b\"$k\\\\0\"" src/gamepad/iokit.rs || { echo "iokit.rs does not use key $k"; exit 1; }
done
cc -std=gnu11 -Wall -Wextra -Werror tests/c/iokit_decls.c -framework IOKit -framework CoreFoundation -o /tmp/bk_iokit_decls
/tmp/bk_iokit_decls

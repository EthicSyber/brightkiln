#!/usr/bin/env sh
# Fail if the committed C header is out of date (guards the stable C ABI against accidental changes).
set -e
cd "$(dirname "$0")/.."
cp include/brightkiln.h /tmp/brightkiln.h.committed
sh scripts/gen_header.sh
diff -u /tmp/brightkiln.h.committed include/brightkiln.h && echo "header up to date"

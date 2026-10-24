#!/usr/bin/env sh
# Compiles tests/c/alsa_decls.c against ALSA's own header: fails if a declaration in src/audio/alsa.rs drifts from it.
# Needs the ALSA development files (libasound2-dev / alsa-lib-devel); skips without them.
set -e
cd "$(dirname "$0")/.."
if ! printf '#include <alsa/asoundlib.h>\n' | cc -fsyntax-only -x c - 2>/dev/null; then
  echo "skipped: ALSA headers not installed (libasound2-dev)"; exit 0
fi
cc -std=gnu11 -fsyntax-only -Wall -Wextra -Werror tests/c/alsa_decls.c
echo "ALSA declarations match alsa/asoundlib.h"

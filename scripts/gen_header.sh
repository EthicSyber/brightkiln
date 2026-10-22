#!/usr/bin/env sh
# Regenerate include/brightkiln.h from src/lib.rs. CI runs scripts/check_header.sh and fails on any diff.
# (Runs cbindgen on the file directly so it works without resolving the full dependency graph.)
set -e
cd "$(dirname "$0")/.."
cbindgen --config cbindgen.toml --output include/brightkiln.h src/lib.rs

#!/usr/bin/env sh
# Everything that can run locally in one go. Optional tools are skipped with a notice.
set -e
cd "$(dirname "$0")/.."
step() { printf '\n== %s ==\n' "$1"; }
step "format";  cargo fmt --check
step "clippy (default features)"; cargo clippy --all-targets -- -D warnings
step "clippy (no window)"; cargo clippy --all-targets --no-default-features -- -D warnings
step "rust tests (headless)"; cargo test --no-default-features
step "rust tests (with window feature)"; cargo test
step "release build"; cargo build --release
if command -v cbindgen >/dev/null; then step "C header up to date"; sh scripts/check_header.sh
  step "C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/abi_smoke.c -Ltarget/release -lbrightkiln -o /tmp/bk_abi_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_abi_smoke
else echo "(skip) cbindgen not installed: cargo install cbindgen --version 0.26.0 --locked"; fi
step "python tests"
if [ -n "$DISPLAY" ] || ! command -v xvfb-run >/dev/null; then python3 -m pytest python/tests -q; else xvfb-run -a python3 -m pytest python/tests -q; fi
step "clippy (gpu)"; cargo clippy --no-default-features --features gpu --all-targets -- -D warnings
step "GPU renderer vs software renderer (skips if no GPU adapter)"; cargo test --no-default-features --features gpu --test gpu_golden

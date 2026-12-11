#!/usr/bin/env sh
# Everything that can run locally in one go. Optional tools are skipped with a notice.
set -e
cd "$(dirname "$0")/.."
step() { printf '\n== %s ==\n' "$1"; }
step "format";  cargo fmt --check
step "clippy (default features)"; cargo clippy --all-targets -- -D warnings
step "clippy (no window)"; cargo clippy --all-targets --no-default-features -- -D warnings
step "macOS build of the audio and gamepad code (cross-check; skips if the target is not installed)"
if [ -d "$(rustc --print sysroot)/lib/rustlib/aarch64-apple-darwin/lib" ]; then
  cargo clippy --lib --tests --target aarch64-apple-darwin --no-default-features --features audio -- -D warnings
else
  echo "skipped: rustup target add aarch64-apple-darwin"
fi
step "Windows build of the audio and gamepad code (cross-check; skips if the target is not installed)"
if [ -d "$(rustc --print sysroot)/lib/rustlib/x86_64-pc-windows-gnu/lib" ]; then
  cargo clippy --lib --tests --target x86_64-pc-windows-gnu --no-default-features --features audio -- -D warnings
else
  echo "skipped: rustup target add x86_64-pc-windows-gnu"
fi
step "system API declarations vs the system headers (each skips without its headers)"
sh scripts/check_alsa_decls.sh
sh scripts/check_wasapi_decls.sh
sh scripts/check_iokit_decls.sh
sh scripts/check_evdev_decls.sh
sh scripts/check_xinput_decls.sh
step "rust tests (headless)"; cargo test --no-default-features
step "data formats (release)"; cargo test --release --no-default-features --test data_json --test data_xml
step "rust tests (with window feature)"; cargo test
step "rustdoc, no window (no warnings)"; RUSTDOCFLAGS="-D warnings" cargo doc --no-default-features --no-deps
step "rustdoc, gpu + window (no warnings)"; RUSTDOCFLAGS="-D warnings" cargo doc --features gpu --no-deps
step "release build (with GPU support)"; cargo build --release --features gpu
if command -v cbindgen >/dev/null; then step "C header up to date"; sh scripts/check_header.sh
  step "C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/abi_smoke.c -Ltarget/release -lbrightkiln -o /tmp/bk_abi_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_abi_smoke
  step "audio C ABI smoke test (uses a silent output; no sound card needed)"; cc -Wall -Wextra -Werror -DBK_AUDIO -Iinclude tests/c/audio_smoke.c -Ltarget/release -lbrightkiln -lpthread -lm -o /tmp/bk_audio_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_audio_smoke
  step "gamepad C ABI smoke test (virtual pads; no gamepad needed)"; cc -Wall -Wextra -Werror -DBK_AUDIO -Iinclude tests/c/gamepad_smoke.c -Ltarget/release -lbrightkiln -lpthread -lm -o /tmp/bk_gamepad_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_gamepad_smoke
  step "actions C ABI smoke test (no window or gamepad needed)"; cc -Wall -Wextra -Werror -DBK_WINDOW -Iinclude tests/c/actions_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_actions_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_actions_smoke
  step "collide C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/collide_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_collide_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_collide_smoke
  step "physics C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/physics_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_physics_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_physics_smoke
  step "camera C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/camera_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_camera_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_camera_smoke
  step "tile layer C ABI smoke test (GPU part skips if no GPU)"; cc -Wall -Wextra -Werror -DBK_GPU -Iinclude tests/c/tiles_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_tiles_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_tiles_smoke
  step "tile collision C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/tilecollide_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_tilecollide_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_tilecollide_smoke
  step "particles C ABI smoke test (GPU part skips if no GPU)"; cc -Wall -Wextra -Werror -DBK_GPU -Iinclude tests/c/particles_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_particles_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_particles_smoke
  step "Data C smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/data_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/data_smoke && DYLD_LIBRARY_PATH=target/release /tmp/data_smoke
  step "compress C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/compress_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_compress_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_compress_smoke
  step "imaging C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/imaging_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_imaging_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_imaging_smoke
  step "imaging operations C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/imaging_ops_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_imaging_ops_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_imaging_ops_smoke
  step "imaging documents C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/imaging_doc_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_imaging_doc_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_imaging_doc_smoke
  step "text engine C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/text_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_text_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_text_smoke
  step "imaging batch C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/imaging_batch_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_imaging_batch_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_imaging_batch_smoke
  step "ECS C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/ecs_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_ecs_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_ecs_smoke
  step "ECS sync C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/ecs_sync_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_ecs_sync_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_ecs_sync_smoke
  step "UI C ABI smoke test (GPU part skips if no GPU)"; cc -Wall -Wextra -Werror -DBK_GPU -DBK_WINDOW -Iinclude tests/c/ui_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_ui_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_ui_smoke
  step "UI menus and shortcuts C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/ui_menus_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_ui_menus_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_ui_menus_smoke
  step "UI dialogs C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/ui_dialogs_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_ui_dialogs_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_ui_dialogs_smoke
  step "UI colour picker C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/ui_picker_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_ui_picker_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_ui_picker_smoke
  step "UI thumbnail grid C ABI smoke test"; cc -Wall -Wextra -Werror -Iinclude tests/c/ui_thumbs_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_ui_thumbs_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_ui_thumbs_smoke
  step "image browser C ABI smoke test (a temporary folder)"; cc -Wall -Wextra -Werror -Iinclude tests/c/imaging_browse_smoke.c -Ltarget/release -lbrightkiln -lm -o /tmp/bk_imaging_browse_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_imaging_browse_smoke
  step "callback main loop C smoke test (opens windows; skips if none)"; cc -Wall -Wextra -Werror -DBK_GPU -DBK_WINDOW -Iinclude tests/c/run_smoke.c -Ltarget/release -lbrightkiln -o /tmp/bk_run_smoke && if [ -n "$DISPLAY" ] || [ "$(uname)" = "Darwin" ] || ! command -v xvfb-run >/dev/null; then LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_run_smoke; else LD_LIBRARY_PATH=target/release xvfb-run -a /tmp/bk_run_smoke; fi
  step "Window C API display"; cc -Wall -Wextra -Werror -DBK_WINDOW -Iinclude tests/c/display_smoke.c -Ltarget/release -lbrightkiln -o /tmp/display_smoke && DYLD_LIBRARY_PATH=target/release /tmp/display_smoke | tee /tmp/display_smoke.txt && grep -q "display smoke ok" /tmp/display_smoke.txt
  step "GPU Window C API display "; cc -Wall -Wextra -Werror -DBK_GPU -DBK_WINDOW -Iinclude tests/c/gpu_display_smoke.c -Ltarget/release -lbrightkiln -o /tmp/gpu_display_smoke && DYLD_LIBRARY_PATH=target/release /tmp/gpu_display_smoke
  step "GPU C ABI smoke test (skips if no GPU)"; cc -Wall -Wextra -Werror -DBK_GPU -Iinclude tests/c/gpu_smoke.c -Ltarget/release -lbrightkiln -o /tmp/bk_gpu_smoke && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release /tmp/bk_gpu_smoke
else echo "(skip) cbindgen not installed: cargo install cbindgen --version 0.26.0 --locked"; fi
step "GPU demo build (used by the Python screen test)"; cargo build --features gpu --example gpu_bounce
step "python tests"
if [ -n "$DISPLAY" ] || ! command -v xvfb-run >/dev/null; then python3 -m pytest python/tests -q; else xvfb-run -a python3 -m pytest python/tests -q; fi
step "clippy (gpu, headless)"; cargo clippy --no-default-features --features gpu --all-targets -- -D warnings
step "clippy (gpu + window)"; cargo clippy --features gpu --all-targets -- -D warnings
step "GPU renderer vs software renderer (skips if no GPU adapter)"; cargo test --no-default-features --features gpu --test gpu_golden
step "canvas view on the GPU vs software (skips if no GPU adapter)"; cargo test --no-default-features --features gpu --test imaging_doc_view the_gpu
step "canvas view from C on the GPU vs software (skips if no GPU adapter)"; cargo test --no-default-features --features gpu --test ffi_imaging_doc_view the_gpu
step "GPU window smoke test (opens a window briefly; skips if there is no display)"
if [ -n "$DISPLAY" ] || [ "$(uname)" = "Darwin" ] || ! command -v xvfb-run >/dev/null; then
  cargo test --features gpu --test gpu_window
else
  xvfb-run -a cargo test --features gpu --test gpu_window
fi

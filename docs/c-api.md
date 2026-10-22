# Using brightkiln from C (and other languages)

The core of brightkiln is a Rust library with a plain C interface, so any language that can call C can use
it. `include/brightkiln.h` is generated from the source and checked by the test suite, so it always matches
the library. This page explains the conventions; the header has every function with its documentation.

## Building and linking

```
cargo build --release                  # add --features gpu for the GPU functions
cc -Iinclude my_program.c -Ltarget/release -lbrightkiln -o my_program
LD_LIBRARY_PATH=target/release ./my_program      # DYLD_LIBRARY_PATH on macOS
```

The GPU and window functions sit behind `#if defined(BK_GPU)` and `#if defined(BK_WINDOW)`. Compile with
`-DBK_GPU` (and `-DBK_WINDOW` for windows) to see them, against a library built with the matching features.

## Conventions

- **Naming.** Functions start with `bk_`; types are opaque handles named `Bk...` (`BkSurface`, `BkFont`,
  `BkDisplay`, `BkGpuCanvas`, ...).
- **Colours** are packed as `0xRRGGBBAA` in a `uint32_t`.
- **Status codes.** Most functions return `BK_OK` (0) or a negative `BK_ERR_*` code: `BK_ERR_NULL` (a null
  handle), `BK_ERR_PANIC`, `BK_ERR_DISPLAY`, `BK_ERR_INVALID` (a bad argument), `BK_ERR_DECODE` and
  `BK_ERR_GPU`. After a failure, `bk_last_error_message` copies a human-readable explanation into your buffer.
- **Constructors return a handle or `NULL`** (for example `bk_surface_new`); check for `NULL`.
- **Ownership.** You own what a constructor returns and release it with the matching `*_free` or `*_close`.
  Buffers the library allocates (such as encoded PNG data) are released with `bk_buffer_free`, never with
  `free`. A window's canvas belongs to the window: do not free it.
- **Safety.** Every function checks for null handles and bad sizes, never crashes on out-of-range coordinates,
  and never lets a panic cross into your code.
- **Threads.** Windows must be used from the main thread, and only one window can exist at a time.

## A first program

```c
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkSurface *s = bk_surface_new(64, 64);
  if (!s) return 1;
  bk_surface_fill(s, 0x102030ffu);                       /* 0xRRGGBBAA */
  if (bk_draw_circle(s, 32, 32, 10, 0xf0aa3cffu) != BK_OK) return 2;

  uint32_t px = 0;
  bk_surface_get_pixel(s, 32, 32, &px);
  printf("centre pixel: %08x\n", px);                    /* f0aa3cff */

  uint8_t *png = NULL;
  size_t len = 0;
  if (bk_surface_encode_png(s, &png, &len) != BK_OK) return 3;
  printf("encoded %zu bytes of PNG\n", len);
  bk_buffer_free(png, len);                              /* released by the library, not free() */

  bk_surface_free(s);
  return px == 0xf0aa3cffu ? 0 : 4;
}
```

## Callback main loops

Windows run their main loop through function pointers, so frames keep coming while the OS is busy with the
window:

```
int32_t on_event(void *user, const BkInputEvent *event);   /* return 0 to stop, nonzero to continue */
int32_t on_frame(void *user, BkGpuWindow *window);         /* draw on the window's canvas; return 0 to stop */
bk_gpu_window_run(window, on_event, on_frame, user_data, 0 /* fps: 0 = display refresh */);
```

`bk_display_run` does the same for the software window. The frame callback must not call the flip function:
the loop presents the frame itself.

## Complete examples

These are compiled and run by the test suite on every change:

- `tests/c/abi_smoke.c`: surfaces, drawing, PNG encode/decode.
- `tests/c/gpu_smoke.c`: the GPU context, canvas and read-back.
- `tests/c/run_smoke.c`: callback main loops for both windows, including a resize while running.

The Python package (`python/brightkiln/`) is itself a small, complete example of wrapping this interface with
`ctypes`.

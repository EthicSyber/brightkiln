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

## Input

Events arrive as a `BkInputEvent` from `bk_display_poll` / `bk_gpu_window_poll` or in the callbacks below. Its `kind`
is one of the `BK_EV_*` values and says which of the fields mean something: key events carry `a` (the key code, a
`BK_K_*` value), `b` (the platform scancode, -1 if there is none; 0 is a real code), `c` (1 for an auto-repeat) and `text`; mouse events carry positions and
buttons; wheel events carry `fx` and `fy` in lines; `text` holds typed characters (`BK_EV_TEXTINPUT`) or a dropped
file's path (`BK_EV_DROPFILE`), as zero-terminated UTF-8 of at most `BK_TEXT_CAP - 1` bytes. `mods` is a mask of
`BK_MOD_SHIFT`, `BK_MOD_CTRL`, `BK_MOD_ALT` and `BK_MOD_SUPER`. The comment on `BkInputEvent` in the header lists
every field for every kind.

You can also ask for the current state instead of watching events:

```
int32_t bk_display_key_down(const BkDisplay *d, int32_t key);                          /* 1 held, 0 not */
size_t  bk_display_pressed_keys(const BkDisplay *d, int32_t *out, size_t cap);         /* the keys held; returns how many */
int32_t bk_display_pointer_state(const BkDisplay *d, BkPointerState *out);             /* pointer, buttons, mods, focus */
int32_t bk_display_set_key_repeat(BkDisplay *d, int32_t enabled);
int32_t bk_display_set_cursor_visible(const BkDisplay *d, int32_t visible);
int32_t bk_display_set_cursor_grab(const BkDisplay *d, uint32_t mode);                 /* 0 free, 1 confined, 2 locked */
```

Every one of these has a `bk_gpu_window_` twin for the GPU window. The state answers as of the last event you were
given, so poll events every frame. When the window loses the focus every key and button counts as released.

Keys have one table: `bk_key_count()` and `bk_key_info()` list every key with its code, its constant's name and a
readable name, which is how the Python constants are generated.

## Timers

A `BkTimers` scheduler holds no function pointers: you add a timer and get an id, and ask which ids are due. Keep your own
table of what each id means. That keeps the interface the same in every language.

```
BkTimers *t = bk_timers_new(0);                       /* 0: real time; nonzero: a manual clock (see bk_timers_advance) */
uint32_t blink, spawn;
bk_timers_add(t, 500, 500, &blink);                   /* first in 500 ms, then every 500 ms */
bk_timers_add(t, 2000, 0, &spawn);                    /* once, in 2000 ms (repeat 0 = one-shot) */

uint32_t due[16];
size_t n = bk_timers_poll(t, due, 16);                /* in your loop: the ids that are due now, earliest first */
for (size_t i = 0; i < n; i++) { /* ... what each id means is up to you ... */ }
bk_timers_free(t);
```

A repeating timer that fell behind is reported once and keeps its rhythm (missed ticks are skipped). `bk_timers_cancel`,
`bk_timers_is_active`, `bk_timers_count`, `bk_timers_clear`, `bk_timers_now` and `bk_timers_next_due` (how long your loop may
sleep) complete the set. `bk_timers_advance` moves a manual clock, which is how the tests run timers exactly and instantly.
A scheduler is not thread-safe: use one from one thread.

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

## Not in the C API yet

Audio (decoding, buffers, synthesis, analysis) is a Rust API for now: see [the audio guide](audio.md). It gets `bk_audio_*`
functions once effects exist and sound output covers more platforms, so the C interface is added once, for the whole of audio. There is no
gamepad support yet either.

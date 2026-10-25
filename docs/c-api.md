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
  `BK_ERR_GPU`, and for audio `BK_ERR_HANDLE` (a freed or wrong-kind handle), `BK_ERR_DEVICE` (the sound card) and
  `BK_ERR_IO` (a file). After a failure, `bk_last_error_message` copies a human-readable explanation into your buffer.
- **Constructors return a handle or `NULL`** (for example `bk_surface_new`); check for `NULL`.
- **Ownership.** You own what a constructor returns and release it with the matching `*_free` or `*_close`.
  Buffers the library allocates (such as encoded PNG data) are released with `bk_buffer_free`, never with
  `free`. A window's canvas belongs to the window: do not free it.
- **Safety.** Every function checks for null handles and bad sizes, never crashes on out-of-range coordinates,
  and never lets a panic cross into your code.
- **Threads.** Windows must be used from the main thread, and only one window can exist at a time. Audio handles can be
  used from any thread (see [Audio](#audio)). The message of `bk_last_error_message` belongs to the calling thread.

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

## Audio

Define `BK_AUDIO` before including `brightkiln.h` to see these declarations (the library has them when it is built with the
`audio` feature, which is on by default). What each part does is explained in [the audio guide](audio.md); the example there
is compiled and run by the tests.

- **Five handle types:** `BkAudioBuffer`, `BkMixer`, `BkSoundboard`, `BkAudioOutput` and `BkAudioStream`. They are made
  by functions that write the new handle through their last argument and return a status, and freed with
  `bk_audio_buffer_free`, `bk_mixer_free`, `bk_soundboard_free`, `bk_audio_output_free` and `bk_audio_stream_free`.
- **Handles are checked.** An audio handle is not an address but a number the library looks up, and numbers are never
  reused. Using a freed handle, freeing one twice, or passing a mixer where a buffer belongs gives `BK_ERR_HANDLE` and a
  message saying which; it never touches freed memory. Freeing `NULL` does nothing.
- **Any thread.** Each call locks the object it works on, so one mixer can be played on one thread and rendered on another.
  A call never holds two locks of the same kind, so calls cannot deadlock each other. Freeing a handle while another thread
  is in the middle of a call with it is safe: that call finishes, and later calls get `BK_ERR_HANDLE`.
- **Ids.** Sounds, voices and effects are `uint64_t` ids, never 0; buses are `uint32_t` numbers (`BK_BUS_MASTER` is 0). An id
  that refers to nothing any more (a finished voice, an unloaded sound) is harmless: functions that look one up return 1
  for found and 0 for not found, and actions on it do nothing.
- **Structures** are filled with defaults first: `bk_play_options_default`, `bk_effect_default` (or `bk_effect_flanger`)
  and `bk_pad_default`; then change the fields you need. `BkEffect` holds the fields of every kind of effect, and `kind`
  says which are used. `BkPad`'s strings are zero-terminated UTF-8 in fixed arrays.
- **Text out** (a bus's name, a soundboard's problems) is written like `bk_last_error_message`: not zero-terminated, with the
  full length returned. **Bytes out** (WAV files, layout JSON) are released with `bk_buffer_free`.
- **An output's mixer.** `bk_audio_output_mixer` gives a `BkMixer` for the mixer the output plays; every `bk_mixer_*` call
  on it changes what you hear. Keep those calls short: while one runs, the audio thread's next block is silent.
  `bk_mixer_load` converts the sound before it takes the mixer. The mixer handle stays usable after the output is freed.
- **Streams.** `bk_audio_stream_open` (a path) or `bk_audio_stream_open_memory` (bytes, copied) reads only a file's
  headers. Until it is played, a `BkAudioStream` is a decoder: `bk_audio_stream_read` fills your array with the next
  frames (exactly the samples `bk_audio_decode` gives) and `bk_audio_stream_seek` goes to any frame.
  `bk_mixer_play_stream(mixer, stream, play_options, stream_options, &voice)` hands it to a voice (fill `BkStreamOptions`
  with `bk_stream_options_default`: half a second read ahead by a reader thread, or `BK_STREAM_READ_MANUAL` and call
  `bk_audio_stream_pump` yourself). It reads the start of the stream before it takes the mixer. Options it refuses leave
  the stream a decoder; a stream plays once. From then on `bk_audio_stream_status` fills a `BkStreamStatus` (state,
  read-ahead, underruns, whether it reached the end or an error) and `bk_audio_stream_error` gives the message.
  `bk_mixer_seek` moves any voice, a stream's included. Freeing the stream handle leaves its voice playing.
- `bk_audio_live_handles` counts the audio handles that are alive, for finding leaks.

## Complete examples

These are compiled and run by the test suite on every change:

- `tests/c/abi_smoke.c`: surfaces, drawing, PNG encode/decode.
- `tests/c/gpu_smoke.c`: the GPU context, canvas and read-back.
- `tests/c/run_smoke.c`: callback main loops for both windows, including a resize while running.
- `tests/c/audio_smoke.c`: synthesis checked against libm, a WAV file read by hand (and streamed: every sample checked),
  a stream voice against the same file loaded, a mixer with a bus and an effect, a soundboard, a silent output, and misuse
  (double frees, wrong-kind handles, one mixer from four threads).

The Python package (`python/brightkiln/`) is itself a small, complete example of wrapping this interface with
`ctypes`.

## Not in the C API yet

Gamepads.

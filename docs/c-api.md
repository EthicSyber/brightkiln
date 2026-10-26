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
  `BK_ERR_GPU`, and for audio, gamepads and actions `BK_ERR_HANDLE` (a freed or wrong-kind handle), `BK_ERR_DEVICE` (the sound
  card), `BK_ERR_IO` (a file) and `BK_ERR_UNSUPPORTED` (a device that cannot do that, such as a pad that cannot
  rumble). After a failure, `bk_last_error_message` copies a human-readable explanation into your buffer.
- **Constructors return a handle or `NULL`** (for example `bk_surface_new`); check for `NULL`.
- **Ownership.** You own what a constructor returns and release it with the matching `*_free` or `*_close`.
  Buffers the library allocates (such as encoded PNG data) are released with `bk_buffer_free`, never with
  `free`. A window's canvas belongs to the window: do not free it.
- **Safety.** Every function checks for null handles and bad sizes, never crashes on out-of-range coordinates,
  and never lets a panic cross into your code.
- **Threads.** Windows must be used from the main thread, and only one window can exist at a time. Audio, gamepad and
  actions handles can be used from any thread (see [Audio](#audio)). The message of `bk_last_error_message` belongs to the calling thread.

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

## Gamepads

Game-style polling from C, with no window needed. `bk_gamepads_new` sees the system's pads (IOKit HID on macOS, evdev on Linux, XInput on Windows) plus virtual
ones; `bk_gamepads_new_virtual_only` sees only virtual ones. Each frame, call `bk_gamepads_update`, then take the events
with `bk_gamepads_poll_event` until it returns 0; then ask for the state. The state changes as events are taken, so it
always agrees with the events seen, and a loop that only polls must still take them.

```c
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkGamepads *pads = NULL;
  if (bk_gamepads_new_virtual_only(&pads) != BK_OK) return 1;
  uint64_t bot = 0;                                   /* a pad the program plays */
  bk_gamepads_add_virtual(pads, "bot", 3, BK_PAD_KIND_XBOX, &bot);
  bk_gamepads_virtual_button(pads, bot, BK_PAD_BUTTON_SOUTH, 1);
  bk_gamepads_virtual_axis(pads, bot, BK_PAD_AXIS_LEFTY, -1.0f);  /* full up: y is positive down */

  uint32_t player = 0;
  bk_gamepads_update(pads);                           /* once a frame */
  BkGamepadEvent e;
  while (bk_gamepads_poll_event(pads, &e) == 1) {
    if (e.kind == BK_PAD_EV_ADDED) {
      BkGamepadInfo info;
      bk_gamepads_info(pads, e.pad, &info);
      printf("player %d: %s\n", e.control + 1, (const char *)info.name);  /* control = slot */
      player = e.pad;
    }
  }
  float y = 0;
  bk_gamepads_axis(pads, player, BK_PAD_AXIS_LEFTY, &y);
  int jump = bk_gamepads_button_down(pads, player, BK_PAD_BUTTON_SOUTH);
  printf("jump %d, left stick y %.1f\n", jump, y);
  bk_gamepads_free(pads);
  return jump == 1 && y == -1.0f ? 0 : 2;
}
```

- **The standard layout.** Buttons are `BK_PAD_BUTTON_*`, named by position (`BK_PAD_BUTTON_SOUTH` is the bottom face
  button, whatever its label); axes are `BK_PAD_AXIS_*`: sticks -1 to 1 with *y* positive down, triggers 0 to 1. Each
  device's raw controls stay readable with `bk_gamepads_raw_button`, `bk_gamepads_raw_axis` and `bk_gamepads_raw_hat`
  (`BK_PAD_HAT_*` bits); `BkGamepadInfo` says how many it has.
- **Events** (`BkGamepadEvent`): `kind` is `BK_PAD_EV_ADDED` (`control` = the slot), `BK_PAD_EV_REMOVED`,
  `BK_PAD_EV_BUTTONDOWN`/`UP` (`control` = the button) or `BK_PAD_EV_AXIS` (`control` = the axis, `value` after the
  deadzone). A press and release between two updates both show; axis events are coalesced to one per axis per update.
  Before a pad's `BK_PAD_EV_REMOVED`, its held buttons are released and its moved axes return to 0, with events. At most
  `BK_PAD_QUEUE_CAP` events wait; `bk_gamepads_queue` says how many wait and how many were skipped (they still count
  toward the state).
- **Pads** are named by a `uint32_t` id from 1, never reused; `bk_gamepads_pads` lists them. A pad's slot is the lowest
  number from 0 not taken by another connected pad ("player 1" is slot 0). The state of a pad that is not connected is
  at rest (buttons up, axes 0), not an error, so a game loop needs no checks; the "is it there" functions
  (`bk_gamepads_info`, `bk_gamepads_raw_*`, `bk_gamepads_deadzone`) return 1 or 0.
- **Deadzones** are per pad: `bk_gamepads_set_deadzone(pads, pad, stick, trigger)`, radial for sticks
  (`BK_PAD_DEFAULT_STICK_DEADZONE`, 0.15; triggers `BK_PAD_DEFAULT_TRIGGER_DEADZONE`, 0.05).
- **Rumble.** `bk_gamepads_rumble(pads, pad, low, high, ms)` returns `BK_ERR_UNSUPPORTED` for a pad that cannot rumble
  (on macOS, any but the Xbox Wireless Controller; on Linux, one without force feedback or whose device node is not
  writable). On Windows the motors are stopped by `bk_gamepads_update` when the time is up, so keep calling it; on
  macOS rumbles longer than 2.55 s are sent again by it.
- **Mappings.** `bk_gamepads_add_mappings(pads, text, len, &count)` reads a mapping text (brightkiln's own format, in
  the [Python reference](reference.md#mapping-text)) to fix or add pads' mappings, at once for connected pads and later
  for new ones; a wrong text is `BK_ERR_INVALID`, its line named in the message, and changes nothing.
  `bk_gamepads_mapping(pads, pad, buf, cap, &len)` writes a pad's current mapping in that form (like
  `bk_last_error_message`: not zero-terminated, full length in `len`).
- **System backends.** macOS: IOKit HID. Linux: evdev (`/dev/input/event*`, no extra library). Windows: XInput (four
  slots; no names, USB ids or Guide button from it). See the Python reference for what each knows about pads.
- **Virtual pads** (`bk_gamepads_add_virtual`) are named by a `uint64_t` handle of their own, and behave exactly like
  real ones: `bk_gamepads_virtual_button`, `bk_gamepads_virtual_axis`, `bk_gamepads_remove_virtual`, and
  `bk_gamepads_virtual_rumble` to see what rumble a program asked for. Their controls are the standard ones.
- **Handles** follow the audio rules: checked numbers, never reused (a freed or wrong-kind handle is `BK_ERR_HANDLE`),
  usable from any thread (each call locks the handle). `bk_gamepads_live_handles` counts the live ones.

## Input actions

Named actions that a game reads instead of raw input, as in the [Python reference](reference.md#actions): button
actions (down, pressed, released) and axis actions (-1 to 1), each bound to keys, mouse buttons and gamepad controls,
rebindable at run time and saved as text. A `BkActions` needs no window or gamepad handle of its own: you give it
input. Each frame, pass it every event (`bk_actions_handle_event` for a `BkInputEvent` from either kind of window or
either loop, `bk_actions_handle_pad` for each `BkGamepadEvent`, `bk_actions_handle_input` for input from anywhere
else), call `bk_actions_update` once, then read.

```c
#include <stdio.h>
#include <string.h>
#include "brightkiln.h"

int main(void) {
  BkActions *a = NULL;
  if (bk_actions_new(&a) != BK_OK) return 1;
  const char *text = "axis move_x (deadzone 0.1) = keys left right, pad left_x\n"
                     "button jump = key space, pad south\n";
  if (bk_actions_load(a, text, strlen(text)) != BK_OK) return 2;
  uint32_t move_x = 0, jump = 0, fire = 0;
  bk_actions_id(a, "move_x", 6, &move_x);
  bk_actions_id(a, "jump", 4, &jump);
  bk_actions_add_button(a, "fire", 4, &fire);
  bk_actions_bind(a, fire, "mouse left", 10);

  /* One frame: the input (made up here), one update, then the reads. */
  bk_actions_handle_input(a, BK_ACTION_INPUT_KEY, 0, BK_K_RIGHT, 1.0f);
  bk_actions_handle_input(a, BK_ACTION_INPUT_KEY, 0, BK_K_SPACE, 1.0f);
  bk_actions_handle_input(a, BK_ACTION_INPUT_KEY, 0, BK_K_SPACE, 0.0f);  /* a tap inside one frame */
  bk_actions_update(a);
  float x = 0;
  bk_actions_value(a, move_x, &x);
  int pressed = bk_actions_pressed(a, jump), down = bk_actions_down(a, jump);
  printf("move_x %.1f, jump pressed %d, down %d\n", x, pressed, down);

  /* Rebinding: listen for the next input, which suits the action: a stick is the whole axis for move_x. */
  BkGamepads *pads = NULL;
  uint64_t pad = 0;
  bk_gamepads_new_virtual_only(&pads);
  bk_gamepads_add_virtual(pads, "pad", 3, BK_PAD_KIND_XBOX, &pad);
  bk_actions_listen_for(a, move_x);
  bk_gamepads_virtual_axis(pads, pad, BK_PAD_AXIS_RIGHTX, 0.9f);
  bk_gamepads_update(pads);
  BkGamepadEvent e;
  while (bk_gamepads_poll_event(pads, &e) == 1) bk_actions_handle_pad(a, &e);
  char heard[64], label[64];
  size_t heard_len = 0, label_len = 0, clashes = 0;
  if (bk_actions_take_listened(a, (uint8_t *)heard, sizeof heard, &heard_len) != 1) return 3;
  bk_actions_conflicts(a, heard, heard_len, NULL, 0, &clashes);           /* who uses it already: nobody */
  bk_actions_bind(a, move_x, heard, heard_len);
  bk_actions_label(heard, heard_len, BK_PAD_KIND_XBOX, (uint8_t *)label, sizeof label, &label_len);
  printf("heard \"%.*s\" (shown as %.*s), %zu clashes\n", (int)heard_len, heard, (int)label_len, label, clashes);

  /* Save the bindings; a wrong text is refused whole, with the line in the message. */
  char saved[512];
  size_t saved_len = 0;
  bk_actions_save(a, (uint8_t *)saved, sizeof saved, &saved_len);
  printf("%.*s", (int)saved_len, saved);
  int bad = bk_actions_load(a, "button jump = key spcae", 23);
  char msg[256];
  size_t msg_len = bk_last_error_message((uint8_t *)msg, sizeof msg);
  printf("%.*s\n", (int)(msg_len < sizeof msg ? msg_len : sizeof msg), msg);

  bk_gamepads_free(pads);
  bk_actions_free(a);
  int ok = x == 1.0f && pressed == 1 && down == 0 && clashes == 0 &&
           heard_len == 11 && memcmp(heard, "pad right_x", 11) == 0 && bad == BK_ERR_INVALID;
  return ok ? 0 : 4;
}
```

- **Actions** are named by a `uint32_t` id, from 0 in the order they were added (`bk_actions_add_button`,
  `bk_actions_add_axis`, or `bk_actions_load` for actions it does not know yet); `bk_actions_id` finds one by name,
  and `bk_actions_count`, `bk_actions_name` and `bk_actions_kind` (`BK_ACTION_KIND_*`) list them. An id that names no
  action is `BK_ERR_INVALID`.
- **Bindings are text**, one at a time: `bk_actions_bind`, `bk_actions_unbind` (1 if it was there),
  `bk_actions_clear_bindings`, and `bk_actions_binding_count` / `bk_actions_binding` to list them. The spelling
  (`"key space"`, `"mouse left"`, `"pad left_y-"`, `"keys a d"`, `"pads dpad_left dpad_right"`) is the one save files
  use, described with every name in the [bindings text](reference.md#bindings-text) section of the reference, so C,
  Python and saved files agree. Names are passed with their length and need no terminating zero.
- **Reads** answer as of the last `bk_actions_update`: `bk_actions_down`, `bk_actions_pressed`,
  `bk_actions_released` (1 or 0), `bk_actions_value` and `bk_actions_vector`. How buttons, axes, deadzones
  (`bk_actions_set_deadzone`), thresholds (`bk_actions_set_threshold`), pads, focus loss and binding changes behave is
  in [How actions behave](reference.md#how-actions-behave); it is the same library underneath.
- **Raw input** for `bk_actions_handle_input(a, kind, pad, code, value)`: `BK_ACTION_INPUT_KEY` (`code` a `BK_K_*`,
  down if `value` is not 0), `BK_ACTION_INPUT_MOUSE` (`code` 1 to 5), `BK_ACTION_INPUT_PAD_BUTTON` (`code` a
  `BK_PAD_BUTTON_*`), `BK_ACTION_INPUT_PAD_AXIS` (`code` a `BK_PAD_AXIS_*`, `value` its new position),
  `BK_ACTION_INPUT_PAD_ADDED`, `BK_ACTION_INPUT_PAD_REMOVED` (releases what that pad held) and
  `BK_ACTION_INPUT_FOCUS_LOST` (releases every key and mouse button). This is the way in from another windowing
  library or a replay. `bk_actions_handle_event` is behind `BK_WINDOW`, like the windows.
- **Players.** `bk_actions_set_pad(a, pad)` limits a set to one pad id (0, the default, means every pad; pad ids
  start at 1), so each player can have their own set: feed every set every event. `bk_actions_pad` gives it back and
  `bk_actions_pad_lost` is 1 once that pad has gone away; no other pad takes its place, and a pad that comes back has
  a new id to assign. **Chords** need nothing new: they are bindings text (`"key ctrl+s"`, `"mouse shift+left"`),
  and the modifiers come from the key events you already feed. See Players and Chords in
  [How actions behave](reference.md#how-actions-behave).
- **Controls screens.** `bk_actions_listen` / `bk_actions_listen_for(a, id)` wait for the next fresh input,
  `bk_actions_listening` says whether they still are, `bk_actions_take_listened` gives what was heard (once) and
  `bk_actions_cancel_listen` gives up. `bk_actions_conflicts` lists the ids already using an input (call it with
  `cap` 0 to ask how many). `bk_actions_label(binding, len, pad_kind, ...)` gives the text to show a player (UTF-8,
  such as "Left Stick ←" or "Cross"), and needs no handle. `bk_actions_save` and `bk_actions_load` keep the bindings as
  text; a wrong text is `BK_ERR_INVALID`, names its line in the message, and changes nothing.
- **Text out** (`bk_actions_name`, `bk_actions_binding`, `bk_actions_save`, `bk_actions_take_listened`,
  `bk_actions_label`) is written like `bk_gamepads_mapping`: no terminating zero, cut to `cap` bytes, its full length
  in `*len`, so a call with `cap` 0 asks for the length. A binding's text is never longer than 64 bytes.
- **Handles** follow the gamepad rules: checked numbers, never reused (a freed handle is `BK_ERR_HANDLE`), usable from
  any thread (each call locks the handle). `bk_actions_live_handles` counts the live ones.

## Sprites and clipping

`bk_surface_blit_ex` draws an image, or part of it, scaled, rotated (degrees, clockwise on screen), flipped and
faded about a pivot; `bk_gpu_canvas_blit_ex` takes the same `BkBlitOptions` and draws the same pixels on a GPU
canvas. Start from `bk_blit_options_init` (or pass `NULL` for the defaults, which give a plain blit), then set what
you need: `area_*` with the `BK_BLIT_AREA` flag, `pivot_x`/`pivot_y` (in the drawn part's pixels; the point placed
at the position), `scale_x`/`scale_y`, `angle`, `BK_BLIT_FLIP_X`/`BK_BLIT_FLIP_Y`, `alpha`. Scales outside
`BK_MIN_SCALE`..`BK_MAX_SCALE` and positions or pivots beyond `BK_MAX_COORD` draw nothing; unknown flag bits are
`BK_ERR_INVALID`.

A clip rectangle limits all drawing, fills and clears included: `bk_surface_set_clip`, `bk_surface_reset_clip`,
`bk_surface_clip`, and `bk_gpu_canvas_set_clip`, `bk_gpu_canvas_reset_clip`, `bk_gpu_canvas_clip`.

```c
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkSurface *sprite = bk_surface_new(8, 4), *screen = bk_surface_new(64, 64);
  if (!sprite || !screen) return 1;
  bk_surface_fill(sprite, 0xf0aa3cffu);

  BkBlitOptions o;
  bk_blit_options_init(&o);
  o.pivot_x = 4.0f;                                     /* turn about the centre */
  o.pivot_y = 2.0f;
  o.scale_x = o.scale_y = 3.0f;
  o.angle = 90.0f;                                      /* a quarter turn clockwise */
  o.flags = BK_BLIT_FLIP_X;

  bk_surface_set_clip(screen, 0, 0, 64, 32);            /* only the top half can be drawn on */
  if (bk_surface_blit_ex(screen, sprite, 32.0f, 32.0f, &o) != BK_OK) return 2;
  bk_surface_reset_clip(screen);

  uint32_t above = 0, below = 0;
  bk_surface_get_pixel(screen, 32, 25, &above);        /* inside the turned sprite, inside the clip */
  bk_surface_get_pixel(screen, 32, 40, &below);        /* inside the turned sprite, outside the clip */
  printf("%08x %08x\n", above, below);                  /* f0aa3cff 00000000 */
  bk_surface_free(sprite);
  bk_surface_free(screen);
  return above == 0xf0aa3cffu && below == 0 ? 0 : 3;
}
```

### Sheets, animations and render to texture

`bk_sprite_sheet_init` fills a `BkSpriteSheet` with the grid of equal frames that fits on an image (with a margin
round the edges and spacing between frames, 0 for none); `bk_sprite_sheet_frame` gives frame `n`'s rectangle (left
to right, then top to bottom), ready for `area_*`. A `BkAnimation` is a sequence of frame numbers, each shown for
its own time: `bk_animation_new(frames, seconds, n, BK_ANIM_LOOP)` (or `BK_ANIM_ONCE`, `BK_ANIM_PINGPONG`), then
`bk_animation_update` with the seconds that passed and `bk_animation_frame` for the frame to draw;
`bk_animation_finished`, `bk_animation_step`, `bk_animation_time` and `bk_animation_set_time` do the rest. Free it
with `bk_animation_free`. Time is kept in whole microseconds, so the same updates always give the same frames.

```c
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkSpriteSheet sheet;
  if (bk_sprite_sheet_init(&sheet, 128, 32, 32, 32, 0, 0) != BK_OK) return 1;   /* four 32 x 32 frames */
  uint32_t frames[4] = {0, 1, 2, 3};
  double seconds[4] = {0.125, 0.125, 0.125, 0.125};
  BkAnimation *walk = bk_animation_new(frames, seconds, 4, BK_ANIM_LOOP);
  if (!walk) return 2;
  bk_animation_update(walk, 0.3);                                  /* 0.3 s in: the third frame */

  BkBlitOptions o;
  bk_blit_options_init(&o);
  o.flags = BK_BLIT_AREA;
  bk_sprite_sheet_frame(&sheet, bk_animation_frame(walk), &o.area_x, &o.area_y, &o.area_w, &o.area_h);
  printf("frame %u at x=%d\n", bk_animation_frame(walk), o.area_x);   /* frame 2 at x=64 */
  int ok = bk_animation_frame(walk) == 2 && o.area_x == 64;
  bk_animation_free(walk);
  return ok ? 0 : 3;
}
```

On the GPU, `bk_gpu_canvas_to_image` copies a canvas, as it is now, into a new `BkGpuImage` without leaving the GPU
(render to texture): draw something once, then blit it scaled, turned or faded like any image, even onto the same
canvas. For a window, make the offscreen canvas on `bk_gpu_window_context(window)` (a new context handle; free it
with `bk_gpu_context_free`) so its images can be drawn on the window's canvas.

## Collision

Shapes are plain values: a `BkCollideShape` holds a kind (`BK_COLLIDE_RECT`, `BK_COLLIDE_CIRCLE`,
`BK_COLLIDE_POLYGON` or `BK_COLLIDE_SEGMENT`), a point count, a radius and up to `BK_COLLIDE_MAX_POLYGON_POINTS`
points. Fill one with a builder (`bk_collide_rect`, `_circle`, `_segment`, `_polygon`, `_rotated_rect`, `_regular`),
which checks it; a shape you fill by hand is checked on every call that takes it (`bk_collide_check` asks first).
Coordinates are `float` screen coordinates with y down, angles degrees clockwise on screen. Every shape includes its
edge, so shapes that only touch overlap with depth 0.

Calls that answer yes or no (`bk_collide_contact`, `_overlaps`, `_raycast`, `_cast`, `_contains_point`, and the grid's
`_raycast`, `_cast`, `_set_shape`, `_translate`, `_remove`, `_get`, `_user_data`, `_set_user_data`, `_layers`,
`_set_layers`) return 1 or 0, and
fill their out-parameters only on 1; any other failure is a negative `BK_ERR_*`:

| Return | Means |
| --- | --- |
| `1` / `0` | yes / no (an id the grid does not hold is a no, not an error) |
| `BK_ERR_NULL` | a pointer that must not be null was |
| `BK_ERR_INVALID` | a bad shape (NaN, negative radius, a polygon that is not strictly convex, a bad count or kind) or argument |
| `BK_ERR_HANDLE` | a `BkCollideGrid` that was freed (handles are never reused) |

Lists follow one pattern: `(array, cap, *count)`. At most `cap` items are written and `*count` is set to how many
there are, which may be more than `cap`; call again with a bigger array, or first with `cap` 0 (and a null array) to
size it. Every list comes back sorted by id. Ids are `uint32_t` counting up from 1, never reused (even after
`bk_collide_grid_clear`); 0 is never an id, so `ignore = 0` passes nothing through.

Each shape is on layers (a bit set, `BK_COLLIDE_DEFAULT_LAYER` at first) and collides with the layers in its mask
(`BK_COLLIDE_ALL_LAYERS` at first); `bk_collide_grid_set_layers(grid, id, layer, mask)` changes both. Pairs and
contacts list two shapes only when each one's mask holds a layer of the other. Queries, casts and slides take `ignore`
and then `mask`: only shapes on a layer in `mask` are looked at, and when `ignore` names a shape, its own mask applies
too. Pass `BK_COLLIDE_ALL_LAYERS` to look at every layer.

A character moves with `bk_collide_grid_move_and_slide`: the grid is not changed, so move the character's own shape
with `bk_collide_grid_translate` by the result's `delta`, and pass its id as `ignore`. `NULL` options mean the
defaults (`bk_collide_slide_defaults`: up `(0, -1)`, 4 sweeps, a 0.01 skin, floors up to 45 degrees).
`bk_collide_clip` takes the hits and a velocity and removes what pushes into them, so standing builds up no falling
speed.

```c
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkCollideGrid *world = NULL;
  if (bk_collide_grid_new(64.0f, &world) != BK_OK) return 1;
  BkCollideShape floor_shape, wall, box;
  bk_collide_rect(0.0f, 400.0f, 800.0f, 40.0f, &floor_shape);
  bk_collide_rect(300.0f, 300.0f, 20.0f, 100.0f, &wall);
  bk_collide_rect(100.0f, 300.0f, 24.0f, 36.0f, &box);
  uint32_t floor_id = 0, wall_id = 0, box_id = 0;
  bk_collide_grid_insert(world, &floor_shape, 0, &floor_id);
  bk_collide_grid_insert(world, &wall, 0, &wall_id);
  bk_collide_grid_insert(world, &box, 0, &box_id);

  /* Two seconds at 60 steps a second: fall, land, walk right into the wall. */
  BkVec2 v = {150.0f, 0.0f};
  BkSlideResult r;
  BkSlideHit hits[8];
  size_t n = 0;
  for (int step = 0; step < 120; step++) {
    v.y += 1500.0f / 60.0f;                                  /* gravity */
    bk_collide_grid_get(world, box_id, &box);
    BkVec2 motion = {v.x / 60.0f, v.y / 60.0f};
    if (bk_collide_grid_move_and_slide(world, &box, motion, NULL, box_id, BK_COLLIDE_ALL_LAYERS, &r, hits, 8, &n) != BK_OK) return 2;
    bk_collide_grid_translate(world, box_id, r.delta);
    bk_collide_clip(hits, n < 8 ? n : 8, v, &v);              /* standing stops the fall, the wall stops the walk, so
                                                               the last steps go nowhere and hit only the floor */
  }
  BkVec2 at;
  bk_collide_grid_get(world, box_id, &box);
  bk_collide_center(&box, &at);
  printf("box at (%.2f, %.2f), floor %u, wall %u\n", at.x, at.y, r.on_floor, r.on_wall);   /* (287.99, 382.00), floor 1, wall 0 */

  /* What does a ray from above the floor, going right, meet first? The wall, at x = 300. */
  uint32_t id = 0;
  BkCollideRayHit hit;
  int found = bk_collide_grid_raycast(world, (BkVec2){0.0f, 350.0f}, (BkVec2){800.0f, 350.0f}, box_id, BK_COLLIDE_ALL_LAYERS, &id, &hit);
  printf("ray: %d, shape %u at x = %.1f\n", found, id, hit.point.x);

  /* Which shapes touch the box? Ask for the count first, then the ids. */
  size_t count = 0;
  bk_collide_grid_query_shape(world, &box, box_id, BK_COLLIDE_ALL_LAYERS, NULL, 0, &count);
  uint32_t ids[4] = {0};
  bk_collide_grid_query_shape(world, &box, box_id, BK_COLLIDE_ALL_LAYERS, ids, 4, &count);
  printf("%zu shapes overlap the box\n", count);              /* 0: the slide keeps a skin's width away */

  int ok = r.on_floor && at.y > 381.9f && at.y < 382.0f && at.x > 287.9f && at.x < 288.0f && found == 1 &&
           id == wall_id && hit.point.x == 300.0f && count == 0 && floor_id == 1;
  bk_collide_grid_free(world);
  return ok ? 0 : 3;
}
```

`tests/c/collide_smoke.c` goes through every call, misuse included.

### Rigid bodies: the physics world

A `BkPhysicsWorld` is a grid of bodies with physics on top, stepped at a fixed rate; bodies do not rotate. It follows
the grid's handle rules (`bk_physics_world_new(cell_size, &w)`, `bk_physics_world_free`, `BK_ERR_HANDLE` once
freed, every call locks, so one world may be used from several threads). A body is `BK_BODY_STATIC` (level geometry,
never moves), `BK_BODY_KINEMATIC` (moves only by its velocity; pushes dynamic bodies, is never pushed back) or
`BK_BODY_DYNAMIC` (falls, bounces, is pushed). Its id is a `uint32_t` from 1, never reused, and is also its shape's id
in the world's grid; its position is its shape's center.

Describe a body in a `BkBodyDef`: `bk_body_def_defaults(&def, kind, &shape)` fills in velocity 0, mass 0 (for a
dynamic body: density times the shape's area), density 1, restitution 0, friction 0.5, gravity scale 1, layer
`BK_COLLIDE_DEFAULT_LAYER`, mask `BK_COLLIDE_ALL_LAYERS`, not a sensor and user data 0; change what you need and pass
it to `bk_physics_world_add(w, &def, &id)`. A sensor (`def.sensor = 1`) reports overlaps and pushes nothing.

The world's settings are a `BkPhysicsSettings` (`gravity` (0, 980), `fixed_step` 1/60, `max_substeps` 8,
`iterations` 8, `bounce_threshold` 20): `bk_physics_world_settings` reads them, `bk_physics_world_set_settings`
changes all of them or, on a bad value, none (0 substeps or iterations count as 1), and `bk_physics_world_set_gravity`
changes just gravity. `bk_physics_world_step(w, dt, &substeps)` runs as many fixed steps as `dt` plus the saved-up
time allows (at most `max_substeps`, dropping the rest), `bk_physics_world_step_once` runs exactly one, and
`bk_physics_world_alpha` says how far the saved-up time is into the next step, for drawing between steps.

Each body has a getter and setter pair: `_position`, `_velocity`, `_shape`, `_mass`, `_material` (restitution and
friction), `_gravity_scale`, `_sensor`, `_layers`, `_user_data`; plus `_kind`, `_apply_impulse` and `_apply_force`
(which lasts one `bk_physics_world_step` call). They return 1, or 0 for an id the world does not hold or a call that
does not apply to the body's kind (a static body's velocity, a kinematic body's mass, an impulse on anything but a
dynamic body); a non-finite or out-of-range value is `BK_ERR_INVALID`. `bk_physics_world_contacts` (`BkBodyContact`:
`a < b`, the `BkCollideContact` with its normal from `a` to `b`, `sensor`, and the impulses used) and
`bk_physics_world_events` (`BkContactEvent`: `a`, `b`, `begin` 1 or 0) are lists in the usual `(array, cap, *count)`
form. Removing a body reports no end event for it. `bk_physics_world_raycast`, `_cast`, `_query_shape` and
`_query_point` take the same arguments as the grid's.

`bk_physics_world_move_and_slide(w, id, motion, opts, mask, &result, hits, cap, &count)` slides body `id`'s shape as
the grid's slide does, passing through the body itself; it returns 0 for an unknown id, and does not move the body.
For a character, make the body kinematic, slide it with a mask that leaves out what it should push, give it the
velocity of the move for one fixed step, then put it exactly where the slide said:

```c
#include <math.h>
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

enum { LEVEL = 1, HERO = 2, CRATES = 4, COINS = 8 };

static uint32_t add(BkPhysicsWorld *w, uint32_t kind, BkCollideShape shape, uint32_t layer, uint32_t mask) {
  BkBodyDef def;
  bk_body_def_defaults(&def, kind, &shape);
  def.layer = layer;
  def.mask = mask;
  uint32_t id = 0;
  bk_physics_world_add(w, &def, &id);
  return id;
}

int main(void) {
  BkPhysicsWorld *w = NULL;
  if (bk_physics_world_new(64.0f, &w) != BK_OK) return 1;
  BkCollideShape s;
  bk_collide_rect(0.0f, 400.0f, 640.0f, 40.0f, &s);
  add(w, BK_BODY_STATIC, s, LEVEL, BK_COLLIDE_ALL_LAYERS);                 /* the floor, its top at y = 400 */
  bk_collide_rect(100.0f, 364.0f, 24.0f, 36.0f, &s);
  uint32_t hero = add(w, BK_BODY_KINEMATIC, s, HERO, BK_COLLIDE_ALL_LAYERS);
  bk_collide_rect(160.0f, 300.0f, 30.0f, 30.0f, &s);
  uint32_t crate = add(w, BK_BODY_DYNAMIC, s, CRATES, BK_COLLIDE_ALL_LAYERS);   /* falls onto the floor */
  bk_collide_circle((BkVec2){250.0f, 380.0f}, 8.0f, &s);
  BkBodyDef def;
  bk_body_def_defaults(&def, BK_BODY_STATIC, &s);
  def.sensor = 1;                                                          /* a coin: reports, pushes nothing */
  def.layer = COINS;
  def.mask = HERO;                                                         /* and notices only the hero */
  uint32_t coin = 0;
  bk_physics_world_add(w, &def, &coin);

  BkPhysicsSettings set;
  bk_physics_world_settings(w, &set);
  float step = set.fixed_step;
  int coins = 0;
  BkSlideResult r;
  BkSlideHit hits[4];
  size_t n = 0;
  for (int frame = 0; frame < 90; frame++) {                               /* walk right for a second and a half */
    BkVec2 at, motion = {frame < 30 ? 0.0f : 200.0f * step, 0.0f};         /* wait for the crate to land first */
    bk_physics_world_move_and_slide(w, hero, motion, NULL, LEVEL, &r, hits, 4, &n);   /* crates don't stop it */
    bk_physics_world_position(w, hero, &at);
    bk_physics_world_set_velocity(w, hero, (BkVec2){r.delta.x / step, r.delta.y / step});
    bk_physics_world_step_once(w);
    bk_physics_world_set_position(w, hero, (BkVec2){at.x + r.delta.x, at.y + r.delta.y});
    BkContactEvent events[8];
    size_t count = 0;
    bk_physics_world_events(w, events, 8, &count);
    for (size_t i = 0; i < count && i < 8; i++) {
      if (events[i].begin && (events[i].a == coin || events[i].b == coin)) {
        coins++;
        bk_physics_world_remove(w, coin, NULL);                            /* collected */
      }
    }
  }
  BkVec2 h, c;
  bk_physics_world_position(w, hero, &h);
  bk_physics_world_position(w, crate, &c);
  printf("hero at x %.1f, crate at (%.1f, %.1f), %d coin\n", h.x, c.x, c.y, coins);   /* shoved along the floor */
  int ok = h.x > 300.0f && c.x > h.x + 20.0f && fabsf(c.y - 385.0f) < 0.5f && coins == 1 &&
           bk_physics_world_contains(w, coin) == 0;
  bk_physics_world_free(w);
  return ok ? 0 : 3;
}
```

`tests/c/physics_smoke.c` goes through every world call, misuse included.

## Complete examples

These are compiled and run by the test suite on every change:

- `tests/c/abi_smoke.c`: surfaces, drawing, PNG encode/decode.
- `tests/c/gpu_smoke.c`: the GPU context, canvas and read-back.
- `tests/c/run_smoke.c`: callback main loops for both windows, including a resize while running.
- `tests/c/audio_smoke.c`: synthesis checked against libm, a WAV file read by hand (and streamed: every sample checked),
  a stream voice against the same file loaded, a mixer with a bus and an effect, a soundboard, a silent output, and misuse
  (double frees, wrong-kind handles, one mixer from four threads).
- `tests/c/gamepad_smoke.c`: gamepads with virtual pads: events and polling agreeing, deadzones, raw controls, rumble,
  removal, slots, a full queue, misuse, and one handle from four threads.
- `tests/c/actions_smoke.c`: input actions: names and ids, bindings as text, edges and values from window events, raw
  input and virtual-pad events, save and load (a wrong text changing nothing), conflicts, listening, labels, and misuse.
- `tests/c/collide_smoke.c`: collision: every shape builder and check, contacts, raycasts and casts, a grid with
  queries, pairs, contacts and move-and-slide, lists longer than their arrays, and misuse.
- `tests/c/physics_smoke.c`: the physics world: every body kind and accessor, settings, stepping, contacts and events,
  sensors, layers, queries and move-and-slide on bodies, and misuse.

The Python package (`python/brightkiln/`) is itself a small, complete example of wrapping this interface with
`ctypes`.

## Not in the C API yet

Nothing that the Rust API has.

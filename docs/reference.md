# brightkiln Python reference

Every public name in the `brightkiln` package. For a guided introduction read `docs/tutorial.md`; the key codes are
listed in `docs/keys.md`. The test suite checks that every public function, method and constant is described here
or there.

```python
import brightkiln as bk
```

## Conventions

- **Coordinates.** Pixels are numbered from the top-left corner; `x` grows right and `y` grows down. Values
  must be whole numbers that fit a signed 32-bit integer. A float is truncated toward zero. `nan` and
  infinity raise `ValueError`, a `bool` raises `TypeError`, and a value that does not fit raises
  `OverflowError`.
- **Colours.** A sequence of 3 or 4 ints from 0 to 255: `(r, g, b)` or `(r, g, b, a)`. Alpha defaults to 255
  (solid). Anything else raises `ValueError` (wrong values) or `TypeError` (not a sequence).
- **Blending.** Drawing with alpha below 255 blends over what is there with the usual "over" formula
  (`result = colour * alpha + existing * (1 - alpha)`).
- **Clipping.** Drawing outside a surface is not an error; the outside part is simply not drawn.
- **Targets.** Wherever a function takes a *target* it accepts a `Surface` or a `gpu.Canvas`.
- **Errors.** Problems reported by the native library raise `BrightkilnError` (a `RuntimeError`), with the
  library's explanation in the message.
- **Threads and windows.** Open windows on the main thread. Only one window (software or GPU) can exist at a
  time.

## BrightkilnError

An exception raised when the native library reports a failure. It subclasses `RuntimeError`.

## Surface

A grid of RGBA pixels in memory. Created fully transparent.

### Surface(size)

`size` is `(width, height)` in pixels, whole numbers from 0 to 2**32 - 1. A surface may hold at most 2**28
pixels; asking for more raises `MemoryError`. Negative or non-integer sizes raise `ValueError`.

### Surface.fill(color)

Set every pixel to `color`, replacing what was there (alpha included).

### Surface.blit(src, dest=(0, 0))

Draw the surface `src` with its top-left corner at `dest`, blending its alpha. Clipped at the edges. `src`
must be a `Surface` (`TypeError` otherwise) and cannot be the surface itself (`ValueError`; use `copy()`).

### Surface.copy()

A new surface with the same size and pixels.

### Surface.get_at(pos)

The `(r, g, b, a)` tuple of the pixel at `pos`. Raises `IndexError` outside the surface.

### Surface.set_at(pos, color)

Draw one pixel, blending `color`'s alpha over it. Positions outside the surface are ignored.

### Surface.get_size()

`(width, height)`.

### Surface.get_width()

The width in pixels.

### Surface.get_height()

The height in pixels.

### Surface.to_bytes()

The pixels as raw RGBA bytes, row by row from the top-left: `width * height * 4` bytes.

## draw

Drawing functions. The first argument is the target (a `Surface` or `gpu.Canvas`) and the second a colour.

### draw.rect(surf, color, rect, width=0)

`rect` is `(x, y, width, height)`. With `width=0` the rectangle is filled; with `width > 0` it is an outline
that many pixels thick, drawn inside the rectangle. A negative `width` raises `ValueError`. Rectangles with a
zero or negative size draw nothing.

### draw.line(surf, color, a, b, width=1)

A line from point `a` to point `b`. A `width` of 1 (or 0) gives a one-pixel line; above 1 gives a thick line.
A negative or `nan` width raises `ValueError`.

### draw.circle(surf, color, center, radius, width=0)

A circle. With `width=0` it is filled; with `width > 0` it is a ring that many pixels thick, inside the
radius. A negative radius draws nothing.

### draw.polygon(surf, color, points, width=0)

`points` is a list of `(x, y)` vertices. With `width=0` the polygon is filled using the even-odd rule, so
concave and self-intersecting shapes work; fewer than 3 points draws nothing. With `width > 0` only the
outline is drawn, as lines of that width.

## image

Loading and saving pictures.

### image.load(path)

Read a PNG or JPEG file into a `Surface`. Raises `ValueError` if it cannot be decoded (and `OSError` if the
file cannot be read). Images up to 16384 pixels on a side are accepted.

### image.loads(data)

Like `load`, from bytes already in memory.

### image.save(surf, path)

Write a `Surface` as a PNG file.

### image.dumps(surf)

Encode a `Surface` as PNG and return the bytes.

### image.frombytes(data, size)

Build a `Surface` from raw RGBA bytes. `len(data)` must equal `width * height * 4`, otherwise `ValueError`.

## Font

A TrueType or OpenType font.

### Font(path=None, *, data=None)

Load a font from a file path, or from bytes with `data=`. Pass exactly one (`TypeError` otherwise). A file that
is not a valid font raises `ValueError`; a missing file raises `OSError`.

### Font.size(text, size)

The `(width, height)` in pixels that `text` takes at pixel size `size`. `"\n"` starts a new line. `size` is a
number from 1 to 512 (`ValueError` otherwise).

### Font.draw(surf, text, pos, size, color=(255, 255, 255))

Draw `text` on a target with the top-left corner of the text at `pos`. Both a `Surface` and a `gpu.Canvas`
put every glyph at the same pixels. There is no kerning or complex shaping, and characters the font lacks show
its placeholder glyph.

### Font.render(text, size, color=(255, 255, 255))

Draw `text` onto a new transparent `Surface` just large enough to hold it, and return it.

## display

The software window. `display` is a single object; there is one window at a time.

### display.set_mode(size, caption="brightkiln")

Open a window with a drawing surface of `size` and return that `Surface`. Calling it again replaces the window
and invalidates the old surface. Raises `RuntimeError` if no window can be opened.

### display.get_surface()

The window's surface, or `None` before `set_mode`.

### display.flip()

Show what has been drawn on the window's surface. Call it once per frame in a polling loop. Not needed inside
`run()`.

### display.update()

The same as `flip()`.

### display.has_focus()

True while the window has the keyboard focus, as of the last event you were given. Needs `event.get()` (or a
`run()` loop) to be called regularly.

### display.set_caption(title)

Change the window's title.

### display.set_size(size)

Ask for the window to be resized to `size` (logical pixels). The window system may decline. The surface keeps
its size and is scaled to fit the window.

### display.run(on_frame, on_event=None, fps=60)

Run a callback-driven main loop until a callback returns `False`. `on_frame(surface)` is called whenever a
frame is due: draw on `surface` and the loop shows it (do not call `flip()`). `on_event(event)` receives input
events; with no `on_event` the loop stops when the window's close button is pressed. `fps` is the frame rate;
`0` means as fast as possible. If a callback raises an exception, the loop stops and the exception is raised
from `run()`. Unlike polling, this keeps drawing while the OS is busy with the window (on macOS, while it is
held or dragged). Call it on the main thread.

### display.quit()

Close the window. Its surface becomes unusable (`ValueError` if used).

## event

### event.get()

Return a list of the input events that arrived since the last call (possibly empty). Call it every frame in a
polling loop.

## Event

What `event.get()` (or `Window.events()`) returns. Every event has `type` and `mods`; the other attributes are
`None` when they do not apply.

| Attribute | Set for | Meaning |
|---|---|---|
| `type` | all | one of the event type constants below |
| `mods` | all | the modifier keys held, a bit mask of the `KMOD_` constants |
| `key` | `KEYDOWN`, `KEYUP` | the key code (a `K_` constant); 0 for a key the library does not know |
| `scancode` | `KEYDOWN`, `KEYUP` | the platform's raw code for the physical key, or `None` if the platform gives none (0 is a real code: on macOS it is the A key). Useful for keys with no `K_` constant |
| `text` | `KEYDOWN`, `TEXTINPUT` | the characters the key types (see below); `''` when it types none |
| `repeat` | `KEYDOWN`, `KEYUP` | True if the event is the operating system's auto-repeat of a held key |
| `pos` | `MOUSEMOTION`, `MOUSEBUTTONDOWN`, `MOUSEBUTTONUP`, `MOUSEWHEEL`, `MOUSEENTER`, `MOUSELEAVE` | `(x, y)` of the pointer, in the surface's (or canvas's) coordinates |
| `rel` | `MOUSEMOTION` | `(dx, dy)`: movement since the previous motion event (`(0, 0)` for the first) |
| `button` | `MOUSEBUTTONDOWN`, `MOUSEBUTTONUP` | 1 left, 2 middle, 3 right, 4 back, 5 forward, 6 and up for others |
| `wheel` | `MOUSEWHEEL` | `(x, y)` scrolled, in lines: positive is right and up |
| `precise` | `MOUSEWHEEL` | True if the device reports smooth pixel scrolling (a touchpad), so `wheel` can be fractional |
| `size` | `VIDEORESIZE` | the window's new size in pixels, `(width, height)` |
| `path` | `DROPFILE` | the path of the file that was dropped on the window |
| `timer` | `TIMER` | the `Timer` that fired |

### Event types

- `QUIT`: the window's close button was pressed (nothing closes until your code does).
- `KEYDOWN`, `KEYUP`: a key was pressed or released. A held key gives one `KEYDOWN` unless `key.set_repeat(True)`.
- `TEXTINPUT`: characters were typed. `text` holds what was produced using the person's keyboard layout and modifiers.
  Auto-repeat gives more of them; Enter, Tab, Backspace and other control keys give none, and neither do shortcuts
  with Ctrl or Command held. Use this, not `KEYDOWN`, to read typed text. (Input-method composition for languages
  like Chinese and Japanese is not supported yet.)
- `MOUSEMOTION`: the pointer moved over the window.
- `MOUSEBUTTONDOWN`, `MOUSEBUTTONUP`: a mouse button was pressed or released.
- `MOUSEWHEEL`: a scroll wheel or touchpad scrolled. One notch of a wheel is 1.0 line; pixel scrolling is divided by
  `WHEEL_PIXELS_PER_LINE`.
- `MOUSEENTER`, `MOUSELEAVE`: the pointer crossed the window's edge.
- `FOCUSGAINED`, `FOCUSLOST`: the window became or stopped being the active window. On `FOCUSLOST` every held key
  and mouse button is treated as released (their release events would never arrive). A key that is already held when
  the window gains focus is not reported as pressed until it is pressed again.
- `VIDEORESIZE`: the window was resized.
- `DROPFILE`: a file was dragged onto the window.
- `TIMER`: a timer made without a function fired. Unlike the others it is made by the library, not the window system, and
  is delivered by `event.get()` or to `on_event`, like any event (see `Scheduler`).

### Modifier constants

`KMOD_SHIFT`, `KMOD_CTRL`, `KMOD_ALT` and `KMOD_SUPER` (the Command key on macOS, the Windows key elsewhere) are bits
of `Event.mods` and of `key.get_mods()`; `KMOD_NONE` is 0. Test with `event.mods & KMOD_CTRL`. A modifier key's own
`KEYDOWN` already shows its bit.

### Mouse button constants

`BUTTON_LEFT` (1), `BUTTON_MIDDLE` (2), `BUTTON_RIGHT` (3), `BUTTON_BACK` (4) and `BUTTON_FORWARD` (5).

### Key constants

Every key has a constant named `K_` plus its name, such as `K_a`, `K_5`, `K_SPACE`, `K_RETURN`, `K_ESCAPE`, `K_LEFT`,
`K_F1`, `K_KP0`, `K_LSHIFT`: 194 keys in all, listed with their codes in `docs/keys.md`. A code names a
*position* on the keyboard, not the character it types (see `TEXTINPUT`). The classic codes (letters and digits as
ASCII, the arrows 273 to 276, and so on) are stable and will not change. A key that is not known reports `key == 0`
with its `scancode`.

**macOS function keys.** On a Mac the top row of the keyboard normally controls the system: brightness (F1, F2), Mission Control (F3), Spotlight (F4), dictation (F5), Do Not Disturb (F6), media playback (F7 to F9) and volume (F10 to F12). The operating system handles those presses itself and does not pass them on, so a program never sees the media and volume keys (`K_MEDIA_*`, `K_VOLUME_*`), and sees F1 to F12 only while **Fn is held**. On the test Mac, holding Fn delivered F1 to F10 and F12; F11 stayed with the system (it shows the desktop), because that macOS shortcut takes priority. macOS also has a setting, "Use F1, F2, etc. keys as standard function keys" (in System Settings, under Keyboard), that makes the top row ordinary function keys without Fn; that setting, and reassigning the F11 shortcut, have not been tried with brightkiln. A program that must run on a Mac should not depend on the top row alone, and should tell its users that function keys need Fn.

### KEY_NAMES

A dictionary from each key code to its human-readable name, as `key.name` returns it.

### WHEEL_PIXELS_PER_LINE

20.0: how many pixels of smooth (touchpad) scrolling count as one line in `Event.wheel`.

## key

Keyboard state and control. The state reflects the events you have been given, so call `event.get()` (or run a
`run()` loop) every frame. It describes the window opened most recently; with no window open these raise
`RuntimeError`.

### key.is_down(code)

True while the key with this code (a `K_` constant) is held.

### key.get_pressed()

A `frozenset` of the codes of the keys now held. Written as `K_LEFT in bk.key.get_pressed()`.

### key.get_mods()

The modifier keys now held, as a bit mask of the `KMOD_` constants.

### key.set_repeat(enabled)

With `True`, a held key's auto-repeat is delivered as repeated `KEYDOWN` events with `repeat` set (off by default).
`TEXTINPUT` events always repeat.

### key.name(code)

A readable name for a key code, such as `'space'` or `'left shift'`; `'unknown key (N)'` for a code that is not in
the table.

### key.code(name)

The key code for a name as `key.name` gives it (`'left shift'`) or for a constant's name (`'K_LSHIFT'`), ignoring
case. Raises `ValueError` for a name that is not known.

## mouse

Mouse state and cursor control, for the window opened most recently (`RuntimeError` if none is open). Positions
are in the coordinates of the window's surface or canvas, however the window is scaled. State reflects the events you
have been given.

### mouse.get_pos()

The pointer's `(x, y)` as of the last event you were given.

### mouse.get_pressed(num_buttons=3)

A tuple of booleans, one per button from the left: by default `(left, middle, right)`. True while held.

### mouse.is_down(button)

True while the mouse button numbered 1 to 32 (see the `BUTTON_` constants) is held. Anything else raises `ValueError`.

### mouse.in_window()

True while the pointer is over the window.

### mouse.set_visible(visible)

Show or hide the mouse cursor while it is over the window.

### mouse.set_grab(mode)

Grab the cursor. `GRAB_NONE` (0 or `False`) releases it; `GRAB_CONFINED` (1 or `True`) keeps it inside the window;
`GRAB_LOCKED` (2) holds it in place so you can steer with `Event.rel`. Platforms differ: macOS supports both grabbing
modes, X11 only confines, and Windows only confines. A mode the platform does not support raises `BrightkilnError`
saying so. Any other value raises `ValueError`.

### GRAB_NONE, GRAB_CONFINED, GRAB_LOCKED

The modes for `mouse.set_grab`: 0, 1 and 2.

## Clock

Keeps a loop to a steady frame rate.

### Clock()

Create a clock. Make one before your loop.

### Clock.tick(fps=0)

Sleep as long as needed so the loop runs at `fps` frames per second (no sleeping when `fps` is 0), and return
the milliseconds since the previous `tick`.

### Clock.get_fps()

The frame rate implied by the last two ticks (0 before the second tick).

## Scheduler

Runs functions, or posts events, after a delay or at a steady rhythm.

Timers do not run in the background. They run when `update()` is called, which for the default scheduler `timer` happens
automatically inside `event.get()`, `Window.events()` and every frame of a `run()` loop. So a timer's function runs on
your own thread, between your own frames, and never needs locking; its precision is that of your loop. If a program falls
behind, a repeating timer fires once for the ticks it missed and keeps its rhythm: missed ticks are skipped, never replayed.
Timers that are due together run in the order they were made. A scheduler holds at most 100,000 timers.

### Scheduler(manual=False)

Make a scheduler. With `manual=True` its clock only moves when you call `advance(ms)`: for tests, and for simulations that
should run at any speed. A scheduler you make yourself is not run automatically: call its `update()`.

### Scheduler.after(ms, callback=None)

Call `callback()` once, `ms` milliseconds from now, and return the `Timer`. `ms` is a number of at least 0 (fractions are cut
to whole milliseconds; absurdly large values are capped). With no `callback`, a `TIMER` event is delivered instead.
`ValueError` for a negative or non-finite `ms`, `TypeError` if `ms` is not a number or `callback` is not callable.

### Scheduler.every(ms, callback=None)

Call `callback()` every `ms` milliseconds (at least 1), starting `ms` from now, and return the `Timer`. With no `callback`,
`TIMER` events are delivered instead, at most one waiting for each timer.

### Scheduler.update()

Run every timer that is due and return how many fired. A timer made by one of those functions waits for the next call. If
functions raise, all the due functions still run, and then the first exception is raised.

### Scheduler.take_events()

The `TIMER` events of function-less timers that have fired since you last took them (the default scheduler's are handed to
you by `event.get()` and to `on_event`, so you only need this for a scheduler you made yourself).

### Scheduler.cancel_all()

Cancel every timer.

### Scheduler.advance(ms)

Move a manual scheduler's clock forward by `ms`. A scheduler that uses the real clock raises `BrightkilnError`.

### Scheduler.now()

The scheduler's clock, in milliseconds.

### Scheduler.next_due()

Milliseconds until the next timer is due (0 if one is due now), or `None` if there are no timers. `len(scheduler)` is the number
of active timers.

## Timer

What `after` and `every` return. Its attributes: `interval` (the delay in milliseconds; for a repeating timer, the time between
ticks), `repeating` (True for `every`) and `callback` (the function, or `None` for a timer that posts events).

### Timer.cancel()

Stop the timer. Returns True if it was still active. Safe to call from inside any timer's function, including its own.

### Timer.active

True while the timer is still going to fire. A one-shot timer is not active once it has fired.

## timer

The default `Scheduler`. `event.get()`, `Window.events()` and `run()` loops keep it going, so `bk.timer.after(...)` and
`bk.timer.every(...)` are all most programs need.

## gpu

GPU drawing through Metal (macOS), Vulkan (Linux) and DirectX 12 (Windows). Needs a library built with
`--features gpu`; without it, using these classes raises `RuntimeError` explaining how to rebuild.

A *context* is a GPU device. `Canvas`es and `Image`s belong to one context and only work together (mixing
raises `BrightkilnError`).

### gpu.HAS_GPU

`True` if the library was built with GPU support.

### gpu.HAS_WINDOW

`True` if the library also has GPU window support.

### gpu.is_available()

`True` if the library has GPU support and a GPU (or a software fallback) can be opened.

### gpu.default_context()

The shared headless context that `Canvas(size)` and `Image(surface)` use when you do not pass one. Created on
first use.

### Context()

Create a new GPU context.

### Context.adapter

A description of the GPU, for example `'Apple M4 Pro (Metal, IntegratedGpu)'`.

### Context.canvas(size)

A new offscreen `Canvas` of `size` on this context.

### Context.image(surface)

Upload a `Surface` to the GPU as an `Image` on this context.

### Context.close()

Release this handle. Canvases and images already made from the context keep working.

### Canvas(size, context=None)

An offscreen GPU drawing surface; `context` defaults to `gpu.default_context()`. It starts transparent. Sizes
must be at least 1 and no larger than the GPU supports (`BrightkilnError` otherwise). Accepts every `draw`
function, `Font.draw`, `clear`, `blit`, and can be read back with `read()`.

### Canvas.clear(color)

Fill the whole canvas, discarding anything drawn before.

### Canvas.fill(color)

The same as `clear`.

### Canvas.blit(image, dest=(0, 0))

Draw a `gpu.Image` with its top-left corner at `dest`. Needs an `Image` (`TypeError` for a `Surface`) from the
same context.

### Canvas.flush()

Send queued drawing to the GPU. `read()` and `Window.flip()` do this for you.

### Canvas.read()

Copy the canvas into a new software `Surface`.

### Canvas.get_at(pos)

One pixel's `(r, g, b, a)`. This reads the whole canvas back, so use `read()` when you need many pixels.

### Canvas.to_bytes()

The canvas as raw RGBA bytes.

### Canvas.get_size()

`(width, height)`.

### Canvas.get_width()

The width in pixels.

### Canvas.get_height()

The height in pixels.

### Image(surface, context=None)

A picture uploaded to the GPU, for `Canvas.blit`. Upload once and draw as often as you like.

### Image.get_size()

`(width, height)`.

### Window(size, caption="brightkiln")

A window whose canvas is drawn by the GPU. Open it on the main thread; only one window can exist at a time.
It works as a context manager (`with bk.gpu.Window(...) as window:`). `window.canvas` is the canvas to draw on.
The canvas keeps the size you gave and is scaled to fit if the window is resized.

### Window.adapter

A description of the GPU the window uses.

### Window.image(surface)

Upload a `Surface` as an `Image` for this window's canvas.

### Window.flip()

Present the canvas. Waits for the display's refresh. Use it in a polling loop.

### Window.events()

A list of the pending input events, like `event.get()`.

### Window.has_focus()

True while the window has the keyboard focus, as of the last event you were given.

### Window.set_caption(title)

Change the window's title.

### Window.set_size(size)

Ask for the window to be resized (logical pixels). The window system may decline.

### Window.run(on_frame, on_event=None, fps=0)

Run a callback-driven main loop until a callback returns `False`; the same as `display.run`, except that
`on_frame(canvas)` receives the canvas and `fps=0` means paced by the display's refresh rate.

### Window.close()

Close the window. Its canvas becomes unusable; images made from it keep working. A `with` block does this
for you.

## Limits

- A surface has at most 2**28 pixels; a decoded image at most 16384 pixels per side.
- Font sizes are 1 to 512 pixels.
- Coordinates must fit a signed 32-bit integer.
- One window at a time, on the main thread.
- Keys the operating system keeps for itself are not delivered: on a Mac that is, by default, the top row (F1 to F12
  arrive only while Fn is held, and F11 not at all on the test Mac) and the media and volume keys; see the note under
  "Key constants".
- Not supported yet: audio from Python (the Rust API has it: see [the audio guide](audio.md)), gamepads, touch screens, input-method (IME) composition for languages like
  Chinese and Japanese, the state of the lock keys (Caps Lock and the like: you see them being pressed), mouse cursor
  shapes (you can hide or grab the cursor), and drag-and-drop *hovering* (only the final drop is reported).
- Text input is limited to 511 bytes per event, and file paths to 511 bytes.
- Timers run when your loop runs them, so they cannot be more precise than your frame rate, and they stop while the program is
  blocked.

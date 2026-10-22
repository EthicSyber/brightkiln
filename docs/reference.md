# brightkiln Python reference

Every public name in the `brightkiln` package. For a guided introduction read `docs/tutorial.md`. The test
suite checks that every public function, method and constant is described here.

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

What `event.get()` returns. Every event has `type`; the other fields are `None` when they do not apply.

| Attribute | Set for | Meaning |
|---|---|---|
| `type` | all | one of the event type constants below |
| `key` | `KEYDOWN`, `KEYUP` | the key code (a `K_` constant) |
| `pos` | `MOUSEMOTION`, `MOUSEBUTTONDOWN`, `MOUSEBUTTONUP` | `(x, y)` in the window's surface coordinates |
| `button` | `MOUSEBUTTONDOWN`, `MOUSEBUTTONUP` | 1 left, 2 middle, 3 right, 4 back, 5 forward |
| `size` | `VIDEORESIZE` | the window's new size in pixels, `(width, height)` |

### Event types

- `QUIT`: the window's close button was pressed (nothing closes until your code does).
- `KEYDOWN`, `KEYUP`: a key was pressed or released. Holding a key does not repeat `KEYDOWN`.
- `MOUSEMOTION`: the pointer moved over the window.
- `MOUSEBUTTONDOWN`, `MOUSEBUTTONUP`: a mouse button was pressed or released.
- `VIDEORESIZE`: the window was resized.

### Key constants

`K_a` to `K_z` are the letters and `K_0` to `K_9` the digits (their values are the lowercase ASCII codes).
`K_SPACE`, `K_RETURN`, `K_ESCAPE`, `K_BACKSPACE` and `K_TAB` are the usual keys, and `K_UP`, `K_DOWN`,
`K_LEFT` and `K_RIGHT` the arrows. Shift and Ctrl report 303/304 and 305/306 (there are no names for them
yet); every other key reports `key == 0`.

## Clock

Keeps a loop to a steady frame rate.

### Clock()

Create a clock. Make one before your loop.

### Clock.tick(fps=0)

Sleep as long as needed so the loop runs at `fps` frames per second (no sleeping when `fps` is 0), and return
the milliseconds since the previous `tick`.

### Clock.get_fps()

The frame rate implied by the last two ticks (0 before the second tick).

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
- There is no audio, gamepad or timer support yet, and no call to ask whether a key is currently held (track
  `KEYDOWN` and `KEYUP` yourself, as the tutorial shows).

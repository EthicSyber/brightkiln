# brightkiln tutorial (Python)

This walks you from your first picture to a small game, then shows how to open windows (several of them,
fullscreen, sharp on high-DPI screens), how to draw on the GPU, how to animate, turn and scale sprites, how to read
input through actions, how to make things collide, how to scroll a camera over a tile map, how to make particle
effects, how to build a user interface, how to keep a game in an entity world, how to read and write data files
(JSON, XML, CSV and a binary form), web pages and whole websites, how to play sound and music, and how to work with photos and image files. The
same tutorial exists for [Rust](tutorial-rust.md) and for [C](tutorial-c.md), with the same chapters.

Every example is a complete program: copy it into a file and run it. They are all run by the test suite
(`python/tests/test_docs.py`), so they work as written.

## Before you start

1. Install brightkiln: `pip install brightkiln`, with Python 3.9 or later. It has everything the tutorial uses, the GPU
   renderer included. There are packages for macOS (11 or later), Windows (x86_64) and Linux (x86_64 and aarch64, glibc 2.28
   or later).
2. Run your scripts from any folder: `python3 myscript.py`.
3. The text examples use the built-in font, `bk.Font.builtin()`: bk_sans, which covers ASCII, Latin-1,
   Latin Extended-A, Greek, Cyrillic and common punctuation and symbols. For other characters or another look, load any TrueType or OpenType file with
   `bk.Font("path/to/font.ttf")`.

To use a clone of the repository instead (for the demos, or a system without a package), build the library with
`cargo build --release --features gpu` and run scripts from the repository's root with
`PYTHONPATH=python python3 myscript.py`. `pip install .` there builds the package and installs it.

Pixels are numbered from the **top-left** corner: `x` grows to the right and `y` grows **downwards**.
Colours are `(red, green, blue)` or `(red, green, blue, alpha)` with each number from 0 to 255; alpha 255 is
solid and 0 is invisible.

## 1. Your first picture

A `Surface` is a grid of pixels in memory. You draw on it with `bk.draw`, and you can save it as a PNG. No
window is needed.

```python
import brightkiln as bk

picture = bk.Surface((320, 200))             # 320 pixels wide, 200 tall, fully transparent
picture.fill((20, 24, 40))                   # a dark blue background
bk.draw.circle(picture, (240, 170, 60), (160, 100), 50)   # centre (160, 100), radius 50
bk.draw.rect(picture, (200, 60, 60), (20, 20, 80, 40))    # x, y, width, height

assert picture.get_at((160, 100)) == (240, 170, 60, 255)  # the pixel at the circle's centre
bk.image.save(picture, "first.png")
print("saved first.png,", picture.get_size())
```

Open `first.png` to see the result. Drawing happens in the order you write it: later shapes cover earlier ones.

## 2. Colours, alpha and shapes

Every `bk.draw` function takes the surface, a colour, and the shape. A `width` of 0 (the default) fills the
shape; a larger `width` draws just an outline that many pixels thick. A colour with alpha below 255 blends
over what is already there.

```python
import brightkiln as bk

canvas = bk.Surface((360, 240))
canvas.fill((16, 18, 28))

bk.draw.rect(canvas, (200, 60, 60), (10, 10, 100, 60))            # filled
bk.draw.rect(canvas, (240, 200, 80), (120, 10, 100, 60), 3)       # outline, 3 pixels thick
bk.draw.circle(canvas, (80, 200, 140), (60, 140), 40)             # filled circle
bk.draw.circle(canvas, (120, 160, 255), (160, 140), 40, 4)        # ring, 4 pixels thick
bk.draw.line(canvas, (255, 255, 255), (10, 200), (350, 230))      # one-pixel line
bk.draw.line(canvas, (200, 120, 255), (10, 230), (350, 200), 6)   # thick line
bk.draw.polygon(canvas, (255, 160, 40), [(260, 20), (290, 90), (235, 50), (285, 50), (230, 90)])  # a star

bk.draw.circle(canvas, (255, 255, 255, 90), (100, 100), 50)       # translucent: alpha 90 of 255
bk.draw.rect(canvas, (255, 0, 0), (-50, -50, 100, 100))           # partly off the canvas: clipped, no error

assert canvas.get_at((60, 140)) == (80, 200, 140, 255)            # inside the green circle
red, green, blue, alpha = canvas.get_at((100, 100))               # under the translucent circle
assert alpha == 255 and red > 16                                  # background, lightened by the white
bk.image.save(canvas, "shapes.png")
```

Nothing outside the surface is an error: shapes are simply clipped. A polygon fills with the *even-odd rule*,
so concave and self-crossing shapes (like the star's overlap) work.

## 3. Images

`bk.image.load` reads a PNG or JPEG into a `Surface`; `bk.image.save` writes a PNG. `blit` copies one surface
onto another, keeping transparent parts transparent.

```python
import brightkiln as bk

# Build a small sprite and save it.
sprite = bk.Surface((32, 32))
bk.draw.circle(sprite, (240, 170, 60), (16, 16), 14)
bk.draw.circle(sprite, (255, 255, 255), (11, 12), 4)
bk.image.save(sprite, "sprite.png")

same = bk.image.load("sprite.png")                  # and read it back
assert same.to_bytes() == sprite.to_bytes()         # PNG is lossless

scene = bk.Surface((200, 120))
scene.fill((16, 18, 28))
for x in range(10, 170, 40):
    scene.blit(sprite, (x, 40))                     # top-left corner of the sprite goes at (x, 40)
scene.blit(sprite, (-16, -16))                      # partly off the edge: clipped

raw = scene.to_bytes()                              # width * height * 4 bytes of RGBA
again = bk.image.frombytes(raw, (200, 120))         # build a surface from raw bytes
assert again.to_bytes() == raw
backup = scene.copy()                               # an independent copy
```

## 4. Text

A `Font` is loaded from a font file. `size()` measures text, `draw()` paints it onto a surface, and `render()`
makes a new surface just big enough for the text. Sizes are in pixels (1 to 512).

```python
import brightkiln as bk

font = bk.Font.builtin()

width, height = font.size("Hello, brightkiln!", 32)        # measure before drawing
card = bk.Surface((width + 40, height + 80))
card.fill((16, 18, 28))
font.draw(card, "Hello, brightkiln!", (20, 20), 32, (255, 255, 255))   # top-left of the text at (20, 20)

label = font.render("score: 42", 20, (240, 170, 60))       # a Surface sized to fit
card.blit(label, (20, height + 30))
font.draw(card, "two\nlines", (width - 20, height + 26), 16)  # "\n" starts a new line
bk.image.save(card, "text.png")
```

`Font` draws one font, in one size and colour, with no kerning: the quick way to put a score or a label on screen.
Characters the font does not have show the font's placeholder glyph.

For more, `brightkiln.text` is the text engine: rich text styled with CSS (several fonts, weights, colours and
decorations in one paragraph), fallback to other fonts for missing characters, kerning, wrapping at a width,
alignment, and finding the character under the mouse:

```python
import brightkiln as bk
from brightkiln import text

fonts = text.FontSet()
story = text.RichText("Score: 42. The kiln is hot, keep going!", "font-size: 18px; color: #f0aa3c")
story.push_span(7, 9, text.Style(font_weight="bold", text_decoration="underline"))
layout = fonts.layout(story, width=150, align="center")     # wrapped at 150 pixels, lines centred
card = bk.Surface((170, 80))
card.fill((16, 18, 28))
layout.draw(card, 10, 10)
index, _ = layout.offset_at(40, 5)                           # the character boundary nearest a point
print(len(layout.lines()), story.text[index:index + 5])
bk.image.save(card, "story.png")
```

The [text guide](text.md) has the rest: font sets and matching, styles, hit testing and carets, Unicode's rules, and
the UI's and the image editor's text.

## 5. Opening a window

`bk.display.set_mode` opens a window and returns the `Surface` you draw on. The classic game loop is: handle
events, update, draw, `flip()` to show the frame, and wait for the next one with a `Clock`.

```python window
import brightkiln as bk

screen = bk.display.set_mode((640, 360), "My first window")
clock = bk.Clock()
x = 0
running = True
while running:
    for event in bk.event.get():              # always drain the events, or the window stops responding
        if event.type == bk.QUIT:             # the window's close button
            running = False

    x = (x + 4) % 640
    screen.fill((16, 18, 28))
    bk.draw.circle(screen, (240, 170, 60), (x, 180), 30)
    bk.display.flip()                         # show what we drew
    clock.tick(60)                            # sleep so we run at about 60 frames per second
bk.display.quit()
```

Open windows on the **main thread**. You can have more than one: see [More than one window](#more-than-one-window)
below. If a window cannot be opened (for example on a machine with no display) `set_mode` raises `RuntimeError`.

### Windows that follow their size

A window's surface keeps the size you opened it at and is scaled to fill the window, so a game drawn for 640 x 360
looks the same however the window is resized. For tools and UIs that should use the space instead, open the window
with `follow=True`: the surface then takes the window's size, and a `VIDEORESIZE` event tells you when it changed.
On a high-DPI screen (a Retina display, say) the surface has one pixel per screen pixel, so it is sharp; scale what
you draw by `display.get_scale()`, which is 2.0 there.

```python window
import brightkiln as bk

screen = bk.display.set_mode((640, 360), "Resize me", follow=True, min_size=(320, 180))
scale = bk.display.get_scale()
print("scale", scale, "surface", screen.get_size())
frames, running = 0, True
while running and frames < 60:
    for event in bk.event.get():
        if event.type == bk.QUIT:
            running = False
        elif event.type == bk.VIDEORESIZE:
            scale = event.scale
            print("the surface is now", event.size)  # it already has that size
    w, h = screen.get_size()
    panel = int(120 * scale)
    screen.fill((16, 18, 28))
    bk.draw.rect(screen, (60, 64, 80), (w - panel, 0, panel, h))  # a side panel that stays on the right edge
    bk.display.flip()
    frames += 1
bk.display.quit()
```

`display.set_follow()` switches at any time, `set_resizable`, `set_min_size` and `set_max_size` change the window's
limits, and `get_window_size()` gives its size in screen pixels. A GPU window takes the same keywords
(`bk.gpu.Window((640, 360), "Resize me", follow=True)`), and its `canvas` follows the window the same way.

### Fullscreen and monitors

A window is `WINDOWED`, `BORDERLESS` (covering its monitor at the monitor's own video mode: quick to switch and kind
to other windows), `MAXIMIZED`, or `EXCLUSIVE` (the monitor switched to a video mode you pick from
`list_modes()`). Open it in a mode with `window_mode=`, or change it at any time; the window answers with a
`VIDEORESIZE` event, so a following surface takes the new size like after any resize. On macOS borderless is
instant, on the current desktop, with no animation (the title bar's fullscreen button still gives the system's
animated kind). F11 is the usual toggle:

```python window
import brightkiln as bk

screen = bk.display.set_mode((640, 360), "Press F11", follow=True)
for i, m in enumerate(bk.display.get_monitors()):
    print(i, m.name or "(no name)", m.size, m.refresh_millihertz / 1000, "Hz")
modes = bk.display.list_modes()            # largest first
if modes:
    print("largest mode:", modes[0].size, "at", modes[0].refresh_millihertz / 1000, "Hz")

frames, running = 0, True
while running and frames < 60:
    for event in bk.event.get():
        if event.type == bk.QUIT:
            running = False
        elif event.type == bk.KEYDOWN and event.key == bk.K_F11:
            full = bk.display.get_window_mode() != bk.WINDOWED
            bk.display.set_window_mode(bk.WINDOWED if full else bk.BORDERLESS)
    screen.fill((16, 18, 28))
    bk.display.flip()
    frames += 1
bk.display.quit()
```

For exclusive fullscreen pass one of the listed modes: `bk.display.set_window_mode(bk.EXCLUSIVE, video_mode=modes[0])`.
Pressing F11 twice quickly is fine: a change asked for while another is still under way (a fullscreen animation) waits
for the window to settle, and the window ends in the mode asked for last; `bk.display.is_mode_changing()` is True
until then.
A GPU window has the same calls, and also chooses how frames reach the screen: `vsync=bk.gpu.VSYNC_FIFO` (the
default) waits for the display's refresh, `VSYNC_MAILBOX` waits too but always shows the newest frame, and
`VSYNC_IMMEDIATE` shows frames at once (the least delay, but it can tear). `window.set_vsync(mode)` switches at any
time and returns the mode it got: a system without the one you asked for gives `VSYNC_FIFO`.

`python3 demos/windows/window_demo.py` shows all of this live: a panel that reflows as the window changes, with the
mode, sizes, scale, vsync and monitors, and the monitor's video modes to pick from. F11 is borderless, Shift+F11
exclusive fullscreen at the picked mode, M maximized, W or Esc windowed, F follow on and off, V the next vsync mode.
`--tour` steps through every mode by itself (`--no-exclusive` leaves exclusive fullscreen out); add `--gpu` for the GPU
window and `--poll` for the polling loop.

### More than one window

A tool window or a second view is a `bk.Window` (or another `gpu.Window`). Each window has its own events, so poll
each one; the `window` attribute of an event says which window it came from, and polling any window fetches
everything that is waiting, so nothing is lost while you handle the others:

```python window
import brightkiln as bk

screen = bk.display.set_mode((320, 180), "game")
palette = bk.Window((160, 120), "palette")
picked = (200, 80, 40)
for frame in range(3):
    for e in bk.event.get():
        if e.type == bk.QUIT:
            pass  # the game window's close button
    for e in palette.events():
        if e.type == bk.MOUSEBUTTONDOWN:
            picked = palette.surface.get_at(e.pos)[:3]
        if e.type == bk.QUIT:
            palette.close()  # closes the palette only
    screen.fill(picked)
    bk.display.flip()
    if palette.get_surface() is not None:
        palette.surface.fill((90, 90, 110))
        palette.flip()
palette.close()
bk.display.quit()
```

Two GPU windows share one GPU device, so an image uploaded for one draws in the other.

The callback loop, `run()`, can drive all of them. Give each extra window a frame callback with `set_on_frame`:
the loop calls it whenever a frame is due and shows the result, and the window's events come to the loop's one
`on_event`, tagged with `event.window`. Windows opened from a callback can join the same way, and closing one
takes it out of the loop:

```python window
import brightkiln as bk

screen = bk.display.set_mode((320, 180), "game")
picked = [(200, 80, 40)]
palette = bk.Window((160, 120), "palette")
palette.set_on_frame(lambda surface: surface.fill((90, 90, 110)))
frames = []


def frame(surface):  # the game window, as before
    surface.fill(picked[0])
    frames.append(1)
    return len(frames) < 5


def on_event(e):
    if e.window == palette.id and e.type == bk.MOUSEBUTTONDOWN:
        picked[0] = palette.surface.get_at(e.pos)[:3]
    elif e.window == palette.id and e.type == bk.QUIT:
        palette.close()  # closes the palette only; the loop goes on
    elif e.type == bk.QUIT:
        return False
    return True


bk.display.run(frame, on_event)
palette.close()
bk.display.quit()
```

Every window is drawn at the loop's pace (its `fps`), but a hidden, minimised or covered window is skipped, so
keep the game's logic in the main frame callback and only draw in the others.

`demos/ui/editor_demo.py` has a second view (F6): the level alone in its own following window, zoomed in on the
selection, with both loops. With `run()` the view joins through `set_on_frame` and its events reach the same `on_event`,
told apart by `event.window`; with polling the loop reads its `events()` and flips it after the main window.
`demos/windows/window_demo.py` opens a second window with N (or `--second`): it shows its own id, sizes and events, in
both loops.

## 6. Keyboard, mouse and focus

There are two ways to learn what the player is doing, and they answer different questions:

- **Events** tell you *what happened*, once: a key went down, a button was clicked, the wheel turned.
  `bk.event.get()` returns the ones since the last call. Use them for things that happen once (a click, a
  jump, a menu choice).
- **State** tells you *what is true right now*: is this key held, where is the pointer. `bk.key` and `bk.mouse`
  answer those. Use it for things that last (walking while an arrow is held).

State follows the events you have been given, so call `bk.event.get()` (or use a `run()` loop) every frame.
Here both are used together:

```python window
import brightkiln as bk

screen = bk.display.set_mode((640, 360), "Input")
font = bk.Font.builtin()
clock = bk.Clock()

x, y = 320, 180
last_click = None
running = True
while running:
    for event in bk.event.get():                      # events: things that happened
        if event.type == bk.QUIT:
            running = False
        elif event.type == bk.KEYDOWN and event.key == bk.K_ESCAPE:
            running = False
        elif event.type == bk.MOUSEBUTTONDOWN and event.button == bk.BUTTON_LEFT:
            last_click = event.pos
        elif event.type == bk.VIDEORESIZE:
            print("the window is now", event.size)

    keys = bk.key.get_pressed()                       # state: what is held right now
    x += 5 * ((bk.K_RIGHT in keys) - (bk.K_LEFT in keys))     # True counts as 1, False as 0
    y += 5 * ((bk.K_DOWN in keys) - (bk.K_UP in keys))

    screen.fill((16, 18, 28))
    bk.draw.circle(screen, (240, 170, 60), (x, y), 20)
    if last_click:
        bk.draw.circle(screen, (255, 255, 255), last_click, 8, 2)
    font.draw(screen, "arrows move, click marks, Esc quits", (12, 10), 20)
    bk.display.flip()
    clock.tick(60)
bk.display.quit()
```

### Keys are positions

A key code such as `bk.K_a` names a *position* on the keyboard, not the character it types: `K_a` is the key in the
"A" place on a US keyboard, so WASD controls work on every layout. Every key has a constant (all 194 are listed in
`docs/keys.md`): letters `K_a`...`K_z`, digits `K_0`...`K_9`, `K_SPACE`, `K_RETURN`, `K_ESCAPE`, the arrows, `K_F1`...`K_F35`,
the keypad (`K_KP0`...), the modifiers (`K_LSHIFT`, `K_RCTRL`, `K_LALT`, `K_LSUPER`...), the media keys and more.
`bk.key.name(code)` gives a readable name ("left shift") and `bk.key.code("left shift")` goes back, which is handy
for settings files. A key the library does not know reports `key == 0`; its `event.scancode` is still there.

One platform note: On a Mac the top row of the keyboard normally controls the system: brightness (F1, F2), Mission Control (F3), Spotlight (F4), dictation (F5), Do Not Disturb (F6), media playback (F7 to F9) and volume (F10 to F12). The operating system handles those presses itself and does not pass them on, so a program never sees the media and volume keys (`K_MEDIA_*`, `K_VOLUME_*`), and sees F1 to F12 only while **Fn is held**. On the test Mac, holding Fn delivered F1 to F10 and F12; F11 stayed with the system (it shows the desktop), because that macOS shortcut takes priority. macOS also has a setting, "Use F1, F2, etc. keys as standard function keys" (in System Settings, under Keyboard), that makes the top row ordinary function keys without Fn; that setting, and reassigning the F11 shortcut, have not been tried with brightkiln. A program that must run on a Mac should not depend on the top row alone, and should tell its users that function keys need Fn.

### Modifiers

Every event carries `mods`, a bit mask of `bk.KMOD_SHIFT`, `bk.KMOD_CTRL`, `bk.KMOD_ALT` and `bk.KMOD_SUPER` (the
Command key on macOS, the Windows key elsewhere), and `bk.key.get_mods()` gives the current mask.

### Typed text is not the same as keys

To read what someone *types* (a name box, a chat line) use `TEXTINPUT` events. They carry the characters produced
with the person's layout, shift state and key repeat, and none for keys like Enter or for Ctrl and Command
shortcuts. Use `KEYDOWN` for the keys themselves (Backspace, Enter, shortcuts):

```python window
import brightkiln as bk

screen = bk.display.set_mode((640, 200), "Typing")
font = bk.Font.builtin()
text = ""

def on_event(event):
    global text
    if event.type == bk.TEXTINPUT:
        text += event.text                                    # the characters typed
    elif event.type == bk.KEYDOWN:
        if event.key == bk.K_BACKSPACE:
            text = text[:-1]
        elif event.key == bk.K_RETURN:
            print("you typed:", text)
            text = ""
        elif event.key == bk.K_s and event.mods & bk.KMOD_CTRL:   # Ctrl+S
            print("save!")

def on_frame(surface):
    surface.fill((16, 18, 28))
    font.draw(surface, "type something, Enter to finish:", (16, 16), 20, (170, 180, 210))
    font.draw(surface, text + "_", (16, 60), 32)

bk.key.set_repeat(True)             # also deliver held-key repeats as KEYDOWN events (so Backspace can repeat)
bk.display.run(on_frame, on_event)
bk.display.quit()
```

By default a held key gives one `KEYDOWN`; `bk.key.set_repeat(True)` delivers the operating system's auto-repeat as
more of them, marked `event.repeat`. Typed text always repeats.

### The mouse

Mouse events carry the pointer position in your surface's coordinates (even if the window has been resized) and
`MOUSEMOTION` also carries `rel`, the movement since the previous one. `MOUSEWHEEL` carries `wheel`, in lines
(positive is up and to the right), and `MOUSEENTER` and `MOUSELEAVE` tell you when the pointer crosses the window's
edge. Touchpads scroll smoothly, so `wheel` can be fractional there (`event.precise` is True):

```python window
import brightkiln as bk

screen = bk.display.set_mode((640, 360), "Mouse")
position = [320, 180]
zoom = 1.0

def on_event(event):
    global zoom
    if event.type == bk.MOUSEWHEEL:
        zoom = max(0.2, min(5.0, zoom * 1.1 ** event.wheel[1]))      # scroll to zoom
    elif event.type == bk.MOUSEMOTION and bk.mouse.is_down(bk.BUTTON_LEFT):
        position[0] += event.rel[0]                                  # drag with the left button
        position[1] += event.rel[1]

def on_frame(surface):
    surface.fill((16, 18, 28))
    if not bk.display.has_focus():                                   # the window is not the active one
        surface.fill((10, 10, 14))
    bk.draw.circle(surface, (240, 170, 60), tuple(position), int(30 * zoom))
    mouse_x, mouse_y = bk.mouse.get_pos()                            # state: where the pointer is now
    bk.draw.line(surface, (255, 255, 255, 90), (mouse_x, 0), (mouse_x, 360))
    bk.draw.line(surface, (255, 255, 255, 90), (0, mouse_y), (640, mouse_y))

bk.display.run(on_frame, on_event)
bk.display.quit()
```

`bk.mouse.get_pressed()` gives `(left, middle, right)` as booleans, `bk.mouse.is_down(button)` checks any button (1 to
5 are left, middle, right, back and forward), and `bk.mouse.in_window()` says whether the pointer is over the window.
`bk.mouse.set_visible(False)` hides the cursor, and `bk.mouse.set_grab(bk.GRAB_CONFINED)` keeps it inside the window
(`GRAB_LOCKED` holds it still so you can steer with `rel`, as a first-person camera does). Not every platform
supports every grab mode; an unsupported one raises `BrightkilnError`.

### Cursor shapes and dropped files

`set_cursor` changes the cursor's shape while it is over a window: `bk.CURSOR_TEXT` over text, `CURSOR_HAND` over
something to click, `CURSOR_CROSSHAIR` for aiming, the `CURSOR_RESIZE_` arrows over edges, `CURSOR_GRAB` and
`CURSOR_GRABBING` for panning, and more (see the reference). Each window has its own; `bk.mouse.set_cursor` sets the
main window's. It is cheap to call every frame, which is the easy way to keep it right.

Files dragged from the desktop onto a window arrive as events. `DROPHOVER` comes for each file as a drag enters the
window (to show that a drop is welcome), `DROPFILE` for each file dropped, and `DROPCANCEL` if the drag leaves
without a drop. `event.path` is always the full path, and `event.index` numbers the files of one drop from 0:

```python window
import brightkiln as bk

screen = bk.display.set_mode((640, 360), "Drop files here")
font = bk.Font.builtin()
dropped, hovering = [], False

def on_event(event):
    global hovering
    if event.type == bk.DROPHOVER:
        hovering = True
    elif event.type == bk.DROPCANCEL:
        hovering = False
    elif event.type == bk.DROPFILE:
        hovering = False
        if event.index == 0:                       # a new drop: forget the last one
            dropped.clear()
        dropped.append(event.path)
    return event.type != bk.QUIT

def on_frame(surface):
    surface.fill((40, 60, 40) if hovering else (16, 18, 28))
    bk.display.set_cursor(bk.CURSOR_GRABBING if hovering else bk.CURSOR_ARROW)
    for i, path in enumerate(dropped[-15:]):
        font.draw(surface, path, (10, 10 + 22 * i), 16)

bk.display.run(on_frame, on_event)
bk.display.quit()
```

A drop carries no pointer position (no system reports it during a drag). Drops work on macOS, Windows and X11, not
yet on Wayland.

`demos/windows/window_demo.py` has a cell for each cursor shape (hover one to see it; C forces each shape in turn) and
lists the last hover, drop and cancel events from either of its windows.

### Focus

`FOCUSLOST` and `FOCUSGAINED` events (and `bk.display.has_focus()`) tell you when the player clicks away. While the
window is not focused, key-up events never arrive, so the library treats every key and mouse button as released
when focus is lost, and your "held" state can never get stuck. A good game pauses on `FOCUSLOST`.

### Try it

`python3 demos/input/input_demo.py` shows everything above live: every key you press (by name, code and scancode), the
modifiers, the pointer, the wheel, the typed text and a log of events. It is the quickest way to see what a particular
keyboard or mouse reports. Add `--gpu` for the GPU window.

## 7. The callback loop: `run()`

The loop above is *polling*: your code asks the window for events. On macOS the operating system takes over
while you hold a window by its edge or title bar, so a polling loop **freezes** until you let go. The
callback loop avoids this: you hand your code to `run()` and the window system calls it.

```python window
import brightkiln as bk

screen = bk.display.set_mode((640, 360), "Callbacks")
state = {"x": 0}

def on_frame(surface):                        # called whenever a frame is due
    state["x"] = (state["x"] + 4) % 640
    surface.fill((16, 18, 28))
    bk.draw.circle(surface, (240, 170, 60), (state["x"], 180), 30)
    # no flip() here: the loop shows the frame for you

def on_event(event):                          # optional
    if event.type == bk.KEYDOWN and event.key == bk.K_ESCAPE:
        return False                          # False stops the loop

bk.display.run(on_frame, on_event, fps=60)    # returns when the loop stops (the close button also stops it)
bk.display.quit()
```

The rules: return `False` from either callback to stop; do not call `flip()` yourself; if a callback raises an
exception the loop stops and the exception is raised from `run()`. `fps=60` is the default for the software
window; `fps=0` means "as fast as possible". Use whichever style you like: both do the same job.

## 8. A small game

Here is everything together: catch the falling stars with the paddle. Move with the left and right arrows.
Miss five and the game ends.

```python window
import random
import brightkiln as bk

W, H = 640, 400
random.seed(1)
screen = bk.display.set_mode((W, H), "Catch the stars")
font = bk.Font.builtin()

paddle_x, paddle_w, paddle_h = W // 2, 90, 14
paddle_y = H - 30
stars = []                    # each star is [x, y, speed]
held = set()
score = misses = 0

def on_event(event):
    if event.type == bk.KEYDOWN:
        if event.key == bk.K_ESCAPE:
            return False
        held.add(event.key)
    elif event.type == bk.KEYUP:
        held.discard(event.key)

def on_frame(surface):
    global paddle_x, score, misses
    paddle_x += 8 * ((bk.K_RIGHT in held) - (bk.K_LEFT in held))
    paddle_x = max(paddle_w // 2, min(W - paddle_w // 2, paddle_x))

    if random.random() < 0.04:                                  # now and then, drop a new star
        stars.append([random.randrange(20, W - 20), -10, random.uniform(2, 5)])
    for star in stars[:]:                                       # [:] so we can remove while looping
        star[1] += star[2]
        on_paddle = abs(star[0] - paddle_x) < paddle_w // 2 + 8
        if paddle_y - 12 < star[1] < paddle_y + paddle_h and on_paddle:
            stars.remove(star)
            score += 1
        elif star[1] > H + 10:
            stars.remove(star)
            misses += 1

    surface.fill((16, 18, 28))
    for sx, sy, _ in stars:
        bk.draw.polygon(surface, (255, 220, 90), [(sx, sy - 9), (sx + 3, sy - 3), (sx + 9, sy - 3),
                                                  (sx + 4, sy + 2), (sx + 6, sy + 9), (sx, sy + 5),
                                                  (sx - 6, sy + 9), (sx - 4, sy + 2), (sx - 9, sy - 3),
                                                  (sx - 3, sy - 3)])
    bk.draw.rect(surface, (80, 200, 140), (paddle_x - paddle_w // 2, paddle_y, paddle_w, paddle_h))
    font.draw(surface, f"score {score}   misses {misses}/5", (12, 10), 22)
    return misses < 5                                           # False ends the game

bk.display.run(on_frame, on_event)
bk.display.quit()
print("final score:", score)
```

## 9. Timers

Things that should happen "in two seconds" or "every half second" (a respawn, a blinking cursor, a cooldown) are
timers. `bk.timer.after(ms, function)` calls your function once, `ms` milliseconds from now, and
`bk.timer.every(ms, function)` calls it over and over. Both return a `Timer`, which you can keep and `cancel()`.

```python window
import brightkiln as bk

screen = bk.display.set_mode((640, 360), "Timers")
font = bk.Font.builtin()
state = {"blink": True, "seconds": 0, "message": ""}

bk.timer.every(500, lambda: state.update(blink=not state["blink"]))        # blink twice a second
bk.timer.every(1000, lambda: state.update(seconds=state["seconds"] + 1))   # a clock
bk.timer.after(2000, lambda: state.update(message="two seconds have passed"))

def on_frame(surface):
    surface.fill((16, 18, 28))
    if state["blink"]:
        bk.draw.circle(surface, (240, 170, 60), (320, 150), 40)
    font.draw(surface, f"seconds: {state['seconds']}", (20, 20), 24)
    font.draw(surface, state["message"], (20, 300), 24, (140, 220, 160))

bk.display.run(on_frame)          # run() keeps the timers going
bk.timer.cancel_all()
bk.display.quit()
```

Timers do not run in the background. They run **on your own thread, between your own frames**: whenever your loop
handles events (`bk.event.get()`, a GPU window's `events()`, or every frame of `run()`). So a timer's function can use
your game's data freely, with no locks, and its precision is that of your loop: a 60 fps loop checks about every
16 milliseconds. A program with no window can call `bk.timer.update()` itself.

A few rules worth knowing:

- If the program falls behind, a repeating timer fires **once** for the ticks it missed and then carries on at its
  original rhythm, so there is never a burst of catch-up calls.
- A timer made inside a timer's function waits for the next update, so a function cannot trap the program in a loop.
- If functions raise exceptions, every function that was due still runs, and then the first exception is raised.
- Timers that are due together run in the order they were made.

A timer made with no function sends a `TIMER` event instead, which suits code that already handles events (its
`event.timer` tells you which timer it was):

```python window
import brightkiln as bk

screen = bk.display.set_mode((400, 200), "Timer events")
spawn = bk.timer.every(300)                   # no function: a TIMER event arrives instead
stars = []

def on_event(event):
    if event.type == bk.TIMER and event.timer is spawn:
        stars.append(len(stars) * 40 + 20)
        if len(stars) == 8:
            spawn.cancel()                    # enough

def on_frame(surface):
    surface.fill((16, 18, 28))
    for x in stars:
        bk.draw.circle(surface, (255, 220, 90), (x, 100), 12)

bk.display.run(on_frame, on_event)
bk.timer.cancel_all()
bk.display.quit()
```

For tests, and for simulations that should run at any speed, make your own scheduler with a **manual clock**. It
moves only when you say so, so timing becomes exact and instant:

```python
import brightkiln as bk

clock = bk.Scheduler(manual=True)         # time stands still until we advance it
log = []

clock.after(500, lambda: log.append("half a second"))
ticker = clock.every(200, lambda: log.append("tick"))

for _ in range(10):
    clock.advance(100)                    # pretend 100 ms went by...
    clock.update()                        # ...and run whatever came due
ticker.cancel()

assert log == ["tick", "tick", "half a second", "tick", "tick", "tick"]   # ticks at 200, 400, 600, 800, 1000
assert clock.now() == 1000
```

## 10. Using the GPU

If the library was built with `--features gpu`, you can draw on the GPU instead. A `bk.gpu.Canvas` accepts
the **same** `bk.draw` calls as a `Surface` and produces the same pixels (translucent blending can differ by a
rounding step), so most code only changes where the target comes from. Check `bk.gpu.is_available()` if your
program should work without a GPU.

A canvas needs no window. `read()` copies it back to an ordinary `Surface`:

```python gpu
import brightkiln as bk

canvas = bk.gpu.Canvas((320, 200))                        # a GPU drawing surface
canvas.clear((20, 24, 40))
bk.draw.circle(canvas, (240, 170, 60), (160, 100), 50)    # the very same draw calls
bk.draw.rect(canvas, (200, 60, 60), (20, 20, 80, 40))

picture = canvas.read()                                   # back to a normal Surface
assert picture.get_at((160, 100)) == (240, 170, 60, 255)
bk.image.save(picture, "gpu.png")
print("rendered on", bk.gpu.default_context().adapter)
```

A `bk.gpu.Window` is a window whose canvas is drawn by the GPU. Pictures to draw are uploaded once as
`Image`s, then drawn as often as you like:

```python gpu window
import brightkiln as bk

font = bk.Font.builtin()
with bk.gpu.Window((640, 360), "GPU window") as window:    # the with-block closes the window for you
    sprite_surface = bk.Surface((32, 32))
    bk.draw.circle(sprite_surface, (240, 170, 60), (16, 16), 14)
    sprite = window.image(sprite_surface)                  # upload once

    state = {"x": 0}

    def on_frame(canvas):
        state["x"] = (state["x"] + 4) % 640
        canvas.clear((16, 18, 28))
        canvas.blit(sprite, (state["x"], 160))             # draw it as often as you like
        font.draw(canvas, f"x = {state['x']}", (12, 10), 24, (255, 255, 255))

    window.run(on_frame)                                   # GPU windows are paced by the display's refresh rate
```

Two things to remember. Images and canvases belong to one GPU "context": an image made by `window.image(...)`
only draws on that window's canvas, and mixing them raises `BrightkilnError`. And the canvas keeps the size you
asked for even if the window is resized: it is scaled to fit.

## 11. Sprites and transforms

`blit` can do more than copy a picture. Its keywords pick part of the picture, and scale, turn, mirror and fade
it, on a `Surface` and on a GPU `Canvas` alike:

| Keyword | What it does |
|---|---|
| `area=(x, y, w, h)` | draw only that part of the picture, e.g. one frame of a sprite sheet |
| `pivot=(x, y)` or `"center"` | the point of the drawn part that lands on `dest`; scaling and turning happen about it (default: the top-left corner) |
| `scale=2` or `scale=(2, 0.5)` | make it bigger or smaller, the same both ways or not |
| `angle=30` | turn it 30 degrees clockwise |
| `flip=(True, False)` | mirror it left-right (and/or upside down) in place |
| `alpha=128` | fade it (0 invisible, 255 as it is) |
| `tint=(255, 120, 120)` | multiply its colours (and alpha, with a fourth number) by these: white leaves it as it is, red makes it redder |
| `blend="add"` | add it to what is there instead of covering it, so it glows (`"alpha"`, the usual see-through mix, is the default) |

With any of them, `dest` may be fractional, so a sprite can move smoothly by less than a pixel a frame. Pixels
are not smoothed: each one shows the nearest pixel of the picture, which keeps pixel art crisp.

### A sprite sheet

A **sprite sheet** keeps the frames of an animation side by side in one picture. Draw frame `n` by giving its
rectangle as `area`; to make a character face the other way, flip it instead of drawing a second set of frames:

```python
import brightkiln as bk

FRAME = 16
sheet = bk.Surface((FRAME * 4, FRAME))                 # four frames of a little walker
for i, step in enumerate((-3, 0, 3, 0)):
    x = i * FRAME
    bk.draw.rect(sheet, (230, 120, 60), (x + 5, 3, 6, 7))               # body
    bk.draw.line(sheet, (60, 70, 120), (x + 8, 10), (x + 8 + step, 15))  # legs
    bk.draw.line(sheet, (60, 70, 120), (x + 8, 10), (x + 8 - step, 15))
    bk.draw.rect(sheet, (255, 255, 255), (x + 9, 4, 2, 2))              # an eye: it faces right

def frame(n):
    return (n % 4 * FRAME, 0, FRAME, FRAME)            # where frame n is on the sheet

screen = bk.Surface((160, 40))
screen.fill((22, 26, 40))
for n in range(4):
    screen.blit(sheet, (n * 20, 4), frame(n))                         # the walk cycle, facing right
    screen.blit(sheet, (80 + n * 20, 4), frame(n), flip=(True, False))  # and facing left
bk.image.save(screen, "walk.png")

# Flipping mirrors the frame in place: the eye moves from the right side to the left.
assert screen.get_at((9, 8)) == (255, 255, 255, 255)
assert screen.get_at((80 + 15 - 9, 8)) == (255, 255, 255, 255)
```

### Turning, scaling and the pivot

The pivot decides what stays put. Turn about `"center"` and a sprite spins on the spot; scale with the pivot at
the bottom middle and its feet stay on the ground while it grows. Quarter turns and whole-number scales are
exact:

```python
import brightkiln as bk

arrow = bk.Surface((8, 4))
arrow.fill((80, 200, 140))
bk.draw.rect(arrow, (255, 255, 255), (6, 0, 2, 4))   # a white tip at the right end

screen = bk.Surface((100, 100))
screen.blit(arrow, (50, 50), pivot=(0, 2), angle=90)         # turned clockwise about its left middle: points down
assert screen.get_at((50, 57)) == (255, 255, 255, 255)       # the tip is now at the bottom

screen = bk.Surface((100, 100))
screen.blit(arrow, (50, 90), pivot=(4, 4), scale=4)          # bottom middle on (50, 90), four times the size
assert screen.get_at((50 - 16, 90 - 1)) == (80, 200, 140, 255)  # the left edge, standing on the line y = 90
assert screen.get_at((50, 90)) == (0, 0, 0, 0)                   # and nothing below it

screen.blit(arrow, (20, 20), pivot="center", angle=33.5, scale=(3, 1.5), alpha=200)  # any mix works
```

### Clipping

A **clip rectangle** limits every drawing call (`fill`, `draw.*`, `blit`, text) to part of the target, which is
handy for panels, mini-maps and scrolling strips. `set_clip(None)` lifts it:

```python
import brightkiln as bk

screen = bk.Surface((200, 100))
screen.set_clip((50, 20, 100, 60))                   # the panel
screen.fill((30, 34, 56))                            # fills only the panel
for x in range(0, 200, 30):
    bk.draw.circle(screen, (240, 170, 60), (x, 50), 14)   # circles near the edges are cut off
screen.set_clip(None)
bk.draw.rect(screen, (120, 130, 180), (48, 18, 104, 64), 2)  # a frame round the panel, outside the clip

assert screen.get_at((10, 50)) == (0, 0, 0, 0)       # nothing was drawn outside the panel
```

### Animating it

Put it together in a window: pick the frame from the time, and the direction from where the walker is going.
On the GPU the calls are the same; upload the sheet once with `window.image(sheet)` and blit that.

```python window
import brightkiln as bk

W, H = 480, 200
screen = bk.display.set_mode((W, H), "Walker")
FRAME = 16
sheet = bk.Surface((FRAME * 4, FRAME))
for i, step in enumerate((-3, 0, 3, 0)):
    x = i * FRAME
    bk.draw.rect(sheet, (230, 120, 60), (x + 5, 3, 6, 7))
    bk.draw.line(sheet, (60, 70, 120), (x + 8, 10), (x + 8 + step, 15))
    bk.draw.line(sheet, (60, 70, 120), (x + 8, 10), (x + 8 - step, 15))
    bk.draw.rect(sheet, (255, 255, 255), (x + 9, 4, 2, 2))

walker = {"x": 40.0, "dir": 1, "time": 0.0}

def on_frame(surface):
    dt = 1 / 60
    walker["time"] += dt
    walker["x"] += walker["dir"] * 90 * dt                       # 1.5 pixels a frame: fractional is fine
    if not 30 <= walker["x"] <= W - 30:
        walker["dir"] = -walker["dir"]                           # turn round at the edges
    n = int(walker["time"] * 8) % 4                              # eight frames a second
    surface.fill((22, 26, 40))
    bk.draw.rect(surface, (40, 60, 50), (0, 150, W, H - 150))
    surface.blit(sheet, (walker["x"], 150), (n * FRAME, 0, FRAME, FRAME),
                 pivot=(FRAME / 2, FRAME), scale=4, flip=(walker["dir"] < 0, False))
    surface.blit(sheet, (W - 60, 50), (n * FRAME, 0, FRAME, FRAME),
                 pivot="center", scale=3, angle=walker["time"] * 120)   # one spinning on the spot

bk.display.run(on_frame)
bk.display.quit()
```

### Sheets and animations, without the arithmetic

Working out frame rectangles and frame numbers by hand gets old quickly. A `SpriteSheet` cuts a picture into
equal frames (with an optional margin and spacing), and an `Animation` keeps track of which frame to show: give it
the frame numbers and how long each lasts, call `update(dt)` every frame, and draw `sheet[anim.frame]`. It can
loop, play once and stop (`"once"`, with `anim.finished` to tell you), or go back and forth (`"pingpong"`), and each
frame can have its own time:

```python
import brightkiln as bk

picture = bk.Surface((64, 16))                        # the 4-frame walker from above, say
sheet = bk.SpriteSheet(picture, (16, 16))
walk = bk.Animation(sheet, 0.125)                     # every frame, eight a second, looping
idle = bk.Animation([0, 3], [1.5, 0.1])               # stand still, with a quick blink now and then
wave = bk.Animation([1, 2, 3], 0.1, "pingpong")       # 1, 2, 3, 2, 1, 2, ...

screen = bk.Surface((100, 40))
dt = 1 / 60
for _ in range(25):                                   # 25 frames: about 0.42 seconds
    walk.update(dt)
    screen.fill((22, 26, 40))
    screen.blit(picture, (50, 36), sheet[walk.frame], pivot=(8, 16), scale=2)
assert walk.frame == 3                                # 0.42 s at eight frames a second: the fourth frame
```

The time is counted in whole microseconds, so a game that feeds the same `dt`s always shows the same frames.

### Drawing into an image (GPU)

On the GPU, `canvas.to_image()` turns what a canvas shows into a `gpu.Image` without leaving the GPU: draw a
mini-map, a fancy background or a whole scene once, then blit it scaled, turned or faded like any other image. In a
window, make the offscreen canvas on the window's context so its images can be drawn on the window:

```python gpu window
import brightkiln as bk

window = bk.gpu.Window((320, 200), "Render to texture")
radar = window.context.canvas((64, 64))               # an offscreen canvas the window can use
spin = 0.0
running = True
while running:
    for event in window.events():
        if event.type == bk.QUIT:
            running = False
    spin += 3
    radar.clear((10, 40, 20))                         # draw the radar...
    bk.draw.circle(radar, (60, 200, 90), (32, 32), 30, 1)
    bk.draw.circle(radar, (240, 220, 80), (44, 24), 3)
    image = radar.to_image()                          # ...turn it into an image...
    window.canvas.clear((22, 26, 40))
    window.canvas.blit(image, (90, 100), pivot="center", angle=spin, scale=2)           # ...and use it twice
    window.canvas.blit(image, (240, 100), pivot="center", scale=(1.5, 0.75), alpha=160)
    window.flip()
window.close()
```

`demos/windows/sprite_demo.py` is a larger version of all this, in a software or GPU window (`--gpu`).

## 12. Input actions

So far the games have asked about keys: "is the right arrow held?". That works until a player wants to use WASD, a
gamepad, or a key of their own choosing. **Actions** put a name between the game and the input: the game asks "how
far is `move` pushed?" and "was `jump` pressed?", and which keys, mouse buttons and pad controls count is a list of
bindings that can change while the game runs.

There are two kinds. A **button** action is down, pressed or released, like a key. An **axis** action has a value from
-1 to 1: from a stick, from a trigger, or from two keys (the first gives -1, the second +1). Here is the star catcher
from section 8 again, steered by an axis that listens to the arrows, A and D, the left stick and the d-pad:

```python window
import random
import brightkiln as bk
from brightkiln import actions, gamepad

W, H = 640, 400
random.seed(1)
bk.display.set_mode((W, H), "Catch the stars (with actions)")
font = bk.Font.builtin()
pads = gamepad.Gamepads()
controls = actions.Actions("""
    axis move (deadzone 0.1) = keys left right, keys a d, pad left_x, pads dpad_left dpad_right
    button quit = key escape, pad back
""")

paddle_x, paddle_w = W / 2, 90
stars, score = [], 0

def on_event(event):
    controls.handle(event)                  # every event: the actions keep what they use

def on_frame(surface):
    global paddle_x, score
    for e in pads.update():                 # and every gamepad event
        controls.handle(e)
    controls.update()                       # once a frame, after the events; the reads answer for this frame
    if controls.pressed("quit"):
        return False

    paddle_x += 9 * controls.value("move")  # keys give -1 or 1; a stick half-way gives about 0.5
    paddle_x = max(paddle_w / 2, min(W - paddle_w / 2, paddle_x))
    if random.random() < 0.04:
        stars.append([random.randrange(20, W - 20), -10, random.uniform(2, 5)])
    for star in stars[:]:
        star[1] += star[2]
        if H - 42 < star[1] < H - 16 and abs(star[0] - paddle_x) < paddle_w / 2 + 8:
            stars.remove(star)
            score += 1
        elif star[1] > H + 10:
            stars.remove(star)

    surface.fill((16, 18, 28))
    for sx, sy, _ in stars:
        bk.draw.circle(surface, (255, 220, 90), (sx, int(sy)), 7)
    bk.draw.rect(surface, (80, 200, 140), (int(paddle_x - paddle_w / 2), H - 30, paddle_w, 14))
    font.draw(surface, f"score {score}", (12, 10), 22)

bk.display.run(on_frame, on_event)
bk.display.quit()
pads.close()
```

The pattern is the same in every loop and both kinds of window: give the actions every event, call `update()` once a
frame, then read. With the polling loop it looks like this (with a GPU window, the events come from
`window.events()` and the frame is `window.canvas`; nothing else changes):

```python window
import brightkiln as bk
from brightkiln import actions, gamepad

screen = bk.display.set_mode((480, 320), "Actions in a polling loop")
clock = bk.Clock()
pads = gamepad.Gamepads()
controls = actions.Actions("""
    axis move_x = keys left right, keys a d, pad left_x
    axis move_y = keys up down, keys w s, pad left_y
    button grow = key space, mouse left, pad south
""")

x, y = 240.0, 160.0
running = True
while running:
    for e in bk.event.get():
        if e.type == bk.QUIT:
            running = False
        controls.handle(e)
    for e in pads.update():
        controls.handle(e)
    controls.update()

    dx, dy = controls.vector("move_x", "move_y")    # a direction, never longer than 1: diagonals are not faster
    x, y = x + 4 * dx, y + 4 * dy
    if controls.pressed("grow"):
        print("grow pressed")                       # once per press, however long it is held
    radius = 30 if controls.down("grow") else 18

    screen.fill((16, 18, 28))
    bk.draw.circle(screen, (240, 170, 60), (int(x), int(y)), radius)
    bk.display.flip()
    clock.tick(60)
bk.display.quit()
pads.close()
```

`pressed` and `released` are true for exactly one frame per press and release, even for a tap shorter than a frame.
Losing the window focus releases every key, and a pad that is unplugged releases its controls, so nothing gets stuck.

### A controls screen

Players like to choose their own controls. The pieces a controls screen needs are all on `Actions`:

- `labels(action, kind)` shows an action's bindings the way the player's pad prints them: "A" on an Xbox pad,
  "Cross" on a PlayStation pad. The kind is the connected pad's `PadInfo.kind`.
- `listen(action)` waits for the player to press something, on any device; `take_listened()` gives it as a binding.
  Whatever was used to pick the row is already held, so it is not heard; and the input heard fires nothing in the
  game, so binding Space to "jump" does not make the player jump.
- `conflicts(binding)` says which actions already use an input, so the screen can warn and move it.
- `save()` and `load(text)` keep the bindings in a file, as text a player could even edit.

This example plays the player's part with made-up events and a virtual pad, so it runs without a window; in a game
the events come from the loop as above.

```python
import brightkiln as bk
from brightkiln import actions, gamepad

DEFAULTS = """
    axis move_x = keys left right, pad left_x
    button jump = key space, pad south
    button fire = key f, mouse left, pad right_shoulder
"""
controls = actions.Actions(DEFAULTS)
pads = gamepad.Gamepads(virtual_only=True)
player_pad = pads.add_virtual("the player's pad", "xbox")

def frame():
    for e in pads.update():
        controls.handle(e)
    controls.update()

def tap(key):                                       # the player presses and lets go of a key
    controls.handle(bk.Event(bk.KEYDOWN, key=key))
    controls.handle(bk.Event(bk.KEYUP, key=key))
    frame()

frame()
kind = pads.info(pads.pads()[0]).kind               # "xbox"
for name in controls.names():
    print(f"{name:7} {', '.join(controls.labels(name, kind))}")

# The player picks "jump" and presses F.
controls.listen("jump")
tap(bk.K_f)
heard = controls.take_listened()
assert heard == "key f" and not controls.pressed("fire")    # heard, and it fired nothing

clash = [name for name in controls.conflicts(heard) if name != "jump"]
print(f"{actions.label(heard)} is used by {clash}")        # F is used by ['fire']
for name in clash:                                          # a real screen would ask; this one moves it
    controls.unbind(name, heard)
controls.bind("jump", heard)
print("jump:", controls.labels("jump", kind))               # ['Space', 'A', 'F']

# Listening for an axis action hears a stick as the whole axis.
controls.listen("move_x")
player_pad.set_stick("right", 0.8, 0.0)
frame()
controls.clear_bindings("move_x")
controls.bind("move_x", controls.take_listened())          # "pad right_x"
print("move_x:", controls.labels("move_x", kind))           # ['Right Stick X']

# Keep the player's choice, and load it next time.
with open("controls.txt", "w", encoding="utf-8") as f:
    f.write(controls.save())
next_time = actions.Actions(DEFAULTS)
with open("controls.txt", encoding="utf-8") as f:
    next_time.load(f.read())
assert next_time.bindings("jump") == ["key space", "pad south", "key f"]

try:
    next_time.load("button jump = key spcae")              # a typo in a hand-edited file
except ValueError as e:
    print(e)                                                # names the line; nothing changed
assert next_time.bindings("jump") == ["key space", "pad south", "key f"]
pads.close()
```

`unbind` removes one binding exactly as written. When the clash is part of a binding (one key of a pair such as `keys a
d`, or half of a stick), find the overlapping binding among `bindings(name)` and remove that.
`demos/input/actions_demo.py` is a complete controls screen: it rebinds with the keyboard, the mouse or a pad, takes an
axis as a stick or as two keys or buttons, asks what to do about a clash, saves, loads and resets to the defaults. The
[reference](reference.md#bindings-text) has the bindings text in full.

### Two players, and shortcuts

For two players on one screen, give each their own set of actions and limit it to their pad. Feed both sets every
event: each reads only its own pad (and the keyboard and mouse, so you can also give one player the keyboard and not
the other).

```python
import brightkiln as bk
from brightkiln import actions, gamepad

CONTROLS = "button jump = pad south; axis move_x = pad left_x, pads dpad_left dpad_right"
pads = gamepad.Gamepads(virtual_only=True)   # a real game: gamepad.Gamepads()
players = [actions.Actions(CONTROLS), actions.Actions(CONTROLS)]
first, second = pads.add_virtual(), pads.add_virtual()   # stand-ins for two real pads

def frame():
    for e in pads.update():
        if e.type == gamepad.ADDED:
            # "Press a button to join" is friendlier; here each new pad goes to the first player without one.
            for p in players:
                if p.pad is None or p.pad_lost:
                    p.pad = e.pad
                    break
        for p in players:
            p.handle(e)
    for p in players:
        p.update()

frame()
second.press("south")
frame()
assert [p.pressed("jump") for p in players] == [False, True]

second.remove()                 # player 2's pad goes away
frame()
assert players[1].pad_lost      # show "reconnect", and assign the next pad that joins
pads.close()
```

A set with no pad (the default) reads every pad, as before. A pad that comes back has a new id, which is why the
code above hands it out again.

**Shortcuts** such as Ctrl+S are chords: `key ctrl+s`. When the player presses Ctrl+S, the chord wins over a plain
`key s` bound in the same set, so "save" does not also walk backwards; a plain key with no chord on it still fires with
modifiers held, so Shift to run and W to walk work together. `listen` hears chords too, and `label` shows them as
"Ctrl+S".

```python
import brightkiln as bk
from brightkiln import actions

editor = actions.Actions("button back = key s; button save = key ctrl+s; button run = key lshift")
editor.handle(bk.Event(bk.KEYDOWN, key=bk.K_LCTRL))
editor.handle(bk.Event(bk.KEYDOWN, key=bk.K_s))
editor.update()
assert editor.pressed("save") and not editor.down("back")
print(actions.label("key ctrl+s"))   # Ctrl+S
```

## 13. Collision

The games so far have kept things apart with a few comparisons: "is the star below the paddle and within its width?".
That stops working once there are slopes, round things and walls everywhere. `brightkiln.collide` answers the
questions a game asks of its shapes: do these two overlap, and how; what does this ray meet first; where does this
moving shape first touch something; and, for a character, how far can it move, and does it end up on the floor?

### Shapes and contacts

There are four kinds of shape: `Rect(x, y, w, h)`, `Circle(center, radius)`, `Polygon(points)` (convex, 3 to 8
points) and `Segment(a, b)` (a line with no thickness). Coordinates are the screen's, with y down, and points are
`(x, y)` tuples. Shapes never change: `translated` gives a moved copy.

`a.collide(b)` returns None when the shapes are apart, or a `Contact`: the `normal`, a unit vector pointing from `a`
toward `b`; the `depth`, how far to move `b` along the normal (or `a` against it) to separate them; and the `points`
where they meet. Every shape includes its edge, so shapes that only touch overlap with depth 0.

```python
from brightkiln import collide

box = collide.Rect(100, 100, 50, 50)
ball = collide.Circle((160, 125), 15)          # its left edge at x = 145, inside the box's right edge at 150
hit = box.collide(ball)
print(hit.normal, hit.depth)                   # (1.0, 0.0) 5.0: push the ball 5 pixels right to separate them
assert hit.normal == (1.0, 0.0) and abs(hit.depth - 5) < 1e-4

ball = ball.translated((5, 0))                 # now they only touch
assert box.overlaps(ball) and box.collide(ball).depth == 0.0
assert not box.overlaps(ball.translated((0.5, 0)))

roof = collide.Polygon.rotated_rect((300, 100), (120, 20), 30)   # turned 30 degrees clockwise
gem = collide.Polygon.regular((300, 300), 20, 6)                 # a hexagon
print(roof.points, gem.aabb())
```

### Rays

`shape.raycast(from_, to)` follows the segment from `from_` to `to` and returns the first `RayHit`: `t` (0 at
`from_`, 1 at `to`), the `point` and the surface's `normal`, facing back toward the start. Line of sight, a laser, or
"what is under the mouse" are rays.

```python
from brightkiln import collide

wall = collide.Rect(200, 0, 20, 400)
hit = wall.raycast((0, 100), (400, 100))
assert hit.point == (200.0, 100.0) and hit.normal == (-1.0, 0.0) and hit.t == 0.5
assert wall.raycast((0, 100), (150, 100)) is None   # stops short
```

### A world of shapes: the grid

A game has many shapes, and testing every one against every other gets slow. A `SpatialGrid` files each shape
under the square cells it covers, so a question only looks at the shapes nearby. `insert` returns an id (an int from
1 up, never reused) and keeps a number of yours with the shape, here what kind of thing it is. Every list comes back
sorted by id, so the same world always gives the same answers.

```python
from brightkiln import collide

WALL, COIN = 1, 2
world = collide.SpatialGrid(64)                # cells about the size of a typical shape work well
floor = world.insert(collide.Rect(0, 400, 640, 40), WALL)
coins = [world.insert(collide.Circle((x, 380), 8), COIN) for x in (100, 200, 300)]

print(world.query_point((200, 380)))           # [3]: the shapes holding a point
print(world.query_aabb((90, 370, 120, 20)))    # [2, 3]: those whose boxes overlap a rectangle
print(world.pairs())                           # [] : no two shapes overlap
hand = collide.Circle((205, 385), 10)
for i in world.query_shape(hand):
    if world.user_data(i) == COIN:
        world.remove(i)                        # picked up
assert world.ids() == [floor, coins[0], coins[2]]
found = world.raycast((0, 380), (640, 380))
assert found[0] == coins[0]                    # (id, RayHit): the first shape along the ray
world.close()
```

### Moving a character: move-and-slide

To move a player, don't just add the velocity to its position and then fix overlaps: a fast player would go through
a thin wall. `world.move_and_slide(shape, motion)` sweeps the shape along `motion`, stops it a hair (the `skin`, 0.01
pixel) short of whatever it meets, and slides it along that surface for the rest of the way, the way a player slides
along a wall or walks up a gentle slope. It returns a `SlideResult`: `delta`, how far the shape went (move your shape
by it), the `hits`, and whether one of them was floor, wall or ceiling. A hit is floor when its normal is within 45
degrees (`floor_max_angle`) of up, ceiling when it is within that of down, and wall otherwise.

The grid is not changed: the player's own shape is in the grid too (so bullets and rays can hit it), so move it
yourself, and pass its id as `ignore` so the player does not collide with itself. Last, `result.clip(velocity)`
takes out the part of the velocity pushing into what was hit: standing builds up no falling speed, and a ceiling
stops a jump.

```python window
import brightkiln as bk
from brightkiln import collide

W, H = 640, 400
bk.display.set_mode((W, H), "Move and slide")
world = collide.SpatialGrid(64)
for shape in (collide.Rect(0, 360, W, 40), collide.Rect(0, 0, 20, 360), collide.Rect(W - 20, 0, 20, 360),
              collide.Rect(380, 300, 120, 20),                                  # a ledge
              collide.Polygon([(150, 360), (290, 280), (330, 280), (330, 360)])):  # a 30 degree slope
    world.insert(shape)
player = world.insert(collide.Rect(60, 200, 24, 36))
vx, vy, on_floor = 0.0, 0.0, False
dt = 1 / 60

def on_frame(surface):
    global vx, vy, on_floor
    keys = bk.key.get_pressed()
    vx = 220 * ((bk.K_RIGHT in keys or bk.K_d in keys) - (bk.K_LEFT in keys or bk.K_a in keys))
    if on_floor and bk.K_SPACE in keys:
        vy = -520                                  # jump
    vy = min(vy + 1400 * dt, 800)                  # gravity, with a top speed
    r = world.move_and_slide(world.get(player), (vx * dt, vy * dt), ignore=player)
    world.translate(player, r.delta)
    vx, vy = r.clip((vx, vy))
    on_floor = r.on_floor

    surface.fill((16, 18, 28))
    for i in world.ids():
        s = world.get(i)
        if isinstance(s, collide.Polygon):
            bk.draw.polygon(surface, (60, 70, 100), [(int(x), int(y)) for x, y in s.points])
        else:
            colour = (240, 170, 60) if i == player else (60, 70, 100)
            bk.draw.rect(surface, colour, (int(s.x), int(s.y), int(s.w), int(s.h)))
    for h in r.hits:                               # where the player touched, and the surface normal there
        x, y = h.point
        bk.draw.line(surface, (120, 230, 140), (int(x), int(y)), (int(x + h.normal[0] * 20), int(y + h.normal[1] * 20)))

bk.display.run(on_frame)
bk.display.quit()
world.close()
```

Two things this small version leaves out, which `demos/collision/collide_demo.py` shows. Standing on a slope, gravity
pulls the player a little into it each frame and the slide turns that into creeping down the slope; the demo keeps a
standing player on the ground with a short cast straight down instead of gravity. And a slide turns walking into a
too-steep slope into climbing it slowly; the demo walks with a plain cast there, which just stops.

Seen from above, there is no gravity, no floor and no ceiling: move in any direction and slide along whatever is in
the way, and treat every hit as a wall (the floor flags then mean nothing). This is all a top-down game needs:

```python
from brightkiln import collide

room = collide.SpatialGrid(64)
room.insert(collide.Rect(100, 0, 20, 300))             # a wall
room.insert(collide.Circle((60, 200), 20))             # a pillar
player = collide.Circle((80, 50), 10)
for _ in range(60):                                    # one second, pushing right and down at 200 pixels a second
    r = room.move_and_slide(player, (200 / 60, 200 / 60))
    player = player.translated(r.delta)
x, y = player.center
assert 89.9 < x < 90 and y > 100                       # stopped by the wall, slid down along it
assert not room.query_shape(player)                    # and never ends up inside anything
room.close()
```

### Fast things: swept casts

A bullet that moves 15 pixels a frame jumps over a 10 pixel wall if you only test where it is each frame. Ask where
it first touches something along the way instead: `world.cast(shape, motion)` returns `(id, CastHit)` for the first
shape it meets, with `t` the fraction of the motion it got through (or None).

```python
from brightkiln import collide

world = collide.SpatialGrid(64)
thin = world.insert(collide.Rect(100, 0, 4, 200))
bullet = collide.Circle((50, 100), 3)
step = (900 / 60, 0)                                   # 15 pixels a frame
for frame in range(10):
    found = world.cast(bullet, step)
    if found:
        hit_id, hit = found
        print(f"frame {frame}: hit {hit_id} at {hit.point}")   # frame 3: hit 1 at (100.0, 100.0)
        break
    bullet = bullet.translated(step)
assert found and found[0] == thin and found[1].normal == (-1.0, 0.0)
world.close()
```

### Layers and masks: who meets whom

Bullets should fly through coins, and ghosts through walls. Every shape is on one or more layers (a bit set, at first
`collide.DEFAULT_LAYER`, which is 1) and has a mask of the layers it meets (at first `collide.ALL_LAYERS`). Two shapes
meet only if each one's mask holds a layer of the other: `a.mask & b.layer` and `b.mask & a.layer` are both nonzero.
That decides `pairs()` and `contacts()`. Queries, casts and slides take a `mask=` too: only shapes on a layer in it
are looked at, and the `ignore`d shape's own mask applies as well, so a moving shape passed as `ignore` sees only
what it meets.

```python
from brightkiln import collide

WALLS, PLAYER, COINS, BULLETS = 1, 2, 4, 8             # one bit each
world = collide.SpatialGrid(64)
wall = world.insert(collide.Rect(300, 0, 20, 400))
coin = world.insert(collide.Circle((200, 100), 8))
world.set_layers(wall, WALLS, collide.ALL_LAYERS)
world.set_layers(coin, COINS, PLAYER)                  # coins only notice the player

bullet = collide.Circle((50, 100), 3)
hit = world.cast(bullet, (400, 0), mask=WALLS)         # bullets see walls, not coins
assert hit[0] == wall
assert world.cast(bullet, (400, 0))[0] == coin          # without the mask, the coin is first
world.close()
```

### Rigid bodies: the World

So far, nothing moved unless you moved it. A `World` adds bodies that move themselves: crates that fall and stack,
balls that bounce, things that get knocked about. It is a grid with physics on top, stepped at a fixed rate, and
each body is one of three kinds:

- `"static"`: level geometry. It never moves.
- `"kinematic"`: moves only by the velocity you give it, pushes dynamic bodies and is never pushed back. Moving
  platforms and characters are kinematic.
- `"dynamic"`: falls with gravity, bounces, rubs, and is pushed by everything else.

`world.add(shape, kind, ...)` returns a `Body`, which you read and change through its properties: `position` (the
shape's center), `velocity`, `shape`, `mass`, `restitution` (bounciness, 0 to 1), `friction` (0 for ice),
`gravity_scale`, `sensor` and `data` (a number of yours). Bodies do not rotate: a crate stays upright.

```python
from brightkiln import collide

world = collide.World(64)                              # gravity (0, 980) by default: down the screen
world.add(collide.Rect(0, 400, 640, 40), "static")     # the floor, its top at y = 400
crate = world.add(collide.Rect(100, 300, 40, 40), friction=0.6)
ball = world.add(collide.Circle((300, 100), 15), restitution=0.7)
print(crate.mass, ball.mass)                           # 1600.0 706.85...: area times density (1)

bounced = False
for frame in range(300):                               # five seconds at 60 frames a second
    world.step(1 / 60)
    bounced = bounced or ball.velocity[1] < 0
assert bounced
assert abs(crate.position[1] - 380) < 0.5              # resting on the floor
assert abs(ball.position[1] - 385) < 0.5 and abs(ball.velocity[1]) < 1   # bounced, then settled
crate.apply_impulse((crate.mass * 300, 0))             # a kick: 300 pixels a second to the right
world.step(1 / 60)
assert crate.velocity[0] > 250                         # friction already slowing it
world.close()
```

#### Stepping

`world.step(dt)` takes the frame's time and runs as many fixed steps (1/60 s by default) as that adds up to, saving
the rest for the next frame, so the physics behaves the same at any frame rate. It runs at most `max_substeps` (8) in
one call and drops the time beyond that, so a long stall does not freeze the game while it catches up. `world.alpha`
says how far the saved-up time is into the next step; to draw smoothly when the frame rate and step rate differ, draw
each body at `previous + (current - previous) * alpha`. A game that already runs its own fixed step, as the collision
demo does, calls `world.step_once()` once per tick instead.

`apply_impulse` changes a dynamic body's velocity at once (a hit, a jump); `apply_force` pushes through the steps of the
next `step` (wind, a thruster: call it every frame). The same calls in the same order give the same world, bit for
bit, on the same machine.

#### Contacts, sensors and events

`world.contacts()` lists what touched in the last fixed step: `BodyContact`s with the two bodies, the `Contact` (its
normal points from `a` to `b`, so a floor `a` under a crate `b` gives `(0, -1)`), and the impulses the solver used,
large for a landing. `world.events()` lists what started and stopped touching: `ContactEvent(a, b, begin)`. A
sensor body is reported like any other and pushes nothing, which makes pickups, triggers and damage zones.

```python
from brightkiln import collide

PLAYER, COINS = 2, 4
world = collide.World(64, gravity=(0, 0))             # seen from above: nothing falls
coin = world.add(collide.Circle((200, 100), 8), "static", sensor=True, layer=COINS, mask=PLAYER)
hero = world.add(collide.Circle((100, 100), 12), "kinematic", velocity=(240, 0), layer=PLAYER)
got = []
for frame in range(60):
    world.step(1 / 60)
    for e in world.events():
        if e.begin and coin in (e.a, e.b):
            got.append(frame)
            coin.remove()                              # collected
assert len(got) == 1 and not coin.alive
assert hero.position[0] > 330                          # the sensor never slowed the hero down
world.close()
```

`world.remove(body)` (or `body.remove()`) reports no end event for the contacts the body had: you removed it, so you
already know.

#### A character in a world

A character should not be a dynamic body: it would be shoved by every crate and bounce off slopes. Make it kinematic
and move it with `world.move_and_slide(body, motion, mask=...)`, exactly like the grid's slide in the section above:
the body passes through itself and only bodies on a layer in `mask` stop it. The slide does not move the body. Set
its `position` yourself and, for the step, give it the velocity of that move so the solver sees it coming and pushes
the crates it walks into. Leave the crates out of the slide's mask and the character walks through them, shoving
them along.

```python
from brightkiln import collide

LEVEL, HERO, CRATES = 1, 2, 4
STEP = 1 / 60
world = collide.World(64)
world.add(collide.Rect(0, 400, 640, 40), "static", layer=LEVEL)
hero = world.add(collide.Rect(100, 364, 24, 36), "kinematic", layer=HERO)
crate = world.add(collide.Rect(160, 370, 30, 30), layer=CRATES)

for frame in range(60):                                # walk right for a second
    r = world.move_and_slide(hero, (200 * STEP, 0), mask=LEVEL)   # the floor and walls stop it; crates do not
    start = hero.position
    hero.velocity = (r.delta[0] / STEP, r.delta[1] / STEP)        # the step moves it by exactly that much
    world.step_once()
    hero.position = (start[0] + r.delta[0], start[1] + r.delta[1])   # and put it exactly where the slide said
assert hero.position[0] > 300                          # walked on through
assert crate.position[0] > hero.position[0] + 20       # with the crate shoved along in front
world.close()
```

The collision demo does this for its platformer and its top-down room, and adds a moving platform (kinematic too),
coins (sensors) and bullets whose cast mask leaves out the coins and the player.

### Pitfalls

- y grows downwards, so up is `(0, -1)` and a floor's normal points up the screen: `(0, -1)`.
- A contact's normal points from the first shape to the second: `a.collide(b).normal` is the way to push `b` out.
- Pass the moving shape's own id as `ignore`, or it hits itself and goes nowhere.
- `move_and_slide` does not move anything in the grid: translate the shape by `delta` yourself.
- Ids are never reused, even after `clear()`: an old id never names a new shape, so a stale id just answers None.
- Shapes that only touch overlap with depth 0; the slide keeps a 0.01 pixel skin, so a player standing on the floor
  does not overlap it.
- Layers are bits: give each kind of thing its own (1, 2, 4, 8, ...) and combine them with `|`. Both masks must agree
  for two shapes to meet.
- A World's bodies do not rotate, and a dynamic body needs an area (or a mass): a dynamic `Segment` without a mass is
  refused.
- `World.step` drops the time beyond `max_substeps` steps, so after a stall things do not jump far ahead.
- A static body never moves by itself, even if you set a velocity (that raises `ValueError`); use a kinematic body
  for anything that moves on a path.
- Teleporting a body by setting `position` keeps its velocity; set `velocity` to `(0, 0)` too if it should arrive
  still.
- Pairs of static bodies are never reported in `World.contacts()`: level pieces that overlap are fine.

`python3 demos/collision/collide_demo.py` puts all of this together: a platformer and a top-down room (Tab switches; F1
shows the grid cells, outlines, contacts and normals). B drops crates and balls into the world, coins are sensors, and
the player is a kinematic body moved with move-and-slide that pushes the crates it walks into.

## 14. Camera and tilemaps

So far the screen has been the world: a point at (100, 50) was drawn at pixel (100, 50). A level bigger than the
window needs a camera to decide which part of the world shows, and a grid of tiles to build the level from.

### The camera

A `camera.Camera` draws into a screen rectangle, its `viewport`. It shows world point `center` at the viewport's
middle, `zoom` screen pixels per world unit. `world_to_screen` and `screen_to_world` convert, and `visible_world` is the
part of the world on screen now. A new camera shows world point (width / 2, height / 2) at the middle, so the world
and the viewport agree until it moves.

```python
from brightkiln import camera

cam = camera.Camera((0, 40, 320, 180))           # a 320 x 180 view, 40 pixels down the screen
cam.center = (1000, 300)                          # look at this world point
assert cam.world_to_screen((1000, 300)) == (160.0, 130.0)   # the viewport's middle
cam.zoom = 2                                      # twice as big: the view shows half as much
assert cam.visible_world.w == 160 and cam.visible_world.h == 90
cam.scroll((10, 0))                               # ten world units to the right
assert cam.screen_to_world((160, 130)) == (1010.0, 300.0)
cam.close()
```

Set the target's clip to `cam.viewport` before drawing through the camera, so nothing spills outside it.

### Bounds and pixel snapping

`bounds` keeps the view inside a world rectangle, usually the level's. On an axis where the level is smaller than the
view, the view is centred on it instead. `pixel_snap` (on by default) rounds the drawing `origin`, the screen point
that world (0, 0) lands on, to whole pixels, so scrolling pixel art moves by whole pixels and does not shimmer.
Snapping never shows anything outside the bounds.

```python
from brightkiln import camera

with camera.Camera((0, 0, 320, 180)) as cam:
    cam.bounds = (0, 0, 2000, 120)                # a long, low level
    cam.center = (-500, 0)                        # asks for too far left and up
    assert cam.center == (160.0, 60.0)            # left edge on the level; centred up and down (it is shorter)
    cam.center = (400.3, 60)
    assert cam.origin == (-240.0, 30.0)           # snapped: 160 - 400.3 is -240.3, rounded
    cam.pixel_snap = False
    assert abs(cam.origin[0] + 240.3) < 1e-3
```

### Following

`follow(point)` tells the camera where the player is, and `update(dt)` moves it. Call both every step. With a
`dead_zone`, the player can move around the middle of the view without the camera moving at all; the camera moves only
when the player pushes past the zone's edge. With a `follow_speed`, it catches up smoothly instead of at once: each
update moves it `follow_speed * dt` of the way, never past the target. A dead zone a little narrower than the jump
height keeps the view still while the player hops on the spot.

```python
from brightkiln import camera

with camera.Camera((0, 0, 320, 180)) as cam:
    cam.center = (0, 0)
    cam.dead_zone = (64, 32)                      # 32 either side, 16 above and below
    cam.follow_speed = 10
    player = [0.0, 0.0]
    for _ in range(60):                           # run right at 2 units a step for a second
        player[0] += 2
        cam.follow(player)
        cam.update(1 / 60)
    lag = player[0] - cam.center[0]
    assert 32 < lag < 45                          # past the dead zone's edge, catching up
    for _ in range(120):                          # stand still: it settles on the edge
        cam.follow(player)
        cam.update(1 / 60)
    assert abs(player[0] - cam.center[0] - 32) < 0.01
```

### Zoom

`zoom_about(screen_point, zoom)` changes the zoom while keeping the world point under `screen_point` where it is:
pass the mouse position for wheel zoom, the way maps do. Plain `zoom` keeps the centre instead. Zooms are held
between 1/1024 and 1024. With bounds, the view can't zoom out past the level, so the bounds win over the point when
they disagree.

```python
from brightkiln import camera

with camera.Camera((0, 0, 400, 300)) as cam:
    mouse = (50, 40)
    under = cam.screen_to_world(mouse)
    cam.zoom_about(mouse, 3)
    assert cam.screen_to_world(mouse) == under and cam.zoom == 3
```

### Shake

`shake(amplitude, duration, frequency=20)` wobbles the view by up to `amplitude` pixels for `duration` seconds. It
fades with the square of the time left, so it starts with a jolt and dies away. It comes from seeded noise, not the
clock: set `shake_seed`, and the same calls give the same shake every run, which keeps replays and tests honest. A
weaker shake than the one running is ignored, so a small bump can't cut short a big one. `shake_offset` is the wobble
now; `origin` and everything drawn through the camera include it.

```python
from brightkiln import camera

def shaken(seed):
    with camera.Camera((0, 0, 320, 180)) as cam:
        cam.shake_seed = seed
        cam.shake(8, 0.4)                         # a hard landing
        cam.update(0.1)
        return cam.shake_offset, cam.is_shaking

offset, shaking = shaken(42)
assert shaking and max(abs(offset[0]), abs(offset[1])) <= 8
assert shaken(42) == (offset, shaking)            # the same seed, the same shake
```

### Sprites through the camera

`place(image, pos, **blit keywords)` works out how to draw an image at a world point: it returns `(dest, options)` for
`target.blit(image, dest, **options)`, with the pivot on `pos` and the zoom multiplied into the scale. It returns None
when no part of the image can show, so off-screen sprites cost nothing.

```python
import brightkiln as bk
from brightkiln import camera

coin = bk.Surface((12, 12))
bk.draw.circle(coin, (255, 210, 60), (6, 6), 6)
screen = bk.Surface((320, 180))
with camera.Camera((0, 0, 320, 180)) as cam:
    cam.zoom = 2
    screen.set_clip(cam.viewport)
    drawn = 0
    for pos in [(150, 80), (170, 95), (5000, 80)]:
        placed = cam.place(coin, pos, pivot="center")
        if placed:
            dest, options = placed
            screen.blit(coin, dest, **options)
            drawn += 1
    assert drawn == 2                             # the far coin was skipped
```

### Tiles and tile ids

A `tiles.TileLayer` is a grid of tile ids: `TileLayer(width, height, tile_size)` makes an empty one, and
`get`/`set`/`fill_rect`/`clear` change the cells. Id 0 is an empty cell, and id n shows frame n - 1 of the tile set.
Three high bits turn the tile without needing more frames: `FLIP_X` mirrors it left to right, `FLIP_Y` top to bottom,
and `DIAG` mirrors it across its main diagonal (before the flips). `tile_id(frame, flip_x=, flip_y=, diag=)` builds
an id and `tile_frame(id)` reads the frame back. The quarter turns combine `DIAG` with a flip:

| Tile | Flags |
|---|---|
| a quarter turn clockwise | `DIAG \| FLIP_X` |
| a half turn | `FLIP_X \| FLIP_Y` |
| a quarter turn anticlockwise | `DIAG \| FLIP_Y` |

So one grass tile with grass on top makes floors (as it is), ceilings (`FLIP_Y`) and walls facing either way (the
quarter turns).

```python
from brightkiln import tiles

grass = tiles.tile_id(0)                          # frame 0 is id 1
ceiling = tiles.tile_id(0, flip_y=True)
wall_facing_right = tiles.tile_id(0, flip_x=True, diag=True)
assert ceiling == grass | tiles.FLIP_Y and tiles.tile_frame(wall_facing_right) == 0

with tiles.TileLayer(10, 4, (16, 16)) as layer:   # 10 x 4 cells of 16 x 16 world units
    layer.fill_rect(0, 3, 10, 1, grass)           # a floor
    layer.set(4, 0, ceiling)
    assert layer.get(4, 0) == ceiling and layer.get(0, 0) == 0 and layer.get(10, 0) is None
    assert layer.world_bounds.w == 160            # a good camera.bounds
    assert layer.cell_at((70, 50)) == (4, 3)      # which cell is under this world point
```

### Tile text

A layer saves to a small text format and loads back from it, so levels can be written by hand or by an editor of
your own. The first line is `brightkiln tiles 1`, then `size W H` and `tile TW TH`, then optional `offset X Y`,
`opacity A` and `visible 0|1` lines, then `rows` and one line per row. A cell is `.` (empty) or an id followed by the
flag letters `x`, `y` and `d`, in that order, and `#` starts a comment. `to_text`/`from_text` and `save`/`load` use it.
Mistakes raise `tiles.TileParseError`, a `ValueError` whose `line` says where.

```python
from brightkiln import tiles

layer = tiles.TileLayer.from_text("""brightkiln tiles 1
size 5 3
tile 32 32
rows
.  .   .  .   .
1  1   .  .   1xd    # grass; grass on a wall facing right (a quarter turn)
2  2   1  1   2      # 2 is dirt
""")
assert layer.get(4, 1) == 1 | tiles.FLIP_X | tiles.DIAG
assert tiles.TileLayer.from_text(layer.to_text()).tiles() == layer.tiles()
try:
    tiles.TileLayer.from_text("brightkiln tiles 1\nsize 2 1\ntile 8 8\nrows\n1 2q\n")
except tiles.TileParseError as e:
    assert e.line == 5
```

### Drawing tiles

A `tiles.TileSet` pairs an image with the `SpriteSheet` that cuts it into frames; give it a frame size for a plain
grid. `target.draw_tiles(layer, tileset, cam)` draws the cells the camera can see, and nothing else, inside the
viewport and the target's clip. Each frame is stretched to fill its cell, and neighbouring cells share their edges
exactly, so there are no seams at any zoom. A layer's `opacity` fades every tile, and `visible = False` skips it.
Draw several layers in order for a background, the level and things in front.

On the GPU, make the tile set from a `gpu.Image` of the canvas's context; it draws the same pixels, each layer in
one batch.

```python
import brightkiln as bk
from brightkiln import camera, tiles

sheet = bk.Surface((32, 16))                      # two 16 x 16 frames: grass and dirt
bk.draw.rect(sheet, (130, 84, 50), (0, 0, 32, 16))
bk.draw.rect(sheet, (70, 170, 70), (0, 0, 16, 5))
tileset = tiles.TileSet(sheet, (16, 16))

level = tiles.TileLayer(40, 12, (16, 16))
level.fill_rect(0, 10, 40, 1, tiles.tile_id(0))
level.fill_rect(0, 11, 40, 1, tiles.tile_id(1))
fog = tiles.TileLayer(40, 12, (16, 16))
fog.fill_rect(10, 8, 5, 2, tiles.tile_id(1))
fog.opacity = 100                                 # a faded layer in front

screen = bk.Surface((320, 180))
with camera.Camera((0, 0, 320, 180)) as cam:
    cam.bounds = level.world_bounds
    cam.follow((300, 160))
    cam.update(1 / 60)
    screen.set_clip(cam.viewport)
    screen.fill((110, 170, 230))
    screen.draw_tiles(level, tileset, cam)
    screen.draw_tiles(fog, tileset, cam)
    x, y = cam.world_to_screen((300, 162))        # in the grass at the top of a floor cell
    assert screen.get_at((int(x), int(y)))[:3] == (70, 170, 70)
```

```python gpu
import brightkiln as bk
from brightkiln import camera, gpu, tiles

sheet = bk.Surface((16, 16))
sheet.fill((70, 170, 70))
layer = tiles.TileLayer(8, 8, (16, 16))
layer.fill_rect(0, 0, 8, 8, 1)
canvas = gpu.Canvas((64, 64))
tileset = tiles.TileSet(canvas.context.image(sheet), (16, 16))   # the image lives on the canvas's GPU context
with camera.Camera((0, 0, 64, 64)) as cam:
    canvas.draw_tiles(layer, tileset, cam)
    assert canvas.get_at((10, 10))[:3] == (70, 170, 70)
```

### Tile collision

A `tiles.TileCollider` turns a layer's solid cells into rectangles for the `collide` module and keeps them in a
`collide.SpatialGrid` (as shapes) or a `collide.World` (as static bodies), so a character can move and slide over the
level. `TileCollider(layer, solid, chunk)` says which cells are solid: a list of frame numbers (each in any flip or
turn), exact ids with `ids=True`, a function of the id, or None for every non-empty cell. `sync(layer, target)` adds
the rectangles, with the same `layer_bits`, `mask`, `friction`, `restitution` and `data` for all of them.

The rectangles are merged, so a long floor is one shape rather than a hundred. The layer is cut into **chunks** of
`chunk` x `chunk` cells (16 by default) and each chunk is merged on its own: no rectangle crosses a chunk's edge, and a
character slides over those seams without catching. Within a chunk each free solid cell, row by row, takes the
longest run of free solid cells to its right and then grows down while the whole span below is free and solid. The
same cells always give the same rectangles, whatever order they were edited in.

When cells change, say which with `invalidate(x, y, w, h)` and call `sync` again: only the chunks the change touched
are merged again, and only their shapes are replaced. A chunk that comes out the same keeps its shapes and their ids.
This is how a block crumbles away or a door opens.

The level's shapes are mixed in with everything else in the grid or world, so `owns(id)` tells them apart: whether a
slide hit, a contact or a query found the level or something else.

```python
import brightkiln as bk
from brightkiln import collide, tiles

level = tiles.TileLayer.from_text("""brightkiln tiles 1
size 10 4
tile 16 16
rows
1 . . . . . . . . 1
1 . . . . . . . . 1
1 . . . . . . . . 1
1 1 1 1 2 2 1 1 1 1     # 2 is a crumbling block
""")
CRUMBLE = 1                                       # its frame
with tiles.TileCollider(level, solid=[0, CRUMBLE]) as walls, collide.World(32) as world:
    walls.sync(level, world)
    assert len(walls.rects()) == 3                # two walls, and one floor across the crumbling blocks
    player = world.add(collide.Rect(70, 34, 10, 12), "kinematic")   # standing on the crumbling blocks
    hit = world.move_and_slide(player, (0, 2))
    assert hit.on_floor and all(walls.owns(h.id) for h in hit.hits)   # the floor it stands on is the level

    level.fill_rect(4, 3, 2, 1, 0)                # they crumble...
    walls.invalidate(4, 3, 2, 1)
    walls.sync(level, world)                      # ...and only that chunk is redone
    assert len(walls.rects()) == 4 and len(world) == 5
    assert not world.move_and_slide(player, (0, 2)).on_floor          # nothing under the player now

    level.fill_rect(4, 3, 2, 1, tiles.tile_id(CRUMBLE))               # they grow back
    walls.invalidate(4, 3, 2, 1)
    walls.sync(level, world)
    assert len(walls.rects()) == 3
```

A function is asked at most once per distinct id each time the collider rebuilds, so it can be as clever as you
like. With a `SpatialGrid` the shapes are plain shapes: `walls.sync(level, grid, layer_bits=WALLS)` puts them on a
layer of your own, so other things can ignore the level by their mask. A collider feeds one grid or world; `detach` it
first to move it to another.

### Parallax

Distant things move less than near ones as the view scrolls. `cam.parallax(fx, fy)` makes a camera for a layer that
scrolls `fx` times as fast as `cam` across and `fy` times as fast down: 0 stays put (a sky), 0.5 is far behind (hills),
1 is `cam` itself, and above 1 is in front of the level (foliage close to the screen). It looks at `cam`'s centre
times the factors, so every layer lines up at world (0, 0); move a layer with its `offset` to line it up elsewhere.
It keeps `cam`'s viewport, zoom, pixel snapping and shake, and leaves out its bounds and target.

Draw a parallax layer, and place its sprites, through that camera, and make it again each frame after
`cam.update`, since it is a snapshot. `into=` fills in a camera you already have, so one spare camera serves every
backdrop. A parallax view covers less of its layer than the main view covers of the level, so a far layer can be
smaller, but make it wide enough to fill the view at the smallest zoom you allow.

```python
import brightkiln as bk
from brightkiln import camera, tiles

sheet = bk.Surface((16, 16))
sheet.fill((90, 130, 170))
tileset = tiles.TileSet(sheet, (16, 16))
hills = tiles.TileLayer(40, 3, (16, 16))
hills.offset = (-160, 120)                        # starts left of world x 0, as the view can look there
hills.fill_rect(0, 1, 40, 2, tiles.tile_id(0))
cloud = bk.Surface((24, 8))
cloud.fill((240, 245, 255))

screen = bk.Surface((320, 180))
with camera.Camera((0, 0, 320, 180)) as cam, camera.Camera((0, 0, 1, 1)) as back:
    cam.center = (600, 90)
    cam.update(1 / 60)
    screen.set_clip(cam.viewport)
    screen.fill((110, 170, 230))
    cam.parallax(0.25, 0.25, into=back)           # the clouds: barely moving
    placed = back.place(cloud, (160, 20), pivot="center")
    if placed:
        screen.blit(cloud, placed[0], **placed[1])
    screen.draw_tiles(hills, tileset, cam.parallax(0.5, 0.5, into=back))   # the same camera, again
    # ...then the level, through cam

    before = back.world_to_screen((0, 0))
    cam.scroll((40, 0))
    cam.parallax(0.5, 0.5, into=back)
    assert back.world_to_screen((0, 0))[0] == before[0] - 20             # half as far
```

### Pitfalls

- World and screen both have y down. The camera has no rotation in this version.
- Set the clip to `cam.viewport` before drawing sprites or shapes through the camera. `draw_tiles` keeps inside the
  viewport by itself, but a `blit` does not.
- Call `follow` and `update` once per fixed step, not once per frame, so a fast or slow machine follows the same way.
- `bounds` win: with bounds set, `center` and `zoom_about` may not land exactly where you asked.
- A tile set made from a Surface draws on surfaces, and one made from a `gpu.Image` draws on canvases of that image's
  context. Mixing them raises an error.
- Id 0 is empty, so frame 0 is id 1: use `tile_id` rather than writing frame numbers into cells.
- `cells_in` may return one more cell on each side than you expect; treat it as "these might touch", not "these do".
- After changing cells, `invalidate` them before the next `sync`, or the collision keeps the old shapes. Changing a
  tile to another solid tile (a flip, say) changes nothing the collider sees, so it needs no `invalidate`.
- `World.clear()` removes the collider's bodies too; make a new collider afterwards rather than syncing the old one.
- A parallax camera is a copy: make it again after every `update`, or the backdrop lags a frame behind.

`python3 demos/tiles/tilemap_demo.py` puts it all together: a scrolling platformer whose level is tile text with flipped
and turned tiles, a faded background layer and covers over a secret room and a hidden attic that fade and hide. The
camera follows with a dead zone and a follow speed inside the level's bounds, zooms about the mouse and shakes on hard
landings. A `TileCollider` keeps the level in a `collide.World`; crumbling blocks (a bridge over a chasm, stepping
stones over spikes, and a roof that drops you into the attic) fall when stood on and grow back through `invalidate`
and `sync`, and `owns` checks that the floor underfoot is the level. Hills and distant clouds scroll behind it
through `parallax`.

## 15. Particles

Sparks, smoke, dust, rain, snow: effects made of many small things that live for a moment. `brightkiln.particles`
makes them. An **emitter** makes particles from an `EmitterConfig` (where they appear, how many a second, which way and
how fast they go, how long they live, and how their size and colour change); you `update` it once per step and draw
it with `draw_particles`. A **particle set** holds many emitters, updates and draws them together, and plays
fire-and-forget effects that remove themselves when they are done.

Positions are world coordinates with y down, and angles are degrees clockwise on screen, as everywhere else: 0 points
right, 90 down and 270 up.

### One-shot effects

Most effects happen once: a puff of dust, a burst of sparks. Give the config a `burst` (made at once), `rate=0` (no
stream after it) and a short `duration` (so the emitter knows it has stopped), and `spawn` it into a set. The set
starts it and takes it out by itself once its last particle has died.

```python
import brightkiln as bk
from brightkiln import particles

sparks = particles.EmitterConfig(
    rate=0, burst=40, duration=0.05,      # 40 at once, then nothing more
    spread=360, speed=(40, 120),          # every direction, each its own speed
    gravity=(0, 200), drag=1.0,           # falling, and slowing down
    life=(0.3, 0.7), size_start=(4, 5), size_end=(1, 1),
    colors=[(255, 240, 160), (255, 120, 20), (200, 30, 0, 0)])   # hot, then orange, then gone

effects = particles.ParticleSet(seed=1)
screen = bk.Surface((160, 120))
effects.spawn(sparks, (80, 60))
assert effects.particle_count() == 40
for step in range(60):                    # one second at 60 steps a second
    effects.update(1 / 60)
    screen.fill((10, 10, 30))
    screen.draw_particles(effects, particles.Style(shape="disc"))
assert len(effects) == 0                  # it removed itself
```

Pairs like `speed=(40, 120)` are a range: each particle picks its own value in it, which is what makes an effect look
natural. A single number means the same for every particle. Up to four `colors` are spread over a life, first at
birth and last at death, and blended in between, alpha included, so fading out is just a last colour with alpha 0.

### A looping emitter that moves

A torch, an engine, a fountain: an emitter that keeps going. Leave `duration` at 0 so it emits until you `stop` it,
`add` it to a set (the set keeps its own copy), and keep the view that `get` gives back: moving the view moves the
emitter inside the set. Move it every step, before `update`.

```python
from brightkiln import particles

flame = particles.Emitter(particles.EmitterConfig(
    rate=60, direction=270, spread=30, speed=(20, 50), life=(0.3, 0.6),
    colors=[(255, 220, 120), (255, 80, 0, 0)]), seed=7)
flame.start()

effects = particles.ParticleSet(seed=1)
torch_id = effects.add(flame)             # the set keeps a copy and gives it an id
torch = effects.get(torch_id)             # a view of the emitter inside the set
player = [40.0, 100.0]
for step in range(60):
    player[0] += 2                        # the player walks right...
    torch.position = (player[0], player[1] - 16)   # ...carrying the torch
    effects.update(1 / 60)
assert torch.position == (160.0, 84.0)
assert 15 <= torch.count() <= 40          # about half a second's worth of flame is alive
torch.stop()                              # the flame dies down
for step in range(60):
    effects.update(1 / 60)
assert torch.count() == 0 and torch.is_done()
assert len(effects) == 1                  # an added emitter stays until you remove it
effects.remove(torch_id)
assert torch_id not in effects
```

An `Emitter` can also be used on its own, without a set: `update` it and draw it the same way.

### Local and world space

When an emitter moves, what happens to the particles it has already made? With `space="world"` (the default) they stay
where they are in the world, so a moving emitter leaves a trail: smoke behind a rocket. With `space="local"` they move
along with the emitter: a flame on a torch that a player is carrying.

```python
from brightkiln import particles

config = particles.EmitterConfig(rate=0, burst=1, speed=0)
trail = particles.Emitter(config)
config.space = "local"
carried = particles.Emitter(config)
for e in (trail, carried):
    e.start()                             # one particle, at (0, 0)
    e.position = (50, 0)                  # then the emitter moves
assert trail.particles()[0].pos == (0, 0)       # left behind
assert carried.particles()[0].pos == (50, 0)    # came along
```

Changing an emitter's `config` (to switch space, say) keeps its live particles; new ones follow the new settings.

### Sprites and sheet frames

Solid squares and discs are cheap and look fine small. For anything else, give the `Style` an image: each particle is
drawn as the image scaled to the particle's `size` (its width in pixels), turned by its `angle` and tinted by its
colour. Draw the image in white and let the colours tint it. With a `SpriteSheet`, frames `first .. first + frames`
play once over each particle's life: a raindrop that splashes, a spark that fades through four pictures.

```python
import brightkiln as bk
from brightkiln import particles

drops = bk.Surface((32, 8))               # four 8 x 8 frames, from a drop to a splash
for i, (w, h) in enumerate([(4, 6), (6, 5), (7, 3), (8, 2)]):
    bk.draw.rect(drops, (255, 255, 255), (i * 8 + (8 - w) // 2, (8 - h) // 2, w, h))
sheet = bk.SpriteSheet(drops, (8, 8))

fountain = particles.Emitter(particles.EmitterConfig(
    rate=80, spread=20, speed=(150, 190), gravity=(0, 400), life=1.0,
    size_start=8, size_end=12,            # 8 is the frame's own size; 12 draws it half as big again
    rotation=(-20, 20),                   # each turned a little
    colors=[(255, 255, 255), (120, 180, 255, 0)]), seed=3)
fountain.position = (80, 110)
fountain.start()
style = particles.Style(image=drops, sheet=sheet, first=0, frames=4)

screen = bk.Surface((160, 120))
for step in range(45):
    fountain.update(1 / 60)
    screen.fill((20, 20, 40))
    screen.draw_particles(fountain, style)
```

On a GPU canvas the image must be a `gpu.Image` of that canvas's context (`canvas.context.image(drops)`); the sheet
can be the same one.

### Glow: additive blending

`blend="add"` adds each particle's colour (times its alpha) to what is already there instead of covering it. Where
particles overlap they get brighter, up to white, so fire, sparks, magic and light look like they glow. It looks best
on a dark background; on white it shows nothing. Smoke and dust, which should darken and hide what is behind them,
keep the usual `blend="alpha"`.

```python
import brightkiln as bk
from brightkiln import particles

screen = bk.Surface((40, 40))
screen.fill((0, 0, 60))
glow = particles.Style(shape="square", blend="add")
dot = [particles.Particle(pos=(20, 20), size=10, color=(200, 80, 0))]
screen.draw_particles(dot, glow)
assert screen.get_at((20, 20)) == (200, 80, 60, 255)      # added to the blue
screen.draw_particles(dot, glow)
assert screen.get_at((20, 20)) == (255, 160, 60, 255)     # twice as bright, and red stops at 255
```

`draw_particles` also takes a plain list of `Particle`s, as here, if you make particles yourself.

The same `tint` and `blend` work on any sprite: `blit(..., tint=(255, 120, 120), blend="add")` (section 11).

### Through the camera

Pass a camera, and particles are drawn as the camera sees them: world positions go to the screen, sizes grow with the
zoom, nothing is drawn outside the camera's viewport, and particles outside it are skipped quickly. Keep the
particles in world coordinates, like everything else in the level.

```python
import brightkiln as bk
from brightkiln import camera, particles

dust = particles.EmitterConfig(rate=0, burst=10, duration=0.02, spread=180, speed=(20, 40), life=0.5,
                               colors=[(200, 190, 170, 200), (160, 150, 130, 0)])
effects = particles.ParticleSet(seed=2)
effects.spawn(dust, (1000, 300))          # world coordinates: far right of the start of the level

screen = bk.Surface((320, 180))
with camera.Camera((0, 0, 320, 180)) as cam:
    cam.center = (1000, 280)
    cam.zoom = 2                          # each particle is drawn twice as big
    cam.update(1 / 60)
    effects.update(1 / 60)
    screen.fill((0, 0, 0))
    screen.draw_particles(effects, particles.Style(), cam)
    x, y = cam.world_to_screen((1000, 300))
    assert (x, y) == (160, 130)           # where the puff is on screen
```

### Replays: the same seed, the same particles

Every random choice an emitter makes comes from its own seeded generator: give the same seed and the same steps, and
you get the same particles, bit for bit, every run on the same machine. That makes replays, recorded demos, tests
and networked games that only send inputs possible. A set seeds the emitters it `spawn`s from its own seed, in order,
so a set too replays exactly. Keep to whole fixed steps (`update(1 / 60)`) rather than the frame time, which varies.

For your own random choices (which colour this explosion is, where the next spark flies) use `particles.Rng`, which
gives the same numbers as the emitters do in Rust, C and Python. An emitter's `rng_state` can be saved and put back to
replay its randomness from a point.

```python
from brightkiln import particles

def play(seed):
    effects = particles.ParticleSet(seed=seed)
    rng = particles.Rng(seed)
    for step in range(120):
        if step % 30 == 0:                # every half a second, a burst somewhere
            pos = (rng.range(0, 320), rng.range(0, 180))
            effects.spawn(particles.EmitterConfig(rate=0, burst=20, duration=0.02, spread=360,
                                                  speed=(10, 60), life=(0.2, 0.8)), pos)
        effects.update(1 / 60)
    return effects.particles()

assert play(5) == play(5)                 # the same seed: the very same particles
assert play(5) != play(6)

fountain = particles.Emitter(particles.EmitterConfig(spread=90), seed=1)
saved = fountain.rng_state
fountain.burst(5)
first = fountain.particles()
fountain.clear()
fountain.rng_state = saved                # back to where it was...
fountain.burst(5)
assert fountain.particles() == first      # ...the same five again
```

### Presets: effects in files

Tuning an effect is easier in a text file than in code. A config saves to a **particle preset**, one setting per line,
named as the `EmitterConfig` properties are, and loads back exactly:

```text
brightkiln particles 1
# Dust kicked up on landing.
shape rect 24 2          # point, rect W H, circle R, ring R, line LEN
rate 0
burst 12
duration 0.02
life 0.3 0.6             # MIN MAX, or one number for both
speed 20 60
direction 270
spread 120
gravity 0 120            # X Y
colors c8b496c8 a0826400 # 1 to 4 colour stops, RRGGBBAA
```

The first line says what the file is. Settings come in any order, and any you leave out keep their defaults; `#`
starts a comment. `EmitterConfig.load(path)` and `EmitterConfig.from_text(text)` read one; `save(path)` and
`to_text()` write every setting, with numbers that read back to the very same value. A mistake raises
`particles.PresetParseError`, whose `line` says where, and nothing is half-loaded.

```python
from brightkiln import particles

dust = particles.EmitterConfig.from_text("""brightkiln particles 1
shape rect 24 2
rate 0
burst 12
duration 0.02
life 0.3 0.6
speed 20 60
spread 120
gravity 0 120
colors c8b496c8 a0826400
""")
assert dust.burst == 12 and dust.colors[1] == (160, 130, 100, 0)

heavy = dust.copy()                       # a variant: tweak a preset in code
heavy.burst = 30
assert particles.EmitterConfig.from_text(heavy.to_text()) == heavy

try:
    particles.EmitterConfig.from_text("brightkiln particles 1\nburst 12\nspread 400\n")
except particles.PresetParseError as e:
    print(f"line {e.line}: {e}")          # line 3: ... spread must be 0 to 360, not 400
```

The demo keeps all its effects this way, in `demos/particles/presets/`, and P reads the files again, so you can tune an
effect while it runs. Rust has the same calls (`EmitterConfig::load`, `from_text`, `save`, `to_text`) and C has
`bk_emitter_config_load`, `_from_text`, `_save` and `_to_text`; the files are the same in all three.

### Collision: sparks that bounce

Particles can hit things. Set `collision` to `"die"` (removed where they hit) or `"bounce"`, and pass the level's
collision shapes to `update`: a `collide.SpatialGrid` (a `tiles.TileCollider` keeps one in step with a tile layer) or a
`collide.World`. Bouncing keeps `restitution` of the speed into the surface (0 to 1) and takes `friction` of the speed
along it (0 to 1) each bounce.

```python
from brightkiln import collide, particles, tiles

level = tiles.TileLayer(20, 6, (16, 16))
level.fill_rect(0, 5, 20, 1, 1)                 # the ground: y 80 to 96
level.fill_rect(12, 3, 3, 2, 1)                 # a block on it
level.fill_rect(0, 0, 1, 5, 1)                  # walls at both ends
level.fill_rect(19, 0, 1, 5, 1)
ground = collide.SpatialGrid(32)
solid = tiles.TileCollider(level)
solid.sync(level, ground)

sparks = particles.EmitterConfig(rate=0, burst=40, duration=0.01, spread=140, speed=(80, 260), gravity=(0, 600),
                                 life=(1.5, 2.5), collision="bounce", restitution=0.45, friction=0.25)
effects = particles.ParticleSet(seed=3)
effects.spawn(sparks, (120, 60))
for _ in range(60):                             # a second of the fixed step
    effects.update(1 / 60, ground)
assert all(p.pos[1] < 80 for p in effects.particles())  # none fell through the ground
print(effects.particle_count(), "sparks still bouncing")
```

Each particle is a point, and every step its move is cast as a line through the grid, so even a spark crossing several
tiles in one step stops at the first wall, and a zero-thickness `collide.Segment` stops it too. That costs one grid
ray per particle per step (plus one per bounce, at most four a step), so collision is cheap for hundreds of particles,
less so for tens of thousands. `collision_mask` picks which layers count, so particles can ignore, say, one-way
platforms or the player's body. A particle born inside a wall dies with `"die"` and moves freely with `"bounce"`, so
it can fly out; a `"local"` emitter carrying its particles into a wall is not swept, so its particles may end up
inside. `Emitter.hits()` counts every bounce and death, handy for a sound on impact. Everything stays deterministic:
the same seed, steps and shapes give the same particles, bit for bit.

The settings live in presets too (`collision bounce`, `restitution 0.45`, `friction 0.25`, `collision_mask ffffffff`).
Rust uses `Emitter::update_colliding(dt, &grid)` and `ParticleSet::update_colliding` (pass `world.grid()` for a
physics world); C has `bk_emitter_update_grid`, `bk_emitter_update_world` and the `bk_particle_set_*` twins.

### Pitfalls

- A `spawn`ed effect is removed only when it has stopped and its particles have died. With `duration` 0 it never stops
  by itself: give one-shots a short `duration`, or `stop` them.
- `size` is the size in pixels at zoom 1: a square's side, a disc's diameter, or a sprite's width.
- `max_particles` caps each emitter (256 by default); beyond it new particles are dropped, and `dropped()` counts
  them. Raise it for long-lived or fast streams: rate times the longest life is how many are alive at once.
- Particles are drawn oldest first, so new ones land on top. To draw smoke under a flame, use two sets (or emitters)
  and draw the smoke first, as each set is drawn with one `Style`.
- `ParticleSet.get` gives a view of an emitter in the set; `add` copies the emitter you pass, so changing your
  original afterwards changes nothing in the set.
- Update particles in your fixed step, not once per frame, or a fast machine plays effects at a different pace and
  replays drift.
- `blend="add"` brightens, so it vanishes on a white background. Use `"alpha"` for dark things like smoke.

`python3 demos/particles/particles_demo.py` puts it together: a fountain of sprite-sheet droplets, a torch you carry
whose flame you can switch between local and world space, explosions on demand (sparks that glow and bounce off the
hills, smoke that drifts up), and snow drifting over a parallax backdrop, all through a following, zooming camera, with
live particle counts. Every effect is a preset file in `demos/particles/presets/`; edit one and press P to see it. Press
T to replay everything since the last reset from the same seed and see the same frame come out. The tilemap demo uses
particles too: dust when you land, debris from crumbling blocks that bounces on the tiles, and sparkles from coins.

## 16. User interface

Games need menus, settings screens and a HUD; tools need panels full of controls. `brightkiln.ui` is brightkiln's own
GUI toolkit: you build a tree of **widgets** once (a retained UI), change it when your game's state changes, and it lays
itself out and draws itself, on a `Surface`, on a GPU `Canvas`, or through your own renderer. Text comes from the
built-in font, `bk_sans`, so nothing has to be loaded first.

A `ui.Ui` owns every widget. Widgets are named by ints from 1 that are never reused; the root (`ui.Ui.root`, always 1)
fills the window. Every `add_*` call takes the parent and returns the new widget's id. Input goes in with
`handle_event`, which says whether the UI used the event (so the game should skip it), and what happened comes back
from `poll` as `UiEvent`s: which widget, and whether it was `"clicked"`, `"changed"`, `"submitted"` or `"back"`.

The same toolkit is in Rust (the `brightkiln::ui` module docs are its guide) and in C ([c-api.md](c-api.md#ui)).

### A menu over a game

The game keeps running underneath; Escape pauses it and shows the menu on top. While the menu is up, every event goes
to it first, and only what it does not use reaches the game.

```python window
import brightkiln as bk
from brightkiln import ui

screen = bk.display.set_mode((640, 400), "A menu over a game")
menu_ui = ui.Ui(640, 400)
menu = menu_ui.add_column(menu_ui.root)
menu_ui.set_anchor(menu, "center")      # pinned to the middle of the root
menu_ui.set_gap(menu, 8)
menu_ui.add_label(menu, "Paused")
resume = menu_ui.add_button(menu, "Resume")
quit_button = menu_ui.add_button(menu, "Quit")

x, running, paused = 0.0, True, True
while running:
    for event in bk.event.get():
        if event.type == bk.QUIT:
            running = False
        elif paused and menu_ui.handle_event(event):
            continue                        # the menu used it: the game does not see it
        elif event.type == bk.KEYDOWN and event.key == bk.K_ESCAPE:
            paused = not paused
    while (e := menu_ui.poll()) is not None:
        if e.kind == "clicked" and e.widget == resume:
            paused = False
        elif e.kind == "clicked" and e.widget == quit_button:
            running = False
        elif e.kind == "back":              # Escape while a button has the focus
            paused = False
    if not paused:
        x = (x + 3) % 640
    screen.fill((20, 24, 40))
    bk.draw.circle(screen, (240, 170, 60), (int(x), 300), 20)
    if paused:
        menu_ui.draw(screen)                # on top of the game
    bk.display.flip()
bk.display.quit()
```

`draw` also ends the UI's frame: `clicked(widget)` answers "was it clicked since the last draw?", for code that would
rather ask than poll. With nothing focused, the UI takes only Tab from the keyboard, so Escape and the arrows still
reach the game; once Tab (or a click) gives a button the focus, the arrows move between the buttons and Enter or Space
presses one.

### Layout

Containers place their children:

- a **row** puts them side by side, a **column** one under another, with a `gap` between them and an `align` across
  (`"start"`, `"center"`, `"end"` or `"stretch"`, the default);
- a **grid** has column tracks and fills them row by row, which is what a form needs: labels in one column, controls
  in the next;
- an **anchor box** pins each child to one of nine points (`"top_left"`, `"top"`, ... `"bottom_right"`) plus an offset,
  overlapping, later children on top. The root is one, which is how HUD pieces stay in the corners.

Each axis of each widget has a size: `ui.FIT` (just big enough for its content, the default), `ui.Size.fixed(px)` (a
plain number means the same) or `ui.Size.fill(weight)` (a share of what is left in the container). `padding` is space
inside a widget, `margin` space outside it, and `set_min_max` limits a size. Lengths are logical pixels; `rect` gives a
widget's place in physical pixels after `layout()` (drawing and input lay out by themselves).

```python
from brightkiln import ui

u = ui.Ui(400, 300)
panel = u.add_column(u.root)
u.set_size(panel, 280, ui.Size.fill())   # 280 wide, the full height
u.set_anchor(panel, "top_right")
u.set_padding(panel, 10)                 # a number: all four sides
u.set_gap(panel, 6)

form = u.add_grid(panel, [ui.FIT, ui.Size.fill()])   # labels as wide as the widest, controls take the rest
u.set_gap(form, 6)
u.add_label(form, "Name")
name = u.add_text_input(form, "Ada")
u.set_size(name, ui.Size.fill(), ui.FIT)
u.add_label(form, "Volume")
volume = u.add_slider(form, 0, 100, 50)
u.set_size(volume, ui.Size.fill(), ui.FIT)

buttons = u.add_row(panel)
u.set_gap(buttons, 6)
ok = u.add_button(buttons, "OK")
cancel = u.add_button(buttons, "Cancel")
u.set_margin(cancel, (4, 0))             # (x, y): 4 on the left and right

u.layout()
px, py, pw, ph = u.rect(panel)
assert (px, py, pw, ph) == (120, 0, 280, 300)
nx, ny, nw, nh = u.rect(name)
vx, vy, vw, vh = u.rect(volume)
assert nx == vx and nx + nw == vx + vw == 400 - 10   # the Fill column ends at the padding
ox, oy, ow, oh = u.rect(ok)
cx, cy, cw, ch = u.rect(cancel)
assert cx == ox + ow + 6 + 4                         # the gap, then the margin
assert u.children(buttons) == [ok, cancel] and u.parent(ok) == buttons and u.kind(form) == "grid"
```

`set_visible(widget, False)` hides a widget and everything under it (it takes no space and no input);
`set_enabled(widget, False)` greys it out and makes it ignore input. `remove(widget)` deletes a whole subtree, and its
ids are never used again: an old id raises `ui.NoSuchWidget`.

### Controls and their events

Besides labels, buttons and images there are **checkboxes**, **sliders** (with an optional step) and one-line **text
inputs** (with an optional character limit). What the *user* changes comes back as events; what *your code* sets with
`set_checked`, `set_value` or `set_text` queues nothing, so you never react to your own changes.

This example plays the user's part with the plain input calls, `pointer_button`, `key` and `type_text`, which is also
how you would feed the UI from your own event source:

```python
import brightkiln as bk
from brightkiln import ui

u = ui.Ui(320, 200)
col = u.add_column(u.root)
music = u.add_checkbox(col, "Music", checked=True)
speed = u.add_slider(col, 0, 10, 5)
u.set_slider_step(speed, 1)                # whole numbers only
name = u.add_text_input(col)
u.set_max_chars(name, 12)

def click(widget):
    x, y, w, h = u.rect(widget)
    u.pointer_button(1, True, (x + 3, y + h // 2))    # a click is a press and a release inside the widget
    u.pointer_button(1, False, (x + 3, y + h // 2))

u.layout()
click(music)
assert not u.checked(music)
click(speed)                               # a press on a slider jumps there (and dragging would follow)
assert u.value(speed) == 0
u.key(bk.K_RIGHT, True)                    # the click gave it the focus: the arrows step it
u.key(bk.K_RIGHT, False)
assert u.value(speed) == 1
click(name)
assert u.type_text("Ada Lovelace!")        # True: a text input took the text, so the game should not
assert u.text(name) == "Ada Lovelace"      # cut at 12 characters
u.key(bk.K_RETURN, True)

events = []
while (e := u.poll()) is not None:
    events.append((u.kind(e.widget), e.kind))
assert events == [("checkbox", "changed"), ("slider", "changed"), ("slider", "changed"),
                  ("text_input", "changed"), ("text_input", "submitted")]

u.set_value(speed, 7.6)                    # your own change: snapped to the step, no event
assert u.value(speed) == 8 and u.poll() is None
```

A text input edits with the usual keys (Left, Right, Home, End, Backspace, Delete); `caret` is where the caret is.
`handle_event` does all of this from window events, including `TEXTINPUT` for typed text.

### Focus, keyboard and gamepad navigation

Buttons, checkboxes, sliders, text inputs and viewports take the **focus**, which is outlined in the theme's focus
colour. From the keyboard: Tab and Shift+Tab go through them in tree order, the arrows move to the nearest one in that
direction (or step a slider, or move a text input's caret), Enter or Space presses the focused one and Escape queues a
`"back"` event. `focus(widget)` and `clear_focus()` move it from code. Set `key_nav = False` to keep Tab, the arrows,
Enter and Space for the game.

Gamepads (and any other input) go through **actions** (section 12): `handle_actions` reads the actions you name in a
`ui.UiNav` (up, down, left, right, accept and back), so the player's own bindings and pads work in menus too. Call it
once a frame, after `Actions.update`.

```python
from brightkiln import actions, gamepad, ui

controls = actions.Actions("""
    button ui_up = key up, pad dpad_up, pad left_y-
    button ui_down = key down, pad dpad_down, pad left_y+
    button ui_left = key left, pad dpad_left, pad left_x-
    button ui_right = key right, pad dpad_right, pad left_x+
    button ui_accept = key return, pad south
    button ui_back = key escape, pad east
""")
nav = ui.UiNav("ui_up", "ui_down", "ui_left", "ui_right", "ui_accept", "ui_back")
pads = gamepad.Gamepads(virtual_only=True)
pad = pads.add_virtual("the player's pad", "xbox")

u = ui.Ui(320, 240)
menu = u.add_column(u.root)
play = u.add_button(menu, "Play")
volume = u.add_slider(menu, 0, 10, 5)
quit_button = u.add_button(menu, "Quit")
u.key_nav = False                          # the keyboard goes through the actions too

def frame():
    for e in pads.update():
        controls.handle(e)
    controls.update()
    u.handle_actions(controls, nav)

def tap(button):
    pad.set_button(button, True)
    frame()
    pad.set_button(button, False)
    frame()

tap(gamepad.BUTTON_DPAD_DOWN)
assert u.focused == play                   # from nothing to the first widget
tap(gamepad.BUTTON_DPAD_DOWN)
tap(gamepad.BUTTON_DPAD_RIGHT)             # left and right step a focused slider
assert u.focused == volume and u.value(volume) > 5
tap(gamepad.BUTTON_DPAD_DOWN)
tap(gamepad.BUTTON_SOUTH)
assert u.clicked(quit_button) and u.poll() == ui.UiEvent(volume, "changed")
pads.close()
controls.close()
```

### Themes and per-widget styles

How widgets look comes from the **theme**: one `ui.WidgetStyle` per kind (`panel` for the containers, then `label`,
`button`, `image`, `checkbox`, `slider`, `text_input` and `viewport`), the focus colour, and the `Fit` widths of
sliders and text inputs. A style has colours for each state (`normal`, `hovered`, `pressed`, `disabled`: background,
border and text), a default padding, a text size and a border width. `ui.Theme()` is the default dark theme. Themes and
styles are plain values: take a copy, change it, set it back.

```python
import brightkiln as bk
from brightkiln import ui

u = ui.Ui(300, 160)
row = u.add_row(u.root)
u.set_anchor(row, "center")
u.set_gap(row, 10)
save = u.add_button(row, "Save")
delete = u.add_button(row, "Delete")

light = ui.Theme()
light.button.normal = ui.StateColors((230, 232, 240), (150, 156, 180), (30, 34, 48))
light.button.text_px = 20
light.focus = (230, 120, 20, 255)
u.theme = light                            # every button follows
assert u.style(save).normal.background == (230, 232, 240, 255)

danger = u.style(delete)                   # a copy of what it uses now
danger.normal = ui.StateColors((170, 40, 40), (220, 100, 100), (255, 255, 255))
danger.border_width = 2
u.set_style(delete, danger)                # its own style, kept when the theme changes
u.theme = ui.Theme()
assert u.style(delete).border_width == 2 and u.style(save).text_px == 16
u.set_style(delete, None)                  # back to the theme's

panel = u.add_column(u.root)               # containers draw nothing until their style has colours
look = u.style(panel)
look.normal.background = (20, 24, 36, 220)
u.set_style(panel, look)

screen = bk.Surface((300, 160))
screen.fill((40, 40, 60))
u.draw(screen)
bk.image.save(screen, "themed.png")
```

#### Themes in files

A theme can live in a text file, so a game's look can be changed without touching its code (and reloaded while it
runs). The format is brightkiln's own: a header line, then one `name = value` per line. Anything left out keeps the
default theme's value, so a file only lists what it changes; `#` starts a comment.

```text
brightkiln theme 1
# A warm look for the menu buttons.
button.normal.background = 120 60 40
button.hovered.background = 150 80 50 255   # R G B is opaque; R G B A
button.padding = 14 8                       # all sides, X Y, or left top right bottom
button.text_px = 18
focus = 255 196 64
slider_length = 140
```

The names are `STYLE.STATE.PART` for colours (styles `panel`, `label`, `button`, `image`, `checkbox`, `slider`,
`text_input`, `viewport`; states `normal`, `hovered`, `pressed`, `disabled`; parts `background`, `border`, `text`),
`STYLE.padding`, `STYLE.text_px` and `STYLE.border_width`, and the theme-wide `focus`, `slider_length` and
`text_input_length` (the full list is in the Rust UI guide), among them `caret_blink` (seconds per phase of a text
field's blinking caret, 0.5; 0 keeps it steady) and `caret_width` (logical pixels, 1). Each may appear once. Colours are whole numbers from 0 to 255; the other values are decimal
numbers within a style's limits (`text_px` 1 to 512, `border_width` 0 to 64, lengths and padding 0 to 1e6).

`ui.Theme.load(path)` and `ui.Theme.from_text(text)` read one; `theme.save(path)` and `theme.to_text()` write every
setting in a fixed order, with numbers that read back exactly. Reading is all or nothing: a wrong line raises
`ui.ThemeParseError` (a `ValueError`) whose `line` says where, and nothing changes.

```python
from brightkiln import ui

warm = ui.Theme.from_text("""\
brightkiln theme 1
button.normal.background = 120 60 40   # the rest stays dark
button.text_px = 18
""")
assert warm.button.normal.background == (120, 60, 40, 255) and warm.slider == ui.Theme().slider
warm.save("warm.txt")
assert ui.Theme.load("warm.txt") == warm

u = ui.Ui(300, 160)
try:
    u.theme = ui.Theme.load("warm.txt")
except (ui.ThemeParseError, OSError) as e:   # keep the old look, say what is wrong
    print("theme not loaded:", e)
```

`demos/ui/ui_demo.py` keeps its light theme in `demos/ui/themes/light.txt` and reloads it with F5.

### Fonts and images

The built-in font is `ui.BUILTIN_FONT`. `register_font` adds another (the UI keeps its own copy) and `set_font` uses it
for one widget. Images work the same way: `register_image` copies a `Surface`, an image widget shows it, `set_tint`
colours it, and `update_image` replaces its pixels later (any size).

```python
import brightkiln as bk
from brightkiln import ui

u = ui.Ui(320, 120)
hud = u.add_row(u.root)
u.set_anchor(hud, "top_left", (8, 8))
u.set_gap(hud, 8)
u.set_align(hud, "center")

heart = bk.Surface((16, 16))
bk.draw.circle(heart, (230, 60, 80), (8, 8), 7)
heart_id = u.register_image(heart)
for _ in range(3):
    u.add_image(hud, heart_id)
score = u.add_label(hud, "score 120")
dejavu = u.register_font(bk.Font("DejaVuSans.ttf"))
u.set_font(score, dejavu)
faded = u.add_image(hud, heart_id)
u.set_tint(faded, (255, 255, 255, 80))     # an empty heart
u.layout()
assert u.rect(faded)[2:] == (16, 16)       # an image widget fits its image

screen = bk.Surface((320, 120))
u.draw(screen)
assert [c.kind for c in u.draw_list()].count("image") == 4
```

### A viewport: the game inside the UI

Editors and tools show the scene in a panel. A **viewport** widget shows a registered image as a render target: draw the
scene into a `Surface`, hand it over with `update_image`, and the viewport shows it stretched over its rectangle. Make
the target the size of the viewport's rectangle to draw it pixel for pixel. Pointer input over a viewport passes
through: the UI does not consume a click there (it only gives the viewport the focus), and `viewport_point` turns a
window position into a position in the image.

```python
import brightkiln as bk
from brightkiln import ui

u = ui.Ui(480, 300)
main = u.add_row(u.root)
u.set_size(main, ui.Size.fill(), ui.Size.fill())
scene_id = u.register_image(bk.Surface((1, 1)))
view = u.add_viewport(main, scene_id)
u.set_size(view, ui.Size.fill(), ui.Size.fill())
side = u.add_column(main)
u.set_size(side, 160, ui.Size.fill())
u.add_button(side, "Add box")

u.layout()
vx, vy, vw, vh = u.rect(view)
scene = bk.Surface((vw, vh))               # the render target, as big as the viewport
scene.fill((30, 60, 40))
bk.draw.rect(scene, (240, 200, 80), (20, 20, 40, 40))
u.update_image(scene_id, scene)

press = bk.Event(bk.MOUSEBUTTONDOWN, button=1, pos=(vx + 30, vy + 25))
assert not u.handle_event(press)           # not consumed: the game handles the click
assert u.viewport_point(view, press.pos) == (30.0, 25.0)
assert u.focused == view
assert u.viewport_point(view, (vx + vw + 10, vy)) is None   # outside the viewport

screen = bk.Surface((480, 300))
u.draw(screen)
assert screen.get_at((vx + 30, vy + 30))[:3] == (240, 200, 80)
```

With a viewport focused, as with nothing focused, the UI takes only Tab from the keyboard: the arrows and Escape go to
the game.

### A document in a viewport

An image editor shows its canvas in a viewport too. An `imaging.View` ([editor guide](editor.md#the-canvas-view))
as big as the viewport's rectangle draws a document zoomed and panned into it, one view pixel per screen pixel:
`show` puts its pixels into the viewport's image, and `pixel_at` turns the position `viewport_point` gives into the
canvas pixel under the pointer. Each frame, call `update` after the document changed and `show` again: the view
draws in the background and shows what it has (`state` says when it is all there). When the viewport is resized,
`set_size` the view to its new rectangle, with the UI's scale as the view's.

```python
import brightkiln as bk
from brightkiln import imaging, ui

doc = imaging.Document.new(640, 400)
sky = imaging.Raster.new(640, 400)
sky.fill((0.3, 0.5, 0.9, 1))
doc.add_pixels(sky, name="sky")

u = ui.Ui(480, 300)
image = u.register_image(bk.Surface((1, 1)))
port = u.add_viewport(u.root, image)
u.set_size(port, ui.Size.fill(), ui.Size.fill())
u.layout()
vx, vy, vw, vh = u.rect(port)

view = imaging.View(vw, vh)                # as big as the viewport
view.fit(doc)
view.update(doc)                           # draws in the background
view.wait()
view.show(u, image)                        # the viewport shows the document

centre = (vx + vw // 2, vy + vh // 2)
press = bk.Event(bk.MOUSEBUTTONDOWN, button=1, pos=centre)
assert not u.handle_event(press)           # the click goes to the editor's tools
x, y = u.viewport_point(port, press.pos)
cx, cy = view.pixel_at(int(x), int(y))     # the canvas pixel under the pointer
assert abs(cx - 320) <= 1 and abs(cy - 200) <= 1

screen = bk.Surface((480, 300))
u.draw(screen)
assert screen.get_at(centre)[:3] == tuple(view.pixels().tobytes()[(vh // 2 * vw + vw // 2) * 4:][:3])
view.close()
```

### The cursor

A UI knows which cursor its widgets want: an I-beam over text fields, resize arrows over split bars, table column
edges and floating windows' edges, a moving cursor while a panel is dragged. `ui.cursor()` reports it; show it with
the window's `set_cursor` once a frame, after input. A widget can have its own with `set_widget_cursor` (it covers
its descendants too, apart from those with a cursor of their own or of their kind), such as `CURSOR_CROSSHAIR` on the
game's viewport or `CURSOR_HAND` on a link-like button; `CURSOR_AUTO` takes it away.

```python
import brightkiln as bk
from brightkiln import ui

u = ui.Ui(320, 200)
name = u.add_text_input(u.root, "Ada")
u.set_size(name, 150, 30)
u.layout()
u.pointer_moved((10, 10))
assert u.cursor() == bk.CURSOR_TEXT    # in a frame: window.set_cursor(u.cursor())
```

### High-DPI screens: scale

Layout is in logical pixels; the viewport, the draw list and pointer positions are physical. `scale` is physical
pixels per logical pixel (0.25 to 16): on a Retina screen with a window twice as many pixels across, set it to 2 and
the UI keeps its size on screen while text and edges get sharper. Edges are rounded to whole pixels, so neighbours
always meet exactly.

```python
from brightkiln import ui

u = ui.Ui(800, 600)
b = u.add_button(u.root, "Start")
u.set_size(b, 100, 30)
u.layout()
assert u.rect(b)[2:] == (100, 30)
u.scale = 2.0                              # the root is now 400 x 300 logical pixels
u.layout()
assert u.rect(b)[2:] == (200, 60)
u.viewport = (1600, 1200)                  # the window grew: tell the UI
assert u.viewport == (1600, 1200)
```

In a window whose surface follows its size (`follow=True`, see "Windows that follow their size"), give the UI the
surface's size as its viewport and the window's scale factor as its scale, once after opening and again on every
`VIDEORESIZE`: the event's `size` is the new surface size in screen pixels and its `scale` the window's factor. The UI
then reflows when the window is resized and is sharp on a high-DPI screen, instead of being stretched:

```python no-run
screen = bk.display.set_mode((960, 600), "Tool", follow=True)
u = ui.Ui(960, 600)
u.viewport, u.scale = screen.get_size(), bk.display.get_scale()
...
for event in bk.event.get():
    if event.type == bk.VIDEORESIZE:
        u.viewport, u.scale = event.size, event.scale
    u.handle_event(event)
```

A setting of your own (a "bigger text" option, say) goes on top: `u.scale = event.scale * factor`.

### Drawing on the GPU

`draw_canvas` draws the same UI on a GPU `Canvas`, within 2 per channel of `draw`. A viewport's render target can stay
on the GPU too: draw the scene on an offscreen canvas of the same context, make an image of it with `to_image`, and give
it to the viewport with `set_gpu_image` (the registered image must be the same size). Nothing is read back.

```python gpu
import brightkiln as bk
from brightkiln import gpu, ui

screen = gpu.Canvas((320, 200))
u = ui.Ui(320, 200)
scene_id = u.register_image(bk.Surface((200, 120)))   # the size the GPU image will have
view = u.add_viewport(u.root, scene_id)
u.set_size(view, 200, 120)
u.set_anchor(view, "center")

scene = screen.context.canvas((200, 120))  # offscreen, on the same context as the screen
for frame in range(3):
    scene.clear((20, 40, 70))
    bk.draw.circle(scene, (240, 170, 60), (40 + frame * 40, 60), 18)
    u.set_gpu_image(scene_id, scene.to_image())
    screen.clear((10, 10, 20))
    u.draw_canvas(screen)
x, y, w, h = u.rect(view)
assert screen.get_at((x + 120, y + 60))[:3] == (240, 170, 60)
```

In a GPU window, draw on `window.canvas` and make the offscreen canvas with `window.context.canvas(size)`.

### Your own renderer: the draw list

`draw_list()` gives the commands that draw the UI (and ends the frame, like `draw`), in physical pixels and back to
front: filled rectangles, outlines drawn inward, text (top-left corner, size, colour, font id), images (with a source
rectangle and a tint) and clip rectangles to push and pop. Anything that can draw those can draw the UI, so the toolkit
is not tied to brightkiln's renderers.

```python
import brightkiln as bk
from brightkiln import ui

u = ui.Ui(200, 80)
u.add_button(u.root, "Hi")
kinds = {}
for cmd in u.draw_list():
    kinds[cmd.kind] = kinds.get(cmd.kind, 0) + 1
    if cmd.kind == "text":
        assert cmd.text == "Hi" and cmd.font == ui.BUILTIN_FONT
assert kinds == {"push_clip": 1, "rect": 1, "rect_outline": 1, "text": 1, "pop_clip": 1}   # the root clips

# A tiny renderer: rectangles and outlines only, with brightkiln's drawing calls (a full one also honours the clips).
screen = bk.Surface((200, 80))
for cmd in u.draw_list():
    if cmd.kind == "rect":
        bk.draw.rect(screen, cmd.color, cmd.rect)
    elif cmd.kind == "rect_outline":
        bk.draw.rect(screen, cmd.color, cmd.rect, cmd.thickness)
```

`demos/ui/ui_demo.py` puts all of this together: a settings panel with every kind of widget next to a small game in a
viewport with a HUD over it, theme and scale switching, keyboard, mouse and gamepad navigation, in a window that
follows its size at the screen's pixel density, with the UI's cursor. `demos/input/actions_demo.py`
builds its controls screen from these widgets.

### Immediate style: a panel as code

Some panels mirror your game's state so closely that keeping widgets in step with it is most of the work: a debug
overlay listing live enemies, a quick tuning panel, an editor's list of objects. For those, `ui.imm(panel)` lets you
describe the panel as code that runs every frame, in the order things appear, and keeps no widget ids at all:

```python
import brightkiln as bk
from brightkiln import ui

u = ui.Ui(320, 240)
panel = u.add_column(u.root)
u.set_gap(panel, 4)
im = u.imm(panel)
tuning = {"gravity": 9.8, "god_mode": False, "spawned": 0}
enemies = ["bat", "slime"]


def debug_panel():
    with im:
        im.label(f"{len(enemies)} enemies")
        tuning["god_mode"] = im.checkbox("God mode", tuning["god_mode"])
        with im.row():
            im.label("Gravity")
            tuning["gravity"] = im.slider(0, 20, tuning["gravity"])
        for name in list(enemies):         # a copy: a click may remove one
            with im.row(id=name):          # one row per enemy, followed by its name
                im.label(name)
                if im.button("Kill"):
                    enemies.remove(name)
        if im.button("Spawn"):
            tuning["spawned"] += 1
            enemies.append(f"enemy{tuning['spawned']}")


screen = bk.Surface((320, 240))
debug_panel()
first = u.children(panel)
debug_panel()
assert u.children(panel) == first          # the same widgets, frame after frame

# Click the first enemy's Kill button; the next frame's call answers it.
kill = u.children(first[3])[1]
u.layout()
x, y, w, h = u.rect(kill)
u.pointer_button(1, True, (x + 2, y + 2))
u.pointer_button(1, False, (x + 2, y + 2))
debug_panel()
debug_panel()                              # this frame's calls no longer make the "bat" row: it is removed
assert enemies == ["slime"] and not u.contains(first[3])
u.draw(screen)
```

How it works: the first frame's calls make ordinary widgets; later frames reuse them, matching each call to last
frame's call of the same kind at the same place among same-kind calls in its scope (a row, column or grid opened with
``with``), or with the same ``id=``. Widgets whose call did not come in a frame are removed when the frame ends, and
the panel's children follow the order of the calls. Give list items an ``id=`` (above, each enemy's row), so that
removing one item keeps the widgets of the others with them: their focus and hover stay where they were.

Values go both ways. `checkbox`, `slider` and `text_input` take your value and return the value to keep: the user's
if they changed the widget since the last frame (`im.changed` is then True), otherwise yours, which the widget then
shows. A button returns True in the frame after its click, until `draw` ends that frame, so call the panel between
handling input and drawing, once per frame.

The widgets are ordinary ones, so everything else in this section applies to them: `im.last` is the widget of the
last call, and `im.created` says whether that call just made it, which is the moment to style it once
(``if im.created: u.set_size(im.last, ui.Size.fixed(120), ui.FIT)``). Themes, focus, keyboard and gamepad navigation
work as before, and a retained menu and an immediate panel can share one `Ui`. The same helper is in Rust
(`Ui::imm_begin` and the other `imm_*` calls) and C (`bk_ui_imm_*`).

### Tool panels: splits, tabs, docking, views and text editing

The same toolkit builds editor-style tools. **Splits** (`add_split`) share their room between panes with bars the
user drags; **tabs** (`add_tabs`) show one page at a time (`set_tab_title`, `select_tab`; drag a header to reorder);
**scroll boxes** (`add_scroll`) scroll whatever is in them with the wheel (`pointer_wheel`, or `handle_event`),
scrollbars, Page Up/Down and dragging.

A **dock** (`add_dock`) arranges named panels the user can rearrange by dragging their tabs: onto another stack, to a
side of one (the drop targets show while dragging), or out into a floating window. `dock_move` does the same from
code, with a `DockTarget` (`tab`, `split`, `float`). Each change queues ``"docked"``; save the arrangement with
`dock_layout_text` or `save_dock_layout` and put it back next run with `set_dock_layout_text` or `load_dock_layout`.

**Views** show your data without copying it: `add_list`, `add_tree` and `add_table` ask a `RowSource` for the rows
they show, so a list of a million items costs only the visible rows. Rows are named by keys you choose, which the
selection (`selection`, ``"single"`` or ``"multi"``), the cursor (`view_cursor`) and expanded rows keep across
changes; call `view_invalidate` when your data changes. Typing while a view has focus finds a row by its first cell
(`type_text` does it; ``"multi"`` views also select by a rubber band dragged from empty space), and rows marked
`movable` can be dragged among their siblings: the view queues ``"row_moved"`` with the row's `key` and new `index`,
and your data moves it. A **text area** (`add_text_area`) edits many lines with
selection, undo (`undo`, Ctrl+Z), the clipboard (`set_clipboard` connects the system's), wrapping (`set_wrap`) and
IME composition (`ime_preedit`, `ime_commit`). Call `step(dt)` on your fixed step: it times double clicks and undo
groups.

```python
import brightkiln as bk
from brightkiln import ui


class Scene(ui.RowSource):
    """An outline of the game's objects: kinds at the top (keys 1, 2), objects under them (key kind * 100 + i)."""

    def __init__(self, objects):
        self.objects = objects          # {"Enemies": [...], "Pickups": [...]}
        self.kinds = list(objects)

    def count(self, parent):
        return len(self.kinds) if parent is None else len(self.objects[self.kinds[parent - 1]])

    def row(self, parent, index, row):
        if parent is None:
            row.key, row.has_children = index + 1, True
            row.cell(self.kinds[index])
        else:
            row.key = parent * 100 + index
            row.cell(self.objects[self.kinds[parent - 1]][index])

    def parent(self, key):
        return None if key < 100 else key // 100


editor = ui.Ui(960, 600)
dock = editor.add_dock(editor.root)
editor.set_size(dock, ui.Size.fill(), ui.Size.fill())
outline = editor.add_dock_panel(dock, "outline", "Outline")
script = editor.add_dock_panel(dock, "script", "Script")
editor.dock_move(outline, ui.DockTarget.split(dock, "left"))   # along the dock's left edge

tree = editor.add_tree(outline)
editor.set_size(tree, ui.Size.fill(), ui.Size.fill())
editor.set_view_source(tree, Scene({"Enemies": ["bat", "slime"], "Pickups": ["coin"]}))
editor.set_expanded(tree, 1, True)
code = editor.add_text_area(script, "on_hit():\n    lives -= 1\n")
editor.set_size(code, ui.Size.fill(), ui.Size.fill())

editor.focus(tree)
editor.set_view_cursor(tree, 100)
editor.key(bk.K_DOWN, True)                         # the user picks "slime"
while (e := editor.poll()) is not None:
    if e.widget == tree and e.kind == "changed":
        print("selected", editor.selection(tree))  # [101]
layout = editor.dock_layout_text(dock)             # keep it with the project
assert layout.startswith("brightkiln dock 1\nsplit horizontal\n")
```

#### Dock layouts in files

Layout text starts with the line `brightkiln dock 1`. Then comes the main tree, one line per node: `split horizontal`
or `split vertical` for a split, and `tabs` followed by its panels' names in order for a stack, the selected one marked
with `*`. A split's children are indented two spaces under it, each starting with its weight. Each floating window
follows, bottom to top, as `float x y w h` (logical pixels) with its tree indented under it:

```text
brightkiln dock 1
split horizontal
  1 tabs *outline
  3 tabs *scene script
float 480 40 260 300
  tabs *props
```

Panels are stored by name, so the text restores an arrangement in a later run that adds the same panels; wrong text
raises `ui.DockLayoutError` with its line, and nothing changes.

#### Tool panels as code

The immediate helper builds panels too: ``with im.split("horizontal"):`` makes each call inside a pane,
``with im.scroll():`` a scroll box, and ``with im.tabs():`` holds ``with im.tab("Scene") as shown:`` pages. What the
user changes stays in the widgets: bar drags (give a pane its first share with `im.pane_weight`, which only applies in
the frame that makes the pane), scrolling, the shown page and the order of dragged tabs, since a tabs scope keeps its
pages where the user put them (a new page goes at the end). Call a hidden page's content anyway, or its widgets go;
`shown` is there to skip expensive work. For a docked editor, keep the dock retained and give each dock panel its own
immediate frame, one after another:

```python
from brightkiln import ui

u = ui.Ui(640, 360)
dock = u.add_dock(u.root)
u.set_size(dock, ui.Size.fill(), ui.Size.fill())
outliner = u.add_dock_panel(dock, "outliner", "Outliner")
props = u.add_dock_panel(dock, "props", "Properties")
u.dock_move(props, ui.DockTarget.split(u.parent(outliner), "right"))  # beside its stack
objects = ["camera", "light", "cube"]
picked = {"name": "cube"}


def frame():
    with u.imm(outliner) as im:
        with im.scroll():
            for name in objects:
                if im.button(name, id=name):
                    picked["name"] = name
    with u.imm(props) as im:
        with im.tabs():
            with im.tab("Object") as shown:
                im.label("Selected: " + picked["name"])
            with im.tab("World"):
                im.label("Gravity 9.8")


frame()
frame()
print(len(u.children(outliner)), u.tab_title(props))  # 1 Properties
```

### Menus, context menus and shortcuts

An editor's commands live in **menus** and **shortcuts**. A menu bar (`add_menu_bar`) holds menus (`add_menu`),
which hold items (`add_menu_item`), separators (`add_menu_separator`) and submenus (a menu added to a menu). A menu
added to any other container is a **context menu**: `set_context_menu` gives it to a widget, and a right click, the
Menu key or Shift+F10 opens it there (`open_menu` opens one from code). Open menus float over everything and stay
inside the window: they flip, move, and scroll when they are taller than it.

Every item runs a **command** (`add_command`), and the same command can run from shortcuts (`bind_shortcut`), so a
menu and its keys never disagree: disable the command (`set_command_enabled`) and its items grey out and its keys do
nothing; make it checkable (`set_command_check`, ``"check"`` or ``"radio"`` in a group) and its items show the mark.
Running a command, from a menu or a key, flips a checkable one and queues a ``"command"`` event with its id: handle
commands, not items.

A shortcut is a key with modifiers, written as text: ``"primary+s"``, ``"ctrl+shift+z"``, ``"f5"``. ``primary`` is
Cmd on a Mac and Ctrl elsewhere, so one table serves both (`platform` says which conventions the UI follows). A
shortcut works everywhere unless given a scope: a widget, inside which it wins over the global one (a viewport's
``b`` for the brush, say). A focused text input keeps the keys typing needs, so a plain ``b`` types a b there while
``primary+s`` still saves. Binding keys already bound in the same scope raises ``ValueError`` naming the other command.

The keyboard reaches the menus as on the desktop: F10 (or a tap of Alt) highlights the bar, Alt+F opens the menu whose
title has ``&F``, the arrow keys move, Enter chooses, letters pick items by their mnemonics, and Escape closes one
level, then gives the focus back.

```python
import brightkiln as bk
from brightkiln import ui

app = ui.Ui(640, 400)
app.platform = "other"                          # Ctrl is primary; Alt+letter opens menus
bar = app.add_menu_bar(app.root)
app.set_size(bar, ui.Size.fill(), ui.FIT)
canvas = app.add_viewport(app.root, app.register_image(bk.Surface((64, 64))))
app.set_anchor(canvas, "bottom")

save = app.add_command("file.save")
grid = app.add_command("view.grid")
brush = app.add_command("tool.brush")
app.set_command_check(grid, "check")
app.bind_shortcut(save, "primary+s")
app.bind_shortcut(grid, "primary+quote")
app.bind_shortcut(brush, "b", canvas)          # only while the canvas has focus

file = app.add_menu(bar, "&File")
app.add_menu_item(file, "&Save", save)          # shows "Ctrl+S"
view = app.add_menu(bar, "&View")
app.add_menu_item(view, "Show &grid", grid)
context = app.add_menu(app.root, "Canvas")
app.add_menu_item(context, "&Brush", brush)
app.set_context_menu(canvas, context)

app.key(bk.K_v, True, bk.KMOD_ALT)              # Alt+V opens View
app.key(bk.K_RETURN, True)                      # Enter chooses Show grid
app.focus(canvas)
app.key(bk.K_b, True)                           # the canvas's shortcut
app.key(bk.K_MENU, True)                        # the canvas's context menu
assert app.open_menus() == [context]
app.key(bk.K_ESCAPE, True)

ran = [e.command for e in iter(app.poll, None) if e.kind == "command"]
assert ran == [grid, brush] and app.command_checked(grid)
```

#### Shortcuts in files

`shortcuts_text` writes the shortcuts of every named command, for a settings file the user can edit, and
`set_shortcuts_text` reads them back: each command it lists gets exactly the shortcuts given, the others keep theirs.
Scopes are named with `set_scope_name` and written in brackets. A wrong line raises `ShortcutParseError` with its line
number, and nothing changes.

```text
brightkiln shortcuts 1
# One line per command and scope: chords separated by commas, or none.
file.save = primary+s
edit.redo = primary+shift+z, primary+y
[canvas] tool.brush = b
view.grid = none
```

### Dialogs

A **dialog** is a window over everything that keeps the keyboard and the pointer until it closes: for a question, a
message, or settings the user fills in before going on. `add_dialog(title)` makes one, closed; put your widgets in its
body (`dialog_body`, a scroll box) and give it buttons with `add_dialog_button(dialog, text, result)`, each answering
an int of your choosing. `set_dialog_default` picks the button Enter presses and `set_dialog_cancel` the result Escape
answers. `open_dialog` shows it centred over a dim (the theme's `dim`), on top of any dialog already open.

While it is open, presses outside it reach nothing, Tab and the arrow keys stay inside, only shortcuts scoped to it
(or to something in it) run, and the menu bar is out of reach; its context menus still work. The focus moves to its
first focusable widget and comes back where it was when it closes. A button (or Enter, or Escape) closes it and queues
``"dialog_closed"`` with the button's `result`: handle that event, as you handle commands. Enter in a text input
submits the input first and then presses the default, so typing a name and pressing Enter does what it should.

`message_dialog` and `question_dialog` are ready-made: a few lines of text and the buttons in `ui.BUTTONS`
(``"ok"``, ``"ok_cancel"``, ``"yes_no"``, ``"yes_no_cancel"``), answering `ui.ANSWER_OK`, `ANSWER_CANCEL`,
`ANSWER_YES` and `ANSWER_NO`; they go away once closed. To check what the user typed before letting a dialog close,
make it hold (`set_dialog_hold`): its buttons then queue ``"dialog_response"`` and you call `close_dialog` yourself.

```python
import brightkiln as bk
from brightkiln import ui

app = ui.Ui(640, 400)
rename_button = app.add_button(app.root, "Rename...")

rename = app.add_dialog("Rename layer")
body = app.dialog_body(rename)
app.add_label(body, "New name:")
name = app.add_text_input(body, "Layer 1")
ok = app.add_dialog_button(rename, "OK", 1)
app.add_dialog_button(rename, "Cancel", 0)
app.set_dialog_default(rename, ok)
app.set_dialog_cancel(rename, 0)
app.set_dialog_hold(rename, True)               # we check the name before closing

def handle_events():
    closed = []
    for e in iter(app.poll, None):
        if e.kind == "dialog_response" and e.widget == rename:
            if e.result == 1 and app.text(name) == "":
                app.message_dialog("Rename layer", "A layer needs a name.")
            else:
                app.close_dialog(rename, e.result)
        elif e.kind == "dialog_closed" and e.widget == rename:
            closed.append(e.result)
    return closed


app.focus(rename_button)
app.open_dialog(rename)
assert app.focused == name                      # the first focusable widget
app.set_text(name, "")
app.key(bk.K_RETURN, True)                      # an empty name...
assert handle_events() == [] and len(app.dialogs()) == 2   # ...opens a message over the dialog
app.key(bk.K_RETURN, True)                      # OK closes the message; the focus is back in the input
app.type_text("Sky")
app.key(bk.K_RETURN, True)
assert handle_events() == [1] and app.text(name) == "Sky"
assert app.dialogs() == [] and app.focused == rename_button

answer = app.question_dialog("Delete", "Delete the layer?\nThis cannot be undone.", "yes_no")
app.key(bk.K_ESCAPE, True)                      # Escape answers the last button: No
assert [e.result for e in iter(app.poll, None) if e.kind == "dialog_closed"] == [ui.ANSWER_NO]
```

### Colour pickers

A **colour picker** (`add_color_picker`) is what a paint program's colour dialog holds: an HSV square (saturation
left to right, value bottom to top) beside a hue strip and an alpha strip, the old and new colours, preset swatches
(`set_color_picker_swatches`) and the recent colours, and fields for R, G, B and A, for H, S and V, and for hex. It
keeps the colour as **codes** at a depth of 8 or 16 bits, the depths documents have, so a colour set and read back is
exactly the same, and typing back what a field shows changes nothing; `color_picker_float` gives it as floats from 0
to 1 for a document's tools. Drag on the square and strips, step them with the arrow keys once focused, or type into
a field and press Enter (or move the focus away): each change queues ``"changed"`` on the picker.

`color_dialog` opens one in a dialog with OK and Cancel; read the colour when its ``"dialog_closed"`` comes with
result 1. OK also puts the colour first in the recent colours, which every picker of the `Ui` shows; save them with
`recent_colors_text` and load them with `set_recent_colors_text`.

```python
import brightkiln as bk
from brightkiln import ui

app = ui.Ui(640, 480)
picker = app.add_color_picker(app.root, (65535, 32768, 0, 65535), 16)   # an orange, 16 bits a channel
app.set_color_picker_swatches(picker, [(230, 60, 50), (60, 170, 90), (50, 120, 220)])

hex_field = app.color_picker_part(picker, "hex")
app.focus(hex_field)
app.set_text(hex_field, "#2060a0")                # 8-bit digits scale up exactly
app.key(bk.K_RETURN, True)
assert app.color_picker_value(picker) == (0x2020, 0x6060, 0xa0a0, 65535)
assert [e.kind for e in iter(app.poll, None)] == ["changed"]
red, green, blue, alpha = app.color_picker_float(picker)   # for a document's tools

fill = app.color_dialog("Fill colour", (40, 120, 200, 255), 8)
app.key(bk.K_RETURN, True)                        # OK
closed = [e for e in iter(app.poll, None) if e.kind == "dialog_closed"]
assert closed[0].result == 1
assert app.color_picker_value(app.dialog_color_picker(fill)) == (40, 120, 200, 255)
assert app.recent_colors() == [(40 * 257, 120 * 257, 200 * 257, 65535)]   # kept as 16-bit codes
app.remove(fill)                                  # a colour dialog stays until removed
```

The picker draws its square, strips and swatches into images the UI makes and owns, numbered from ``0x80000000``
and freed with the picker. If you draw `draw_list` yourself, read them like your own images: `image_size` and
`image_pixels` take either kind.

### Thumbnail grids

A **thumbnail grid** (`add_thumbnail_grid`) shows pictures as an image browser does: square thumbnails with a label
under each, in rows that wrap to the grid's width and scroll down. It is a view, so it asks the same `RowSource` as a
list for its items (the top level only: each row's first cell is the label, and its icon shows until the thumbnail
comes), only for those that show, and it has a list's selection (``"multi"`` at first), cursor and events. A click
selects an item, Ctrl+click toggles one and Shift+click selects a range; the arrows move the cursor by an item or a
row, Page Up and Page Down by the rows that show, Home and End to the ends, and Enter or a double click queues
``"submitted"``. A right press on an item moves the cursor there (and selects it, unless it is selected already)
before the grid's context menu opens, so the menu acts on what was clicked.

The grid never loads pictures itself. When an item comes into view without a thumbnail it queues
``"thumbnail_wanted"`` with the item's `key`; answer with `set_thumbnail(grid, key, surface)`, at once or later
when a thread has made it. The grid keeps a copy that fits its box (`set_thumbnail_size`, 96 logical pixels at
first) at the screen's pixel size, shrunk by an area average and never enlarged, and drops copies to stay under a
byte budget (`set_thumbnail_budget`, 64 MiB): the least recently shown first, and never one that shows. Dropped
items, and all of them after a change of scale or size, are asked for again when they show; `forget_thumbnail`
drops copies whose pictures changed. The copies are images the UI owns, freed with the grid. Pictures in a colour
profile other than the screen's go through a transform: `set_thumbnail_display(grid, imaging.Transform(...))` maps
each copy as it is made.

```python
import brightkiln as bk
from brightkiln import ui


class Photos(ui.RowSource):
    """A folder of 5 000 photos: keys are the photos' numbers, labels their names."""

    def count(self, parent):
        return 5000

    def row(self, parent, index, row):
        row.cell(f"IMG_{index:04}.png")


def load(key):
    """The photo with this key, at its full size (here, a flat colour)."""
    s = bk.Surface((640, 480))
    s.fill((key * 40 % 256, 120, 200))
    return s


app = ui.Ui(480, 320)
grid = app.add_thumbnail_grid(app.root)
app.set_size(grid, ui.Size.fill(), ui.Size.fill())
app.set_view_source(grid, Photos())

app.layout()
wanted = [e.key for e in iter(app.poll, None) if e.kind == "thumbnail_wanted"]
assert wanted == list(range(12))                  # 4 across, 3 rows: only what shows
for key in wanted:
    app.set_thumbnail(grid, key, load(key))
assert app.image_size(app.thumbnail_image(grid, 0)) == (96, 72)
assert app.thumbnail_usage(grid) == (12, 12 * 96 * 72 * 4)

app.focus(grid)
app.key(bk.K_END, True)                           # the last photo: its row is asked for now
app.layout()
assert 4999 in [e.key for e in iter(app.poll, None) if e.kind == "thumbnail_wanted"]
assert app.view_cursor(grid) == 4999 and app.selection(grid) == [4999]
```

### Property inspectors

An editor shows the thing you picked as rows of names and editors: a **property inspector**. You do not build its
widgets; you describe your data with a `ui.PropertySource` and the inspector builds and updates them. `count` says how
many properties there are and `property(index)` returns each as a `ui.Property`: a `key` (an int naming it, unique
and stable), a name, a `ui.PropValue` (which picks the editor: `bool` a checkbox, `number` a slider when both bounds
are finite and a number input otherwise, `text` a text input, `choice` a button cycling its options, `color` a swatch
and a ``#rrggbbaa`` input, `vector` 2 to 4 number inputs, `group` a header that folds), a `depth` (rows deeper than a
group just before them belong to it) and `read_only`. When the user edits one, `set(key, value)` gets the new
`PropValue`: change your data and return True (an ``"edited"`` event with the key follows), or return False to refuse
it and the editor goes back. Text commits on Enter or when it loses the focus.

```python
from brightkiln import ui
import brightkiln as bk


class Player:
    def __init__(self):
        self.name, self.speed, self.team, self.visible = "Ada", 4.0, 0, True


class PlayerProps(ui.PropertySource):
    TEAMS = ("Red", "Blue")

    def __init__(self, player):
        self.p = player

    def count(self):
        return 6

    def property(self, index):
        p = self.p
        return (
            ui.Property(1, "Player", ui.PropValue.group()),
            ui.Property(2, "Name", ui.PropValue.text(p.name), depth=1),
            ui.Property(3, "Speed", ui.PropValue.number(p.speed, 0, 10, 0.5), depth=1),
            ui.Property(4, "Team", ui.PropValue.choice(p.team, self.TEAMS), depth=1),
            ui.Property(5, "Visible", ui.PropValue.bool(p.visible), depth=1),
            ui.Property(6, "Kind", ui.PropValue.text("hero"), depth=1, read_only=True),
        )[index]

    def set(self, key, value):
        p = self.p
        if key == 2 and value.value.strip():
            p.name = value.value.strip()
        elif key == 3:
            p.speed = value.value
        elif key == 4:
            p.team = value.value  # a choice's value is the index picked
        elif key == 5:
            p.visible = value.value
        else:
            return False  # an empty name: refused, the input goes back to the name
        return True


u = ui.Ui(400, 300)
player = Player()
insp = u.add_inspector(u.root)
u.set_size(insp, ui.Size.fill(), ui.Size.fill())
u.set_inspector_source(insp, PlayerProps(player))

# The user renames the player: select the text, type, press Enter.
name = u.inspector_widget(insp, 2)
u.focus(name)
u.set_text_selection(name, 0, 3)
u.type_text("Grace")
u.key(bk.K_RETURN, True)
u.key(bk.K_RETURN, False)
# ...and clicks the team button, which picks the next team.
u.layout()
x, y, w, h = u.rect(u.inspector_widget(insp, 4))
u.pointer_button(1, True, (x + 3, y + 3))
u.pointer_button(1, False, (x + 3, y + 3))
edits = [e.key for e in iter(u.poll, None) if e.kind == "edited"]
print(edits)  # [2, 4]

# The game changed the data: the inspector reads it again, keeping the focus and folding.
player.speed = 7.5
u.inspector_refresh(insp)
print(player.name, player.team, u.value(u.inspector_widget(insp, 3)))  # Grace 1 7.5
assert edits == [2, 4] and player.name == "Grace" and player.team == 1
```

The inspector reads its source only when it gets it and on `inspector_refresh`, so call that when your data changes
from elsewhere (the game moved the object, an undo); between those calls, `property` must give the same answers. The
rows are matched by key, so a refresh keeps what the user is doing. `inspector_widget(insp, key)` gives a row's editor
to focus or style (None when it is folded away), `set_inspector_name_width` sets the name column (120 by default), and
`set_inspector_expanded` folds groups from code (the user's folding queues ``"expanded"`` and ``"collapsed"``). The
source's methods run inside Ui calls, so they must not call that Ui; an exception in one is raised after the call.

### Animation

Menus feel alive when things slide and fade. `Ui.animate(widget, anim)` moves one property of a widget from where it
is to a target over some seconds; make the `ui.Anim` with `Anim.offset(dx, dy, seconds)` (where the widget and its
children are drawn), `opacity` (0 to 1), `tint` (a background colour), `size` (the sizes become fixed), `scroll` (a
scroll box) or `value` (a slider), and add `.ease(name)` (one of `ui.EASES`: ``"linear"``, ``"in_quad"``,
``"out_quad"``, the default, ``"in_out_quad"``, ``"out_back"`` with a little overshoot, ``"step"``) or `.delay(seconds)`.
Animations move only with `Ui.step`, the clock you already advance on your fixed step, so they are deterministic and a
test can drive them. Each one that ends queues an ``"anim_done"`` event with its id in `anim`, which is how you chain
them; a new animation of the same property replaces the running one from where it is, and a zero duration lands on the
next step.

```python
from brightkiln import ui

u = ui.Ui(320, 200)
menu = u.add_column(u.root)
play = u.add_button(menu, "Play")

# Fade the button out over half a second, and slide the menu off to the right after a short wait.
fade = u.animate(play, ui.Anim.opacity(0.0, 0.5).ease("linear"))
u.animate(menu, ui.Anim.offset(40, 0, 0.4).delay(0.1))
u.step(0.25)
print(u.anim_value(play, "opacity")[0], u.animating(menu))  # 0.5 True
u.step(0.3)  # both are over
done = [e.anim for e in iter(u.poll, None) if e.kind == "anim_done"]
print(fade in done, len(done))  # True 2

# A slide in from the left: jump there (zero duration lands on the next step), then slide back.
u.animate(menu, ui.Anim.offset(-200, 0, 0))
u.step(1 / 60)
print(u.anim_value(menu, "offset")[:2])  # (-200.0, 0.0)
u.animate(menu, ui.Anim.offset(0, 0, 0.3).ease("out_back"))
u.finish_anims(menu)  # skip to the end (a "Skip" button, a test)
print(u.anim_value(menu, "offset")[:2])  # (0.0, 0.0)
```

Offset and opacity change only how a widget is drawn; it is still clicked where the layout put it. `cancel_anim`
stops one where it is (no event) and `animating` says whether any is running or waiting. In immediate style,
`im.animate(anim)` right after a call animates that call's widget and starts only when the target changes, so it can
run every frame: ``im.button("Play")`` then ``im.animate(ui.Anim.offset(0, 8 if shown else 0, 0.15))``. For whole
themes, three transition times (seconds, 0 for off) make the toolkit animate itself: `hover_fade` blends a widget's
colours when it is hovered or pressed, `tab_slide` slides a newly shown tab page in, `float_fade` fades a new floating
window in:

```python
from brightkiln import ui

u = ui.Ui(320, 200)
theme = u.theme
theme.hover_fade, theme.tab_slide = 0.12, 0.2
u.theme = theme
print(round(u.theme.tab_slide, 3))  # 0.2 (stored as a 32-bit float)
```

### Pitfalls

- **The game reacts to clicks on the menu.** Skip every event `handle_event` returns True for.
- **Nothing happens on click.** A click is a press *and* a release inside the widget; events come from `poll` (or
  `clicked`, until the next `draw`).
- **The arrows stop moving the player.** A widget other than a viewport has the focus and takes them: `clear_focus()`
  or focus the viewport when the player goes back to the game (the `"back"` event is the moment).
- **My own `set_value` did not fire `"changed"`.** On purpose: only the user's changes queue events.
- **`NoSuchWidget`.** The id was removed (with its parent, perhaps); ids are never reused.
- **An immediate panel's widgets swap their focus or values when a list changes.** Give the list items an ``id=``.
- **`im.button` never returns True.** Run the panel once per frame between input and `draw`: `draw` ends the frame.
- **`set_gpu_image` fails.** The registered image and the GPU image must be the same size, and the GPU image must come
  from the context of the canvas you draw on.
- **A view shows stale rows.** Call `view_invalidate` after your data changes; until then the view keeps what it was
  told. Keys must stay the same for the same item, or the selection jumps.
- **Double clicks never happen.** They are timed on the UI's clock: call `step(dt)` on your fixed step. Animations
  and theme transitions move only with it too.
- **An inspector shows old values.** Call `inspector_refresh` after your data changes outside the inspector.
- **An inspector's text edit did nothing.** Text commits on Enter or when the input loses the focus, and `set` may
  have refused it (return True to accept).
- **An animated widget is clicked where it was.** Offsets and opacity change drawing only; animate `size` or change the
  layout to move what is hit.

## 17. Entities and systems

For a game with many things in it, `brightkiln.ecs` keeps them as **entities** (plain ints) with **components**
(named records of fields) and runs your game logic as **systems** over them, once per fixed step. Everything comes
out in a fixed order, so the same inputs give the same game.

### Components and queries

Register your own components with their fields; the built-ins (`ecs.Name`, `ecs.Transform2D`, ...) are always there.

```python
from brightkiln import ecs

world = ecs.World()
health = world.register("Health", [("hp", "i32"), ("max", "i32")])
team = world.register("Team", [("side", "enum", ["red", "blue"])])

hero = world.spawn()
world.add(hero, ecs.Name, name="hero")
world.add(hero, health, hp=7, max=10)
world.add(hero, team, side="blue")
goblin = world.spawn()
world.add(goblin, health, hp=3, max=3)

assert world.get(hero, health) == {"hp": 7, "max": 10}
world.set(hero, health, hp=8)
assert world.get_field(hero, "Team", "side") == "blue"      # a name works too
assert world.query(health) == [hero, goblin]
assert world.query(health, without=[team]) == [goblin]
tick = world.advance_tick()
world.set(goblin, health, hp=2)
assert world.query(health, changed=[health], since=tick - 1) == [goblin]
```

`changed` and `added` find components changed or added after a tick: the world's tick advances before each system,
so a system asks for changes since `ctx.last_run`.

### Systems, commands and events

A `Schedule` runs named systems in order. Each gets the world and a `SystemCtx`. Spawning, destroying and adding or
removing components while you go through a query is best done with the system's **commands**, which are applied
when it returns. Events are sent to everyone and kept for two steps; each system reads each one once.

```python
from brightkiln import ecs

world = ecs.World()
health = world.register("Health", [("hp", "i32")])
hurt = world.register_event("Hurt", [("who", "entity"), ("amount", "i32")])

a, b = world.spawn(), world.spawn()
world.add(a, health, hp=3)
world.add(b, health, hp=10)

def poison(world, ctx):
    for e in world.query(health):
        world.send_event(hurt, who=e, amount=2)

def apply_damage(world, ctx):
    for seq, ev in ctx.read(hurt):
        hp = world.get_field(ev["who"], health, "hp") - ev["amount"]
        world.set(ev["who"], health, hp=hp)
        if hp <= 0:
            ctx.commands.destroy(ev["who"])

schedule = ecs.Schedule()
schedule.add("damage", apply_damage)
schedule.add("poison", poison, before="damage")
assert schedule.names() == ["poison", "damage"]
for _ in range(2):
    schedule.run(world, 1 / 60)
assert not world.alive(a) and world.get(b, health) == {"hp": 6}

gone = ecs.EventCursor()
assert [ev["entity"] for _, ev in world.read_events(ecs.Destroyed, gone)] == [a]
```

### The hierarchy and transforms

Entities form a tree. A `Transform2D` is relative to the parent; `propagate_transforms` works out every entity's
`GlobalTransform2D` in the world (angles in degrees, clockwise on screen). `destroy` takes the children with it;
`destroy_keep_children` hands them to the grandparent where they were.

```python
from brightkiln import ecs

world = ecs.World()
ship, turret = world.spawn(), world.spawn()
world.set_transform(ship, ecs.Transform((100, 50), angle=90))
world.set_transform(turret, ecs.Transform((10, 0)))
world.set_parent(turret, ship)
world.propagate_transforms()
x, y = world.global_transform(turret).pos
assert abs(x - 100) < 1e-3 and abs(y - 60) < 1e-3   # 10 to the right of the ship, turned 90 degrees
assert world.children(ship) == [turret] and world.roots() == [ship]

world.set_parent(turret, None, keep_global=True)     # detach, staying put
world.propagate_transforms()
assert world.parent(turret) is None
assert abs(world.global_transform(turret).pos[1] - 60) < 1e-3
```

### Saving worlds

A world turns into readable text and back; loading adds the entities after the ones already there.

```python
from brightkiln import ecs

world = ecs.World()
coins = world.register("Coins", [("count", "u32")])
hero = world.spawn()
world.add(hero, ecs.Name, name="hero")
world.add(hero, coins, count=12)
world.save("level.world")

again = ecs.World()
again.register("Coins", [("count", "u32")])        # loading needs the same components
(loaded,) = again.load("level.world")
assert again.get(loaded, "Coins") == {"count": 12}
assert again.get_field(loaded, ecs.Name, "name") == "hero"
try:
    again.load_text("brightkiln-world 1\nentity #1\n  Nope x=1\n")
except ecs.WorldTextError as e:
    assert e.line == 3
else:
    raise AssertionError("expected a WorldTextError")
```

A **prefab** is a template entity (with its children) that the world keeps by name: `define_prefab(name, root)`
makes one from an entity (which becomes its first instance), and `instantiate(name)` makes another. Prefabs are saved with the world, and each instance
is written as its differences from its prefab. The same world, prefabs included, can also be written as JSON, XML or
the binary form (`to_json`, `save_data`, `load_json`, `load_data_file`), on its own or inside a bigger file such as a
save game (chapter 18):

```python
from brightkiln import ecs

with ecs.World() as world:
    coin = world.spawn()
    world.add(coin, ecs.Name, name="coin")
    world.define_prefab("Coin", coin)
    first = world.instantiate("Coin")
    world.set(first, ecs.Name, name="lucky coin")          # an instance that differs from its prefab
    text = world.to_text()
    json_text = world.to_json()

with ecs.World() as again:
    again.load_json(json_text)
    assert again.prefab_names() == ["Coin"]
    names = sorted(again.get_field(e, ecs.Name, "name") for e in again.roots())
    assert names == ["coin", "lucky coin"]
assert 'prefab "Coin"' in text and 'entity "lucky coin" from "Coin"' in text
```

### Built-in components, syncs and drawing

The built-in components cover the usual game objects: `Velocity`, `Sprite`, `SpriteAnim`, `Collider`, `Emitter`
and `CameraFollow`. **Syncs** connect them to the physics world, animations, particles and the camera; each is a
system, so a whole game step is one `Schedule`, in this order:

```python
import brightkiln as bk
from brightkiln import collide, ecs
from brightkiln.camera import Camera

world = ecs.World()
hero = world.spawn()
world.add(hero, ecs.Name, name="hero")
world.set_transform(hero, ecs.Transform((80, 20)))
world.add(hero, ecs.Collider, kind="dynamic", size=(8.0, 8.0))
world.add(hero, ecs.Sprite, image=1, pivot=(4.0, 4.0))
world.add(hero, ecs.SpriteAnim, clip="walk")
world.add(hero, ecs.CameraFollow)

physics = collide.World(64, gravity=(0, 300))
camera = Camera((0, 0, 160, 120))
anims = ecs.AnimSync()
anims.add_clip("walk", bk.Animation([0, 1], 0.1))

step = ecs.Schedule()
step.add("velocity", ecs.VelocitySystem())
step.add("physics", ecs.PhysicsSync(physics))
step.add("transforms", ecs.PropagateSystem())
step.add("animation", anims)
step.add("camera", ecs.CameraSync(camera))
for _ in range(30):
    step.run(world, 1 / 60)

sheet_image = bk.Surface((16, 8))
sheet_image.fill((250, 200, 60))
screen = bk.Surface((160, 120))
ecs.draw_sprites(screen, world.sprite_draws(), {1: (sheet_image, bk.SpriteSheet(sheet_image, (8, 8)))}, camera)
assert world.transform(hero).pos[1] > 20               # it fell
assert world.get(hero, ecs.Sprite)["frame"] == 1       # and walked
```

`ecs.draw_sprites` also draws onto a `gpu.Canvas` (with `gpu.Image` pictures). An `ecs.EmitterSync` makes particle
emitters from named presets the same way.

### Inspecting a world

An editor shows a world with `ecs.Outliner` (the hierarchy, in a tree) and `ecs.EntityInspector` (one entity's
components, editable):

```python
from brightkiln import ecs, ui

world = ecs.World()
hero = world.spawn()
world.add(hero, ecs.Name, name="hero")
world.set_transform(hero, ecs.Transform((10, 20)))

u = ui.Ui(480, 320)
tree = u.add_tree(u.root)
u.set_view_source(tree, ecs.Outliner(world))
panel = u.add_inspector(u.root)
inspector = ecs.EntityInspector(world, hero)
u.set_inspector_source(panel, inspector)
u.layout()
assert u.view_row_count(tree) == 1
inspector.entity = None             # show nothing
u.inspector_refresh(panel)
```

## 18. Data formats

Games and tools keep a lot outside their code: levels, settings, saves, tables of enemies, data from the web.
`brightkiln.data` reads and writes four formats with one set of calls: **JSON**, **XML**, **CSV**, and brightkiln's
own compact **binary** form. All four are written here, in brightkiln, and all four read into the same tree, so
what you learn for one works for the others. When a file is wrong, the error says where: line, column, and for
mapped data the field (`players[2].hp`).

### Plain values

The quickest way in and out: `loads_*` turns text into dicts, lists, strings and numbers, `dumps_*` turns them
back into text.

```python
from brightkiln import data

level = data.loads_json('{"name": "cave", "size": [64, 32], "gravity": 9.8, "secret": null}')
assert level == {"name": "cave", "size": [64, 32], "gravity": 9.8, "secret": None}

level["size"][0] = 80
assert data.dumps_json(level) == '{"name":"cave","size":[80,32],"gravity":9.8,"secret":null}'
print(data.dumps_json(level, pretty=True))    # two spaces per level; indent=4 or tabs=True for others

assert data.loads_json("18446744073709551616") == 2**64        # whole numbers of any size stay exact
assert data.loads_json("0.1") == 0.1                           # floats come back to the bit
```

Keys keep the order they were written in. A key given twice is an error unless you ask otherwise
(`duplicates="last"` keeps the last one, `duplicates="keep"` with `pairs=True` keeps them all as a `data.Pairs`).
More options for writing: `sort_keys=True`, `ascii_only=True` (escape everything beyond ASCII) and
`non_finite="null"` (JSON has no NaN or infinity: by default writing one is an error).

`data.save(obj, path)` and `data.load(path)` do the same with files, picking the format from `.json`, `.xml` or
`.csv` (pass `format=` for anything else).

### XML

XML has more than objects and lists: elements with attributes, text, comments. They come in as `data.Element`
(and `data.Comment`, `data.CData`, `data.Instruction`, `data.Doctype`), and `loads_xml` gives the list of the
document's top-level nodes:

```python
from brightkiln import data

text = """<settings version="1">
  <title>Cave</title>
  <spawn x="3" y="12"/>
</settings>"""
(settings,) = data.loads_xml(text, xml_whitespace=False)   # drop the indentation between elements
assert settings.name == "settings" and settings.attrs == {"version": "1"}
title, spawn = settings.children
assert title.children == ["Cave"]
assert spawn.attrs == {"x": "3", "y": "12"}                 # attributes are always text

spawn.attrs["x"] = "4"
out = data.dumps_xml(settings)
assert out == '<settings version="1"><title>Cave</title><spawn x="4" y="12"/></settings>'
```

By default everything is kept as written: comments, processing instructions, CDATA sections and whitespace-only
text. Turn them off with `xml_comments=False`, `xml_instructions=False`, `xml_cdata=False` (CDATA becomes plain
text) and `xml_whitespace=False`. Only the five predefined entities (`&lt;` and friends) and character references are
read; a DOCTYPE is kept as text and never expanded, so a hostile file cannot make the reader fetch or multiply
anything.

### CSV

CSV is a table: an array of rows. Without a header each row is a list of strings; `header=True` makes each row
a dict, and `infer=True` turns numbers, `true`/`false` and empty fields into numbers, bools and `None`:

```python
from brightkiln import data

table = "name,hp,boss\nbat,3,false\nogre,40,true\n"
assert data.loads_csv(table) == [["name", "hp", "boss"], ["bat", "3", "false"], ["ogre", "40", "true"]]
rows = data.loads_csv(table, header=True, infer=True)
assert rows[1] == {"name": "ogre", "hp": 40, "boss": True}

assert data.dumps_csv(rows) == table                    # dicts: the header is their keys
assert data.dumps_csv([["a;b", 1]], separator=";") == '"a;b";1\n'
```

Other options: `quote`, `line_ending="crlf"`, `ragged` (rows of different lengths), `quote_all`, `skip_blank`
and `comment` (a character that starts a comment line).

### The binary form

`dumps_binary` writes brightkiln's own format: no text to parse, repeated strings stored once, and exact for
everything, including `bytes`, NaN and the XML node kinds that JSON cannot hold. A checksum at the end catches
damaged files.

```python
import math
from brightkiln import data

save = {"player": "Ann", "pos": [1.5, -2.0], "thumbnail": b"\x89PNG...", "best": math.inf}
blob = data.dumps_binary(save)
assert isinstance(blob, bytes) and blob[:4] == b"BKDT"
assert data.loads_binary(blob) == save

try:
    data.loads_binary(blob[:-1] + bytes([blob[-1] ^ 1]))   # one bit flipped
except data.DataError as e:
    assert e.message == "the checksum does not match"
```

In the text formats `bytes` are written as base64 strings, and come back as strings: only the binary form, or
mapping to a class with a `bytes` field (below), turns them back into bytes.

### Documents: positions and editing in place

`data.Document` keeps the tree in the library, with every node's place in the file. Use it to point at a
problem in a file, or to change a file without rebuilding it all:

```python
from brightkiln import data

text = """{
  "name": "cave",
  "enemies": [
    {"kind": "bat", "hp": 3},
    {"kind": "ogre", "hp": -40}
  ]
}"""
with data.Document.parse(text, "json") as doc:
    for enemy in doc.root["enemies"]:
        hp = enemy["hp"]
        if hp.value < 0:
            print(f"line {hp.pos.line}, column {hp.pos.column}: hp cannot be negative")   # line 5, column 28
            assert (hp.pos.line, hp.pos.column) == (5, 28)
            hp.set(40)
    doc.root["enemies"].add({"kind": "slime", "hp": 1})
    doc.root.add("dark", key="mood")                # a new key at the end
    assert [e["kind"].value for e in doc.root["enemies"]] == ["bat", "ogre", "slime"]
    assert doc.root.keys() == ["name", "enemies", "mood"]
    print(doc.dumps("json", pretty=True))
    xml_doc = data.Document.parse("<a><b n='1'/>hi</a>", "xml")
    a = xml_doc.root[0]
    assert a.name == "a" and a.text == "hi" and a[0].attr("n") == "1"
```

A node is found by key (`node["hp"]`, `get`), by index, or by walking `items()`; `kind` says what it is
(`"int"`, `"string"`, `"object"`, `"element"` ...); `value` gives a scalar and `to_python()` a whole subtree. Every
node has an id that is never reused, so a node you removed cannot be confused with a new one.

### Errors and limits

Every reading and mapping error is a `data.DataError` (a `ValueError`) with `line`, `column`, `path` and
`message`; for the binary form the place is a byte `offset`.

```python
from brightkiln import data

try:
    data.loads_json('{"hp": 10,\n "mp": }')
except data.DataError as e:
    assert (e.line, e.column) == (2, 8)
    print(e)                                    # line 2, column 8: expected a value, found '}'

deep = "[" * 1000 + "]" * 1000
try:
    data.loads_json(deep)
except data.DataError as e:
    assert "deeper than the limit of 256" in e.message
assert data.loads_json(deep, max_depth=None) is not None     # when you trust the file
```

Limits guard against hostile or broken input: `max_depth` (256 levels), `max_string` (64 MiB), `max_nodes` and
`max_input` (no limit unless given). Data from the network should keep them; your own files can lift them.

### Large files: streaming

A file too large to hold, or one that keeps arriving, is read a piece at a time with `data.Reader` and written with
`data.Writer`. JSON Lines (one value per line, `lines=True`) suits logs and datasets:

```python
from brightkiln import data

with data.Writer("json", "scores.jsonl", lines=True) as w:
    for i in range(1000):
        w.value({"player": f"p{i}", "score": i * 7 % 100})

best = 0
with data.Reader.open("scores.jsonl", "json", multiple=True) as r:
    for doc in r.documents():                   # one small document per line
        best = max(best, doc.root["score"].value)
assert best == 99

events = [e.kind for e in data.Reader("json", '{"a": [1, "x"]}')]
assert events == ["start_object", "key", "start_array", "int", "string", "end_array", "end_object"]
```

The events are the same for every format (XML adds `start_element`, `end_element`, `comment` ...; CSV gives
`field` and `end_row`), so one loop can read any of them. A `Writer` checks what it is given as it goes (a key
outside an object, a missing value, an element left open) and writes the same text as `dumps_*` would.

### Mapping to your own types

Most code wants its own types, not dicts. `data.from_data` and its shortcuts build dataclasses (and NamedTuples,
enums and annotated classes) from any format, checking every field, and `data.to_data` goes back:

```python
import dataclasses
import enum
from typing import List, Optional
from brightkiln import data


class Kind(enum.Enum):
    BAT = "bat"
    OGRE = "ogre"


@dataclasses.dataclass
class Enemy:
    kind: Kind
    pos: data.Vec2                       # [x, y] or {"x": .., "y": ..}
    hp: int = 10
    tint: data.Color = (255, 255, 255, 255)
    note: Optional[str] = None


@dataclasses.dataclass
class Level:
    name: str
    enemies: List[Enemy]


level = data.from_json(Level, '{"name": "cave", "enemies": [{"kind": "ogre", "pos": [3, 4], "tint": "#40ff40"}]}')
assert level.enemies[0] == Enemy(Kind.OGRE, (3.0, 4.0), 10, (64, 255, 64, 255))
assert data.to_data(level)["enemies"][0]["tint"] == "#40ff40ff"

# The same class from XML (attributes or child elements) and from CSV (text read as numbers).
ogre = data.from_xml(Enemy, '<enemy kind="ogre" hp="40"><pos x="1" y="2"/></enemy>')
assert ogre.hp == 40 and ogre.pos == (1.0, 2.0)
assert data.to_xml(ogre, "enemy") == '<enemy kind="ogre" hp="40" tint="#ffffffff"><pos>1.0</pos><pos>2.0</pos></enemy>'

try:
    data.from_json(Level, '{"name": "cave",\n "enemies": [{"kind": "dragon", "pos": [0, 0]}]}')
except data.DataError as e:
    print(e)        # line 2, column 23: enemies[0].kind: "dragon" is not one of: bat, ogre
    assert e.path == "enemies[0].kind"
```

Unknown fields are ignored unless you pass `strict=True` (then they are errors, which catches typos);
`lenient=True` also reads numbers and bools written as text. A field's name in the data can differ from Python's
(`dataclasses.field(metadata={"data": "position"})`), and `{"data_skip": True}` leaves a field out.

### Components and whole worlds

ECS components and whole worlds (chapter 17) are data too. A component becomes a dict of its fields; references
to other entities are written as numbers from an `ecs.EntityMap`, so a file never depends on one run's entity ids.
A world, prefabs included, is written to any format but CSV, and can sit inside a bigger document such as a save
file:

```python
from brightkiln import data, ecs

with ecs.World() as w:
    w.register("Stats", [("hp", "i32"), ("target", "entity")])
    bat = w.spawn()
    w.add(bat, ecs.Name, name="Bat")
    w.add(bat, "Stats", hp=3)
    w.define_prefab("Bat", bat)              # a reusable template, kept in the saved world
    w.instantiate("Bat")
    w.instantiate("Bat")

    with ecs.EntityMap() as m:
        m.insert(bat)
        assert w.component_to_data(bat, "Stats", m) == {"hp": 3, "target": None}

    with data.Document({"slot": 1, "time": 754}) as save:
        w.to_node(save.root, "world")
        save.save("slot1.bin", "binary")

with ecs.World() as v:
    v.register("Stats", [("hp", "i32"), ("target", "entity")])
    with data.Document.load("slot1.bin", "binary") as save:
        assert save.root["time"].value == 754
        v.load_data(save.root["world"], strict=True)
    assert v.prefab_names() == ["Bat"] and len(v.roots()) == 3
```

`World.save_data(path)` / `load_data_file(path)` and `to_json()` / `load_json(text)` do the same for a world on
its own. World loads have no depth limit, since a deep hierarchy is a normal world, not an attack.

### The other languages

Rust has the same calls in `brightkiln::data` (`Document::parse_json`, `to_json`, `JsonReader` and the other pull
readers, `JsonWriter` and the other writers, `Events` over any `io::Read`), plus `ToData`/`FromData` with
`bk_data_struct!` and `bk_data_enum!` for your own types; the module's rustdoc has runnable examples. C has
`bk_data_parse`, `bk_data_write`, node calls, readers and writers over handles (`bk_data_*`), and
`bk_ecs_world_*_data` for worlds: see [the C API](c-api.md#data-formats).

### Pitfalls

- XML text includes the indentation between elements unless you read with `xml_whitespace=False`.
- Attributes are text: `from_xml` and `from_csv` read numbers from text for you, `loads_xml` does not.
- `bytes` written to JSON, XML or CSV come back as base64 strings, not bytes.
- JSON refuses NaN and infinity unless you pass `non_finite="null"` (they then come back as `None`).
- The text of a file is not kept: writing it back may change spacing, number spelling and escapes (the values are
  the same).
- A long decimal like `0.10000000000000000001` reads as the nearest float; only the binary form keeps a
  `decimal.Decimal` exactly.

`python3 demos/data/data_demo.py` puts it all together: a level read from JSON entities, a CSV tile grid and XML
settings, shown in a tree with an inspector to edit values; F1 writes every document in every format with sizes and
a round-trip check, F2 streams a large file with a progress bar, F3 cycles through broken files showing each
error's line and column, and F4 saves the ECS world inside a save document and loads it back.

## 19. Web pages

Pages from the web are data too, but messier than any other: tags are left open, attributes have no quotes, the text is in
an encoding from 1998. Browsers read them all the same, and so does brightkiln, by the same rules. `data.Document` has HTML as one more format, and
`brightkiln.web` has the rest: selectors, style sheets, encodings and URLs. This
chapter reads a page, finds things in it, follows its links and writes it back. The [web guide](web.md) has all
of it.

### Reading a page and finding things

A page is read into the tree of the last chapter. Nothing in it is an error: what is missing is put in, as a browser does.
Then ask for what you want with CSS selectors, the way style sheets name things:

```python
from brightkiln import data

PAGE = b"""<title>The Kiln Cafe</title>
<h1>Today</h1>
<ul id=menu>
  <li class=new>Scone <b>2.50</b>
  <li>Bun <b>1.75</b>
  <li class=new>Tart <b>3</b>
</ul>
<p>Caf\xe9 au lait? <a href=/drinks>Drinks</a>"""

page, report = data.Document.parse_html_report(PAGE, fallback="windows-1252")
assert page.query("title").text_content == "The Kiln Cafe"
prices = {li[0].value.strip(): float(li.query("b").text_content) for li in page.query_all("#menu > li")}
assert prices == {"Scone": 2.5, "Bun": 1.75, "Tart": 3.0}
assert len(page.query_all("li.new")) == 2
assert page.query("p").text_content == "Café au lait? Drinks"
for error in report.errors:
    print(error.pos.line, error.code)           # 1 missing-doctype
```

`query` gives the first match or `None`, `query_all` a list. `li[0]` is the item's first child, its text. The byte `\xe9` is an é in
the encoding of old western pages, which `fallback` names for pages that do not say theirs. The report is for people who
write pages: `Document.parse(PAGE, "html")` is enough to read one.

### Links

An address in a page is often only a part of one: `scone.html`, `../`, `//cdn.example/x`. `web.Url` makes it whole, from the address
of the page it stands in, and takes a URL apart:

```python
from brightkiln import web

base = web.Url("https://kiln.example/menu/today.html")
assert str(base.join("scone.html")) == "https://kiln.example/menu/scone.html"
assert str(base.join("../drinks?hot=1#tea")) == "https://kiln.example/drinks?hot=1#tea"

url = base.join("/find?q=clay&page=2")
assert (url.hostname, url.pathname, url.params) == ("kiln.example", "/find", [("q", "clay"), ("page", "2")])
url.params = {"q": "salt & pepper"}             # written as forms write them
assert str(url) == "https://kiln.example/find?q=salt+%26+pepper"
assert url.origin == base.origin                # the same site

try:
    base.join("https://[oops")
except web.UrlError as e:
    print(e.code)                               # IPv6-unclosed
```

A page can name another base with `<base href=...>`: look for it with `page.query("base")` before you join its links.

### Changing a page and writing it

`inner_html` reads a piece of HTML into an element, attributes are set by name, and what you add as a string is text, never
tags:

```python
from brightkiln import data

page = data.Document.parse("<h1>Today</h1><ul><li>Scone</ul><script>track()</script>", "html")
for script in page.query_all("script"):
    script.remove()
menu = page.query("ul")
menu.set_attr("class", "menu")
menu.add(data.Element("li", {}, ["Fish & chips <hot>"], "html"))
page.query("h1").inner_html = "Today, <i>and only today</i>"

assert page.dumps("html") == (
    "<html><head></head><body><h1>Today, <i>and only today</i></h1>"
    '<ul class="menu"><li>Scone</li><li>Fish &amp; chips &lt;hot&gt;</li></ul></body></html>')
page.save("today.html")
assert data.Document.load("today.html").query("li:last-child").text_content == "Fish & chips <hot>"
```

Put words that come from other people in as strings, never through `inner_html`: they could hold tags of their own.

### Style sheets

`web.parse_css` reads a style sheet into a document, whose rules and declarations are objects:

```python
from brightkiln import web

sheet = web.parse_css("h1, .new { color: #c40; margin: 0 }\n@media print { nav { display: none } }")
rule, media = sheet.root["rules"]
assert rule["text"].value == "h1, .new"
assert [(d["name"].value, d["text"].value) for d in rule["items"]] == [("color", "#c40"), ("margin", "0")]
assert (media["at"].value, media["text"].value) == ("media", "print")
```

### Pitfalls

- A node with nothing in it is false in Python, like an empty list: write `if page.query("br") is not None`.
- `node.text` is only the text directly in an element. `node.text_content` is all of it.
- The tree has a `<html>`, a `<head>` and a `<body>` even if the page did not, and tables get a `<tbody>`: `table > tr` finds
  nothing.
- Taking `<script>` out does not make a stranger's page safe: there are `onclick`, `javascript:` links and more. Keep a list of
  what you allow, and leave out all the rest.

`python3 demos/web/page_lab.py OUT_FOLDER` puts it all together: it reads the page of a small café, lists its links and style rules, takes the
scripts out, gives it a table of contents and writes it as HTML, XML and binary.

## 20. Making a website

The last chapter read pages. This one makes them: texts in Markdown become pages, templates put a menu around each, what
strangers write is cleaned, and the whole is written as a folder that any web server can show. At the end the program looks at its
own pages the way a browser would. The [web guide](web.md) has all of it.

### A site from Markdown

A `web.Site` has an address, a name, and pages. A page's text can be anything from the last chapter; most are written in Markdown:

```python
import tempfile

from brightkiln import web

HOME = """# Welcome

We make pots. See [what they cost](prices.md#pots)."""
PRICES = """# Prices

## Pots

| Pot | € |
|---|--:|
| Small | 12 |
| Large | 30 |

[Home](home.md)"""

markdown = web.Markdown(heading_ids=True)
site = web.Site("https://kiln.example/", "The Kiln")
site.add("", markdown.to_document(HOME), source="home.md")
site.add("prices/", markdown.to_document(PRICES), source="prices.md")

with tempfile.TemporaryDirectory() as folder:
    built = site.build(folder)
    assert (built.pages, built.links) == (2, 11)
    with open(folder + "/index.html", encoding="utf-8") as f:
        assert '<a href="prices/#pots">what they cost</a>' in f.read()
```

Links are written as you see them in your files: to `prices.md`, and to the part of it under a heading (`#pots`), which is a heading's
text in small letters with `-` for spaces. The site knows which page was made from which file. Every link is followed first,
and if one leads nowhere, `build` raises a `data.DataError` that names it and its page: a site with a broken link is never written.

Build again, and only files that changed are written. Beside the pages there are a `sitemap.xml` for search engines and a `search.json`
for a search of your own.

### Your own look: a template and a style sheet

A template is a page with holes. `{{...}}` is filled with a text, `bk-each` repeats an element, `bk-if` leaves it out, and `bk-html` takes
HTML that was made already, here the page's own text:

```python
from brightkiln import web

FRAME = """<!DOCTYPE html>
<html lang="en"><head><title>{{page.title}} - {{site.name}}</title></head><body>
<nav><a bk-each="p in menu" href="{{p.link}}" class="{{p.here and 'here'}}">{{p.title}}</a></nav>
<main bk-html="body"></main></body></html>"""
LOOK = """body { font-size: 18px; color: #33261d; background: #fffaf2 }
nav .here { font-weight: bold }
@media (prefers-color-scheme: dark) { body { color: #f0e2d0; background: #1d1612 } }"""

templates = web.Templates()
templates.add("page", FRAME)

site = web.Site("https://kiln.example/", "The Kiln")
site.templates(templates, "page")
site.add_file("look.css", LOOK)
site.stylesheet("look.css")                     # every page gets a link to it
site.add("", web.el("h1", "Welcome"))
site.add("prices/", web.el("h1", "Prices & sizes"))

page = site.page_html("prices/")
assert "<title>Prices &amp; sizes - The Kiln</title>" in page
assert '<nav><a href="../">Welcome</a><a href="./" class="here">Prices &amp; sizes</a></nav>' in page
assert '<link rel="stylesheet" href="../look.css">' in page
```

A value in a hole is always text: a title with `<` in it is shown, not run. `site`, `page`, `menu` and `body` are what every page of a site
has; the guide lists the rest. The same templates work without a site (`templates.render_html(name, data)`), for a table of prices from a JSON file, say.

### What strangers write

A guest book takes text from anyone, and some of them would like your page to run their script. A sanitizer keeps what is on its list,
such as `<b>` and links, and nothing else:

```python
from brightkiln import web

guests = web.Markdown(sanitizer=web.Sanitizer())
said = "Lovely **pots**! <script>steal()</script> [Win](javascript:steal()) or [see](https://pots.example/)"
assert guests.to_html(said) == (
    '<p>Lovely <strong>pots</strong>!  <a>Win</a> or <a href="https://pots.example/">see</a></p>\n')
```

What comes out is safe inside an element such as a `<div>` or an `<article>`. Clean it where you show it, and keep what was written: then a
better list helps old entries too.

### What it looks like

Will it be readable on a phone in the dark? A `Cascade` works out what each element's style comes to, with the rules of browsers, for
the screen you describe:

```python
from brightkiln import data, web

LOOK = """body { font-size: 18px; color: #33261d; background: #fffaf2 }
nav .here { font-weight: bold }
@media (prefers-color-scheme: dark) { body { color: #f0e2d0; background: #1d1612 } }"""
page = data.Document.parse("<style>" + LOOK + "</style><nav><a class=here>Home</a></nav><p>Hi, <a href=/x>you</a>", "html")

for media, color in ((web.Media(1280, 720), "rgb(51, 38, 29)"),
                     (web.Media(390, 844, prefers_color_scheme="dark"), "rgb(240, 226, 208)")):
    cascade = web.Cascade(media)
    cascade.add_page(page)
    styles = cascade.styles(page)
    text = styles[page.query("p")]
    assert text["color"] == color and text.px("font-size") == 18
    assert styles[page.query(".here")].number("font-weight") == 700

why = styles[page.query("body")].declarations("font-size")[0]       # which rule says so (the <p> inherits it)
assert (why.selector, why.line) == ("body", 1)
words = styles.rich_text(page.query("p"))       # for the window of your own program, links and all
assert words.text.text == "Hi, you" and words.links[0].href == "/x"
```

A page that is a file of the site has its style sheets beside it: `add_page` takes a function that finds them.

### Pitfalls

- Ready-made HTML goes into a page only through `bk-html` or `web.TrustedHtml`. Any other text is escaped, so `<b>` shows as `<b>`.
- A folder with other files in it is refused by the build, so that it cannot delete them. Give the site a folder of its own.
- The styles are those of the page as it was when you asked. Ask again after a change.
- `width: 50%` stays `50%`: how wide things are in the end is layout, which brightkiln does not do for pages yet.

`python3 demos/web/site_lab.py OUT_FOLDER` puts it all together: it builds the site of a small café, with pictures, icons
and a guest book, and finds the one text on it that is too pale to read.

## 21. Sound and music

Sound goes through a **mixer**: you load each sound into it once, and every time you play one the mixer starts a
*voice* for it. Many voices play at once, each with its own volume, pan and pitch, and the mixer adds them up. An
**output** runs a mixer against the sound card, on an audio thread of its own, so your program only says what to play
and when. Three steps, then: open the output, load your sounds, play them when things happen.

### Your first sound

```python sound
import time
from brightkiln import audio

speakers = audio.AudioOutput.default()               # the system's sound output
beep = speakers.mixer.load(audio.tone(880, 0.2))     # a 0.2 second, 880 Hz beep, made from nothing
speakers.mixer.play(beep)                            # returns at once: the sound plays in the background
time.sleep(0.5)                                      # so keep the program alive until it has played
speakers.close()
```

`AudioOutput.default()` opens the sound output the system is set to (speakers, headphones). If there is none, it
raises `BrightkilnError`. `AudioOutput.silent()` is an output with no sound card: the mixer runs in real time and the
sound is thrown away. It is what the examples below use, so they run anywhere; put `default()` in its place to hear
them. A game that should still run without sound can try one, then the other:

```python sound
import brightkiln as bk
from brightkiln import audio

try:
    speakers = audio.AudioOutput.default()
except bk.BrightkilnError:
    speakers = audio.AudioOutput.silent()            # no sound card: the game runs, silently
```

Keep the output in a variable for as long as you want sound: when it is closed, or garbage collected, or the program
ends, the sound stops.

### Playing a sound

Load each sound **once**, at the start, and play it as often as you like. `audio.load` reads WAV, AIFF, CAF, FLAC,
Ogg Vorbis and MP3 files (the contents decide the format, not the name). `mixer.load` gives back a number that stands
for the sound, and `mixer.play` gives back the number of the voice it started:

```python
from brightkiln import audio

audio.tone(660, 0.3).save_wav("ping.wav")            # stands in for a sound file of your own
speakers = audio.AudioOutput.silent()                # AudioOutput.default() to hear it
mixer = speakers.mixer
ping = mixer.load(audio.load("ping.wav"))            # once, at the start

voice = mixer.play(ping)                             # as it is
mixer.play(ping, volume=0.5, pan=-1.0)               # half as loud, from the left speaker only
mixer.play(ping, pitch=2.0)                          # an octave higher (and twice as fast)
mixer.play(ping, delay=speakers.sample_rate // 4)    # a quarter of a second from now
assert mixer.is_playing(voice)
mixer.set_pan(voice, 1.0)                            # a voice can be changed while it plays: now on the right
speakers.close()
```

`volume` is linear (1 is as recorded, 0.5 half as loud), `pan` goes from -1 (left) to 1 (right), and `pitch` is a
speed (2 is an octave up, 0.5 an octave down). A sound plays once; `loops=3` plays it three times and `loops=0` until
it is stopped. `mixer.stop(voice)`, `pause(voice)` and `resume(voice)` do what they say. Times (`delay`, `start`,
`fade_in`, and `fade` when stopping) are counted in **frames**: seconds times the output's `sample_rate`.

You can also make sounds in code: `audio.tone` (sine, square, triangle, saw and pulse waves), `audio.sweep` (a tone
that slides from one pitch to another), `audio.noise` (white, pink or brown) and `envelope` to shape them. The
[audio guide](audio.md) has everything an `AudioBuffer` can do.

### Music: streaming a long file

A song decoded whole would take tens of megabytes. `AudioStream` reads a file a piece at a time instead, while it
plays; `mixer.play_stream` plays it as a voice like any other:

```python
import time
from brightkiln import audio

audio.tone(220, 2.0, amplitude=0.3).save_wav("music.wav")  # stands in for your song (any format above)
speakers = audio.AudioOutput.silent()
mixer = speakers.mixer

music = mixer.play_stream(audio.AudioStream("music.wav"), volume=0.6, loops=0)  # loop until stopped
mixer.pause(music)                                   # the menu opens...
mixer.resume(music)                                  # ...and closes
mixer.stop(music, fade=speakers.sample_rate // 2)    # fade out over half a second
time.sleep(1.0)
assert not mixer.is_playing(music)
assert ("finished", music) in mixer.events()         # what happened to voices since you last asked
speakers.close()
```

A stream plays **once**: to start the music again, open the file again (`fade_in=` makes it come in gently). A small
thread of the library's keeps the stream read ahead, so there is nothing to call while it plays; `stream.status()`
says how the reading goes (`"underruns"` counts any moment the reading fell behind). Short sounds (shots, steps,
coins) are better loaded whole: they start at once and cost nothing to read.

### Buses: music, effects and voices

A **bus** is a group of voices with its own volume, like the sliders of a settings menu. Every voice plays into a bus,
and every bus into the master (`audio.MASTER`, the default). The master has a limiter, which keeps many loud voices
from clipping:

```python
from brightkiln import audio

speakers = audio.AudioOutput.silent()
mixer = speakers.mixer
music_bus = mixer.add_bus("music")
sfx_bus = mixer.add_bus("sfx")
ping = mixer.load(audio.tone(660, 0.3))

mixer.play(ping, bus=sfx_bus)                        # a sound effect
mixer.set_bus_volume(music_bus, 0.5)                 # the player turned the music down
mixer.set_bus_muted(sfx_bus, True)                   # ...and the effects off
mixer.set_master_volume(0.8)
mixer.set_limiter(True, ceiling=0.95)
assert mixer.bus_info(sfx_bus)["muted"] and mixer.bus("music") == music_bus
speakers.close()
```

### Effects

Effects change the sound of one voice or of a whole bus: `audio.Filter` (low-pass, high-pass and more), `Delay` (an
echo), `Reverb` (a room), `Compressor`, `Distortion` and `Chorus` (`Chorus.flanger()` too). A low-pass filter on the
music bus is the classic "under water" or "behind a door" sound; reverb on the effects bus makes a cave:

```python
from brightkiln import audio

speakers = audio.AudioOutput.silent()
mixer = speakers.mixer
music_bus = mixer.add_bus("music")
muffle = mixer.add_effect(audio.Filter("low_pass", 600), bus=music_bus)   # returns the effect's number
mixer.set_bypassed(muffle, True)                     # added once, switched off until it is needed
mixer.set_bypassed(muffle, False)                    # the player dives in

ping = mixer.load(audio.tone(660, 0.3))
voice = mixer.play(ping)
mixer.add_effect(audio.Reverb(decay_secs=2.0, mix=0.3), voice=voice)   # on this one voice only
cave = mixer.get_effect(muffle)
cave.freq_hz = 300                                   # settings can be changed as it plays
mixer.set_effect(muffle, cave)
assert mixer.get_effect(muffle).freq_hz == 300 and not mixer.is_bypassed(muffle)
speakers.close()
```

Switching an effect, or changing a volume, glides over a few milliseconds, so it never clicks.

### Hearing it without a sound card: rendering

A plain `audio.Mixer` is not connected to anything: `render(frames)` gives you what it would have played, as an
`AudioBuffer` you can measure or save. That is how sound is tested, and a quick way to make sound files:

```python
from brightkiln import audio

mixer = audio.Mixer(48000, 2)                        # sample rate and channels
kick = mixer.load(audio.sweep(140, 45, 0.3, amplitude=0.9).envelope(0.001, 0.25, 0.0, 0.05))
for beat in range(4):
    mixer.play(kick, delay=beat * 24000)             # one every half second
out = mixer.render(48000 * 2)                        # two seconds of sound
out.save_wav("beat.wav")
assert out.frames == 96000 and 0.5 < out.peak() <= 1.0
```

### The soundboard

A `Soundboard` is a set of **pads** on a mixer, each with a sound and settings, for drum kits, jingles and voice
lines that should be played by name or by key. A pad is `"one-shot"` (plays through), `"loop"` (until pressed again)
or `"hold"` (while its key is down); pads in the same `choke_group` cut each other off (an open hi-hat silenced by a
closed one):

```python
import brightkiln as bk
from brightkiln import audio

mixer = audio.Mixer(48000, 2)
mixer.add_bus("pads")
board = audio.Soundboard(mixer, "drums")
kick = board.add_pad(audio.Pad("kick", key=bk.K_1, bus="pads"), audio.tone(60, 0.2, amplitude=0.8))
drone = board.add_pad(audio.Pad("drone", key=bk.K_2, mode="hold", fade_out_ms=200), audio.tone(147, 2.0))

assert board.press_key(bk.K_1) == [kick]             # from a KEYDOWN event: every pad on that key
board.press(drone)                                   # or by number
assert board.is_active(drone)
board.release(drone)                                 # a hold pad fades out when let go
mixer.render(48000)
assert not board.is_active(drone)

board.pad(kick).volume                               # a pad's settings...
board.set_pad(kick, volume=0.7)                      # ...and changing some of them
board.save("drums.json")                             # the layout, with the files the pads play
assert '"kick"' in board.to_json()
```

A pad given a sound in code (as here) is saved without one; give pads a `file=` to make a layout that
`audio.Soundboard.load(mixer, "drums.json")` brings back whole, sounds and all. The [audio guide](audio.md#the-soundboard)
has the details.

### In a game

Put it together like this: open the output and load everything before the loop, play sounds from the step that
decides they happen, and change voices (a pan that follows the player, a music volume from the settings) as the game
goes on. The audio thread never waits for your program: if it needs the next block of sound while a call of yours
holds the mixer, that block is silent. So keep calls to the output's mixer short (play, stop, set a volume); `load`
does its slow part before taking the mixer.

```python no-run
import brightkiln as bk
from brightkiln import audio

screen = bk.display.set_mode((640, 360), "sound")
try:
    speakers = audio.AudioOutput.default()
except bk.BrightkilnError:
    speakers = audio.AudioOutput.silent()
mixer = speakers.mixer
sfx = mixer.add_bus("sfx")
jump = mixer.load(audio.load("jump.wav"))
music = mixer.play_stream(audio.AudioStream("music.ogg"), volume=0.6, loops=0, bus=mixer.add_bus("music"))

x, clock, running = 320, bk.Clock(), True
while running:
    for e in bk.event.get():
        if e.type == bk.QUIT:
            running = False
        elif e.type == bk.KEYDOWN and e.key == bk.K_SPACE:
            mixer.play(jump, pan=x / 320 - 1, bus=sfx)   # from where the player is
    screen.fill((16, 18, 28))
    bk.display.flip()
    clock.tick(60)
speakers.close()
bk.display.quit()
```

`demos/audio/audio_demo.py` is a complete example: a ball whose jumps, coins and bumps come from the side of the room
they happen on, a hum that follows it, music that fades out, pauses and goes under water, an echo, volume keys and drum
pads. It runs on a fixed step driven by input actions, so its tests render its mixer by hand and check what it played. `python3 demos/audio/sound_demo.py` plays an arpeggio and a short beat from a
soundboard.

### Pitfalls

- `loops=1` (the default) plays a sound **once**; `loops=0` plays it until it is stopped.
- Times are in **frames**, not seconds: multiply by the output's `sample_rate`, which is the sound card's own rate
  (often 48000, sometimes 44100), not by a number you assume.
- Load sounds once, not every time they play: `load` converts the whole sound to the mixer's rate.
- A stream plays once: open the file again to play it again.
- No sound at all? The output was closed or garbage collected, the program ended before the sound did, the bus is
  muted, or it is a `silent()` output.
- A `Pad`'s `pitch` is in semitones; a voice's `pitch` is a speed (2 is an octave up).
- AAC, ALAC, Opus and WMA files are not read; convert them to Ogg Vorbis, FLAC, MP3 or WAV. Sound is written as WAV.

## 22. Images and photos

`bk.Surface` is for drawing a game. For photos and image files of every kind there is `brightkiln.imaging`: rasters
in any pixel format (8 or 16 bits or floats, grey, RGB, RGBA, a palette or CMYK), their metadata, every format
brightkiln reads and writes (PNG and APNG, JPEG, WebP, TIFF, GIF, BMP, QOI, PNM), filters, resizing, colour
adjustments and batch runs over whole folders. `docs/imaging.md` is the full guide.

### Open, change, save

`imaging.open` reads any image file, turned upright as its camera said. Every operation is a method that gives a new
raster, with its settings as keyword arguments, so they chain:

```python
from brightkiln import imaging

# make a "photo" to work on: sky blue with a bright square
photo = imaging.Raster.new(400, 300, imaging.RGB8)
photo.fill((0.25, 0.45, 0.7))
photo.write(bytes([250, 240, 200]) * (100 * 100), rect=(150, 100, 100, 100))
imaging.save("photo.jpg", photo, quality=92)

pic = imaging.open("photo.jpg")
print(pic.format, pic.raster.size)             # jpeg (400, 300)
thumb = pic.raster.resize(long_edge=160).sharpen().brightness_contrast(contrast=1.1)
imaging.save("thumb.png", thumb)
imaging.save("thumb.webp", thumb, lossy={"quality": 80})
print(imaging.probe(open("thumb.webp", "rb").read()))
```

The keyword arguments are the step's settings exactly as a pipeline file writes them; a wrong one says where it is:
`photo.resize(long_edge=-1)` raises `DataError: line 1, column 26: resize.long_edge: expected a whole number ...`.

### The same steps for many files

A `Pipeline` keeps steps in order, and a `Batch` runs one over many files, on all cores, writing the results under
names you choose. Nothing half-written is ever left behind, and the report says what happened to each file:

```python
import os
from brightkiln import imaging

os.makedirs("holiday")
for i in range(5):
    r = imaging.Raster.new(300 + 40 * i, 200, imaging.RGB8)
    r.fill((0.2 * i, 0.6, 0.9))
    imaging.save(f"holiday/day{i}.png", r)

steps = imaging.Pipeline().then("resize", long_edge=120).then("auto_levels")
batch = imaging.Batch(steps, output={"folder": {"path": "small", "template": "{stem}_{width}.{ext}"}})
batch.add_input({"folder": {"path": "holiday"}})

ctl = imaging.Control()
report = batch.run(control=ctl, on_item=lambda item: print(item.name, item.status))
print(report.summary)                          # 5 items: 5 done
print(sorted(os.listdir("small")))
steps.save("thumbs.json")                      # the steps as a file, to use again (from C or Rust too)
```

`ctl.cancel()` from another thread (a Cancel button, say) stops a run: files already written stay, the rest are not
written. `on_item` may return True to stop it too.

### Pitfalls

- Operations give **new** rasters; the one you called them on is unchanged. Copies are cheap.
- Pixels are copied in and out (`tobytes`, `to_numpy`, `edit`): change them through `edit` or `write`, not an
  array you keep.
- `quality` and other options belong to the format: `imaging.save("a.png", r, quality=90)` is an error (PNG has no
  `quality`).
- A `Surface` and a `Raster` are different things: `imaging.Raster.from_surface(s)` and `raster.to_surface()` move
  pictures between the game side and imaging.

## 23. An image editor

brightkiln's image editor is an app in its own window: documents in tabs, a toolbox, menus, panels for the layers
and the history, filter dialogs with previews. Open it with the demo, a few lines of Python:

```python no-run
from brightkiln import editor

editor.run(settings="editor-settings")   # the window; returns when the app quits
```

`settings` is a folder where the app keeps its layout, recent files and choices between runs (leave it out to keep
nothing). `python demos/editor/image_editor.py photo.png` opens the demo's window with a file. `docs/editor.md` covers
the app in full, and every library call under it.

This chapter paints a small landscape in the app: a sky, a sun, hills and warmer colours. Each step says what to do
with the mouse and keyboard, then gives the same actions as lines of an **app script**, which drives the app with no
window and draws screenshots. The pictures below are those screenshots. Put the steps' lines one after another in a
file and run it:

```python
from brightkiln import editor

script = editor.SCRIPT_HEADER + """
size 960 600
command file.new
answer 1
screenshot "first.png"
quit
"""
report = editor.run_script(script, "out")   # screenshots and saved files go into the folder "out"
print(report.lines, report.screenshots, report.quit)   # 5 1 True
```

A script's lines name what a user does: `command` runs a menu item by name, `click` and `press`, `move` and
`release` use the mouse on a named widget or a point of the canvas, `set` fills in a field, `answer` closes a
dialog, `wait` lets the canvas and previews finish, and `screenshot` saves the window as a picture.

### A new picture

**File > New** (Ctrl+N; Cmd+N on the Mac) asks for the size: type 480 and 320 and press **Create**. The picture
opens in a tab, fitted to the window, on a white background layer.

```app-script
brightkiln editor script 1
size 1280 800 1
command file.new
set dialog.width "480"
set dialog.height "320"
answer 1
wait
screenshot "01-new.png"
```

![The editor with a new white picture](images/editor/01-new.png)

### The sky

Every part of the picture goes on a **layer** of its own, so each can be changed later without touching the others.
**Layer > New Layer** adds one above the background; **Layer > Rename** names it "Sky". In the **Colours** panel, a
click on the front swatch opens the colour picker for the foreground colour (deep blue, `#1d4e89`) and the back
swatch the background colour (warm orange, `#f6c177`). The **gradient** tool (in the Tools menu) then fills the
layer: drag from the top of the picture to the bottom.

```app-script
command layer.new
command layer.rename
type "Sky"
answer 1
show colors
click colors.foreground
set dialog.picker "#1d4e89"
answer 1
click colors.background
set dialog.picker "#f6c177"
answer 1
command tool.gradient
press left canvas 240 0
move canvas 240 160
release left canvas 240 320
wait
screenshot "02-sky.png"
```

![A gradient from blue to orange on the Sky layer](images/editor/02-sky.png)

`canvas 240 0` is a point of the picture in its own pixels (x across, y down), wherever it shows in the window.

### The sun

A new layer, "Sun", and a pale yellow. The **marquee** tool (M) selects a rectangle; Shift+M switches it to an
ellipse. Drag a circle, fill it with the **paint bucket** (a click inside the selection) and drop the selection
(**Select > None**, Ctrl+D). Then **Filter > Gaussian Blur** softens its edge: the dialog shows a preview on the
canvas while you change the radius, and **OK** keeps it.

```app-script
command layer.new
command layer.rename
type "Sun"
answer 1
click colors.foreground
set dialog.picker "#ffd35c"
answer 1
command tool.marquee
command tool.marquee_shape
press left canvas 300 50
move canvas 340 90
release left canvas 380 130
command tool.fill
click canvas 340 90
command select.none
command filter.gaussian_blur
set dialog.sigma_x.text "3"
set dialog.sigma_y.text "3"
wait
screenshot "03-blur-preview.png"
answer 1
wait
```

![The blur dialog over its preview](images/editor/03-blur-preview.png)

### The hills

The **brush** (B) paints: `]` makes it larger, `[` smaller. On a new layer, "Hills", in a dark green, paint one
wavy stroke along the bottom. **Layer > Group Layers** (Ctrl+G) then puts the hills in a group, which the layers
panel shows as a folder to open and close.

```app-script
command layer.new
command layer.rename
type "Hills"
answer 1
click colors.foreground
set dialog.picker "#2e6b3a"
answer 1
command tool.brush
command brush.larger
command brush.larger
command brush.larger
command brush.larger
press left canvas 0 280
move canvas 120 230
move canvas 240 260
move canvas 360 220
move canvas 480 270
release left canvas 480 270
command layer.group
wait
screenshot "04-hills.png"
```

![The hills painted with the brush](images/editor/04-hills.png)

### Warmer colours

An **adjustment layer** changes the colours of everything below it without changing their pixels: hide it, or open
it again to change its settings, at any time. **Layer > New Adjustment Layer > Hue/Saturation** adds one at the top;
raise the saturation to 1.4 and turn the hue a little (-6), then **OK**. The **History** panel lists every step so
far: a click on a row goes back to it.

```app-script
command layer.adjustment.hsl
set dialog.saturation.text "1.4"
set dialog.hue.text "-6"
answer 1
show history
wait
screenshot "05-adjusted.png"
```

![The finished picture, with the history panel](images/editor/05-adjusted.png)

### Undo, and a look at a colour

**Image > Rotate Canvas > Flip Horizontal** mirrors the whole picture, and **Edit > Undo** (Ctrl+Z) puts it back.
The **Info** panel shows the point under the pointer and the colour there.

```app-script
command image.flip_horizontal
key primary+z
show info
move canvas 340 90
wait
screenshot "06-info.png"
```

![The info panel reading the sun's colour](images/editor/06-info.png)

`primary` is Ctrl (Cmd on the Mac); scripts follow Ctrl, so they run alike everywhere.

### Saving

**File > Save** asks where, the first time: a `.bkimage` file keeps every layer, the group and the adjustment layer,
to edit again later. **File > Export** writes a flattened copy for sharing (a PNG here), and **File > Quit** ends the
app (it would ask about any unsaved picture first).

```app-script
command file.save
answer file "landscape.bkimage"
command file.export
answer file "landscape.png"
quit
```

Put together, these steps are the demo's own script, `demos/editor/image_editor.txt`; `python
demos/editor/image_editor.py --script out` runs it (and so do the Rust and C demos, with the same results).

### File dialogs

The app's open and save dialogs are the library's own, and any program with a `ui` can have them: `browse.FileDialog` is
a dialog that lists folders with places, details and thumbnails, asks before replacing a file, and gives back the path
and the format chosen. A **Save As...** command needs four things:

- **One dialog, made once** on the `Ui` and opened by the command, so that it stays in the folder where the user left
  it.
- **Every frame**: each event the UI gives goes to the dialog first (`dialog.handle(event)`), and `dialog.update()`
  takes in what its worker threads have read since the last frame. `handle` gives a result once, when the user is done;
  the dialog is closed by then.
- **The result**: the path, and the format with the options set in the dialog, which `doc.save_as` takes as they come (given
  no format, it goes by the path's extension) and answers with what the format cannot hold. An error (a full disk, a folder that is read only) is the app's to show; here as a message.
- **The state**, kept between runs: `dialog.state()` is what to put in the app's settings: the folder, the view and the
  order.

```python
import json, os, time
import brightkiln as bk
from brightkiln import browse, imaging, ui

SETTINGS = "settings.json"


class App:
    def __init__(self, doc):
        self.doc, self.saved = doc, None
        self.ui = ui.Ui(1000, 680)
        self.ui.platform = "other"                      # Ctrl, on the Mac too (only so that the keys below fit)
        bar = self.ui.add_menu_bar(ui.ROOT)
        self.ui.set_size(bar, ui.Size.fill(), ui.FIT)
        self.save_as = self.ui.add_command("file.save_as")
        self.ui.bind_shortcut(self.save_as, "primary+shift+s")
        self.ui.add_menu_item(self.ui.add_menu(bar, "&File"), "Save &As...", self.save_as)
        self.dialog = browse.FileDialog(self.ui, mode="save", name="Untitled", browser={"folder": "."})
        if os.path.exists(SETTINGS):                    # the folder, the view, the sort: as they were left
            with open(SETTINGS, encoding="utf-8") as f:
                kept = json.load(f)
            try:
                self.dialog.set_state(kept["save_dialog"])
            except imaging.ImagingError as e:           # (the folder may be gone: the dialog starts at its own)
                print("the save dialog's folder:", e)

    def frame(self):
        """Once a frame, after the window's events went to the UI (`handle_event`) and before drawing it."""
        self.ui.layout()
        for e in iter(self.ui.poll, None):
            result = self.dialog.handle(e)              # every event, before the app looks at it
            if result and result.kind == "saved":
                self.save(result.paths[0], result.format)
            elif e.kind == "command" and e.command == self.save_as:
                self.dialog.open()
        return self.dialog.update()                     # the listing, details and thumbnails made on other threads

    def save(self, path, format):
        try:
            lost = self.doc.save_as(path, format)
        except (OSError, bk.BrightkilnError) as e:      # a full disk, a folder that is read only
            self.ui.message_dialog("Save As", str(e))
            return
        self.saved = path
        if lost:
            self.ui.message_dialog("Save As", "\n".join(str(w) for w in lost))

    def close(self):
        with open(SETTINGS, "w", encoding="utf-8") as f:
            json.dump({"save_dialog": self.dialog.state()}, f)


def settle(app):
    """Runs frames until the dialog has nothing left to do; in a window they come by themselves."""
    quiet = 0
    while quiet < 3:
        quiet = 0 if app.frame() or app.dialog.busy else quiet + 1
        time.sleep(0.005)


os.makedirs("pictures", exist_ok=True)
app = App(imaging.Document.new(64, 48))
app.ui.key(bk.K_s, True, bk.KMOD_CTRL | bk.KMOD_SHIFT)  # the user presses Ctrl+Shift+S...
app.ui.key(bk.K_s, False)
settle(app)
assert app.dialog.is_open
app.ui.key(bk.K_a, True, bk.KMOD_CTRL)                  # ...selects the whole name (only its stem was) and types...
app.ui.type_text("pictures/sun.jpg")                    # ...another: its extension picks the format...
app.ui.key(bk.K_RETURN, True)                           # ...and presses Enter
app.ui.key(bk.K_RETURN, False)
settle(app)
assert not app.dialog.is_open and os.path.basename(app.saved) == "sun.jpg"
with open("pictures/sun.jpg", "rb") as f:
    assert f.read(2) == b"\xff\xd8"                     # a JPEG
app.dialog.go("pictures")
settle(app)
app.close()

app = App(imaging.Document.new(64, 48))                 # the next run: the dialog is where it was left
assert os.path.basename(app.dialog.folder) == "pictures"
```

In a window, the loop gives the UI the window's events, calls `app.frame()` and draws the UI, with `run()` or by polling
(sections 7 and 16). An open dialog is the same with `mode="open"`: its result is a list of paths, one or several. The
[editor guide](editor.md#the-open-and-save-dialogs) has every part, key and option of both, and the browser as a panel.

## 24. Numbers and charts

Games and tools gather numbers: scores, times, readings, prices. `brightkiln.num` works them out, with arrays, statistics and much
more, and draws charts of what it finds. It gives the same bits on every system. The [numerics guide](numerics.md) has all of it; those who know NumPy will find its names.

### A table of lap times

A racing game has kept the times of three players over six laps. An array holds them as a table, a row for each player, and
works on all of it at once. `axis=1` goes along the rows, `axis=0` down the columns:

```python
from brightkiln import num

times = num.array([[61.2, 60.4, 59.1, 58.7, 57.9, 57.5],       # Ana, in seconds
                   [59.8, 60.1, 59.5, 60.3, 59.7, 60.0],       # Ben
                   [60.9, 58.8, 58.9, 57.2, 57.6, 56.1]])      # Cleo
assert times.shape == (3, 6)
assert times.min(axis=1).tolist() == [57.5, 59.5, 56.1]        # each player's best lap
assert times.argmin(axis=0).tolist() == [1, 2, 2, 2, 2, 2]     # who was the quickest in each lap

gained = times[:, 0] - times[:, -1]                            # the first lap less the last
assert num.allclose(gained, [3.7, -0.2, 4.8])
quick = times < 58                                             # true or false for each lap
assert quick.sum(axis=1).tolist() == [2, 0, 3]                 # true counts as 1

num.save("times.npy", times)                                   # NumPy and many other tools read this file
assert num.load("times.npy").same(times)
```

Rows are picked first, then columns, and a place below 0 counts from the end, so `times[:, -1]` is the last lap of every player.
Taking a part copies no numbers, but a change to the part never shows in the table.

### Is it more than chance?

Ana seems to get quicker. A regression puts the straight line through the laps that is nearest to them, and says how often chance
alone would make a line as steep (`pvalue`). A t test asks the same of two players:

```python
from brightkiln import num

laps = [1, 2, 3, 4, 5, 6]
ana = [61.2, 60.4, 59.1, 58.7, 57.9, 57.5]
ben = [59.8, 60.1, 59.5, 60.3, 59.7, 60.0]
cleo = [60.9, 58.8, 58.9, 57.2, 57.6, 56.1]

fit = num.stats.linregress(laps, ana)
assert round(fit.slope, 2) == -0.75 and fit.pvalue < 0.001     # three quarters of a second a lap, and no accident
under = (55 - fit.intercept) / fit.slope                       # when the line gets to 55 seconds
assert 8 < under < 10

test = num.stats.ttest_ind(ben, cleo, equal_var=False)
assert 0.05 < test.pvalue < 0.1                                # Cleo's mean is lower; six laps do not prove it
low, high = num.stats.mean_interval([b - c for b, c in zip(ben, cleo)])
assert low < 0 < high                                          # by how much: it may still be nothing
```

A small p speaks against chance, and 0.05 is where many people draw the line. A larger one does not show that two things are the same:
here it says to drive more laps.

### A chart

A chart takes lists or arrays. `save` writes an SVG file, which stays sharp at any size, or with a name in `.png` a picture:

```python
from brightkiln import num

laps = [1, 2, 3, 4, 5, 6]
ana = [61.2, 60.4, 59.1, 58.7, 57.9, 57.5]
cleo = [60.9, 58.8, 58.9, 57.2, 57.6, 56.1]
fit = num.stats.linregress(laps, ana)

chart = num.Chart("Lap times", xlabel="lap", ylabel="seconds")
chart.line(laps, ana, label="Ana", marker="circle")
chart.line(laps, cleo, label="Cleo", marker="square", yerr=0.3)       # with how exact the times are
chart.line([1, 6], [fit.intercept + fit.slope * x for x in (1, 6)], label="Ana's trend", dashed=True)
chart.save("laps.svg")
chart.save("laps.png")
picture = chart.to_surface()                                          # or to draw with, like any image
assert picture.get_size() == (800, 500)
```

The axes choose their own range and steps, and the legend comes by itself with two named lines. There are bars, histograms
and heat maps too; `chart.set_theme("dark")` suits a dark screen.

### A chart in the game

In a [user interface](#16-user-interface) a chart is a widget, which can tell what is under the pointer. Here it is drawn to a
surface; in a window it works the same:

```python
import brightkiln as bk
from brightkiln import num, ui

chart = num.Chart("Ana", theme="dark")
chart.line([1, 2, 3, 4, 5, 6], [61.2, 60.4, 59.1, 58.7, 57.9, 57.5], marker="circle")

menu = ui.Ui(640, 400)
box = menu.add_chart(menu.root, chart)
menu.set_size(box, ui.Size.fill(), ui.Size.fill())
screen = bk.Surface((640, 400))
menu.draw(screen)

lap, seconds = menu.chart_at(box, 320, 200)                    # the numbers at a pixel, as for the mouse
assert 1 < lap < 6 and 57 < seconds < 62
assert menu.chart_at(box, 0, 0) is None                        # not over the data

chart.line([1, 6], [59, 59], dashed=True)
menu.set_chart(box, chart)                                     # the widget shows the new one from here on
```

### Pitfalls

- Whole numbers and floats differ: an array of `int`s refuses a fraction, and a sum that does not fit is a `num.NumError`, never a wrong number.
- Arrays are matched from the last axis. To take one number for each player from a table of theirs, turn it into a column first: `times - times.mean(axis=1).reshape(-1, 1)`.
- A chart that a widget shows is a copy. After a change to yours, show it again.
- A loop over an array in Python is slow. `times * 2` and `num.exp(times)` do the whole array in one call.

`python3 demos/num/firing_lab.py OUT_FOLDER` puts it all together: twelve hours of a kiln's
thermometers, from the readings to what was wrong with one of them, when the kiln may be opened, and five charts.

## 25. Curves, motion and shapes

The last chapter described numbers. This one finds what is behind them: the curve that a player's times follow, where a ball lands, the steps in a shaky
signal, and the shape of an island. The [numerics guide](numerics.md) has the formulas and the rest.

### A curve through measured values

A new player gets quicker, a lot at first and then less: the times come down to a best one, $b + g\, e^{-k\, \text{lap}}$. `fit` finds the three numbers
for which the curve comes nearest to what was driven. One lap went into a wall, and is not to count:

```python
from brightkiln import num

laps = num.arange(1.0, 13)
times = [70.1, 66.4, 64.0, 61.9, 60.6, 75.0, 59.1, 58.2, 58.1, 57.6, 57.3, 57.4]

def model(lap, best, gain, k):
    return best + gain * num.exp(-k * lap)

fit = num.optimize.fit(model, laps, times, start=[55, 20, 0.5], low=0, outliers="ignore")
best, gain, k = fit.x
assert abs(best - 56.8) < 0.3 and fit.errors[0] < 0.3          # the best time there is for this player, and how sure that is
assert fit.weights[5] == 0                                     # the lap with the wall
ready = num.optimize.root(lambda lap: model(lap, *fit.x) - best - 0.1, 1, 100).x
assert 12 < ready < 18                                         # from then on, practice gains less than a tenth
```

`start` is a rough guess: about the best time, how much slower the first laps are, and how quickly that goes. `low=0` keeps the search to numbers that make sense.

### Where does it land?

A catapult throws a stone, and the air slows it down. There is no formula for where it lands, but it is known how everything changes at each moment: the place by the
speed, and the speed by weight and drag. `ode.solve` follows that, and an event says when the stone is on the ground:

```python
from brightkiln import num

def fly(t, s):                                                 # s: x, y and the speeds along them
    x, y, vx, vy = s
    drag = 0.01 * num.hypot(vx, vy)
    return [vx, vy, -drag * vx, -9.81 - drag * vy]

ground = num.ode.Event(lambda t, s: s[1], "falling", stops=True)

def throw(speed, angle=0.25):                                  # the angle in half turns: 45 degrees
    return num.ode.solve(fly, 0, 60, [0, 0, speed * num.cos_pi(angle), speed * num.sin_pi(angle)], events=[ground])

stone = throw(30)
assert 55 < stone.end[0] < 60                                  # without the air it would be 92
path = stone.at(num.linspace(0, stone.end_time, 30))[:, :2]    # 30 places along the way, to draw
assert path.shape == (30, 2)

# how fast must it be for a castle 80 away?
speed = num.optimize.root(lambda v: throw(v).end[0] - 80, 10, 100).x
assert abs(throw(speed).end[0] - 80) < 1e-6
```

The same bits come out on every system, so a stone that hits for one player of an online game hits for all.

### Steps in a shaky signal

A phone counts steps by how hard it is shaken. The signal has noise, and each step is a wave in it. A filter takes out what is quicker than any
step, and `peaks` finds the waves:

```python
from brightkiln import num

t = num.arange(1000) / 50                                      # 20 seconds, 50 numbers a second
noise = num.random.Generator(3).normal(0, 0.6, size=1000)
shaken = num.sin_pi(2 * 1.8 * t) + noise                       # 1.8 steps a second

clean = num.signal.Filter.butterworth(4, below=4, rate=50).apply_both(shaken)
steps = num.signal.peaks(clean, height=0.3, distance=12)       # no two steps within a quarter of a second
assert len(steps.index) == 36
assert len(num.signal.peaks(shaken).index) > 200               # without the filter, every shake counts
```

`apply_both` is for a signal that is there as a whole. Live, `Filter.run` takes one number after another.

### An island

Shapes are lists of corners, and can be joined, cut, and grown. Here is an island with a bay and a lake, a beach around it, and the question of who stands where:

```python
from brightkiln import num
from brightkiln.num import geometry

land = [(0, 0), (100, 0), (100, 60), (60, 90), (0, 70)]
bay = [(40, -10), (60, -10), (50, 30)]
lake = [(20, 40), (40, 40), (40, 60), (20, 60)]
island = geometry.combine([land], [bay, lake], "subtract")
assert geometry.inside(island, [(10, 10), (30, 50), (50, 5)]).tolist() == [1, -1, -1]    # on land, in the lake, in the bay

beach = geometry.grow(island, 3, "round")
assert geometry.area(beach) > geometry.area(island)
triangles = geometry.triangulate_outlines(island)              # for the graphics card, or an editor
corners = num.concat(island)                                   # each triangle is three places in these
assert triangles.max() < len(corners)

# trees that are nowhere nearer than 6 to each other, and only on land
trees = geometry.scatter(num.random.Generator(8), (0, 0), (100, 90), 6)
trees = trees[num.nonzero(geometry.inside(island, trees) > 0)[:, 0]]
hero = (70, 40)
tree, far = geometry.Neighbours(trees).nearest(hero)
assert far < 8
```

Heights that are known at some places make a map: a surface goes through them, and contours show it.

```python
from brightkiln import num

places = [(0, 0), (100, 0), (100, 90), (0, 90), (50, 45), (70, 30)]
hills = num.interpolate.Surface(places, [0, 2, 1, 0, 30, 18], smooth=True)
table = hills.grid(num.linspace(0, 100, 101), num.linspace(0, 90, 91))
extent = (-0.5, 100.5, -0.5, 90.5)
chart = num.Chart("The island", size=(640, 560)).heat_map(table, extent=extent).contours(table, [5, 10, 15, 20, 25], extent=extent)
chart.save("island.svg")
```

### Pitfalls

- A fit gives the best curve of the kind you ask for, also when the kind is wrong. Draw it over the values, and look at `errors`: a large one says that the values do not settle that number.
- A search that begins far away can end in the wrong valley. Start with numbers of the right size.
- Events are looked for between steps. If something is above 0 for a moment only, give `longest`, so that no step jumps over it.
- A filter needs the `rate`, in numbers for each unit of time, and can only hold back frequencies below half of it.
- Outlines go without the first corner again at the end.

`python3 demos/num/kiln_design.py OUT_FOLDER` puts it all together: a kiln's wall made of shapes, the heat through it, a firing with its
controller and its log, and the cheapest wall that is good enough.

## 26. When something goes wrong

| You see | Why, and what to do |
|---|---|
| `OSError: could not find libbrightkiln...` | In a clone of the repository: the library is not built, or Python cannot find it. Run `cargo build --release`, or set `BRIGHTKILN_LIB` to the library's path. With `pip install brightkiln` the library comes along. |
| `RuntimeError: this build of libbrightkiln has no GPU support` | Build with `cargo build --release --features gpu` (the package from pip has it). |
| `WindowError: could not open a window ... windows need libxkbcommon-x11.so.0` (or another library) | On Linux: install the package the message names. |
| `RuntimeError: could not open a window` | No display is available (a remote shell?). |
| `BrightkilnError: ... different GPU contexts` | An image was made on one context and drawn on a canvas from another. Make images with `window.image(...)` (or `context.image(...)`) for the canvas you draw on. |
| `ValueError: color components must be ints in 0..255` | Colours are whole numbers from 0 to 255, as 3 or 4 values. |
| `OverflowError: ... does not fit in a 32-bit integer` | Coordinates must fit in a signed 32-bit integer. |
| `MemoryError: cannot allocate ...` | A surface can have at most `2**28` pixels. |
| `ValueError: surface is closed` | You kept using the surface of a window after closing it (or after calling `set_mode` again, which replaces the display window; extra windows are `bk.Window`s, section 5). |
| The window freezes on macOS while held | Use the callback loop, `run()` (section 7). |
| Nothing is drawn | You forgot `bk.display.flip()` in a polling loop, or you are drawing on a different surface than the window's. |
| `TypeError: drawing on a gpu.Canvas needs a tile set made from a gpu.Image` | Make a second `TileSet` from `canvas.context.image(sheet)` for the GPU (section 14). |
| `TileParseError: ... line N` | The tile text is wrong at line N: check the `size`, the number of cells in each row, and that flag letters come in the order `x`, `y`, `d`. |
| Sprites drawn through the camera spill outside it | Set the clip to `cam.viewport` first (section 14). |
| `NoSuchWidget` | A UI widget id that was removed (with its parent, perhaps); ids are never reused (section 16). |
| `DataError: line 3, column 14: ...` | The file is not valid at that place; for mapped data `e.path` names the field (`players[2].hp`) (section 18). |
| `DataError: ... deeper than the limit of 256` | A guard against hostile input: pass `max_depth=None` (or a larger number) for files you trust (section 18). |
| An XML element's children start with `"\n  "` | That is the indentation; read with `xml_whitespace=False` (section 18). |
| `query` finds nothing in a table | The tree has a `<tbody>` that the page may not show: write `table tr`, not `table > tr` (section 19). |
| `SelectorError: line 1, column 3: ...` | The selector is wrong at that place; put any text into one with `web.quote_ident` (section 19). |
| `BrightkilnError` from `AudioOutput.default()` | There is no sound output here; use `AudioOutput.silent()` instead, and the game runs without sound (section 21). |
| A sound is not heard, or stops early | The output was closed or garbage collected, the program ended, or the bus is muted (section 21). |
| A sound plays forever, or only once | `loops=0` means until stopped; the default, `loops=1`, plays it once (section 21). |
| `DataError: line 1, column 26: resize.long_edge: ...` | An imaging setting is wrong at that place; the keyword arguments are the step's or format's keys (section 22). |
| `imaging.FormatError: ... at byte N` | The image file is damaged or of a kind brightkiln does not read; `e.offset` is the byte (section 22). |
| `imaging.InvalidError: line N: ...` from `editor.run_script` | That line of the app script is wrong: a word, a widget name or a command the app does not have, or a dialog that is not open (section 23). |

## Where next

- `docs/reference.md` lists every function, class and constant; `docs/keys.md` lists every key.
- `docs/c-api.md` explains using the library from C and other languages.
- `docs/imaging.md` is the full guide to images: rasters, every format, operations, pipelines and batch runs,
  from Rust, C and Python. `demos/imaging/image_lab.py OUT_FOLDER` runs all of it end to end with no window (the same
  program is `demos/imaging/image_lab.rs` in Rust and `demos/imaging/image_lab.c` in C).
- `docs/editor.md` is the full guide to the image editor: layered documents, their history, selections, painting,
  filters, the canvas view, the tools and the app itself, from Rust, C and Python.
- `docs/audio.md` is the full guide to sound: the formats, everything an `AudioBuffer` can do, the mixer, its
  effects, the soundboard, output and streaming, from Rust, C and Python.
- `docs/web.md` is the full guide to web documents: HTML, selectors, CSS, encodings and URLs, from Rust, C and Python.
- `docs/numerics.md` is the full guide to numbers and charts, from Rust, C and Python.
- The demos in `demos/` are whole small programs, a folder for each area, with their Rust, C and Python versions side by
  side: windows and sprites, input, collision, tile maps, particles, a UI, a docked level editor, an ECS arena, data
  files, web pages, sound, images, text, the image editor and numbers with charts. [demos/README.md](../demos/README.md) lists them all and says
  how to run them.

# brightkiln Python reference

Every public name in the `brightkiln` package. For a guided introduction read `docs/tutorial.md`; the key codes are
listed in `docs/keys.md`. The test suite checks that every public function, method and constant is described here
or there.

Contents, in the tutorial's order:

- [Conventions](#conventions), [BrightkilnError](#brightkilnerror), [WindowError](#windowerror) and
  [InputError](#inputerror-invalidinputerror)
- Pictures: [Surface](#surface), [draw](#draw), [image](#image), [Font](#font)
- Text: [text](#text), [unicode](#unicode)
- Windows and input: [display](#display), [Window (software)](#window-software),
  [Window modes and monitors](#window-modes-and-monitors), [event](#event), [Event](#event-1), [key](#key),
  [mouse](#mouse)
- Time: [Clock](#clock), [Scheduler](#scheduler), [Timer](#timer), [timer](#timer-1)
- The system: [platform](#platform)
- The GPU: [gpu](#gpu)
- Sprites: [SpriteSheet](#spritesheet), [Animation](#animation)
- Game input: [gamepad](#gamepad), [actions](#actions)
- The game world: [collide](#collide), [camera](#camera), [tiles](#tiles), [particles](#particles)
- User interface: [ui](#ui)
- Entities: [ecs](#ecs)
- Data formats: [data](#data)
- Web documents: [web](#web)
- Numerics: [num](#num)
- Compression and zip archives: [compress](#compress)
- Images: [imaging](#imaging)
- Sound: [audio](#audio), [AudioBuffer](#audiobuffer), [Mixer](#mixer), [Effects](#effects),
  [Soundboard](#soundboard), [Pad](#pad), [AudioStream](#audiostream), [AudioOutput](#audiooutput)
- [Limits](#limits)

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
  library's explanation in the message. Each module's own errors subclass it (`imaging.ImagingError`,
  `data.DataError`, `compress.CompressError`, `num.NumError`, `text.TextError`, `ecs.WorldTextError`, `audio.AudioError`,
  `WindowError`, `InputError`); those about bad input are also `ValueError`s. `audio.AudioError`, `WindowError`
  and `InputError` carry `kind` (`"invalid"`, `"io"`, `"decode"`, `"unsupported"`, `"limit"`, `"device"`,
  `"display"`, `"cancelled"`, ...) and `code` (the C status).
- **Paths.** A path is a `str`, `bytes` or any path-like object (`pathlib.Path`), passed to the library as the
  system's bytes (`os.fsencode`), so a file name that is not UTF-8 works where the file system has one (Linux;
  macOS's take UTF-8 names only), as `os.listdir` gives it; paths the library gives back are `str` (`os.fsdecode`) and name the same file. Paths inside JSON
  (batch documents, scripts) are text.
- **Threads and windows.** Open windows on the main thread. Any number can be open at once, software and GPU
  alike, each with its own events (see [Window (software)](#window-software)).

## BrightkilnError

An exception raised when the native library reports a failure. It subclasses `RuntimeError`.

## WindowError

A window call failed (software and GPU windows, `display`): a `BrightkilnError` with `kind` (`"display"` for the
window system, `"invalid"` for an argument, `"limit"` for a surface too large) and `code`. Opening a window that
cannot be opened raises one (`kind` `"display"`).

## InputError, InvalidInputError

An `actions` or `gamepad` call failed: a `BrightkilnError` with `kind` and `code` (`"unsupported"` for a pad that
cannot rumble). An invalid argument or text raises `InvalidInputError`, an `InputError` that is also a `ValueError`
(what these calls raised before 0.36).

## Control(threads=0)

The settings of long calls, safe to share between threads: given as `control=` to the imaging calls (threads,
cancelling, progress) and to the long data, compress, zip and ECS calls (`data.loads_json` and the other loads_*,
`data.load`, `data.Document.parse`, `data.Document.load`, `compress.deflate`, `compress.inflate`,
`compress.ZipReader` from a path, `compress.ZipReader.read`, `compress.ZipWriter.add`, `compress.ZipWriter.save`,
`ecs.World.load`, `audio.load`, `audio.loads`, `audio.AudioStream.open`, `audio.AudioStream.from_bytes`,
`audio.AudioStream.seek`), which use its cancel flag only: they run on one thread. `imaging.Control` is this class.

- `Control.threads`: threads used by imaging calls given this control (0: one per core); settable. Results never
  depend on it.
- `Control.cancel()`: sets the cancel flag (any thread, any time). Calls given a cancelled control raise
  `Cancelled`, and running ones stop soon (data reads every 64 KiB, inflating every 256 KiB of output).
- `Control.reset()`: clears the flag (it stays set until then, also after a run it cancelled).
- `Control.cancelled`: whether the flag is set.
- `Control.progress`: the counts of the latest imaging batch run given this control, readable while it runs: an
  `imaging.Progress` (`total`, `finished`, `done`, `skipped`, `failed`, `in_flight`, `bytes_in_flight`).

## Cancelled

Raised by a call given a cancelled `Control`; a `BrightkilnError`. A cancelled call changes nothing it was given:
no entry is added, no document or archive is made, no entity is loaded. Imaging calls raise `imaging.Cancelled`,
which is one too (and an `imaging.ImagingError`), and audio calls `audio.Cancelled` (an `audio.AudioError`).

## Surface

A grid of RGBA pixels in memory. Created fully transparent.

### Surface(size)

`size` is `(width, height)` in pixels, whole numbers from 0 to `2**32 - 1`. A surface may hold at most `2**28`
pixels; asking for more raises `MemoryError`. Negative or non-integer sizes raise `ValueError`.

### Surface.fill(color)

Set every pixel (inside the clip, if there is one) to `color`, replacing what was there (alpha included).

### Surface.blit(src, dest=(0, 0), area=None, *, scale=None, angle=None, flip=None, pivot=None, alpha=None, tint=None, blend=None)

Draw the surface `src` with its top-left corner at `dest`, blending its alpha. Clipped at the edges and to the
clip rectangle. `src` must be a `Surface` (`TypeError` otherwise) and cannot be the surface itself
(`ValueError`; use `copy()`).

With any of the keywords the image is transformed, and `dest` may be fractional (without them it is cut to
whole pixels, as before):

- `area`: `(x, y, width, height)`, draw only that part of `src` (cut to it).
- `pivot`: the point of the drawn part, in its pixels, that is placed at `dest` and that scaling and rotation
  turn about. Default `(0, 0)`, the top-left corner; `"center"` for the middle.
- `scale`: a number or an `(x, y)` pair; must be positive (`ValueError`). Scales outside 1/1024 to 1024 draw nothing.
- `angle`: degrees, clockwise on screen.
- `flip`: `(flip_x, flip_y)`, a pair of bools: mirror the image in place.
- `alpha`: 0 to 255, multiplied into the image's own alpha.
- `tint`: `(r, g, b[, a])`, multiplied into every pixel, alpha included (`round(c * t / 255)` per channel); white
  leaves the image unchanged.
- `blend`: `"alpha"` (the default, see-through "over") or `"add"` (colour times alpha added to what is there,
  saturating: glows, fire, sparks). Anything else is `ValueError`.

The keywords can come from a settings file as a `bk.BlitOptions` (below): `surface.blit(img, dest, **options)`.

Sampling is nearest-pixel, and a GPU `Canvas` draws exactly the same pixels (within 2 per channel when the
image is translucent or faded).

```python
import brightkiln as bk

sheet = bk.Surface((64, 16))                        # a sprite sheet: four 16x16 frames side by side
for i in range(4):
    bk.draw.rect(sheet, (60 * i + 60, 120, 200), (i * 16, 0, 16, 16))
    bk.draw.rect(sheet, (255, 255, 255), (i * 16 + 10, 2, 4, 4))    # an "eye" near the right edge

screen = bk.Surface((200, 120))
screen.fill((0, 0, 0))
screen.blit(sheet, (10, 10), (16, 0, 16, 16))                      # frame 1, as a plain blit
screen.blit(sheet, (40, 10), (16, 0, 16, 16), flip=(True, False))  # the same frame facing left
assert screen.get_at((40 + 3, 12)) == (255, 255, 255, 255)        # the eye moved to the other side
screen.blit(sheet, (100, 60), (32, 0, 16, 16), pivot="center", angle=45, scale=3)  # turned about its middle
screen.blit(sheet, (150.5, 20.25), (0, 0, 16, 16), scale=(2, 0.5))  # fractional position, stretched
screen.blit(sheet, (10, 90), (48, 0, 16, 16), alpha=128)            # half faded, over black
assert screen.get_at((12, 92)) == (120, 60, 100, 255)
screen.blit(sheet, (0, 0), (0, 0, 16, 16), scale=5000)              # outside 1/1024..1024: draws nothing
```

### Surface.draw_particles(particles, style=None, camera=None)

Draws particles (a `particles.Emitter`, a `particles.ParticleSet` or a list of `particles.Particle`) in order, oldest
first, in a `particles.Style` (solid squares by default), through a `camera.Camera` if given (world coordinates,
drawing kept inside its viewport) or else at their positions as pixels, inside the surface's clip. See
[particles](#particles).

### Surface.draw_tiles(layer, tileset, camera)

Draws the cells of a `tiles.TileLayer` that a `camera.Camera` can see, from a `tiles.TileSet` made from a Surface,
inside the camera's viewport and the surface's clip. A hidden layer draws nothing.

### Surface.set_clip(rect=None)

Limit all drawing on the surface (`fill`, `draw`, `blit`, text) to `rect`, `(x, y, width, height)`, cut to
the surface; `None` removes the limit. Reading pixels is not limited.

### Surface.get_clip()

The clip rectangle as `(x, y, width, height)`: the whole surface when there is none.

```python
import brightkiln as bk

screen = bk.Surface((100, 60))
screen.set_clip((10, 10, 40, 20))                     # a panel: nothing is drawn outside it
screen.fill((30, 30, 60))                             # fills just the panel
bk.draw.circle(screen, (240, 170, 60), (50, 20), 30)  # cut at the panel's edges
assert screen.get_at((5, 5)) == (0, 0, 0, 0)          # untouched outside
assert screen.get_at((49, 15)) == (240, 170, 60, 255)
assert screen.get_clip() == (10, 10, 40, 20)
screen.set_clip((90, 50, 100, 100))                   # cut to the surface
assert screen.get_clip() == (90, 50, 10, 10)
screen.set_clip(None)                                 # draw anywhere again
assert screen.get_clip() == (0, 0, 100, 60)
```

### Surface.copy()

A new surface with the same size and pixels.

### Surface.get_at(pos)

The `(r, g, b, a)` tuple of the pixel at `pos`. Raises `IndexError` outside the surface.

### Surface.set_at(pos, color)

Draw one pixel, blending `color`'s alpha over it. Positions outside the surface are ignored.

### Surface.resize(size)

Change the surface's size in place, keeping the pixels that still fit (top-left aligned). New pixels are transparent
and the clip is reset to the whole surface. Raises `ValueError` if the size is too large.

```python
import brightkiln as bk

s = bk.Surface((4, 4))
s.fill((255, 0, 0))
s.resize((6, 2))
assert s.get_size() == (6, 2)
assert s.get_at((3, 1)) == (255, 0, 0, 255)   # kept
assert s.get_at((5, 1)) == (0, 0, 0, 0)       # new
```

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

```python
import brightkiln as bk

s = bk.Surface((64, 48))
s.fill((20, 24, 32))
bk.draw.rect(s, (90, 160, 90), (4, 4, 24, 16))                  # filled
bk.draw.rect(s, (255, 255, 255), (4, 4, 24, 16), width=2)       # its outline, inside the same rectangle
bk.draw.circle(s, (240, 170, 60, 128), (44, 24), 12)            # half see-through
bk.draw.line(s, (255, 0, 0), (0, 47), (63, 47))
bk.draw.polygon(s, (60, 120, 240), [(8, 40), (20, 40), (14, 28)])
assert s.get_at((10, 10)) == (90, 160, 90, 255) and s.get_at((4, 4)) == (255, 255, 255, 255)
```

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

### draw.smooth_polygon(surf, color, points), draw.smooth_line(surf, color, points, width=1.0, closed=False), draw.smooth_ellipse(surf, color, rect)

The same kinds of shapes with smooth edges (0.39), on a `Surface` or a `gpu.Canvas`. Points and sizes may lie between pixels: a pixel that a shape covers half gets half
the colour. The polygon is filled by the nonzero rule: where it overlaps itself it is filled once. The line has round
ends and corners, and `closed` joins its last point to the first; it is up to 4,096 pixels wide.

- `draw.smooth_polygon`, `draw.smooth_line`, `draw.smooth_ellipse`

## image

Loading and saving pictures.

```python
import brightkiln as bk

s = bk.Surface((16, 16))
s.fill((200, 40, 40))
bk.image.save(s, "red.png")
again = bk.image.load("red.png")
assert again.get_size() == (16, 16) and again.to_bytes() == s.to_bytes()
assert bk.image.loads(bk.image.dumps(s)).to_bytes() == s.to_bytes()    # the same in memory
```

More formats, metadata, animations and deeper pixels are in [imaging](#imaging).

### image.load(path)

Read a PNG or JPEG file into a `Surface`. Raises `ValueError` if it cannot be decoded (and `OSError` if the
file cannot be read). Images up to 16384 pixels on a side and 2^27 pixels in all are accepted. Every PNG and every
JPEG process (baseline, progressive, lossless, arithmetic-coded, 12-bit, CMYK) loads; the EXIF orientation is
applied, and deep or CMYK images are converted to the surface's 8-bit RGBA.

### image.loads(data)

Like `load`, from bytes already in memory.

### image.save(surf, path)

Write a `Surface` as a PNG file.

### image.dumps(surf)

Encode a `Surface` as PNG and return the bytes.

### image.frombytes(data, size)

Build a `Surface` from raw RGBA bytes. `len(data)` must equal `width * height * 4`, otherwise `ValueError`.

## Font

A TrueType or OpenType font. `Font.builtin()` gives brightkiln's own font; any other TrueType or OpenType file
loads with `Font(path)`.

### Font(path=None, *, data=None)

Load a font from a file path, or from bytes with `data=`. Pass exactly one (`TypeError` otherwise). A file that
is not a valid font raises `ValueError`; a missing file raises `OSError`.

### Font.builtin()

brightkiln's built-in font, **bk_sans**: a monoline geometric sans made in-house and licensed like brightkiln. It
covers ASCII, Latin-1, Latin Extended-A and common punctuation, arrows and symbols; other characters show its
placeholder box. Each call returns a fresh copy. At 16 pixels a line is 19 pixels high (`size("", 16)` is `(0, 19)`).

```python
import brightkiln as bk

font = bk.Font.builtin()
print(font.size("Score: 120", 16))
assert font.size("", 16) == (0, 19)
surf = font.render("Move: ← →", 20, (255, 220, 120))
assert surf.get_size()[1] > 0
```

### Font.builtin_data()

The built-in font's TrueType file as `bytes`: save it as a `.ttf` file, or load it with `Font(data=...)` (which
draws exactly like `Font.builtin()`).

```python
import brightkiln as bk

data = bk.Font.builtin_data()
assert data[:4] == b"\x00\x01\x00\x00"         # a TrueType file
font = bk.Font(data=data)
assert font.size("Hi", 16) == bk.Font.builtin().size("Hi", 16)
```

### Font.size(text, size)

The `(width, height)` in pixels that `text` takes at pixel size `size`. `"\n"` starts a new line. `size` is a
number from 1 to 512 (`ValueError` otherwise).

### Font.draw(surf, text, pos, size, color=(255, 255, 255))

Draw `text` on a target with the top-left corner of the text at `pos`. Both a `Surface` and a `gpu.Canvas`
put every glyph at the same pixels. There is no kerning or complex shaping, and characters the font lacks show
its placeholder glyph.

### Font.render(text, size, color=(255, 255, 255))

Draw `text` onto a new transparent `Surface` just large enough to hold it, and return it.

## text

`brightkiln.text` (0.35) is the text engine: font sets, styles as CSS, rich text and layouts (Rust's
`brightkiln::text`, the C API's `bk_font_set_*`, `bk_rich_text_*` and `bk_layout_*`). Positions are `str` indices;
text with lone surrogates raises `ValueError`. Handles are freed when collected, or at once with `close()`. [The text
guide](text.md) explains the engine with examples in Python, Rust and C.

```python
from brightkiln import text

fonts = text.FontSet()
rich = text.RichText("Hello, bold world", text.Style(font_size=20))
rich.push_span(7, 11, text.Style(font_weight="bold", text_decoration_line="underline"))
layout = fonts.layout(rich, width=110)
assert [(l.start, l.end) for l in layout.lines()] == [(0, 12), (12, 17)]
assert layout.offset_at(1000, 5) == (12, text.Affinity.UPSTREAM)
```

### text.TextError

A `ValueError`: a style that does not read as CSS, a span crossing another, a family the set lacks.

### text.Style(**properties)

A text style, immutable: CSS declarations for `font-family`, `font-size`, `font-weight`, `font-style`,
`font-stretch`, `color`, `line-height`, `letter-spacing` and `text-decoration` with its longhands, each set or left
to inherit. Keywords are the property names with `_` (`font_size=24`, `text_decoration="underline wavy"`); a value
is CSS text, or a number (pixels for `font_size`, `letter_spacing`, `text_decoration_thickness`; a weight; a
`line_height` factor; a `font_stretch` percentage), `(r, g, b[, a])` floats for colours, or a list of names for
`font_family`. Values read back as normal CSS text (`Style(font_size=24).font_size == "24px"`); equal styles compare
and hash equal. `TextError` for values the engine refuses.

### text.Style.from_css(css)

A style from CSS declaration text, read strictly.

### text.Style.to_css()

The normal CSS text: longhands in a fixed order, numbers as the shortest decimals that read back, colours as
`#rrggbb[aa]` or `color(srgb r g b / a)`; `""` for no declarations.

### text.Style.get(prop)

A property's normal CSS value (`"font-size"` or `"font_size"`), or None.

### text.Style.replace(**properties)

A copy with the longhands given changed (None removes one).

### text.Style.size_px

The font size in pixels (None when unset or relative). Also `text.Style.weight` (a number, None for unset,
`bolder`, `lighter`), `text.Style.color` (`(r, g, b, a)` floats, or None) and `text.Style.families` (the family
names, or None).

### text.Span

A rich text span: `start`, `end` (str indices), `style` and `tag` (0.36: a number of yours that layout ignores and
`text.Layout.span_at` reports, 0 for none; in a UI label a tagged span is a link).

### text.TaggedSpan

A tagged span found by hit testing (`text.Layout.span_at`, 0.36): `tag`, and its whole range as `start` and `end`
(str indices).

### text.RichText(text="", style=None)

Text with a root style (a `Style`, CSS text or None: the default family at 16 pixels, black) and spans that nest.
`text.RichText.text`, `text.RichText.root` and `text.RichText.spans` read it; `text.RichText.set_root(style)`
replaces the root style; `text.RichText.push_span(start, end, style, tag=0)` adds a span (apart from, inside or
around each one there; the same range as another overrides it; `tag`, 0.36, 0 to `2**64 - 1`, see `text.Span`); `text.RichText.replace_range(start, end, text)` edits the text,
spans carried along as an editor carries them; `text.RichText.copy()` (also `copy.copy`); `text.RichText.close()`.

### text.FontSet()

Fonts styles match faces in (bk_sans to start). `text.FontSet.add(font, family=None)` adds every face of a font
file's bytes or path, under `family` or the file's own names, and returns their ids (`ValueError`, nothing added,
for a file that does not read); `text.FontSet.families`; `text.FontSet.set_generic(generic, family)` (a CSS generic
keyword such as `"serif"`), `text.FontSet.set_default_family(family)`, `text.FontSet.push_fallback(family)`;
`text.FontSet.copy()`; `text.FontSet.close()`.

### text.FontSet.layout(text, width=None, align=Align.START, tab_size=8, style=None)

Lays a `RichText` (or a str in `style`) out in lines: wrapped at `width` pixels (None: only at line breaks),
aligned, tab stops every `tab_size` spaces. The layout owns copies of the text and the set.

### text.Align

`START`, `END`, `CENTER`, `JUSTIFY` (also given as `"start"`, `"left"`, `"end"`, `"right"`, `"center"`,
`"justify"`).

### text.Affinity

`DOWNSTREAM` or `UPSTREAM`: at a wrap point, the next line's start or the line before's end.

### text.Layout

Rich text laid out. `text.Layout.text`; `text.Layout.size` (`(width, height)`); `text.Layout.first_baseline`;
`text.Layout.lines()` (`Line` values); `text.Layout.glyphs()` (`Glyph` values); `text.Layout.decorations()`
(`Decoration` values); `text.Layout.offset_at(x, y)` (`(index, Affinity)`, the nearest grapheme boundary);
`text.Layout.span_at(x, y)` (0.36: the innermost tagged span under a point as a `TaggedSpan`, or None off the text
or over untagged text);
`text.Layout.caret(index, affinity=Affinity.DOWNSTREAM)` (a `Rect` one pixel wide);
`text.Layout.selection_rects(start, end)` (one `Rect` per line); `text.Layout.relayout(*, width, align, tab_size)`
(those given change; `width=None` for no wrapping); `text.Layout.set_width(width)`; `text.Layout.draw(target, x=0,
y=0)` (onto a `Surface` or a `gpu.Canvas`); `text.Layout.glyph_bitmap(glyph)` (a `GlyphBitmap`);
`text.Layout.close()`. Positions are pixels from the top-left corner of the first line box.

### text.Line

A line: `start`, `end`, `top`, `baseline`, `height`, `x`, `width`, `hanging` (the white space hanging after `width`)
and `ends` (`"wrap"`, `"break"` or `"end"`).

### text.Glyph

A glyph placed: `face`, `glyph`, `face_uid` (key caches by it), `size`, synthesized `oblique` and `bold`, its pen
(`x`, `baseline`, and rounded as brightkiln rounds them: `pen_x` plus `quarter` quarter pixels, `pen_y`), its
`cluster` index, its `line` and `color`.

### text.GlyphBitmap

A glyph's coverage: `width` x `height` bytes (`coverage`, 0 to 255), drawn at `(pen_x + left, pen_y - top)`: blend
the glyph's colour with its alpha times the coverage and you draw what `Layout.draw` draws.

### text.Decoration

An underline, overline or line-through: `line`, `kind`, `style` (`"solid"`, `"double"`, `"dotted"`, `"dashed"`,
`"wavy"`), `color`, `x0`, `x1`, `top`, `thickness`.

### text.Rect

`x`, `y`, `w`, `h` in a layout's pixels.

## unicode

`brightkiln.unicode` (0.35): Unicode 17.0's rules over `str` indices (`bk_unicode_*` in C). `ValueError` for lone
surrogates and indices outside the text.

- `unicode.graphemes(s)` (the grapheme clusters) and `unicode.grapheme_boundaries(s)` (from 0 to `len(s)`).
- `unicode.words(s)`: the word segments, covering `s`, as `(segment, word_like)`.
- `unicode.line_breaks(s)`: `(index, mandatory)` where a line may end.
- `unicode.next_grapheme_boundary(s, i)`, `unicode.prev_grapheme_boundary(s, i)`, `unicode.next_word_boundary(s, i)`,
  `unicode.prev_word_boundary(s, i)`.
- `unicode.width(s, ambiguous_wide=False)`: terminal cells, each grapheme cluster 0, 1 or 2;
  `unicode.char_width(c, ambiguous_wide=False)`: one character as `wcwidth` counts.
- `unicode.nfc(s)`, `unicode.nfd(s)` (0.36): `s` in Normalization Form C (letters and marks as one character where
  Unicode has it) or D (taken apart), marks in one order; `unicode.is_nfc(s)`, `unicode.is_nfd(s)`.
- `unicode.find_all(s, query, *, match_case=False, whole_word=False)` (0.36): the matches as `(start, end)`, left to
  right, none overlapping, whatever the case (unless `match_case`) and however accents were typed, between grapheme
  clusters. `unicode.fold_case(s)`: `s` with its case folded away (full case folding), to compare by.
- `unicode.script(c)` (ISO 15924: `"Latn"`, `"Zyyy"`), `unicode.general_category(c)` (`"Lu"`),
  `unicode.east_asian_width(c)` (`"W"`, `"Na"`, ...), `unicode.combining_class(c)` (0 to 240, 0.36), and
  `unicode.VERSION` (`(17, 0, 0)`).

```python
from brightkiln import unicode

hello = "Hi \U0001F44B\U0001F3FD!"                              # a waving hand with a skin tone: one cluster
assert unicode.graphemes(hello) == ["H", "i", " ", "\U0001F44B\U0001F3FD", "!"]
assert unicode.width(hello) == 6                                # the hand is two cells wide
assert [w for w, is_word in unicode.words("It's 3.5 km.") if is_word] == ["It's", "3.5", "km"]
assert unicode.find_all("Stra\u00dfe, STRASSE", "strasse") == [(0, 6), (8, 15)]
```

## display

The main software window: `display` is a `Window` (the software one, below) that `set_mode` opens. More windows
can be open beside it (tool windows, a second view): see [Window (software)](#window-software).

### display.set_mode(size, caption="brightkiln", *, follow=False, high_dpi=True, resizable=True, min_size=None, max_size=None, window_mode=WINDOWED)

Open a window of `size` (logical pixels) and return its drawing `Surface`. Calling it again replaces the window
and invalidates the old surface.

- By default the surface keeps the opening size and is scaled to fill the window (nearest neighbour), however the
  window is resized.
- `follow=True`: the surface takes the window's size instead. It is resized when you are given the `VIDEORESIZE`
  event (same `Surface` object, new size; the pixels that still fit are kept and the rest is transparent), and mouse
  positions are in its pixels. With `high_dpi=True` it has one pixel per screen pixel, so it is sharp on high-DPI
  screens (draw a UI at `Ui.scale = display.get_scale()`); with `high_dpi=False` one pixel per logical pixel.
- `resizable=False` stops the user resizing the window. `min_size` and `max_size` limit how far they can, in logical
  pixels (`None`, or 0 on a side, for no limit).
- `window_mode` opens the window `"windowed"` (the default), `"borderless"` or `"maximized"` (or the constants
  `WINDOWED`, `BORDERLESS`, `MAXIMIZED`; see `display.set_window_mode`). Exclusive fullscreen needs a video mode, so
  it is chosen once the window is open.

- `vsync` (0.36) is taken for `gpu.Window`'s sake and checked (`"fifo"`, `"mailbox"`, `"immediate"`, or
  `VSYNC_FIFO`, ...); the software window paces by frame rate.

Modes (0.36): calls take a mode as its word (as the option text writes it), as a member of `bk.WindowMode` or
`bk.VsyncMode` (and `bk.CursorShape` and `bk.CursorGrab` for cursors), or as its number; getters (`get_window_mode`, `get_vsync`, `WindowOptions.window_mode`, ...) give the
member, which equals the number and the old constants (`bk.BORDERLESS == 1`) and whose `str` is the word.

The keywords' defaults are the C API's (`bk_window_options`), and a `bk.WindowOptions` (below) passes them all at
once: `display.set_mode(caption="game", **options)`.

Raises `ValueError` (with the C API's reason, from `bk_window_options_check`) for a size below 1 x 1, a minimum larger
than the maximum or an unknown window or vsync mode (`EXCLUSIVE` included), `TypeError` if `follow`, `high_dpi` or
`resizable` is not a bool or `window_mode` or `vsync` not an int, and `RuntimeError` if no window can be opened.

### display.get_surface()

The window's surface, or `None` before `set_mode`.

### display.flip()

Show what has been drawn on the window's surface. Call it once per frame in a polling loop. Inside `run()` it
does nothing for the window running the loop and for windows with a frame callback (the loop shows those).

### display.update()

The same as `flip()`.

### display.has_focus()

True while the window has the keyboard focus, as of the last event you were given. Needs `event.get()` (or a
`run()` loop) to be called regularly.

### display.set_caption(title)

Change the window's title.

### display.set_size(size)

Ask for the window to be resized to `size` (logical pixels). The window system may decline. A fixed surface keeps
its size and is scaled to fit the window; a following one takes the new size.

### display.get_follow()

`True` if the surface follows the window's size.

### display.set_follow(follow, high_dpi=True)

Switch between a surface that follows the window's size (`True`) and one that keeps its size and is scaled to fit
(`False`), at any time. Following resizes the surface at once and queues a `VIDEORESIZE` event with its size;
turning it off keeps the current size. The `Surface` object stays the same.

### display.get_scale()

The window's scale factor: screen pixels per logical pixel, as a float (1.0 on most screens, 2.0 on most high-DPI
ones). It changes when the window moves to another screen; `VIDEORESIZE` events carry it too.

### display.get_window_size()

The window's size in screen pixels, `(width, height)`.

### display.set_resizable(resizable)

Let the user resize the window (`True`) or not.

### display.set_min_size(size)

The smallest size the user can make the window, in logical pixels (`None`, or 0 on a side, for no limit). Raises
`ValueError` if it is larger than the maximum.

### display.set_max_size(size)

The largest size the user can make the window, in logical pixels (`None`, or 0 on a side, for no limit). Raises
`ValueError` if it is smaller than the minimum.

### display.get_window_mode()

The window's mode now, as the system reports it (the user may have changed it, for example by maximizing the
window): one of the window mode constants below.

### display.set_window_mode(mode, monitor=None, video_mode=None)

Change the window's mode, at any time:

| `mode` | What it does |
|---|---|
| `WINDOWED` | an ordinary window with a frame (the default) |
| `BORDERLESS` | a frameless window covering the whole monitor, at the monitor's own video mode: switching is quick |
| `MAXIMIZED` | a framed window as large as the monitor's work area allows |
| `EXCLUSIVE` | the monitor switched to `video_mode` (one of `list_modes(monitor)`), with the window covering it |

`monitor` picks the monitor for `BORDERLESS` and `EXCLUSIVE`, as a number from `get_monitors()`; `None` means the
window's own. A `VIDEORESIZE` event follows once the window's size has changed, so a following surface takes the new
size like after any resize. Raises `ValueError` for an unknown mode or monitor, `EXCLUSIVE` without a video mode, or a
video mode the monitor does not have; `TypeError` if `video_mode` is not a `VideoMode`.

On macOS, `BORDERLESS` is instant: the window covers its monitor on the current desktop with the menu bar and dock
hidden, with no animation and no desktop of its own (the title bar's fullscreen button still gives the system's
animated fullscreen, which reads as `BORDERLESS` too). With `monitor`, the window is moved onto that monitor first;
an error is raised if it cannot be. Exclusive fullscreen and the button's fullscreen are animated by macOS, so a new
one waits until no window of the program is in such a change and a second has passed since the last one (closing a
window in that fullscreen counts); `is_mode_changing()` is True while it waits.

A toggle on F11:

```python no-run
if e.type == bk.KEYDOWN and e.key == bk.K_F11:
    full = display.get_window_mode() == bk.BORDERLESS
    display.set_window_mode(bk.WINDOWED if full else bk.BORDERLESS)
```

Changes can come faster than the window carries them out: going in and out of fullscreen is animated on some systems
(macOS), and a change asked for during the animation would be lost there. So a change asked for while an earlier one
is still under way waits until the window has settled (it has stopped resizing), and only the last one asked for is
kept; if the window settles in another mode, the last one asked for is given again. The window ends in the mode
asked for last. Changes are carried on while the
program polls or runs the window. `get_window_mode` keeps reporting what the window is meanwhile.

### display.is_mode_changing()

True while a mode change from `display.set_window_mode` is still under way or waiting for an earlier one to finish;
False once the window has settled in the mode asked for last, and for a closed window. A program can wait for it
before reading sizes it means to keep, or show that a change is in progress.

### display.get_monitors()

The monitors, as a list of `Monitor`, in the order the system lists them; a monitor's number is its place in the
list.

### display.get_current_monitor()

The number of the monitor the window is on (mostly), or `None` if the system does not say.

### display.drag_files(paths)

Drags files (a list of paths) out of the window to another program (0.36). Call it while the left button is held, when a
press on what stands for them becomes a drag: the system takes over until the button is released, and the program they
are dropped on is offered a **copy**, never to move them. A `MOUSEBUTTONUP` and a `DRAGEND` event (whose `taken` says
whether a program took them) tell the end. On Windows the call returns only then, on macOS and X11 at once.

`WindowError` with the button up or without files (kind `"invalid"`), for a file that is not there (`"io"`), for more than
10 000 files or 1 MiB of paths (`"limit"`), and on Wayland (`"unsupported"`).

```python no-run
import brightkiln as bk

bk.display.set_mode((320, 240), "press to drag a file out")
while True:
    for e in bk.event.get():
        if e.type == bk.QUIT:
            raise SystemExit
        if e.type == bk.MOUSEBUTTONDOWN and e.button == 1:
            bk.display.drag_files(["picture.png"])
        if e.type == bk.DRAGEND:
            print("taken" if e.taken else "not taken")
    bk.display.flip()
```

### display.get_monitor_profile(monitor=None)

A monitor's colour profile as the system keeps it (0.36), as ICC bytes (`imaging.Profile.parse` reads them), or `None`
when it has none. `monitor=None` means the window's own monitor.

### display.get_pixel_profile()

The `imaging.Profile` the window's pixels are shown in (0.36): on macOS sRGB, as the system matches a
software window's pixels to the screen itself; on Windows and Linux the monitor's. Give it to a canvas view
(`imaging.View.display_profile`) or convert colours to it, and they look right on the screen the window is on. `None`
when the system has none (take it as sRGB); `WindowError` (kind `"unsupported"`) when it is one brightkiln cannot
convert to. It changes with the window's monitor: ask now and then.

### display.list_modes(monitor=None)

A monitor's video modes for `EXCLUSIVE` fullscreen, as a list of `VideoMode`: largest first, then highest refresh
rate, then deepest colour, without repeats. `monitor=None` means the window's own monitor (or the first). An empty
list if there is no such monitor or it lists no modes.

### display.run(on_frame, on_event=None, fps=60)

Run a callback-driven main loop until a callback returns `False`. `on_frame(surface)` is called whenever a
frame is due: draw on `surface` and the loop shows it (do not call `flip()`). `on_event(event)` receives input
events; with no `on_event` the loop stops when the window's close button is pressed. `fps` is the frame rate;
`0` means as fast as possible. If a callback raises an exception, the loop stops and the exception is raised
from `run()`. Unlike polling, this keeps drawing while the OS is busy with the window (on macOS, while it is
held or dragged). Call it on the main thread.

One loop can drive every window: windows given a frame callback with `set_on_frame` (software and GPU alike) are
drawn by it too, and their events come to the same `on_event`, so check `event.window`. With no `on_event`, the
loop stops when this window is closed, and another window that is closed is closed for good. Other windows' events
wait in their queues (`events()`). Windows can be opened (and then given a frame callback) and closed from the
callbacks; closing this window from a callback stops the loop and closes it when `run()` returns. All windows
share the loop's `fps`; with `0`, GPU windows using `VSYNC_FIFO` each wait for the display, so several of them
share its rate: give the loop an `fps`, or use `VSYNC_IMMEDIATE` on the extra windows.

### display.set_on_frame(on_frame)

Have every `run()` loop draw this window too, whichever window runs it. When a frame is due, `on_frame(surface)`
(a `gpu.Window` passes its canvas) is called and the loop shows the result; return `False` to stop the loop
(an exception stops it too and is raised from `run()`). It is called at most once per frame of the loop, and
again at once after the window is resized. While the window is hidden, minimised or covered it is not drawn, so
keep game logic in the main `on_frame`, not here. The window's events go to the loop's `on_event` instead of
`events()`. `None` takes the callback away; outside a loop nothing changes (poll and flip as usual). The window
keeps `on_frame` until it is replaced, taken away or the window is closed. Raises `TypeError` for something not
callable.

```python window
import brightkiln as bk

screen = bk.display.set_mode((320, 180), "game")
tool = bk.Window((160, 120), "tool")
tool.set_on_frame(lambda surface: surface.fill((40, 90, 160)))
frames = []


def frame(surface):
    surface.fill((20, 20, 20))
    frames.append(1)
    return len(frames) < 5


def on_event(e):
    if e.type == bk.QUIT and e.window == tool.id:
        tool.close()  # only the tool window
        return True
    return e.type != bk.QUIT


bk.display.run(frame, on_event)
tool.close()
bk.display.quit()
```

### display.has_on_frame()

True while the window has a frame callback (`set_on_frame`); False once it is closed.

### display.quit()

Close the window. Its surface becomes unusable (`ValueError` if used). Inside a `run()` loop, any other window
can be closed at once, even from its own frame callback; the window running the loop stops the loop and closes
when `run()` returns.

### display.close()

The same as `quit()`.

### display.id

The window's id, from 1: the `window` attribute of its events. Every window opened while the program runs gets a
new one (software and GPU windows share the numbering), so an id is never reused. 0 while the window is not
open.

### display.events()

The window's pending events, the same as `event.get()`.

### display.is_key_down(code)

True while the key with this code (a `K_` constant) is held in this window, as of the last event the window gave
you. Every window has its own key and pointer state.

### display.get_pressed_keys()

A frozenset of the codes of the keys held in this window.

### display.get_mouse_pos()

The pointer's `(x, y)` in this window's surface coordinates, as of its last event.

### display.get_mouse_buttons(num_buttons=3)

A tuple of booleans, one per mouse button from the left: True while held in this window.

### display.mouse_in_window()

True while the pointer is over this window.

### display.set_cursor(shape)

Show the cursor as `shape` (a word such as `"hand"`, or a `CURSOR_` constant, see
[Cursor constants](#cursor-constants)) while it is over this window. Cheap to call every frame: the window system is
asked only when the shape changes. A hidden cursor keeps its shape and shows it again when it is shown. A value that
is not a shape raises `ValueError` (`CURSOR_AUTO` too: it is only for UI widgets); anything but a word or an int
raises `TypeError`.

### display.get_cursor()

The cursor shape set for this window: `CURSOR_ARROW` until `set_cursor`.

## BlitOptions, WindowOptions

`bk.BlitOptions(**keywords)` holds `Surface.blit`'s (and `gpu.Canvas.blit`'s) keywords, and
`bk.WindowOptions(size, **keywords)` those of `display.set_mode`, `bk.Window` and `gpu.Window`, as one object each
(0.36), for settings files. Their attributes are the keywords, with the C API's defaults (`bk_blit_options_init`,
`bk_window_options`; a `BlitOptions`' `area` and `tint` are None when not set, and its `pivot` is an (x, y) pair).
`from_text(text)` reads the C API's option text, one JSON object (`ValueError` with the reason when it is wrong),
and `to_text()` writes it back on one line with the defaults left out:

- blit options: `area` (`[x, y, w, h]`), `pivot` and `scale` (`[x, y]`), `angle`, `flip_x`, `flip_y`, `alpha`, `tint`
  (`[r, g, b, a]`), `blend` (`"alpha"`, `"add"`);
- window options: `width` and `height` (needed), `surface` (`"fixed"`, `"follow"`), `high_dpi`, `resizable`,
  `min_width`, `min_height`, `max_width`, `max_height`, `window_mode` (`"windowed"`, `"borderless"`,
  `"maximized"`), `vsync` (`"fifo"`, `"mailbox"`, `"immediate"`).

As a mapping each holds the keywords that differ from the defaults (a `WindowOptions` always its `size`), so
``**options`` passes only those: `surface.blit(img, dest, **blit_options)`,
`display.set_mode(caption="game", **window_options)`.

```python
import brightkiln as bk

glow = bk.BlitOptions.from_text('{"scale": [2, 2], "blend": "add"}')
print(dict(glow), glow.to_text())
win = bk.WindowOptions.from_text('{"width": 800, "height": 450, "surface": "follow"}')
print(win.size, win.follow, dict(win))
print(bk.WindowOptions((640, 360), vsync=bk.gpu.VSYNC_MAILBOX).to_text())
```

## Window (software)

### bk.Window(size, caption="brightkiln", *, follow=False, high_dpi=True, resizable=True, min_size=None, max_size=None, window_mode=WINDOWED)

Another software window, beside `display` or instead of it. Any number can be open at once; open them on the main
thread. The keywords are those of `display.set_mode`, with the same checks and errors. `window.surface` is its
drawing surface, and every `display.*` call above works on it too (`flip`, `events`, `set_follow`, `get_scale`,
`set_window_mode`, `is_key_down`, `run`, ...), except `set_mode` and `quit`: close it with `close()` or a `with`
block.

Each window has its own events: `window.events()` returns only that window's, each with `window` set to its `id`.
Polling any window checks the window system once for all of them and puts every event in the queue of the window it
belongs to, so a window you poll less often loses nothing. (A window nobody reads keeps a bounded backlog: from about
a thousand waiting events on, mouse motion and size changes in a row are merged; beyond 4096 the oldest are
dropped, but their effect on the key and pointer state is kept, and `QUIT` and `VIDEORESIZE` are never dropped.)
A window's close button gives a `QUIT` for that window only. `event.get()` and the `key` and `mouse` functions
belong to the main window: `display` while it is open, else the oldest open window.

```python window
import brightkiln as bk

screen = bk.display.set_mode((320, 180), "game")
tool = bk.Window((200, 150), "tool", follow=True)
assert tool.id != bk.display.id
for frame in range(3):
    for e in bk.event.get():  # the game window's events
        assert e.window in (None, bk.display.id)  # None: a timer's event
    for e in tool.events():  # the tool window's
        assert e.window in (None, tool.id)
    screen.fill((20, 24, 36)); bk.display.flip()
    tool.surface.fill((60, 60, 70)); tool.flip()
tool.close()
bk.display.quit()
```

A `run()` loop drives the window it is called on and every window given a frame callback with `set_on_frame`
(see `display.run`); other windows' events wait in their queues meanwhile.

### bk.Window.surface

The window's drawing `Surface` (`None` once it is closed). The same object for the window's life: a following
surface is resized in place.

### bk.Window.close()

Close the window. Its surface becomes unusable. Closing twice is fine.

## Window modes and monitors

The window mode constants are `WINDOWED` (0), `BORDERLESS` (1), `MAXIMIZED` (2) and `EXCLUSIVE` (3), for
`display.set_window_mode` and `Window.set_window_mode`.

### VideoMode

A named tuple `(size, bit_depth, refresh_millihertz)`: a video mode from `list_modes()`, with its size in screen
pixels, bits per pixel, and refresh rate in thousandths of a hertz (`59940` is 59.94 Hz). Pass one to
`set_window_mode(EXCLUSIVE, video_mode=...)`.

### Monitor

A named tuple `(name, position, size, refresh_millihertz, scale)` from `get_monitors()`: the monitor's name (`""` if
the system gives none), its position `(x, y)` on the desktop and size `(width, height)` in screen pixels, its
current refresh rate in thousandths of a hertz (0 if unknown) and its scale factor.

## event

### event.get()

Return a list of the main window's (`display`'s) input events that arrived since the last call (possibly empty).
Call it every frame in a polling loop. Another window has its own `events()`.

## Event

What `event.get()` (or `Window.events()`) returns. Every event has `type` and `mods`; the other attributes are
`None` when they do not apply.

| Attribute | Set for | Meaning |
|---|---|---|
| `type` | all | one of the event type constants below |
| `mods` | all | the modifier keys held, a bit mask of the `KMOD_` constants |
| `window` | all but `TIMER` | the `id` of the window the event belongs to |
| `key` | `KEYDOWN`, `KEYUP` | the key code (a `K_` constant); 0 for a key the library does not know |
| `scancode` | `KEYDOWN`, `KEYUP` | the platform's raw code for the physical key, or `None` if the platform gives none (0 is a real code: on macOS it is the A key). Useful for keys with no `K_` constant |
| `text` | `KEYDOWN`, `TEXTINPUT` | the characters the key types (see below); `''` when it types none |
| `repeat` | `KEYDOWN`, `KEYUP` | True if the event is the operating system's auto-repeat of a held key |
| `pos` | `MOUSEMOTION`, `MOUSEBUTTONDOWN`, `MOUSEBUTTONUP`, `MOUSEWHEEL`, `MOUSEENTER`, `MOUSELEAVE` | `(x, y)` of the pointer, in the surface's (or canvas's) coordinates |
| `rel` | `MOUSEMOTION` | `(dx, dy)`: movement since the previous motion event (`(0, 0)` for the first) |
| `button` | `MOUSEBUTTONDOWN`, `MOUSEBUTTONUP` | 1 left, 2 middle, 3 right, 4 back, 5 forward, 6 and up for others |
| `wheel` | `MOUSEWHEEL` | `(x, y)` scrolled, in lines: positive is right and up |
| `precise` | `MOUSEWHEEL` | True if the device reports smooth pixel scrolling (a touchpad), so `wheel` can be fractional |
| `size` | `VIDEORESIZE` | the surface's (or canvas's) new size if it follows the window, else the window's size in screen pixels, `(width, height)` |
| `window_size` | `VIDEORESIZE` | the window's size in logical pixels, `(width, height)` |
| `scale` | `VIDEORESIZE` | the window's scale factor: screen pixels per logical pixel (see `display.get_scale()`) |
| `path` | `DROPFILE`, `DROPHOVER` | the full path of the file dropped on (or dragged over) the window, however long |
| `index` | `DROPFILE`, `DROPHOVER` | the file's place among the files of one drop or drag: 0 for the first |
| `taken` | `DRAGEND` | True when another program took the files dragged out of the window |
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
- `DROPFILE`: a file was dropped on the window. Several files dropped at once give one event each, in a row, with
  `index` 0, 1, 2, ...
- `DROPHOVER`: a file is being dragged over the window, one event per file as the drag comes in (not as it moves).
  A drag that hovered ends with its `DROPFILE` events or with `DROPCANCEL`.
- `DROPCANCEL`: the files dragged over the window left it, or the drag was given up, without a drop.
- `DRAGEND`: a drag of files out of the window ended (`display.drag_files`, 0.36), just after the `MOUSEBUTTONUP` of the
  button that dragged; `taken` says whether another program took them.

Drop events carry no pointer position: the operating system does not report the pointer during a drag. They are
reported on macOS, Windows and X11; Wayland does not report them yet.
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

```python window
import brightkiln as bk

screen = bk.display.set_mode((320, 240), "arrows move, a click jumps")
x, y = 160, 120
running = True
while running:
    for e in bk.event.get():
        if e.type == bk.QUIT:
            running = False
        elif e.type == bk.MOUSEBUTTONDOWN:
            x, y = e.pos
    x += 3 * (bk.key.is_down(bk.K_RIGHT) - bk.key.is_down(bk.K_LEFT))
    y += 3 * (bk.key.is_down(bk.K_DOWN) - bk.key.is_down(bk.K_UP))
    bk.mouse.set_cursor("hand" if bk.mouse.is_down(bk.BUTTON_LEFT) else "arrow")
    screen.fill((20, 24, 32))
    bk.draw.circle(screen, (240, 170, 60), (x, y), 20)
    bk.display.flip()
bk.display.close()
```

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

Grab the cursor. `"none"` (`GRAB_NONE`, 0 or `False`) releases it; `"confined"` (`GRAB_CONFINED`, 1 or `True`) keeps
it inside the window; `"locked"` (`GRAB_LOCKED`, 2) holds it in place so you can steer with `Event.rel`. Platforms differ: macOS supports both grabbing
modes, X11 only confines, and Windows only confines. A mode the platform does not support raises `BrightkilnError`
saying so. Any other value raises `ValueError`.

### GRAB_NONE, GRAB_CONFINED, GRAB_LOCKED

The modes for `mouse.set_grab`: 0, 1 and 2, the members of `bk.CursorGrab` (`"none"`, `"confined"`, `"locked"`).

### mouse.set_cursor(shape)

Show the cursor as `shape` (a word or a `CURSOR_` constant) while it is over the window, as `display.set_cursor` does for the
main window.

### mouse.get_cursor()

The cursor shape set for the main window.

### Cursor constants

Shapes for `set_cursor` on a window, and what `ui.Ui.cursor()` reports: `CURSOR_ARROW` (0, the default),
`CURSOR_TEXT` (1, an I-beam for text), `CURSOR_HAND` (2, something to click), `CURSOR_CROSSHAIR` (3, picking a point),
`CURSOR_WAIT` (4, busy), `CURSOR_RESIZE_EW` (5, left and right), `CURSOR_RESIZE_NS` (6, up and down),
`CURSOR_RESIZE_NWSE` (7, top-left to bottom-right), `CURSOR_RESIZE_NESW` (8, top-right to bottom-left), `CURSOR_MOVE`
(9), `CURSOR_NOT_ALLOWED` (10), `CURSOR_GRAB` (11, an open hand: something to drag, such as a view to pan) and
`CURSOR_GRABBING` (12, a closed hand: being dragged). On Windows the two hands show as the pointing hand.
`CURSOR_AUTO` (255) is only for `ui.Ui.set_widget_cursor`: it takes a widget's own cursor away.

They are the members of `bk.CursorShape` (0.36), which calls also take as a word, the constant's name in lower case
without `CURSOR_`: `"arrow"`, `"text"`, `"hand"`, `"resize_ew"`, `"not_allowed"`, ... Getters give the member, which
equals the number and whose `str` is the word.

## Clock

Keeps a loop to a steady frame rate.

```python
import brightkiln as bk

clock = bk.Clock()
for frame in range(3):                                          # your loop
    ms = clock.tick(100)                                        # waits: at most 100 frames a second
print(f"{ms} ms since the last frame, {clock.get_fps():.0f} fps")
```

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

```python
import brightkiln as bk

clock = bk.Scheduler(manual=True)                               # its time moves only when told to: for tests, replays
log = []
clock.after(1200, lambda: log.append("spawn"))                  # once
blink = clock.every(500, lambda: log.append("blink"))           # again and again
for _ in range(20):
    clock.advance(100)
    clock.update()                                              # runs what is due
assert log == ["blink", "blink", "spawn", "blink", "blink"]
blink.cancel()
```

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

## platform

What brightkiln asks the operating system itself (0.36): the local time zone, and when a folder changes. A failed call
raises `PlatformError`, a `BrightkilnError` with a `kind` (`"io"`, ...) and a `code`; text or data that is not a time
zone, or an offset out of range, `platform.InvalidError`, a `ValueError` too.

```python
from brightkiln import platform

here = platform.TimeZone.local()                      # the system's, read as it is now
print(here.name, here.at(1_782_907_200))              # 'Europe/Paris' LocalTime(year=2026, month=7, day=1, hour=14, ...)

paris = platform.TimeZone.from_posix("CET-1CEST,M3.5.0,M10.5.0/3")
assert paris.offset_at(1_767_268_800) == 3600         # 1 January 2026: an hour ahead of UTC
assert paris.offset_at(1_782_907_200) == 7200         # 1 July: two
assert paris.abbreviation_at(1_782_907_200) == "CEST"
```

### platform.TimeZone

Which offset from UTC is in force when, daylight saving time and changes of the past included. Times are seconds from
1970, as `time.time()` and `os.stat` give them. Made by:

- `TimeZone.local()`: the system's: on macOS and Linux what the `TZ` variable says, else `/etc/localtime`; on Windows
  the one in its settings; UTC when none can be read. Ask again to see the user change it.
- `TimeZone.named(name)`: one of the system's: on macOS and Linux the time zone database's (`"Europe/Paris"`), on
  Windows its own (`"W. Europe Standard Time"`); `"UTC"` everywhere. `PlatformError` when there is none of that name.
- `TimeZone.from_posix(text)`: from the POSIX `TZ` text, where an offset counts west of Greenwich.
- `TimeZone.from_tzif(data, name="")`: from a time zone file's bytes (TZif, RFC 9636).
- `TimeZone.fixed(utc_offset)`: one offset at all times, in seconds, east positive, within 26 hours.
- `TimeZone.utc()`.

`TimeZone.name` is its name (`""` when the system gives none). `TimeZone.at(seconds)` gives a `platform.LocalTime`:
`year`, `month`, `day`, `hour`, `minute`, `second`, `weekday` (0 is Sunday), `utc_offset` and `dst` (whether daylight
saving time was in force). `TimeZone.offset_at(seconds)` is the offset alone, and `TimeZone.abbreviation_at(seconds)`
the short name (`"CET"`, `"CEST"`; `"+01"` where a zone has no letters, as all of Windows').

### platform.FolderWatch

`FolderWatch(path)` watches one folder through the system (kqueue, inotify, `ReadDirectoryChangesW`): whether anything
directly inside it was added, removed, renamed or written. It says that, not what: read the folder again to know, or
use [`browse.Folder`](#browse), which does all of it.

```python
import os, tempfile
from brightkiln import platform

with tempfile.TemporaryDirectory() as folder, platform.FolderWatch(folder) as watch:
    open(os.path.join(folder, "new.txt"), "w").close()
    assert watch.wait(10)                             # returns as soon as the system tells of it
```

- `FolderWatch.changed()`: whether something changed since this or `wait` last said so.
- `FolderWatch.wait(seconds)`: waits until something changes, at most that long: whether it did. Other threads run.
- `FolderWatch.is_live`: False once the folder itself is removed, renamed (not told on Windows) or unmounted.
- `FolderWatch.path`, and `FolderWatch.close()` (also at the end of a `with`).

`platform.PlatformError` when the folder cannot be watched. Changes made by other computers on a network drive may never
be told, and Windows does not let the folders above a watched one be renamed.

`platform.UTC_LOCAL` is C's `BK_UTC_LOCAL`; Python's own options take `utc_offset=None` for the system's time zone.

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

Fill the whole canvas, discarding anything drawn before. With a clip rectangle, only the clip is filled.

### Canvas.fill(color)

The same as `clear`.

### Canvas.blit(image, dest=(0, 0), area=None, *, scale=None, angle=None, flip=None, pivot=None, alpha=None, tint=None, blend=None)

Draw a `gpu.Image` with its top-left corner at `dest`. Needs an `Image` (`TypeError` for a `Surface`) from the
same context. The keywords work as for `Surface.blit` and give the same pixels.

```python gpu
import brightkiln as bk

sheet = bk.Surface((64, 16))
for i in range(4):
    bk.draw.rect(sheet, (60 * i + 60, 120, 200), (i * 16, 0, 16, 16))

canvas = bk.gpu.Canvas((120, 80))
image = bk.gpu.default_context().image(sheet)   # the canvas's context; a window's canvas needs window.image()
surface = bk.Surface((120, 80))
for target, picture in ((canvas, image), (surface, sheet)):
    target.set_clip((0, 0, 100, 80))
    target.blit(picture, (60, 40), (16, 0, 16, 16), pivot="center", angle=30, scale=4, flip=(True, False))
    target.set_clip(None)
assert canvas.read().to_bytes() == surface.to_bytes()   # opaque: the same pixels exactly
```

### Canvas.draw_particles(particles, style=None, camera=None)

As `Surface.draw_particles`, in one batch, with the same pixels (within 2 per channel). A style with an image needs a
gpu.Image of the canvas's context (`TypeError` for a Surface, `BrightkilnError` for another context's image).

### Canvas.draw_tiles(layer, tileset, camera)

As `Surface.draw_tiles`, from a tile set made from a gpu.Image of the canvas's context, with the same pixels and one
batch per layer.

### Canvas.set_clip(rect=None)

Limit all drawing on the canvas to `rect`, as `Surface.set_clip` does.

### Canvas.get_clip()

The clip rectangle as `(x, y, width, height)`: the whole canvas when there is none.

### Canvas.flush()

Send queued drawing to the GPU. `read()` and `Window.flip()` do this for you.

### Canvas.read()

Copy the canvas into a new software `Surface`.

### Canvas.context

The `Context` the canvas belongs to; for a window's canvas, `Window.context`. Offscreen canvases and images made
on it can be drawn onto this canvas.

### Canvas.to_image()

Copy the canvas, as it is now, into a new `gpu.Image` on the same context: **render to texture**. The copy stays
on the GPU, so it is much cheaper than `read()` and uploading the result, and draws exactly the same pixels.
Drawing on the canvas afterwards does not change the image, and the image can be drawn back onto the same canvas.
Use it to draw something once (a mini-map, a background, a whole scene) and then place it scaled, turned or faded
like any other image. To draw it onto a window's canvas, make the offscreen canvas on `window.context`.

```python gpu
import brightkiln as bk

badge = bk.gpu.Canvas((32, 32))                          # draw a badge once...
bk.draw.circle(badge, (240, 170, 60), (16, 16), 15)
bk.draw.rect(badge, (40, 40, 80), (10, 10, 12, 12))
image = badge.to_image()                                 # ...and keep it as an image

screen = bk.gpu.Canvas((160, 100))
screen.clear((22, 26, 40))
for k in range(4):                                       # then place it as often as you like
    screen.blit(image, (30 + k * 35, 50), pivot="center", angle=k * 30, scale=0.5 + k * 0.25)
assert screen.get_at((30, 50)) == (40, 40, 80, 255)      # the first badge's middle
```

### Canvas.get_at(pos)

One pixel's `(r, g, b, a)`. This reads the whole canvas back, so use `read()` when you need many pixels.

### Canvas.to_bytes()

The canvas as raw RGBA bytes.

### Canvas.get_size()

`(width, height)`.

### Canvas.resize(size)

Change the canvas's size, like `Surface.resize`: the pixels that fit in both sizes keep their place at the top left,
new pixels are transparent and the clip is lifted. Raises `ValueError` for a size the GPU cannot make (the canvas is
unchanged). A window's canvas that follows the window's size takes it again at the next `VIDEORESIZE`.

### Canvas.get_width()

The width in pixels.

### Canvas.get_height()

The height in pixels.

### Image(surface, context=None)

A picture uploaded to the GPU, for `Canvas.blit`. Upload once and draw as often as you like.

### Image.get_size()

`(width, height)`.

### Window(size, caption="brightkiln", *, follow=False, high_dpi=True, resizable=True, min_size=None, max_size=None, window_mode=WINDOWED, vsync=VSYNC_FIFO, context=None)

A window whose canvas is drawn by the GPU. Open it on the main thread; any number of windows, software and GPU, can
be open at once, each with its own events, key and pointer state (as for the software `bk.Window`). It works as a
context manager (`with bk.gpu.Window(...) as window:`). `window.canvas` is the canvas to draw on.

`context` chooses the GPU device. With `None` (the default) the window shares the context of the first open GPU
window that can present to it, so an `Image` or canvas made for one window draws in the others; if none can (or
none is open) it gets a context of its own. Given a `Context`, the window uses exactly that one (a fresh
`Context()` gives it a device of its own) and raises `BrightkilnError` if it cannot present to the window.

The keywords are those of `display.set_mode`, with the same checks and errors, plus `vsync` (see
`Window.set_vsync`). By default the canvas keeps the size you gave and is scaled to fit the window. With
`follow=True` it takes the window's size instead: the same `Canvas` object is resized when you are given the
`VIDEORESIZE` event (the pixels that still fit are kept), and mouse positions are in its pixels; with
`high_dpi=True` it has one pixel per screen pixel, sharp on high-DPI screens.

```python window gpu
from brightkiln import gpu

win = gpu.Window((320, 180), "follows", follow=True, vsync=gpu.VSYNC_MAILBOX)
assert win.canvas.get_size() == win.get_window_size()  # in screen pixels
assert win.get_vsync() in win.get_vsync_modes()  # MAILBOX, or FIFO where the system lacks it
win.close()
```

### Window.get_follow()

`True` if the canvas follows the window's size.

### Window.set_follow(follow, high_dpi=True)

Switch between a canvas that follows the window's size (`True`) and one that keeps its size and is scaled to fit
(`False`), like `display.set_follow`. Following resizes the canvas at once and queues a `VIDEORESIZE` event.

### Window.get_scale()

The window's scale factor, like `display.get_scale()`.

### Window.get_window_size()

The window's size in screen pixels, `(width, height)`.

### Window.set_resizable(resizable)

Let the user resize the window (`True`) or not.

### Window.set_min_size(size)

The smallest size the user can make the window, like `display.set_min_size`.

### Window.set_max_size(size)

The largest size the user can make the window, like `display.set_max_size`.

### Window.get_window_mode()

The window's mode now, as the system reports it (the user may have changed it, for example by maximizing the
window): one of the window mode constants below.

### Window.set_window_mode(mode, monitor=None, video_mode=None)

Change the window's mode, at any time:

| `mode` | What it does |
|---|---|
| `WINDOWED` | an ordinary window with a frame (the default) |
| `BORDERLESS` | a frameless window covering the whole monitor, at the monitor's own video mode: switching is quick |
| `MAXIMIZED` | a framed window as large as the monitor's work area allows |
| `EXCLUSIVE` | the monitor switched to `video_mode` (one of `list_modes(monitor)`), with the window covering it |

`monitor` picks the monitor for `BORDERLESS` and `EXCLUSIVE`, as a number from `get_monitors()`; `None` means the
window's own. A `VIDEORESIZE` event follows once the window's size has changed, so a following canvas takes the new
size like after any resize. Raises `ValueError` for an unknown mode or monitor, `EXCLUSIVE` without a video mode, or a
video mode the monitor does not have; `TypeError` if `video_mode` is not a `VideoMode`.

On macOS, `BORDERLESS` is instant: the window covers its monitor on the current desktop with the menu bar and dock
hidden, with no animation and no desktop of its own (the title bar's fullscreen button still gives the system's
animated fullscreen, which reads as `BORDERLESS` too). With `monitor`, the window is moved onto that monitor first;
an error is raised if it cannot be. Exclusive fullscreen and the button's fullscreen are animated by macOS, so a new
one waits until no window of the program is in such a change and a second has passed since the last one (closing a
window in that fullscreen counts); `is_mode_changing()` is True while it waits.

A toggle on F11:

```python no-run
if e.type == bk.KEYDOWN and e.key == bk.K_F11:
    full = win.get_window_mode() == bk.BORDERLESS
    win.set_window_mode(bk.WINDOWED if full else bk.BORDERLESS)
```

Changes can come faster than the window carries them out: going in and out of fullscreen is animated on some systems
(macOS), and a change asked for during the animation would be lost there. So a change asked for while an earlier one
is still under way waits until the window has settled (it has stopped resizing), and only the last one asked for is
kept; if the window settles in another mode, the last one asked for is given again. The window ends in the mode
asked for last. Changes are carried on while the
program polls or runs the window. `get_window_mode` keeps reporting what the window is meanwhile.

### Window.is_mode_changing()

True while a mode change from `Window.set_window_mode` is still under way or waiting for an earlier one to finish;
False once the window has settled in the mode asked for last, and for a closed window. A program can wait for it
before reading sizes it means to keep, or show that a change is in progress.

### Window.get_monitors()

The monitors, as a list of `Monitor`, in the order the system lists them; a monitor's number is its place in the
list.

### Window.get_current_monitor()

The number of the monitor the window is on (mostly), or `None` if the system does not say.

### Window.drag_files(paths)

Drags files (a list of paths) out of the window to another program (0.36). Call it while the left button is held, when a
press on what stands for them becomes a drag: the system takes over until the button is released, and the program they
are dropped on is offered a **copy**, never to move them. A `MOUSEBUTTONUP` and a `DRAGEND` event (whose `taken` says
whether a program took them) tell the end. On Windows the call returns only then, on macOS and X11 at once.

`WindowError` with the button up or without files (kind `"invalid"`), for a file that is not there (`"io"`), for more than
10 000 files or 1 MiB of paths (`"limit"`), and on Wayland (`"unsupported"`).

### Window.get_monitor_profile(monitor=None)

A monitor's colour profile as the system keeps it (0.36), as ICC bytes (`imaging.Profile.parse` reads them), or `None`
when it has none. `monitor=None` means the window's own monitor.

### Window.get_pixel_profile()

The `imaging.Profile` the window's pixels are shown in (0.36): the monitor's for a GPU window, on every system;
for a software window (`bk.Window`) as [display.get_pixel_profile](#displayget_pixel_profile). Give it to a canvas view
(`imaging.View.display_profile`) or convert colours to it, and they look right on the screen the window is on. `None`
when the system has none (take it as sRGB); `WindowError` (kind `"unsupported"`) when it is one brightkiln cannot
convert to. It changes with the window's monitor: ask now and then.

### Window.list_modes(monitor=None)

A monitor's video modes for `EXCLUSIVE` fullscreen, as a list of `VideoMode`: largest first, then highest refresh
rate, then deepest colour, without repeats. `monitor=None` means the window's own monitor (or the first). An empty
list if there is no such monitor or it lists no modes.

### Window.get_vsync()

How frames are presented now: a `bk.VsyncMode` (`VSYNC_FIFO`, `VSYNC_MAILBOX` or `VSYNC_IMMEDIATE`; `str` gives
`"fifo"`, ...).

### Window.set_vsync(mode)

Choose how frames are presented, and return the mode now in use:

| `mode` | What it does |
|---|---|
| `"fifo"`, `gpu.VSYNC_FIFO` | wait for the display's refresh: never tears, may queue one frame (the default; every system has it) |
| `"mailbox"`, `gpu.VSYNC_MAILBOX` | wait for the refresh, but replace a waiting frame with a newer one: no tearing, less delay |
| `"immediate"`, `gpu.VSYNC_IMMEDIATE` | present at once: the least delay, but may tear |

A mode the system lacks falls back to `VSYNC_FIFO`. Raises `ValueError` for an unknown mode, `TypeError` for
anything but a word or an int. The software window has no vsync setting: it paces frames by the `fps` you give `run()`.

### Window.get_vsync_modes()

The vsync modes this window's system offers, in number order; always including `VSYNC_FIFO`.

### Window.adapter

A description of the GPU the window uses.

### Window.image(surface)

Upload a `Surface` as an `Image` for this window's canvas.

### Window.context

The window's GPU `Context`. Offscreen canvases made on it (`window.context.canvas(size)`) can be turned into
images with `Canvas.to_image()` and drawn onto `window.canvas`; images from `window.context.image(surface)` work like
`window.image(surface)`.

### Window.flip()

Present the canvas. With `VSYNC_FIFO` (the default) it waits for the display's refresh. Use it in a polling loop.

### Window.events()

A list of this window's pending input events, like `event.get()` (each with `window` set to its `id`).

### Window.has_focus()

True while the window has the keyboard focus, as of the last event you were given.

### Window.id

The window's id: the `window` attribute of its events (see `display.id`).

### Window.is_key_down(code)

True while the key is held in this window (see `display.is_key_down`).

### Window.get_pressed_keys()

A frozenset of the codes of the keys held in this window.

### Window.get_mouse_pos()

The pointer's `(x, y)` in this window's canvas coordinates, as of its last event.

### Window.get_mouse_buttons(num_buttons=3)

A tuple of booleans, one per mouse button from the left: True while held in this window.

### Window.set_cursor(shape)

As `display.set_cursor`, for this GPU window.

### Window.get_cursor()

As `display.get_cursor`, for this GPU window.

### Window.mouse_in_window()

True while the pointer is over this window.

### Window.set_caption(title)

Change the window's title.

### Window.set_size(size)

Ask for the window to be resized (logical pixels). The window system may decline. A fixed canvas keeps its size
and is scaled to fit; a following one takes the new size.

### Window.run(on_frame, on_event=None, fps=0)

Run a callback-driven main loop until a callback returns `False`; the same as `display.run`, except that
`on_frame(canvas)` receives the canvas and `fps=0` means paced by the display's refresh rate. It draws
windows with a frame callback too, software ones included.

### Window.set_on_frame(on_frame)

The same as `display.set_on_frame`: `on_frame(canvas)` is called with the window's canvas.

### Window.has_on_frame()

True while the window has a frame callback; False once it is closed.

### Window.close()

Close the window. Its canvas becomes unusable; images made from it keep working. A `with` block does this
for you. From a callback of its own `run()` loop it stops the loop and closes when `run()` returns.

## SpriteSheet

### SpriteSheet(image, frame_size, margin=0, spacing=0)

A grid of equal frames on a picture, numbered left to right, then top to bottom, from 0. `image` is a `Surface`,
a `gpu.Image` or a `(width, height)` pair; `frame_size` is `(width, height)`; `margin` is the gap round the edges
of the picture and `spacing` the gap between frames, in pixels. Only whole frames count, so a sheet can have no
frames; a frame size of 0 is a `BrightkilnError`. `sheet[n]` is frame `n`'s `(x, y, width, height)`, ready for
`blit(..., area=sheet[n])`; negative numbers count from the end, and `len(sheet)` is the number of frames.
Iterating gives every frame's rectangle in order.

### SpriteSheet.columns

Frames across the sheet.

### SpriteSheet.rows

Frames down the sheet.

### SpriteSheet.frame_size

`(width, height)` of each frame.

```python
import brightkiln as bk

picture = bk.Surface((100, 70))
sheet = bk.SpriteSheet(picture, (32, 32))            # 3 columns, 2 rows: the spare pixels are not a frame
assert (sheet.columns, sheet.rows, len(sheet)) == (3, 2, 6)
assert sheet[4] == (32, 32, 32, 32) and sheet[-1] == (64, 32, 32, 32)
tiles = bk.SpriteSheet((54, 20), (16, 16), margin=2, spacing=1)
assert list(tiles) == [(2, 2, 16, 16), (19, 2, 16, 16), (36, 2, 16, 16)]
```

## Animation

### Animation(frames, frame_time=0.1, mode="loop")

A sequence of frame numbers (usually `SpriteSheet` frames), each shown for its own time. `frames` is a list of
frame numbers, or a `SpriteSheet` for all of its frames in order; `frame_time` is the seconds each one is shown, or
a list with a time for each (above 0, at most a million seconds); `mode` is `"loop"`, `"once"` (stop on the last
frame) or `"pingpong"` (back and forth, without showing the end frames twice). Time is kept in whole microseconds,
so the same updates always show the same frames, on every platform. Bad arguments raise `ValueError` or
`TypeError`.

### Animation.update(dt)

Let `dt` seconds pass and return the frame number to show now. Negative, zero and non-finite times are ignored.

### Animation.frame

The frame number to show now.

### Animation.step

Which step of the sequence is showing (0 for the first).

### Animation.time

Seconds since the start; set it to jump.

### Animation.finished

`True` once a `"once"` animation has played to the end; never for the other modes.

### Animation.restart()

Go back to the start.

```python
import brightkiln as bk

sheet = bk.SpriteSheet((64, 16), (16, 16))
walk = bk.Animation(sheet, 0.125)                      # all four frames, eight a second, looping
assert walk.update(0.3) == 2                           # 0.3 s in: the third frame
screen = bk.Surface((40, 40))
screen.blit(bk.Surface((64, 16)), (10, 10), sheet[walk.frame], scale=2)

blink = bk.Animation([0, 1, 0], [2.0, 0.1, 0.0001], "once")   # each frame its own time
blink.update(5)
assert blink.finished and blink.frame == 0
bounce = bk.Animation([0, 1, 2], 0.1, "pingpong")      # 0, 1, 2, 1, 0, 1, ...
assert [bounce.update(0.1) for _ in range(4)] == [1, 2, 1, 0]
```

## gamepad

```python no-run
from brightkiln import gamepad
```

Gamepads with game-style polling: call `update()` once a frame, then ask what is held, or look at the events it returned.
It works without a window. It is a thin layer over the C gamepad API (`bk_gamepads_*`).

```python
from brightkiln import gamepad

pads = gamepad.Gamepads(virtual_only=True)      # Gamepads() also sees the system's pads
bot = pads.add_virtual("bot", "xbox")           # a pad the program plays: for tests, replays and bots
for e in pads.update():
    if e.type == gamepad.ADDED:
        player = e.pad
        print("player", e.slot + 1, "is", pads.info(e.pad).name)

bot.press("south")
bot.set_stick("left", 0.0, -1.0)                # full up: y is positive down
pads.update()
assert pads.button_down(player, gamepad.BUTTON_SOUTH)
assert pads.stick(player, "left") == (0.0, -1.0)
pads.close()
```

- **The standard layout.** Every pad is shown the same way. Buttons are named by position (`"south"` is the bottom face
  button, whatever its label): `gamepad.BUTTON_SOUTH`, `BUTTON_EAST`, `BUTTON_WEST`, `BUTTON_NORTH`, `BUTTON_BACK`
  (View / Select / Share / Minus), `BUTTON_GUIDE` (the Xbox, PS or Home button), `BUTTON_START` (Menu / Start / Options /
  Plus), `BUTTON_LEFTSTICK`, `BUTTON_RIGHTSTICK`, `BUTTON_LEFTSHOULDER`, `BUTTON_RIGHTSHOULDER`, `BUTTON_DPAD_UP`,
  `BUTTON_DPAD_DOWN`, `BUTTON_DPAD_LEFT`, `BUTTON_DPAD_RIGHT`, `BUTTON_MISC1` (Xbox Share, PlayStation microphone,
  Switch Capture), `BUTTON_PADDLE1`, `BUTTON_PADDLE2`, `BUTTON_PADDLE3`, `BUTTON_PADDLE4` and `BUTTON_TOUCHPAD`; `BUTTON_COUNT` is 21. Axes are
  `AXIS_LEFTX`, `AXIS_LEFTY`, `AXIS_RIGHTX`, `AXIS_RIGHTY` (-1 to 1, *y* positive down), `AXIS_TRIGGERLEFT` and
  `AXIS_TRIGGERRIGHT` (0 to 1); `AXIS_COUNT` is 6. Wherever a button or axis is taken, its number or its name from
  `gamepad.BUTTON_NAMES` (`"south"`, ..., `"left_shoulder"`, `"dpad_up"`, ...) or `gamepad.AXIS_NAMES` (`"left_x"`,
  `"left_y"`, `"right_x"`, `"right_y"`, `"trigger_left"`, `"trigger_right"`) will do.
- **Pads** are named by an id from 1 that is never reused. Each also has a *slot*: the lowest number from 0 not taken by
  another connected pad, which suits "player 1, player 2". At most `gamepad.MAX_PADS` (16) are connected at once.
- **State and events agree.** Between two updates nothing changes; after one, the state is the state after the events it
  returned. A press and release between two updates both appear as events. Axis events are coalesced (at most one per
  axis per update, with the latest value). When a pad goes away its held buttons are released and its moved axes return
  to 0, with events, before its `REMOVED` event.
- **Deadzones.** Sticks have a radial deadzone (`gamepad.DEFAULT_STICK_DEADZONE`, 0.15) and triggers a deadzone of
  `gamepad.DEFAULT_TRIGGER_DEADZONE` (0.05). What is outside is rescaled, so values still move smoothly from 0 to 1.
- **The system's pads.** macOS reads them through IOKit HID (the Xbox Wireless Controller over Bluetooth is known;
  the DualShock 4, DualSense and Switch Pro Controller have tables of their own, not yet checked on a pad), Linux
  through evdev (`/dev/input/event*`; Xbox pads as their drivers present them, other gamepads, PlayStation and Switch
  Pro ones included, by the kernel's layout; none checked on a real pad yet), Windows through XInput (its fixed layout, so known; pads are named by
  XInput slot, have no USB ids, and the Guide button is not reported). Pads not known get a guessed layout
  (`PadInfo.known` is False). Pads plugged in later appear at an update (on Windows within a second); on Linux a pad
  appears only if the session may read its device node, which desktop sessions normally grant.
- **Mappings.** A pad mapped wrongly, or not known, can be given a mapping of your own as text
  (`Gamepads.add_mappings`, format below); `Gamepads.mapping(pad)` writes a pad's current one in the same form, to
  start from.
- **Errors** are `InputError`s (`BrightkilnError`s with a `kind`) with the library's message; mapping text that is
  wrong raises `InvalidInputError` (also a `ValueError`); buttons, axes and numbers that cannot be right raise
  `ValueError` or `TypeError` first. Asking for a pad that is not connected is not an error: its buttons are up and its
  axes 0, as for a pad at rest.

### gamepad.Gamepads(virtual_only=False)

The connected pads: the operating system's (where it has a backend) plus virtual ones; with `virtual_only=True`, only
virtual ones. It holds a native object, freed when collected or at once by `close()` or a `with` block. Usable from any
thread: each call locks it.

### Gamepads.update()

Read what the pads did since the last call; call it once a frame. Returns what happened, oldest first, as a list of
`gamepad.PadEvent`s: use it or ignore it.

### Gamepads.pads()

The ids of the connected pads, in id order.

### Gamepads.info(pad)

A `gamepad.PadInfo` for a connected pad, or `None`: `id`, `slot`, `name`, `vendor` and `product` (USB ids, 0 if
unknown), `kind` (`"xbox"`, `"playstation"`, `"nintendo"` or `"unknown"`; `gamepad.KINDS` maps them to the C numbers),
`known` (False when the layout is a guess) and `raw_buttons`, `raw_axes`, `raw_hats` (how many of each the device has).

### Gamepads.button_down(pad, button)

True while the standard button is held.

### Gamepads.buttons(pad)

The standard buttons held, as a sorted list of numbers.

### Gamepads.axis(pad, axis)

A standard axis after the deadzone.

### Gamepads.stick(pad, which)

A stick as `(x, y)`; `which` is `"left"` or `"right"`.

### Gamepads.raw_button(pad, index)

The device's own button `index` as of the last update (`True`/`False`), or `None` if there is no such button. The raw
controls are what the mapping to the standard layout is built from; they are handy for pads the library does not know.

### Gamepads.raw_axis(pad, index)

The device's own axis `index`, -1 to 1 over the range the device declares, or `None`.

### Gamepads.raw_hat(pad, index)

The device's own hat `index` as a mask of `gamepad.HAT_UP`, `HAT_RIGHT`, `HAT_DOWN` and `HAT_LEFT` (0 when centred), or
`None`.

### Gamepads.deadzone(pad)

`(stick, trigger)`, or `None` for a pad that is not connected.

### Gamepads.set_deadzone(pad, stick=None, trigger=None)

Set a pad's deadzones (each at least 0 and less than 1; `None` keeps the current value). Takes effect at the next
update.

### Gamepads.rumble(pad, low, high, ms)

Run the low- and high-frequency motors at `low` and `high` (0 to 1) for `ms` milliseconds; a new call replaces the old
one and `rumble(pad, 0, 0, 0)` stops. Returns `False` if the pad cannot rumble: on macOS, any pad but the Xbox
Wireless Controller; on Linux, a pad without force feedback or whose device node is not writable. On Windows the motors
are stopped by `update()` once the time is up, so keep calling it; on Linux the kernel stops them too (at most 65.5 s at
a time; longer rumbles are played again by `update()`); on macOS the pad stops by itself (at most 2.55 s at a time;
`update()` sends longer rumbles again every 2 s, so they stop within 2.55 s if updates stop).

### Gamepads.dropped_events

How many events were skipped because more than `gamepad.QUEUE_CAP` (1024) happened between two updates. Skipped events
still count toward the state.

### Gamepads.add_mappings(text)

Read a mapping text (below) and use its entries from now on: pads already connected change at once (with events for
any button or axis that changes), and pads that come later get them too. An entry replaces an earlier one for the same
pad. A pad mapped this way has `known` True. Virtual pads keep the standard mapping. Returns how many entries there
were; raises `ValueError`, naming the line, if the text is wrong, and then nothing changes.

### Gamepads.mapping(pad)

A connected pad's mapping as mapping text (a whole entry: edit it and give it to `add_mappings`), or `None`.

### Mapping text

brightkiln's own format for a pad's mapping, one entry per pad:

```text
# A pad by its USB vendor:product ids (four hex digits each), with an optional kind and "keep".
pad 054c:09cc playstation
south = b1               # raw button 1
west = b0
left_x = a0              # raw axis 0, whole
left_y = a1
right_y = ~a5            # ~ flips the axis
trigger_left = a3        # a whole axis reads 0 at one end and 1 at the other
left_shoulder = a4-      # the negative half of axis 4 (+ for the positive half)
dpad_up = h0.up, b11     # hat 0 pointing up, or raw button 11
```

- `pad VVVV:PPPP [kind] [keep]` starts an entry. The kind is `xbox`, `playstation`, `nintendo` or `unknown` (by
  default the one the vendor suggests). Without `keep` the entry is the whole mapping; with `keep` it starts from the
  built-in mapping and each control it lists gets only the sources given (`none` for no source at all).
- Each line is `control = source, source, ...`, the control named as in `BUTTON_NAMES` and `AXIS_NAMES`. Sources are the
  raw controls, numbered as `raw_button`, `raw_axis` and `raw_hat` number them: `bN` a button, `aN` an axis (`aN+`,
  `aN-` its positive or negative half, `~aN` flipped first), `hN.up` a hat direction (`up`, `down`, `left`, `right`, or
  several joined by `+`). A button is down when any of its sources is at least half on; a trigger takes the largest
  of its sources; a stick axis adds its sources up.
- Lines may also be separated by `;`, so an entry fits on one line. `#` starts a comment, to the end of the line or
  the next `;`.
- Raw numbers come from the system's backend, so an entry written on one system may not suit the same pad on another.
  Pads without USB ids (XInput pads, ids 0000:0000) cannot be matched.

### Gamepads.add_virtual(name="virtual pad", kind="xbox")

Add a `gamepad.VirtualPad`. It appears at the next update, whose `ADDED` event gives its pad id.

### Gamepads.close()

Free the native object now. Closing twice is harmless.

### gamepad.PadEvent

What `update()` returns. `type` is `gamepad.ADDED` (with `slot`), `REMOVED`, `BUTTONDOWN` or `BUTTONUP` (with `button`)
or `AXIS` (with `axis` and `value`, after the deadzone); `pad` is the pad's id. Fields that do not apply are `None`.
`gamepad.EVENT_NAMES` maps the types to their names.

### gamepad.VirtualPad

A pad the program plays. Its changes take effect at the next update, in the order they were made.

### VirtualPad.press(button)

Press a standard button.

### VirtualPad.release(button)

Release a standard button.

### VirtualPad.set_button(button, down)

Press or release a standard button.

### VirtualPad.set_axis(axis, value)

Move a standard axis (sticks -1 to 1, triggers 0 to 1; values outside are limited to the range).

### VirtualPad.set_stick(which, x, y)

Move the `"left"` or `"right"` stick.

### VirtualPad.rumble

The last rumble asked of this pad, `(low, high, ms)`, or `None`: a test can check what a game asked for.

### VirtualPad.remove()

Unplug the pad; it goes away (releasing what it held) at the next update.

### gamepad.button_name(button)

The name of a standard button, such as `"south"`.

### gamepad.axis_name(axis)

The name of a standard axis, such as `"left_x"`.

### gamepad.live_handles()

How many native gamepad objects are alive (for finding leaks).

## actions

```python no-run
from brightkiln import actions
```

Named **actions** that a game reads instead of raw input: buttons (down, pressed, released) and axes (-1 to 1), each
bound to any number of keys, mouse buttons and gamepad controls, rebindable while the game runs and saved as text. It
is a thin layer over the C actions API (`bk_actions_*`). Each frame: give `handle` every event, call `update` once,
then read.

```python
import brightkiln as bk
from brightkiln import actions

controls = actions.Actions("""
    button jump = key space, pad south
    axis move_x = keys a d, pad left_x
""")
controls.handle(bk.Event(bk.KEYDOWN, key=bk.K_d))     # in a game: every event from event.get() and Gamepads.update()
controls.update()                                     # once a frame, after the events
assert controls.value("move_x") == 1.0 and not controls.pressed("jump")
print(controls.labels("jump", "xbox"))                # ['Space', 'A']
```

Actions are named by their name or by the id (0, 1, ...) that `add_button` / `add_axis` gave, in the order they were
added; an unknown name or id raises `KeyError`. Names are 1 to `actions.MAX_NAME` (64) bytes of letters, digits, `_`,
`-` and `.`, unique within a set. Bindings are always given and returned as bindings text, one binding at a time (`"key
space"`), the same spelling a saved text uses, so a binding can go straight from `take_listened` to `bind`, a file, or
`label`. `tutorial.md` section 12 builds a game and a controls screen with them, and `demos/input/actions_demo.py` is a
complete one.

Constants: `actions.DEFAULT_THRESHOLD` (0.5), `actions.MAX_NAME` (64 bytes), `actions.MAX_BINDINGS` (32 per action),
`actions.MAX_MOUSE_BUTTON` (5), `actions.LISTEN_PUSH` (0.5: how far an axis must move for `listen` to hear it).

### Bindings text

How a set of actions and their bindings is written down, to keep a player's controls in a file and to set up
actions in one go. It is brightkiln's own format, in the style of the gamepad mapping text:

```text
# One action per line: its kind, its name, optional settings, then its bindings.
button jump = key space, pad south, mouse left
axis move_x (deadzone 0.2) = keys a d, pad left_x, pads dpad_left dpad_right
axis throttle = pad trigger_right
button menu_down (threshold 0.7) = pad left_y+, key down
button unused = none
button save = key ctrl+s, key super+s
button add_to_selection = mouse shift+left
```

- **Lines.** Each line is `button NAME` or `axis NAME`, optional settings in brackets, `=`, then the bindings
  separated by commas, or `none` for no bindings. Lines may also be separated by `;`. `#` starts a comment that runs
  to the end of the line (or the next `;`); blank lines are skipped; spaces around words do not matter.
- **Settings.** `(deadzone D, threshold T)`: either or both, in any order, each at most once. A deadzone is at least
  0 and less than 1 (0 if left out); a threshold is above 0 and at most 1 (0.5 if left out).
- **Bindings.** One binding names one input, or two for a pair:

| Binding | Means | Reads |
|---|---|---|
| `key K` | a key: its constant's name in lower case without `K_` (`space`, `a`, `5`, `lshift`, `return`, `kp0`, `semicolon`; every one is in `keys.md`) | 1 while held |
| `mouse M` | a mouse button: `left`, `middle`, `right`, `back`, `forward` | 1 while held |
| `pad B` | a standard pad button: `south`, `east`, `west`, `north`, `back`, `guide`, `start`, `left_stick`, `right_stick`, `left_shoulder`, `right_shoulder`, `dpad_up`, `dpad_down`, `dpad_left`, `dpad_right`, `misc1`, `paddle1` to `paddle4`, `touchpad` | 1 while held |
| `pad A` | a whole standard pad axis: `left_x`, `left_y`, `right_x`, `right_y`, `trigger_left`, `trigger_right` | the axis, -1 to 1 (triggers 0 to 1); *y* is positive down |
| `pad A+`, `pad A-` | one half of an axis: `left_y-` is the left stick pushed up | 0 to 1, how far it is pushed that way |
| `keys NEG POS` | two keys as an axis (axis actions only) | -1 for the first, +1 for the second, 0 for both or neither |
| `pads NEG POS` | two pad buttons as an axis (axis actions only) | as `keys` |
| `key MODS+K`, `mouse MODS+M` | a chord: the key or mouse button pressed while the modifiers are held, such as `key ctrl+s`, `key ctrl+shift+z`, `mouse alt+left` (see Chords below) | 1 while held |

- **Modifiers** are `ctrl`, `shift`, `alt` and `super` (Command on a Mac, the Windows key on a PC), joined with `+` in
  any order, each at most once; either side's key counts. A chord's key cannot be a modifier key itself (bind
  `key lshift` on its own for that), and pairs and pad bindings take no modifiers. Saved text writes them in the
  order ctrl, shift, alt, super.
- **Rules.** A binding listed twice in a line counts once; a pair's two inputs must differ; at most
  `actions.MAX_BINDINGS` bindings per action; a name may be listed once per text; an action that already exists must
  keep its kind.
- **Loading** (`Actions(text)`, `load`) gives each action listed exactly the kind, settings and bindings written,
  replacing its old bindings, and adds the actions that are not there yet. Actions the text does not list are left as
  they are, so a saved file from an older version of a game loads into a newer one with more actions. Loading is all
  or nothing: a text with any mistake raises `ValueError` naming the line (counted from 1, a `;` starting a new one)
  and what is wrong, such as `bindings text, line 2: "spcae" is not a key name (space, a, lshift, kp0, semicolon...)`,
  and changes nothing.
- **Saving** (`save`) writes every action in id order, one line each, with settings only where they differ from the
  defaults and bindings in the order they were added. Loading that text gives the same settings and bindings, and
  saving again gives the same text.

### How actions behave

- **Frames.** The reads (`down`, `pressed`, `released`, `value`, `vector`) answer as of the last `update`, so they do
  not change during a frame, however the events and the reads are interleaved. The actions follow events rather than
  sampling the input once a frame, so a key tapped and released between two updates reads as both pressed and
  released in the next frame (and not as down).
- **Buttons.** A button action is down while any of its bindings is active: a key, mouse button or pad button held,
  or a pad axis (or half of one) pushed at least as far as the action's threshold. Its value is 0.0 or 1.0.
- **Axes.** An axis action's value is the binding pushed furthest (bindings are not added up), then the action's
  deadzone: a value inside it reads 0 and the rest is stretched back to the full range, so 0.6 with a deadzone of 0.2
  reads 0.5. A single key or button reads 1. An axis action is also down while its value is at least the threshold
  either way, with pressed and released edges, which is handy for menus driven by a stick. `vector(x, y)` reads two
  axis actions as a direction, shortened to length 1 if longer, so diagonals are no faster.
- **Pads.** Pad bindings apply to every connected pad: a button is held if it is held on any pad, an axis reads the
  pad pushing it furthest, unless the set is limited to one pad (see Players). A pad that goes away releases its
  controls. Pads have their own deadzone already (see
  `Gamepads.set_deadzone`), which is why an action's deadzone is 0 unless set.
- **Players.** For local multiplayer, give each player their own `Actions` and set its `pad` to that player's pad id;
  feed every set every event. A set with a pad reads only that pad (the keyboard and mouse as usual, so a keyboard
  player can share a set with a pad player), and `listen` hears only that pad. If the pad goes away its controls are
  released and `pad_lost` turns `True`; the set keeps waiting for that pad, and no other pad takes its place. Pad ids
  are never reused, so a pad that comes back is a new id: assign it again (a "press a button to join" screen does
  that). The pad is not part of the bindings text, which is the player's controls, not who is holding which pad.
- **Chords.** Which bindings a key or mouse press fires is decided when it goes down, from the modifiers held then.
  Of the set's bindings on that key whose modifiers are all held, the ones needing the most modifiers win. So with
  `key ctrl+s` bound, a plain `key s` does not fire on Ctrl+S (and `key ctrl+shift+s` outranks both); but with nothing
  bound to Shift+W, a plain `key w` still fires while Shift is held, so running on Shift and walking on W work
  together. Pairs (`keys a d`) count as plain bindings of each key. A press stays as it was decided until it is let
  go: letting go of Ctrl first does not release Ctrl+S, and pressing Ctrl while S is held does not turn it into
  Ctrl+S. Modifier keys can still be bound on their own.
- **Window events.** Key and mouse button events count, from either kind of window and either loop; auto-repeated key
  presses are ignored. Losing the focus releases every key and mouse button (their release events would never come).
- **Changes.** Binding, unbinding, loading and changing a deadzone or threshold take effect at once (an action bound
  to a key that is already held reads as down) but make no pressed or released edge.
- **Listening.** `listen` hears the next *fresh* input on any device: a key or mouse button (1 to 5) or pad button
  going down, or a pad axis pushed at least `actions.LISTEN_PUSH` either way from below that mark. Inputs already held
  when listening starts do not count until they are let go and pressed again, so the key or button that chose a row
  on a controls screen is not heard. A trigger is heard as the whole axis; a stick as the half it was pushed along
  (`pad left_x-`), or as the whole axis when listening for an axis action (`listen(action)`). Listening stops at the
  first input heard; `take_listened` then gives it once. The input heard reaches no action: it fires nothing and
  counts as not held (an axis as at rest) until it is let go, so binding it at once makes no edge either. Every other
  input goes on to the actions as usual. Calling `listen` again starts over and forgets anything not yet taken. A key
  or mouse button pressed while modifiers are held is heard as a chord (`key ctrl+s`). A modifier key is held back
  and heard as a plain key (`key lshift`) when it is let go with nothing else heard since, so it can start a chord
  instead.
- **Conflicts.** `conflicts(binding)` names the actions with a binding reading any input that `binding` reads: the
  same key or button, one key or button of a pair, or an overlapping part of an axis (`pad left_x` overlaps
  `pad left_x+` and `pad left_x-`, which do not overlap each other). A chord only clashes with the same chord: `key s`
  and `key ctrl+s` never fire on the same press. It lists the action being rebound too, if it
  has the input, and does not change anything: whether to move the input, keep both or cancel is the game's choice.

### Labels

Bindings text is for saving; `actions.label` and `Actions.labels` give what to show a player. A pad is shown as the
kind of pad it is (`PadInfo.kind`; for a game with one player, the first connected pad's kind is the usual choice),
because the bottom face button is "A" on an Xbox pad, "Cross" on a PlayStation pad and "B" on a Nintendo one:

| Bindings text | `"unknown"` | `"xbox"` | `"playstation"` | `"nintendo"` |
|---|---|---|---|---|
| `key space`, `key pageup`, `key f2` | Space, Page Up, F2 | same | same | same |
| `mouse left` | Mouse Left | same | same | same |
| `pad south`, `pad east` | South Button, East Button | A, B | Cross, Circle | B, A |
| `pad left_shoulder`, `pad start` | Left Shoulder, Start | LB, Menu | L1, Options | L, + |
| `pad dpad_up` | D-pad Up | same | same | same |
| `pad left_x`, `pad left_x-`, `pad left_y-` | Left Stick X, Left Stick ←, Left Stick ↑ | same | same | same |
| `pad trigger_right` | Right Trigger | RT | R2 | ZR |
| `keys a d`, `pads dpad_left dpad_right` | A / D, D-pad Left / D-pad Right | same | same | same |
| `key ctrl+s`, `mouse shift+left`, `key super+w` | Ctrl+S, Shift+Mouse Left, Cmd+W on macOS and Super+W elsewhere | same | same | same |

Labels are UTF-8 (arrows and the Nintendo "−"); the built-in font (`Font.builtin()`) has those characters.
Labels do not read back as bindings.

### actions.Actions(text=None)

An empty set of actions, or the actions `text` describes (as `load`). It holds a native object, freed when collected or
at once by `close()` or a `with` block. Usable from any thread: each call locks it.

### Actions.add_button(name)

Add a button action with no bindings; returns its id. Names are letters, digits, `_`, `-` and `.`, and unique.

### Actions.add_axis(name)

Add an axis action with no bindings; returns its id.

### Actions.id(name)

The id of the action called `name`, or `None`.

### Actions.names()

Every action's name, in id order. `len(actions)` is how many there are.

### Actions.name(action)

An action's name.

### Actions.kind(action)

`"button"` or `"axis"`.

### Actions.handle(event)

Take an event into account: an `Event` (keys, mouse buttons and focus loss count) or a `gamepad.PadEvent`.

### Actions.update()

Start a new frame: the reads answer for the events handled so far until the next call.

### Actions.down(action)

Is the action held?

### Actions.pressed(action)

Did it go down since the update before (even if released again since)?

### Actions.released(action)

Did it go up since the update before (even if pressed again since)?

### Actions.value(action)

-1 to 1 for an axis, 0.0 or 1.0 for a button.

### Actions.vector(x, y)

Two axis actions as a direction `(x, y)`, shortened to length 1 if longer.

### Actions.pad

The one pad this set reads (a pad id from `Gamepads`), or `None` for every pad (the default). Settable, for local
multiplayer (see Players above); setting it makes no pressed or released edge. Raises `ValueError` for anything but
a pad id or `None`.

```python
from brightkiln import actions, gamepad

with gamepad.Gamepads(virtual_only=True) as pads:
    players = [actions.Actions("button jump = pad south, key space") for _ in range(2)]
    pads.add_virtual()
    pads.add_virtual()
    joined = [e.pad for e in pads.update()]   # the pads' added events, in order
    for p, pad in zip(players, joined):
        p.pad = pad
    assert [p.pad for p in players] == joined
```

### Actions.pad_lost

Has the pad given to `pad` gone away (its removal handled) since it was set? A game can show "reconnect your
controller" and assign the pad again once one joins.

### Actions.bind(action, binding)

Add a binding (bindings text). Adding one the action has does nothing; pairs only suit axis actions.

### Actions.unbind(action, binding)

Remove a binding; returns whether the action had it.

### Actions.clear_bindings(action)

Remove all of an action's bindings.

### Actions.bindings(action)

The action's bindings as bindings text, in the order they were added.

### Actions.labels(action, kind="unknown")

The action's bindings as `actions.label` shows them.

### Actions.deadzone(action)

The action's deadzone (0 unless set).

### Actions.set_deadzone(action, deadzone)

At least 0 and less than 1: axis values inside it read 0, the rest is stretched back to the full range.

### Actions.threshold(action)

How far an axis must be pushed to count as down (0.5 unless set).

### Actions.set_threshold(action, threshold)

Above 0 and at most 1.

### Actions.save()

Every action and its bindings as bindings text, in id order (settings only where not default).

### Actions.load(text)

Read bindings text: each action listed gets exactly the kind, settings and bindings given (added if missing); unlisted
actions are left alone. If the text is wrong, `ValueError` names the line and nothing changes.

### Actions.conflicts(binding)

The names of the actions with a binding reading any input `binding` reads (one key of a pair, an overlapping half of
an axis), for a controls screen to warn about or undo a clash.

### Actions.listen(action=None)

Listen for the next fresh input (a key, mouse button or pad button going down, or a pad axis pushed past
`actions.LISTEN_PUSH`; anything already held does not count). A stick is heard as the half pushed along, or as the
whole axis when `action` is an axis action; a trigger whole. The input heard fires nothing and is held back until let
go, so binding it at once makes no edge.

### Actions.listening

Is `listen` still waiting?

### Actions.cancel_listen()

Stop listening (an input heard and not taken is dropped).

### Actions.take_listened()

What `listen` heard, as bindings text (once), or `None`.

### Actions.close()

Free the native object now; later uses raise `BrightkilnError`.

### actions.label(binding, kind="unknown")

How to show a binding to a player: `"Space"`, `"Page Up"`, `"Mouse Left"`, `"Left Stick ←"`, `"Right Trigger"`,
`"A / D"`. With `kind` (`"xbox"`, `"playstation"`, `"nintendo"`: a `PadInfo.kind`), pad buttons and triggers as that
pad prints them (`"A"`, `"Cross"`, `"RT"`, `"L2"`); `"unknown"` names them by position (`"South Button"`). Labels are
for showing only: save the bindings text.

### actions.live_handles()

How many native actions objects are alive (for finding leaks).

## collide

```python no-run
from brightkiln import collide
```

2D collision: shapes, contacts, raycasts, swept casts, a spatial grid and move-and-slide, a thin layer over the C
collision API (`bk_collide_*`). Coordinates are screen coordinates with y down (32-bit floats); points and vectors
are `(x, y)` tuples; angles are degrees, clockwise on screen. Every shape includes its edge, so shapes that only touch
overlap with depth 0. Shapes never change (`translated` returns a new one) and compare with `==`. Bad input (a NaN, a
negative radius, a polygon that is not strictly convex) raises `ValueError`. Results are bit-identical for the same
inputs on the same machine.

```python
from brightkiln import collide

world = collide.SpatialGrid(64)
floor = world.insert(collide.Rect(0, 400, 800, 40))
player = collide.Circle((100, 300), 16)
moved = world.move_and_slide(player, (30, 200))
player = player.translated(moved.delta)
assert moved.on_floor and moved.hits[0].id == floor
vx, vy = moved.clip((30, 200))        # (30, 0): no falling speed builds up while standing
```

### collide.ALL_LAYERS

`0xFFFFFFFF`: every layer; the mask every shape starts with, and the default `mask=` of queries.

### collide.DEFAULT_LAYER

`1`: the layer every shape starts on.

### collide.MAX_POLYGON_POINTS

The most points a polygon can have: 8.

### collide.Shape

The shapes below share these methods. `Shape` itself cannot be made.

### Shape.collide(other)

How this shape and `other` overlap, as a `Contact` with the normal from this shape toward `other`, or None. The depth
is the least distance that separates them: move `other` by `normal * depth` (or this shape by the opposite) and they
only touch. Shapes that touch give depth 0. When the centers coincide and no direction is better, the normal is
`(0, 1)`. A segment has no inside, so another shape crossing it is pushed out to the nearer side.

```python
from brightkiln import collide

k = collide.Rect(0, 0, 10, 10).collide(collide.Rect(8, 2, 10, 4))
assert k.normal == (1.0, 0.0) and k.depth == 2.0 and len(k.points) == 2   # two edges lying against each other
```

### Shape.overlaps(other)

Whether the two overlap (touching counts): the same answer as `collide(other) is not None`.

### Shape.raycast(from_, to)

The first `RayHit` where the segment from `from_` to `to` meets the shape, or None. A cast starting inside hits at
once (`t` 0, the point `from_`) with `inside` set and a zero normal. A cast of zero length is a point test. Rays
graze: a ray along a shape's edge hits it.

### Shape.cast(motion, other)

Sweeps this shape by `motion` against `other` (which stays put): the first `CastHit`, or None. `t` is the fraction of
`motion` it can travel before touching, so `translated((mx * t, my * t))` puts it against `other`; keep a small gap
back if you go on to move it again. Shapes already overlapping hit at once (`t` 0, `start_overlap` set) only when the
motion goes deeper, so a shape resting on a floor can slide along or leave it; a zero motion never hits. To move
something fast without passing through thin things, cast first and move by the part before the hit.

```python
from brightkiln import collide

bullet, wall = collide.Circle((0, 0), 2), collide.Rect(50, -10, 1, 20)
h = bullet.cast((100, 0), wall)
assert abs(h.t - 0.48) < 1e-6 and h.normal == (-1.0, 0.0) and not h.start_overlap
```

### Shape.contains_point(p)

Whether `p` is inside the shape or on its edge.

### Shape.aabb()

The smallest `Rect` holding the shape.

### Shape.translated(d)

The shape moved by `d`, as a new shape of the same kind.

### Shape.center

A rect's or circle's center, a segment's midpoint, a polygon's centroid.

### collide.Rect(x, y, w, h)

An axis-aligned rectangle with its top left at `(x, y)`; a negative size goes the other way.

### Rect.x

The left edge.

### Rect.y

The top edge.

### Rect.w

The width (right edge minus left edge, in 32-bit floats).

### Rect.h

The height.

### Rect.min

The top left corner.

### Rect.max

The bottom right corner.

### collide.Circle(center, radius)

A circle; the radius must not be negative.

### Circle.radius

The radius (the center is `Shape.center`).

### collide.Segment(a, b)

A line segment from `a` to `b`, with no thickness.

### Segment.a

The start.

### Segment.b

The end.

### collide.Polygon(points)

A strictly convex polygon through 3 to 8 points, given either way round and kept clockwise on screen.

### Polygon.points

The corners, clockwise on screen.

### Polygon.rotated_rect(center, size, degrees)

A `size` (`(w, h)`) rectangle around `center`, turned `degrees` clockwise.

### Polygon.regular(center, radius, sides, degrees=0.0)

A regular polygon of 3 to 8 `sides` on a circle of `radius`, the first corner straight up, turned `degrees` clockwise.

### collide.Contact

How two shapes meet: `normal` (unit, from the first shape toward the second), `depth` (0 when touching) and `points`
(one contact point, or two when edges lie against each other; each halfway through the overlap). Read-only;
contacts compare with `==`.

### collide.RayHit

A raycast hit: `t` (0 to 1 along the cast), `point` (`from_` moved `t` of the way to `to`), `normal` (unit, the
surface's, facing back toward the cast; `(0, 0)` when inside) and `inside` (the cast started inside the shape).
Read-only; compares with `==`.

### collide.CastHit

A swept cast hit: `t` (0 to 1 along the motion), `point` (where they first touch), `normal` (unit, the other
shape's surface there, facing the mover: a floor's is `(0, -1)`) and `start_overlap` (they already overlapped and
the motion went deeper; `t` is then 0). Read-only; compares with `==`.

### collide.SpatialGrid(cell_size)

Shapes in a sparse grid of square cells (about the size of a typical shape works well). Each shape gets an id, an
int counting up from 1 and never reused, even after `clear`, and holds a number of yours (`data`, 0 to `2**64 - 1`).
Calls about an id the grid does not hold answer None or False. Queries, casts and slides take `ignore`, one id to pass
through (0 ignores nothing). Every list comes back sorted by id. It holds a native object, freed when collected or at
once by `close()` or a `with` block; usable from any thread. `len(grid)`, `id in grid` and `for id in grid` work.

### SpatialGrid.insert(shape, data=0)

Adds `shape`; returns its new id.

### SpatialGrid.set_shape(id, shape)

Replaces a shape; False if there is no such shape.

### SpatialGrid.translate(id, d)

Moves a shape by `d`; False if there is no such shape.

### SpatialGrid.remove(id)

Takes a shape out and returns it, or None.

### SpatialGrid.get(id)

The shape with that id, or None.

### SpatialGrid.user_data(id)

The shape's number, or None.

### SpatialGrid.set_user_data(id, data)

Changes the shape's number; False if there is no such shape.

### SpatialGrid.ids()

Every id, in order.

### SpatialGrid.clear()

Removes every shape.

### SpatialGrid.cell_size

The cell width.

### SpatialGrid.query_aabb(rect)

The ids of the shapes whose bounding rectangles overlap `rect` (a `Rect` or `(x, y, w, h)`), touching included; the
shapes themselves may not reach the rectangle. A quick first pass, for example for what to draw on screen.

### SpatialGrid.set_layers(id, layer, mask)

Puts the shape on the layers `layer` (a bit set, usually one bit) and makes it collide only with shapes on a layer in
`mask`; False if there is no such shape. New shapes are on `DEFAULT_LAYER` with mask `ALL_LAYERS`. `pairs` and
`contacts` list two shapes only when each one's mask holds a layer of the other; queries, casts and slides take a
`mask=` and apply `ignore`'s own mask too.

```python
from brightkiln import collide

PLAYER, BULLET, PICKUP = 1, 2, 4
with collide.SpatialGrid(64) as world:
    me = world.insert(collide.Circle((0, 0), 8))
    coin = world.insert(collide.Circle((4, 0), 4))
    world.set_layers(coin, PICKUP, PLAYER)
    world.set_layers(me, PLAYER, collide.ALL_LAYERS & ~BULLET)
    assert world.layers(coin) == (PICKUP, PLAYER) and world.pairs() == [(me, coin)]
    assert world.query_point((4, 0), mask=BULLET) == []
    assert world.query_point((4, 0), ignore=me) == [coin]
```

### SpatialGrid.layers(id)

The shape's `(layer, mask)`, or None if there is no such shape.

### SpatialGrid.query_shape(shape, ignore=0, mask=ALL_LAYERS)

The ids of the shapes overlapping `shape` (touching counts), other than `ignore`, on a layer in `mask` (and in
`ignore`'s own mask, so asking as a shape follows its layers). `shape` need not be in the grid:
use it for triggers and pick-ups.

### SpatialGrid.query_point(p, ignore=0, mask=ALL_LAYERS)

The ids of the shapes holding `p`, filtered as for `query_shape`.

### SpatialGrid.pairs()

Every overlapping pair as `(a, b)`, `a < b`, sorted; only pairs whose layers match (each one's mask holds a layer
of the other).

### SpatialGrid.contacts()

Every overlapping pair as `(a, b, Contact)`, the normal from `a` to `b`.

### SpatialGrid.raycast(from_, to, ignore=0, mask=ALL_LAYERS)

The first shape the segment meets, filtered as for `query_shape`, as `(id, RayHit)` (a tie goes to the smaller id), or None.
A ray starting inside a shape hits it at once.

### SpatialGrid.cast(shape, motion, ignore=0, mask=ALL_LAYERS)

The first shape (filtered as for `query_shape`) that `shape` meets when moved by `motion`, as `(id, CastHit)` (a tie goes to the
smaller id), or None; the rules of `Shape.cast` apply to each. `shape` need not be in the grid.

### SpatialGrid.move_and_slide(shape, motion, *, up=(0.0, -1.0), max_iterations=4, skin=0.01, floor_max_angle=45.0, ignore=0, mask=ALL_LAYERS)

Moves `shape` (a character) by `motion`: it stops `skin` short of what it meets and slides along it, at most
`max_iterations` sweeps, after first being pushed out of anything it starts in. A hit is floor when its normal is
within `floor_max_angle` degrees of `up`, ceiling within that of the opposite, and wall otherwise. Returns a
`SlideResult`. The grid is not changed: move the character's own shape yourself (and pass its id as `ignore`;
only shapes `mask` and its own mask let through count).
Call it every frame, even with a zero motion, so that something moving into the character pushes it out. `up` sets
which way is up (a zero `up` means `(0, -1)`); for a game seen from above, ignore the floor flags and treat every hit
as a wall. Raises `ValueError` for a bad motion or option.

```python
from brightkiln import collide

with collide.SpatialGrid(64) as world:
    world.insert(collide.Rect(0, 100, 200, 10))
    r = world.move_and_slide(collide.Rect(10, 50, 10, 10), (30, 60))
    assert r.on_floor and r.floor_normal == (0.0, -1.0) and 94.98 < r.position[1] < 95  # a skin above the floor
    assert r.position[0] == 45.0                 # slid the rest of the way along the floor
```

### SpatialGrid.close()

Frees the native object now; closing twice is harmless.

### collide.SlideResult

What a slide did: `position` (the moved shape's center), `delta`, `hits` (`SlideHit`s with `id`, `normal` and
`point`, in order), `on_floor`, `on_wall`, `on_ceiling` and `floor_normal` (or None).

### collide.SlideHit

One thing a slide ran into: `id`, `normal` (facing the moving shape) and `point`.

### SlideResult.clip(velocity)

`velocity` with the parts pushing into what was hit taken out: no falling speed builds up while standing, and a jump
stops at a ceiling.

### collide.World(cell_size, gravity=(0, 980), step=1/60, max_substeps=8, iterations=8, bounce_threshold=20)

Rigid bodies (no rotation) in a `SpatialGrid` of `cell_size`, stepped at a fixed rate. A body is `"static"` (level
geometry: never moves), `"kinematic"` (moves only by the velocity you give it; pushes dynamic bodies and is not
pushed back: moving platforms, characters) or `"dynamic"` (falls, bounces and is pushed). Bodies are `Body` objects;
each has an id (an int from 1 up, never reused, even after `clear`), which is also its shape's id in the world's grid,
and its `position` is its shape's center. Coordinates are the screen's, y down, so the default gravity pulls down.

Each fixed step: gravity and forces change dynamic velocities; overlapping pairs become contacts (skipped when both
bodies are static, or neither is dynamic and neither is a sensor, or their layers and masks keep them apart, as in
`SpatialGrid.set_layers`); a solver of `iterations` passes stops them pushing into each other, bounces them by the
larger restitution of the two (when they close faster than `bounce_threshold`), and rubs them with friction (the
square root of the product of the two); then every body moves by its velocity and what still overlaps is pushed
apart. A sensor's contacts are reported and push nothing. The same calls in the same order give bit-identical results
on the same machine.

It holds a native object, freed when collected or at once by `close()` or a `with` block; usable from any thread.
`len(world)`, `body in world` (a `Body` or an id) and `for body in world` (in id order) work. A bad argument raises
`ValueError`.

```python
from brightkiln import collide

with collide.World(64) as world:
    world.add(collide.Rect(0, 400, 640, 40), "static")
    ball = world.add(collide.Circle((320, 100), 10), restitution=0.5)
    for _ in range(240):                       # four seconds of fixed steps
        world.step(1 / 60)
    x, y = ball.position
    assert abs(y - 390) < 0.5 and abs(ball.velocity[1]) < 1   # bounced, then came to rest on the floor
```

### World.add(shape, kind="dynamic", *, velocity=(0, 0), mass=0, density=1, restitution=0, friction=0.5, gravity_scale=1, layer=DEFAULT_LAYER, mask=ALL_LAYERS, sensor=False, data=0)

Adds a body of `shape` and returns its `Body`. `kind` is `"static"`, `"kinematic"` or `"dynamic"`. A dynamic body's
`mass` of 0 means `density` times the shape's area (a dynamic `Segment` has no area, so it needs a mass); static and
kinematic bodies have no mass. `restitution` is bounciness from 0 to 1, `friction` 0 for ice; `layer` and `mask`
work as in `SpatialGrid.set_layers`; a `sensor` reports overlaps and pushes nothing; `data` is a number of yours (0
to `2**64 - 1`). A negative or non-finite number raises `ValueError`.

### World.body(id)

The `Body` with id `id`, or None if the world holds no such body.

### World.bodies()

Every `Body`, in id order.

### World.remove(body)

Takes `body` (a `Body` or an id) out of the world and returns its shape, or None if there was no such body. No end
event is reported for the contacts it had.

### World.clear()

Removes every body. Ids keep counting up, so an old id never names a new body.

### World.step(dt)

Adds `dt` seconds of frame time and runs as many fixed steps as the saved-up time allows, at most `max_substeps` (the
time beyond that is dropped, so a long stall does not freeze the game catching up). Returns how many ran. Forces from
`Body.apply_force` act through those steps and are then cleared. A negative `dt` adds nothing.

### World.step_once()

Runs exactly one fixed step, leaving the saved-up time alone: for a game that runs its own fixed-step loop.

### World.alpha

How far the saved-up time is into the next fixed step, 0 to 1. Draw a body at `previous + (current - previous) *
alpha` for smooth motion when the frame rate and the step rate differ.

### World.contacts()

What was touching in the last fixed step, as `BodyContact`s sorted by id (sensor overlaps included).

### World.events()

The pairs that started or stopped touching during the last `step` (all its fixed steps) or `step_once`, as
`ContactEvent`s in the order they happened, each fixed step's sorted by id.

### World.gravity

Gravity as `(x, y)`, in units per second squared (default `(0, 980)`: down). Settable.

### World.fixed_step

Seconds per fixed step (default 1/60, above 0). Settable.

### World.max_substeps

The most fixed steps one `step` call runs (default 8; 0 counts as 1). Settable.

### World.iterations

Solver passes per fixed step (default 8; 0 counts as 1): more makes stacks stiffer. Settable.

### World.bounce_threshold

The closing speed below which bodies do not bounce (default 20 units per second), so resting bodies stay at rest.
Settable.

### World.raycast(from_, to, ignore=None, mask=ALL_LAYERS)

The first body that the segment from `from_` to `to` meets, as `(Body, RayHit)`, or None. `ignore` (a `Body` or an
id) is passed through; only bodies on a layer in `mask` (and in `ignore`'s own mask) are looked at.

### World.cast(shape, motion, ignore=None, mask=ALL_LAYERS)

The first body that `shape` moved by `motion` meets, as `(Body, CastHit)`, or None; `ignore` and `mask` as for
`raycast`. A fast bullet cast this way never skips through a thin wall.

### World.query_shape(shape, ignore=None, mask=ALL_LAYERS)

The bodies overlapping `shape` (touching counts), in id order; `ignore` and `mask` as for `raycast`.

### World.query_point(p, ignore=None, mask=ALL_LAYERS)

The bodies holding the point `p` (edges count), in id order; `ignore` and `mask` as for `raycast`.

### World.move_and_slide(body, motion, *, up=(0, -1), max_iterations=4, skin=0.01, floor_max_angle=45, mask=ALL_LAYERS)

Works out how `body` would move by `motion`, as `SpatialGrid.move_and_slide` does: it passes through itself, and only
bodies on a layer in `mask` and in its own mask stop it. Returns a `SlideResult` whose hits' ids are body ids. The
body is not moved: set its `position`, and give a kinematic character the velocity of that move for the step, so the
dynamic bodies it walks into are pushed (the collision demo shows the whole pattern).

### World.close()

Frees the native world now; its bodies are gone and later uses raise `BrightkilnError`. Closing twice is harmless.

### World.live_handles()

How many native worlds are open (for finding leaks). A static method.

### collide.Body

A body in a `World`, made by `World.add` (or `World.body`). Two `Body` objects for the same id in the same world are
equal. Once the body is removed, reading or setting anything raises `ValueError` (`alive` says which).

### Body.id

The body's id in its world (also its shape's id in the world's grid).

### Body.world

The `World` the body is in.

### Body.alive

False once the body has been removed, or its world cleared or closed.

### Body.kind

`"static"`, `"kinematic"` or `"dynamic"`.

### Body.position

The center of the body's shape as `(x, y)`. Setting it teleports the body; its velocity is kept.

### Body.velocity

The velocity as `(x, y)`, in units per second. A kinematic body moves by it each fixed step; a static body's is
always `(0, 0)` and setting it raises `ValueError`.

### Body.shape

The body's shape where it is now. Setting it changes the body's size or outline (a dynamic body's mass is kept).

### Body.mass

A dynamic body's mass; 0 for static and kinematic bodies. Only a dynamic body's can be set, to a number above 0
(otherwise `ValueError`).

### Body.restitution

Bounciness, 0 (none) to 1 (keeps its speed). Of two bodies meeting, the larger counts. Settable.

### Body.friction

Friction, 0 for ice. Two bodies meeting use the square root of the product of theirs. Settable.

### Body.gravity_scale

How much of the world's gravity the body feels (1 at first, 0 for none; not negative). Settable.

### Body.sensor

True if the body only reports overlaps (in `World.contacts` and `World.events`) and pushes nothing: pickups,
triggers, damage zones. Settable.

### Body.data

A number of yours, 0 to `2**64 - 1`: what kind of thing the body is, or an index into your own list. Settable.

### Body.set_layers(layer, mask)

Puts the body on the layers `layer` and lets it meet only bodies on a layer in `mask` (see `SpatialGrid.set_layers`).

### Body.layers()

The body's `(layer, mask)`.

### Body.apply_impulse(impulse)

Changes a dynamic body's velocity by `impulse / mass` at once (a hit, a jump); False if the body is not dynamic.

### Body.apply_force(force)

Pushes a dynamic body with `force` through the fixed steps of the next `World.step` that runs any, then the force is
cleared (a thruster, wind: call it every frame); False if the body is not dynamic.

### Body.remove()

Takes the body out of its world and returns its shape (None if it was gone already).

### collide.BodyContact

Two bodies touching in the last fixed step (`World.contacts`): `a` and `b` (`Body`s, `a.id < b.id`), the `contact`
(a `Contact` whose normal points from `a` to `b`: a floor `a` under a crate `b` gives `(0, -1)`), `sensor` (True when
one of them is a sensor, so nothing was pushed), and the `normal_impulse` and `tangent_impulse` the solver used in that
step (how hard they pressed and rubbed: a landing's impulse is large, resting weight's small).

### collide.ContactEvent

Bodies `a` and `b` (`a.id < b.id`) started touching (`begin` True) or stopped (`begin` False), from `World.events`.
Events compare equal by their bodies and `begin`.

### collide.live_handles()

How many native grids are alive (for finding leaks); `World.live_handles()` counts worlds.

## camera

`brightkiln.camera` is a centre-based 2D camera: world point `center` shows at the middle of a screen `viewport`,
with `zoom` screen pixels per world unit (no rotation). It keeps the view inside optional world `bounds`, follows a
target with a dead zone and a follow speed, zooms about a screen point, and shakes with seeded noise. World points are
`(x, y)` float tuples (stored as 32-bit floats), screen coordinates have y down like the world, and world rectangles
come back as `collide.Rect` (pass a `collide.Rect` or an `(x, y, width, height)` sequence). Bad values (a NaN or
infinity, a value beyond the library's coordinate range, a negative dead zone, speed or shake value, a zoom of 0 or
less) raise `ValueError` and change nothing.

A frame through a camera goes like this: tell it where the target is and let time pass (once per fixed step), clip to
its viewport, then draw tile layers with `draw_tiles` and sprites with `place`.

```python
import brightkiln as bk
from brightkiln import camera

with camera.Camera((0, 0, 320, 180)) as cam:
    cam.bounds = (0, 0, 1000, 400)               # the level: the view never leaves it
    cam.dead_zone = (48, 32)
    cam.follow_speed = 8
    player = (500, 200)
    cam.center = player                          # start on the player at once
    for _ in range(10):                          # each fixed step
        cam.follow(player)
        cam.update(1 / 60)
    assert cam.center == (500.0, 200.0)
    assert cam.world_to_screen((500, 200)) == (160.0, 90.0)

    screen = bk.Surface((320, 180))
    screen.set_clip(cam.viewport)                # nothing drawn through the camera spills outside it
    sprite = bk.Surface((16, 16))
    placed = cam.place(sprite, player, pivot="center")
    if placed:                                   # None when it is off screen
        dest, options = placed
        screen.blit(sprite, dest, **options)
```

### camera.Camera(viewport)

A camera drawing into the screen rectangle `viewport` (x, y, width, height ints, width and height above 0; also the
clip to use). It starts at zoom 1 showing world point (width / 2, height / 2) at the viewport's middle, so world and
viewport agree, with no bounds, pixel snapping on, no target, a dead zone of (0, 0), a follow speed of 0 and shake
seed 0. Use it as a context manager or `close` it to free it at once; `ValueError` for a bad viewport.

### Camera.viewport

The screen rectangle it draws into, as (x, y, width, height) ints; settable. Changing it keeps the centre on its world
point (and the bounds apply again). Pass it to `set_clip` before drawing through the camera.

### Camera.center

The world point at the viewport's middle (before shake). Setting it keeps the view inside the bounds, so the centre
read back may differ from the one set.

### Camera.scroll(delta)

Moves the camera by `delta` (dx, dy) world units, kept inside the bounds.

### Camera.zoom

Screen pixels per world unit, above 0; values outside 1/1024..1024 are clamped. Setting it keeps the centre.

### Camera.zoom_about(screen, zoom)

Sets the zoom keeping the world point under screen point `screen` where it is, as far as the bounds allow: pass the
mouse position to zoom toward the mouse.

```python
from brightkiln import camera

with camera.Camera((0, 0, 400, 300)) as cam:
    under = cam.screen_to_world((50, 40))
    cam.zoom_about((50, 40), 2.5)
    assert cam.screen_to_world((50, 40)) == under
```

### Camera.bounds

A `collide.Rect` the view is kept inside, or None (the default). Where the bounds are smaller than the view on an
axis, the view is centred on them. Set a `collide.Rect`, an (x, y, width, height) sequence or None;
`TileLayer.world_bounds` is a ready-made value.

### Camera.pixel_snap

Whether the drawing origin is rounded to whole pixels (default True). Snapping never reveals anything outside the
bounds; it keeps scrolled pixel art crisp. Turn it off for smooth sub-pixel motion of smooth-shaded art.

### Camera.origin

The screen point world (0, 0) lands on now, shake included and rounded when snapping:
`world_to_screen(p)` is `origin + p * zoom`.

### Camera.world_to_screen(p)

The screen point where world point `p` shows.

### Camera.screen_to_world(s)

The world point shown at screen point `s`, for example under the mouse. The reverse of `world_to_screen`.

### Camera.visible_world

The world rectangle (a `collide.Rect`) the viewport shows now, shake included: draw only what overlaps it.
`TileLayer.cells_in(cam.visible_world)` gives the cells on screen.

### Camera.world_rect_to_screen(rect)

The screen rectangle (x, y, width, height ints) covering world rectangle `rect`, each edge rounded on its own, so
rectangles sharing an edge in the world share it on screen at any zoom. Use it to draw boxes, outlines and debug
rectangles through the camera.

### Camera.place(image, pos, *, area=None, scale=None, angle=None, flip=None, pivot=None, alpha=None, tint=None, blend=None)

How to draw `image` (a Surface, a gpu.Image, or a (width, height) pair) at world point `pos` with `blit`'s keywords:
`(dest, options)` for `target.blit(image, dest, **options)`. The pivot lands on `pos`, and the zoom is multiplied
into the scale; `tint` and `blend` come back in the options when set. Returns None when no part of it can show in the viewport (or `area` misses the image), so the blit can
be skipped. The test is conservative: a sprite just off screen may still be placed, but nothing visible is ever
culled.

### Camera.target

The world point being followed, or None.

### Camera.follow(target)

Follow world point `target` from the next `update` on. Call it again whenever the target moves, normally every step.

### Camera.unfollow()

Stop following; the camera stays where it is.

### Camera.dead_zone

The (width, height), in world units, of a rectangle around the centre the target can move in without the camera
moving; not negative. Default (0, 0): the camera keeps the target at the centre.

### Camera.follow_speed

How fast the camera catches up, not negative. Each `update` moves it `follow_speed * dt` of the way (at most all of
it) toward keeping the target inside the dead zone, never overshooting; 0 (the default) catches up at once.

```python
from brightkiln import camera

with camera.Camera((0, 0, 200, 100)) as cam:
    cam.center = (0, 0)
    cam.follow_speed = 2
    cam.follow((100, 0))
    cam.update(0.25)                             # 2 * 0.25: half the way
    assert cam.center == (50.0, 0.0)
```

### Camera.shake(amplitude, duration, frequency=20.0)

Shakes the view by up to `amplitude` pixels for `duration` seconds at `frequency` wobbles per second (all not
negative), fading with the square of the time left. A shake weaker than the one running now is ignored; a stronger one
replaces it. An amplitude or duration of 0 does nothing.

### Camera.stop_shake()

Stops shaking at once.

### Camera.is_shaking

True while a shake runs.

### Camera.shake_seed

The shake's seed (an int 0 to `2**32 - 1`, default 0). The shake is noise from the seed, not the clock: the same seed
and the same calls give the same shake.

### Camera.shake_offset

The shake's screen offset now, in pixels (not rounded; `origin` rounds it when snapping). (0, 0) when not shaking.

### Camera.update(dt)

Moves time on by `dt` seconds: follows the target and runs the shake. A negative or non-finite `dt` does nothing.
Call it once per fixed step, after `follow`.

### Camera.parallax(fx, fy, into=None)

A camera for a parallax layer that scrolls `fx` times as fast as this one across and `fy` times as fast down: 0
stays put (a sky), between 0 and 1 is behind (distant hills), 1 is this camera, above 1 is in front. It looks at
this camera's centre (after its bounds) times the factors, so the layers line up at world (0, 0); move a layer with
its `offset` to line it up elsewhere. It keeps the viewport, zoom, pixel snapping and the current shake, and has no
bounds or target. Draw that layer (`draw_tiles`) and place its sprites (`place`) through it, and make it again each
frame after `update`. With both factors 1 and pixel snapping on it draws exactly like this camera.

Pass a `Camera` as `into` to fill that one in (and get it back) instead of making a new camera each frame.
`ValueError` for a factor that is negative or not finite.

```python
from brightkiln import camera

with camera.Camera((0, 0, 320, 180)) as cam, camera.Camera((0, 0, 1, 1)) as far:
    cam.center = (400, 90)
    cam.parallax(0.5, 1.0, into=far)
    assert far.center == (200, 90)
    cam.scroll((20, 0))
    cam.parallax(0.5, 1.0, into=far)
    assert far.center == (210, 90)          # half as far
    assert cam.parallax(0, 0).center == (0, 0)
```

### Camera.close()

Frees the native object now (later uses raise `BrightkilnError`); closing twice is harmless.

### camera.live_handles()

How many native cameras are alive (for finding leaks).

## tiles

`brightkiln.tiles` holds grids of tile ids drawn through a `camera.Camera` with `Surface.draw_tiles` or
`Canvas.draw_tiles`. Only the cells the camera can see are drawn, inside its viewport and the target's clip. Each
frame is stretched to fill its cell, and neighbouring cells share their screen edges, so there are no seams at any
zoom. Both renderers draw the same pixels (exactly for opaque tiles, within 2 per channel where they blend).

Id 0 is an empty cell and id n shows frame n - 1 of a `TileSet`'s sheet. The top three bits flip or turn the tile:

| Constant | Bit | Meaning |
|---|---|---|
| `tiles.FLIP_X` | 31 | mirror left to right |
| `tiles.FLIP_Y` | 30 | mirror top to bottom |
| `tiles.DIAG` | 29 | mirror across the main diagonal, applied before the two flips |

A quarter turn clockwise is `DIAG | FLIP_X`, a half turn `FLIP_X | FLIP_Y` and a quarter turn anticlockwise
`DIAG | FLIP_Y`. `tiles.FRAME_MASK` keeps an id's frame bits (`id & FRAME_MASK` is the frame plus 1), and
`tiles.MAX_CELLS` (`2**24`) is the most cells a layer can have.

```python
import brightkiln as bk
from brightkiln import camera, tiles

layer = tiles.TileLayer.from_text("""brightkiln tiles 1
size 3 2
tile 16 16
rows
1 2 2x
. . 1d
""")
sheet_image = bk.Surface((32, 16))
tileset = tiles.TileSet(sheet_image, (16, 16))
cam = camera.Camera((0, 0, 48, 32))
screen = bk.Surface((48, 32))
screen.draw_tiles(layer, tileset, cam)
assert layer.get(2, 0) == tiles.tile_id(1, flip_x=True)
assert tiles.tile_frame(layer.get(2, 1)) == 0
```

### Tile layer text

`TileLayer.to_text`, `from_text`, `save` and `load` use a small line-based text format:

```text
brightkiln tiles 1     # the format and its version: always the first line
size 4 2               # cells across and down
tile 16 16             # a cell's width and height in world units
offset 0 -32           # optional: the layer's top-left corner (default 0 0)
opacity 200            # optional: 0 to 255 (default 255)
visible 1              # optional: 0 or 1 (default 1)
rows                   # then exactly H lines of W cells
. 1  2  2x
3 3 3d 3xyd
```

A cell is `.` (empty) or an id without its flag bits (frame + 1), followed by any of the letters `x` (`FLIP_X`), `y`
(`FLIP_Y`) and `d` (`DIAG`) in that order. Cells are separated by spaces or tabs. `#` starts a comment, and blank
lines are skipped. The reader is strict: an unknown line, a missing `size` or `tile`, a row with the wrong number of
cells, too few rows, an unknown or repeated letter, or an id too big raises `TileParseError` with the line number.
`to_text` writes a canonical form that reads back to an equal layer.

```python
from brightkiln import tiles

layer = tiles.TileLayer.from_text("""brightkiln tiles 1
size 4 2
tile 16 16
offset 0 -32
opacity 200
rows
. 1  2  2x
3 3 3d 3xyd
""")
assert layer.offset == (0.0, -32.0) and layer.opacity == 200
assert layer.get(3, 1) == 3 | tiles.FLIP_X | tiles.FLIP_Y | tiles.DIAG
again = tiles.TileLayer.from_text(layer.to_text())
assert again.tiles() == layer.tiles() and again.offset == layer.offset
```

### tiles.FLIP_X

The id bit that mirrors a tile left to right.

### tiles.FLIP_Y

The id bit that mirrors a tile top to bottom.

### tiles.DIAG

The id bit that mirrors a tile across its main diagonal, before the flips; with them it makes quarter turns.

### tiles.FRAME_MASK

The bits of an id that number the frame: `id & FRAME_MASK` is 0 for an empty cell, else the frame plus 1.

### tiles.MAX_CELLS

The most cells a layer can have, `2**24`.

### tiles.tile_id(frame, flip_x=False, flip_y=False, diag=False)

The id that shows frame `frame` (from 0) flipped and turned as asked (the flags are bools); `ValueError` if the frame
is too big for an id.

```python
from brightkiln import tiles

assert tiles.tile_id(0) == 1
quarter_turn_clockwise = tiles.tile_id(4, flip_x=True, diag=True)
assert quarter_turn_clockwise == 5 | tiles.FLIP_X | tiles.DIAG
assert tiles.tile_frame(quarter_turn_clockwise) == 4
```

### tiles.tile_frame(id)

The frame an id shows (from 0), or None for an empty cell (an id whose frame bits are 0, whatever its flags).

### tiles.TileParseError

The `ValueError` for tile layer text that cannot be read; `line` is the line number (from 1), and the message says
what is wrong.

### tiles.TileSet(image, sheet)

An image and the `SpriteSheet` that cuts it into frames: tile id n draws frame n - 1. `image` is a Surface (to draw
on surfaces) or a gpu.Image (to draw on canvases of the same context); `sheet` is a `SpriteSheet`, or a frame (width,
height) pair for a plain grid over the whole image. `len()` is the number of frames. The tile set keeps both alive,
and later changes to the image's pixels show in what it draws. Frames may be any size: each is stretched to fill its
cell.

### TileSet.image

The image the tiles are cut from (a Surface or a gpu.Image).

### TileSet.sheet

The `SpriteSheet` that cuts the image into frames.

### tiles.TileLayer(width, height, tile_size)

A `width` x `height` grid of tile ids (1 to `MAX_CELLS` cells), each cell `tile_size` (width, height) world units
(above 0), all empty, with its top-left corner at `offset` (default (0, 0)), drawn at full opacity. `ValueError` for a
bad size. Use it as a context manager or `close` it to free it at once.

### TileLayer.from_text(text)

A layer read from tile layer text (see [Tile layer text](#tile-layer-text)); `TileParseError` if it is wrong.

### TileLayer.load(path)

A layer read from a tile layer text file; `OSError` if it cannot be read, `TileParseError` if it is wrong.

### TileLayer.to_text()

The layer as tile layer text, which `from_text` reads back to an equal layer.

### TileLayer.save(path)

Writes the layer as tile layer text; `OSError` if it cannot be written.

### TileLayer.width

Columns of cells.

### TileLayer.height

Rows of cells.

### TileLayer.tile_size

The (width, height) of a cell in world units, above 0; settable, as long as the layer stays inside the coordinate
range.

### TileLayer.offset

The world point of the layer's top-left corner; settable. Move a layer to put several maps side by side.

### TileLayer.opacity

The opacity the layer is drawn with, an int 0 to 255 (default 255), multiplied into every tile. Change it a little
each step to fade a layer in or out.

### TileLayer.visible

Whether the layer is drawn (default True). A hidden layer keeps its cells, and nothing else about it changes.

### TileLayer.get(x, y)

The id at cell (x, y), or None outside the layer.

### TileLayer.set(x, y, id)

Puts `id` at cell (x, y) (0 empties it); `ValueError` outside the layer.

### TileLayer.fill_rect(x, y, w, h, id)

Puts `id` in every cell of the `w` x `h` block at (x, y); the part outside the layer is ignored.

### TileLayer.clear()

Empties every cell.

### TileLayer.tiles()

Every cell's id as a list, row by row from the top (cell (x, y) at `y * width + x`). One call is much faster than a
`get` per cell.

### TileLayer.set_tiles(ids)

Replaces every cell's id with `width * height` ids, row by row; `ValueError` for the wrong count, changing nothing.

```python
from brightkiln import tiles

with tiles.TileLayer(3, 2, (8, 8)) as layer:
    layer.set_tiles([0, 0, 1,
                     1, 1, 1])
    layer.fill_rect(1, 0, 5, 1, 2)               # clipped to the layer
    assert layer.tiles() == [0, 2, 2, 1, 1, 1]
```

### TileLayer.cell_rect(x, y)

The world rectangle of a cell (a `collide.Rect`), or None outside the layer.

### TileLayer.world_bounds

The world rectangle (a `collide.Rect`) the whole layer covers: a good `Camera.bounds`.

### TileLayer.cell_at(p)

The cell (x, y) world point `p` is in, or None outside the layer. A point on an edge belongs to the cell right of or
below it. With `Camera.screen_to_world` it finds the tile under the mouse.

### TileLayer.cells_in(rect)

The block of cells touching world rectangle `rect` (a `collide.Rect` or (x, y, width, height)) as `(x0, y0, x1, y1)`:
columns `range(x0, x1)` and rows `range(y0, y1)`, inside the layer and empty when `rect` misses it. It may hold one
extra cell on each side.

```python
from brightkiln import camera, tiles

with tiles.TileLayer(100, 50, (16, 16)) as layer, camera.Camera((0, 0, 320, 180)) as cam:
    cam.center = (800, 400)
    layer.set(50, 25, 7)
    under_mouse = layer.cell_at(cam.screen_to_world((160, 90)))
    assert under_mouse == (50, 25) and layer.get(*under_mouse) == 7
    x0, y0, x1, y1 = layer.cells_in(cam.visible_world)
    assert x0 <= 40 and x1 >= 60 and y0 <= 20 and y1 >= 31   # every cell on screen
```

### TileLayer.close()

Frees the native object now (later uses raise `BrightkilnError`); closing twice is harmless.

### tiles.live_handles()

How many native tile layers are alive (for finding leaks).

### tiles.TileCollider(layer, solid=None, chunk=16, *, ids=False)

A tile layer's solid cells merged into rectangles for the `collide` module, kept up to date in a
`collide.SpatialGrid` (as plain shapes) or a `collide.World` (as static bodies).

`solid` says which cells are solid: None (every non-empty cell), an iterable of frame numbers (from 0; those frames
turned or flipped any way), an iterable of exact ids (flag bits included) with `ids=True`, or a function taking a
tile id and answering true or false. The function is asked at most once per distinct id each rebuild and never
about id 0; an exception it raises comes out of the call that rebuilt.

**The merge rule.** The layer is cut into chunks of `chunk` x `chunk` cells (0: the whole layer is one chunk).
Within a chunk the cells are scanned row by row from the top, left to right. Each solid cell no rectangle has
claimed yet starts one, which takes the longest run of unclaimed solid cells to its right, then grows down one row at
a time while every cell under that run is solid and unclaimed. Rectangles never cross a chunk's edge, and their edges
are the cells' edges, so neighbours share edges exactly. They are listed chunk by chunk, each chunk's in the order
they were made, so the same cells always give the same rectangles. Smaller chunks make an edit cheaper to rebuild;
bigger ones give fewer rectangles. 16 suits most levels. Bodies slide across the seams between rectangles without
catching.

**Edits.** After changing cells, call `invalidate` with them: the next `sync` (or `rebuild`) re-merges only the
chunks they touch, removes those chunks' old shapes and adds the new ones. A chunk whose rectangles come out the same
keeps its shapes and their ids. A change to the layer's size, tile size or offset is noticed by itself.

Use it as a context manager, or `close` it, to free it at once. Its shapes stay in the grid or world: `detach`
first to remove them.

```python
from brightkiln import collide, tiles

level = tiles.TileLayer.from_text("""brightkiln tiles 1
size 6 3
tile 16 16
rows
1 . . . . 1
1 . . 2 . 1
1 1 1 1 1 1
""")
with tiles.TileCollider(level, solid=[0]) as walls, collide.World(32) as world:   # frame 0 (id 1) is solid
    walls.sync(level, world, friction=0.8)
    assert len(walls.rects()) == 3                  # two walls grown down, and the floor between them
    assert all(world.body(i).kind == "static" for i in walls.ids())
    level.set(3, 1, 1)                              # the crate (frame 1) becomes a wall block
    walls.invalidate(3, 1)
    walls.sync(level, world)
    assert len(walls.rects()) == 5 and len(world) == 5   # the block grows down; the floor splits around it
```

### TileCollider.chunk

The chunk size in cells (0: the whole layer is one chunk).

### TileCollider.set_solid(solid=None, *, ids=False)

Changes which cells are solid (as for the constructor); everything is rebuilt on the next `sync` or `rebuild`.

### TileCollider.invalidate(x, y, w=1, h=1)

Marks the chunks touching cells `x .. x + w`, `y .. y + h` (clipped to the layer) to be rebuilt. Call it after
changing those cells.

### TileCollider.invalidate_all()

Marks every chunk to be rebuilt.

### TileCollider.rebuild(layer)

Re-merges the marked chunks of `layer` (all of them if its size, tile size or offset changed) without touching the
grid or world, and returns how many chunks' rectangles changed. `sync` does this itself.

### TileCollider.rects()

Every rectangle (a list of `collide.Rect`) as of the last `rebuild` or `sync`, chunk by chunk.

### TileCollider.ids()

The ids of the collider's shapes (or bodies) in its grid or world, in the order of `rects` as of the last `sync`;
empty before the first sync and after `detach`.

### TileCollider.owns(id)

Whether shape or body `id` is one of the collider's: for example, whether a contact or a slide hit was with the
level.

### TileCollider.sync(layer, target, *, layer_bits=collide.DEFAULT_LAYER, mask=collide.ALL_LAYERS, friction=0.5, restitution=0.0, data=0)

Rebuilds what is out of date and brings `target` (a `collide.SpatialGrid` or `collide.World`) in line: changed
chunks' old shapes are removed and their new rectangles added, on layers `layer_bits` colliding with `mask`, with user
data `data` (0 to `2**64 - 1`). In a `World` they are static bodies with this `friction` and `restitution`. Changed
options re-add every shape. Call it after each batch of edits (once a frame is fine: with nothing invalidated it does
nothing).

A collider feeds one grid or world: syncing with another one while it is open raises `ValueError` until you
`detach` (one that was closed is simply forgotten).

The keywords' defaults are the C API's (`bk_tile_body_options_default`); a `tiles.TileBodyOptions` passes them all at
once: `collider.sync(layer, world, **options)`.

### tiles.TileBodyOptions(**keywords)

`TileCollider.sync`'s keywords as one object (0.36), for settings files: attributes `layer_bits`, `mask`,
`friction`, `restitution` and `data`, with the C API's defaults. `tiles.TileBodyOptions.from_text(text)` reads the C
API's option text (one JSON object: `layer`, `mask`, `friction`, `restitution`, `user_data`; keys left out keep their
defaults; `ValueError` with the reason for text that is wrong) and `to_text()` writes it back, defaults left out. As a
mapping it holds the keywords that differ from the defaults, so `**options` passes only those.

```python
from brightkiln import tiles

ice = tiles.TileBodyOptions.from_text('{"friction": 0, "layer": 2}')
print(dict(ice), ice.to_text())
```

### TileCollider.detach(target)

Removes every shape the collider added to `target` (its grid or world), so it can sync with another one.

### TileCollider.close()

Frees the native object now (later uses raise `BrightkilnError`); closing twice is harmless. Its shapes stay in the
grid or world.

### tiles.live_colliders()

How many native tile colliders are alive (for finding leaks).

## particles

`brightkiln.particles` makes, moves and fades many small dots or sprites. An `Emitter` makes particles from an
`EmitterConfig` while it emits; a `ParticleSet` holds emitters that update and draw together, and makes fire-and-forget
effects with `spawn`. Randomness comes from a seeded generator, so the same seed and the same steps give the same
particles, bit for bit, in Rust, C and Python. Particles are drawn oldest first, so newer ones land on top. Bad values
raise `ValueError`, wrong types `TypeError`.

```python
import brightkiln as bk
from brightkiln import particles

sparks = particles.EmitterConfig(rate=0, burst=30, duration=0.05, spread=360, speed=(40, 90), life=(0.3, 0.6),
                                 colors=[(255, 220, 80), (255, 60, 0, 0)])
effects = particles.ParticleSet(seed=1)
effects.spawn(sparks, (60, 40))                 # removed by itself once its particles die
screen = bk.Surface((120, 80))
for _ in range(10):
    effects.update(1 / 60)
    screen.fill((0, 0, 30))
    screen.draw_particles(effects, particles.Style(shape="disc", blend="add"))
assert effects.particle_count() == 30
for _ in range(60):
    effects.update(1 / 60)
assert len(effects) == 0
```

### particles.MAX_PARTICLES

The most particles one emitter may hold (262144): the top of `EmitterConfig.max_particles` and `EmitterConfig.burst`.

### particles.MAX_COLOR_STOPS

How many colour stops a config may have (4).

### particles.MAX_VALUE

The largest size, speed, rate, drag, spin, rotation or gravity part (1000000).

### particles.MAX_LIFE

The longest particle life or emission `duration`, in seconds (3600).

### particles.live_handles()

How many native emitters and particle sets are alive, as `(emitters, sets)` (for finding leaks).

### particles.Rng(seed=0)

A seeded random number generator, the same numbers as Rust's `brightkiln::rng::Rng` and C's `BkRng`.

### Rng.state

Where the generator is now; set it back to replay the numbers from there.

### Rng.copy()

A separate generator at the same state.

### Rng.next_u32()

The next number, any 32-bit unsigned int.

### Rng.next_f32()

The next number from 0 up to but not including 1, in steps of `2**-24`.

### Rng.range(a, b)

`a + (b - a) * next_f32()`, in float32: a number from `a` towards `b`. `ValueError` unless both are finite.

### Rng.below(n)

A whole number from 0 up to but not including `n` (0 when `n` is 0).

### Rng.chance(p)

True with probability `p` (0 never, 1 always).

### particles.EmitterConfig(**settings)

How an emitter makes particles; keywords set any of the properties below. The defaults: 10 white 4-unit particles a
second from a point, going up at 50 units a second for 1 second, at most 256. Pairs are `(min, max)` (a single
number means min = max): each particle draws its own value between them. Setting a property checks its type;
`validate` and every use check the limits.

### EmitterConfig.shape

Where particles appear, around the emitter and turned by its angle: `("point",)`, `("rect", width, height)`,
`("circle", radius)` (anywhere inside), `("ring", radius)` (on the edge) or `("line", length)` (along the emitter's
angle). `"point"` is accepted too.

### EmitterConfig.rate

Particles per second while emitting (fractions carry over: 2.5 gives 5 every 2 seconds).

### EmitterConfig.burst

Particles made at once by `Emitter.start`.

### EmitterConfig.duration

Seconds of emission after `start`, then the emitter stops by itself; 0 emits until `Emitter.stop`.

### EmitterConfig.max_particles

The most live particles, at least 1; new ones beyond it are dropped and counted by `Emitter.dropped`.

### EmitterConfig.life

Seconds each particle lives, a pair above 0.

### EmitterConfig.speed

Starting speed in units per second, a pair.

### EmitterConfig.direction

The middle of the directions particles leave in, degrees clockwise from right (270 is up), added to the emitter's
angle.

### EmitterConfig.spread

How wide the cone of directions is, 0 to 360 degrees.

### EmitterConfig.gravity

Acceleration `(x, y)` in units per second per second (y positive pulls down).

### EmitterConfig.drag

How fast particles slow down: each step multiplies their speed by `1 - drag * dt` (never below 0).

### EmitterConfig.size_start

Size at birth, a pair: a square's side, a disc's diameter, or a sprite's width, in pixels at zoom 1.

### EmitterConfig.size_end

Size at the end of life, a pair; the size changes in a straight line.

### EmitterConfig.spin

Turning speed in degrees per second, clockwise, a pair.

### EmitterConfig.rotation

Starting rotation in degrees, a pair.

### EmitterConfig.colors

Colour stops, 1 to 4 `(r, g, b, a)` tuples spread evenly over a life (first at birth, last at death) and blended
between, alpha included. Set it to a list of colours or to one colour.

### EmitterConfig.space

`"world"` (live particles stay put when the emitter moves: a trail) or `"local"` (they move with it: a carried
torch).

### EmitterConfig.collision

What particles do when they meet a shape in `Emitter.update` or `ParticleSet.update` given a grid or world: `"off"`
(they pass through; the default), `"die"` (removed where they hit) or `"bounce"`. See [Particle collision](#particle-collision).

### EmitterConfig.restitution

With `collision="bounce"`: how much of the speed into a surface comes back out of it, 0 (none: the particle slides
along) to 1 (all). 0.5 by default.

### EmitterConfig.friction

With `collision="bounce"`: how much of the speed along a surface each bounce takes away, 0 (none; the default) to 1
(all).

### EmitterConfig.collision_mask

Which layers particles collide with: a shape is hit only when its layer shares a bit with this mask (as
`collide.SpatialGrid.set_layers` and `collide.World` bodies set them). `0xFFFFFFFF`, every layer, by default; 0
collides with nothing.

### Particle collision

Particles collide with the shapes of a `collide.SpatialGrid` (feed a tile layer in with `tiles.TileCollider.sync`) or
the bodies of a `collide.World` (static, kinematic and dynamic alike) when the config's `collision` is `"die"` or
`"bounce"` and you pass the grid or world to `update`. Plain `update(dt)` never collides.

Each particle is a point, and each step its move from where it was to where it would end up is cast as a segment
through the grid, so however fast it goes it cannot pass through a wall, even a zero-thickness segment; the first shape
on the way (the smaller id on a tie) is the one it hits. With `"die"` it is removed there. With `"bounce"` its velocity
is split along the surface normal: the part into the surface is reversed and scaled by `restitution`, the part along it
scaled by `1 - friction`; it is put back a hair off the surface (1/64 unit, plus about a millionth of its distance from
the origin), or in a corner, where that would be at or in another shape, a little back the way it came, and carries on for
the rest of the step. At most 4 hits are followed per particle per step (after the 4th
it waits at the last one until the next step), so the cost is one grid raycast per moving particle per step, plus one
per bounce.

A particle whose move starts inside a shape (born inside one, or carried into one by a `"local"` emitter's move, which
is not swept) dies with `"die"`, and moves freely for that step with `"bounce"`, so it can get out. `Emitter.hits`
counts bounces and deaths. Collision follows the same determinism rules as the rest: the same seed, steps and shapes
give bit-identical particles.

```python
from brightkiln import collide, particles, tiles

layer = tiles.TileLayer(16, 2, (16, 16))
layer.fill_rect(0, 1, 16, 1, 1)  # a floor along the bottom row: y 16 to 32
ground = collide.SpatialGrid(32)
tiles.TileCollider(layer).sync(layer, ground)

sparks = particles.EmitterConfig(rate=0, burst=30, duration=0.01, spread=50, speed=(100, 200), gravity=(0, 500),
                                 life=2, collision="bounce", restitution=0.4, friction=0.5)
effects = particles.ParticleSet(seed=1)
effects.spawn(sparks, (128, 4))
for _ in range(60):
    effects.update(1 / 60, ground)
assert all(p.pos[1] < 16 for p in effects.particles())  # on the ground, none through it
```

### EmitterConfig.validate()

Checks every limit; `ValueError` if one fails.

### EmitterConfig.color_at(t)

The colour `(r, g, b, a)` at `t` of the way through a life (clamped to 0..1).

### EmitterConfig.copy()

A separate config with the same settings.

### Particle preset text

A config saves to and loads from a small text format of brightkiln's own, so effects can live in files as presets.
The first line that is not blank or a comment is `brightkiln particles 1`; then each line is a setting, named as the
`EmitterConfig` properties are, followed by its value(s). Settings may come in any order, each at most once, and a
setting left out keeps its default. `#` starts a comment, which runs to the end of the line.

```text
brightkiln particles 1
# A puff of smoke that drifts up and fades.
shape circle 6            # point, rect W H, circle R, ring R or line LEN
rate 30                   # one number: rate, burst, duration, max_particles, direction, spread, drag
life 1 2                  # MIN MAX, or one number for both: life, speed, size_start, size_end, spin, rotation
gravity 0 -20             # X Y
colors 5a5a5ac8 3c3c3c00  # 1 to 4 colour stops, 8 hex digits RRGGBBAA each
space world               # world or local
collision bounce          # off, die or bounce
restitution 0.4           # 0 to 1, as is friction
collision_mask ffffffff   # 8 hex digits
```

`burst` and `max_particles` take whole numbers; other numbers are decimal (`2`, `0.5`, `-20`, `1e3`). Every value is
checked against the limits above, so a config read back is always valid. `to_text` writes every setting in a fixed
order, with numbers that read back exactly, so `EmitterConfig.from_text(cfg.to_text()) == cfg` for any valid config
made in Python. An unknown or repeated setting, a wrong number of values, a word that is not a number or colour, or a
value out of range raises `PresetParseError` with the line number.

```python
from brightkiln import particles

text = """brightkiln particles 1
shape circle 6   # a puff
rate 30
life 1 2
colors 5a5a5ac8 3c3c3c00
"""
smoke = particles.EmitterConfig.from_text(text)
assert smoke.shape == ("circle", 6.0) and smoke.life == (1.0, 2.0)
assert smoke.colors == ((90, 90, 90, 200), (60, 60, 60, 0))
assert particles.EmitterConfig.from_text(smoke.to_text()) == smoke
try:
    particles.EmitterConfig.from_text("brightkiln particles 1\nrate 30\nlife 2 1\n")
except particles.PresetParseError as e:
    assert e.line == 3 and "min above max" in str(e)
```

### EmitterConfig.from_text(text)

A config read from particle preset text (class method); `PresetParseError` if the text is wrong.

### EmitterConfig.load(path)

A config read from the particle preset file at `path` (class method); `OSError` if it cannot be read,
`PresetParseError` if the text is wrong.

### EmitterConfig.to_text()

The config as particle preset text: every setting, one per line, in a fixed order, with numbers that read back
exactly. Pairs whose min and max are the same are written as one number, and only the colour stops in use are
written. `ValueError` if the config is not valid.

### EmitterConfig.save(path)

Writes the config as particle preset text to the file at `path`; `ValueError` if the config is not valid, `OSError`
if the file cannot be written.

```python
import os, tempfile
from brightkiln import particles

path = os.path.join(tempfile.mkdtemp(), "sparks.txt")
sparks = particles.EmitterConfig(rate=0, burst=30, spread=360, speed=(40, 90), colors=[(255, 220, 80), (255, 60, 0, 0)])
sparks.save(path)
assert particles.EmitterConfig.load(path) == sparks
```

### particles.PresetParseError

The `ValueError` for particle preset text that cannot be read; `line` is the line number (from 1), and the message
says what is wrong.

### particles.Emitter(config=None, seed=0)

A stopped emitter at (0, 0) with angle 0, made from `config` (the default config if None), its randomness drawn from
`seed`. `ParticleSet.get` also gives Emitter objects that refer to an emitter inside a set.

### Emitter.close()

Frees the native object now (later uses raise `BrightkilnError`); for an emitter from `ParticleSet.get`, only this
reference. Emitters also work as context managers.

### Emitter.copy()

A new, separate emitter that is a copy of this one, particles, state and randomness included.

### Emitter.config

A copy of the config; setting it changes the config. Live particles keep the values they were born with but take
the new gravity, drag and colours; if `max_particles` shrinks, the oldest particles go.

### Emitter.position

Where new particles appear, `(x, y)`. Setting it moves the emitter (and its live particles with `space="local"`).

### Emitter.angle

Degrees clockwise: it turns the spawn shape and the direction of new particles (live ones keep going their way).

### Emitter.rng_state

The generator's state; set it back to replay the same randomness (or to any number to reseed).

### Emitter.start()

Begins emitting (again): `burst` particles now, then `rate` a second for `duration` seconds (or until `stop`).

### Emitter.stop()

Stops making new particles; live ones play out.

### Emitter.is_emitting()

Whether it is making particles.

### Emitter.is_done()

Whether it is stopped with no particles left: a one-shot effect has finished.

### Emitter.burst(n)

Makes `n` particles now, emitting or not; those that do not fit are dropped.

### Emitter.update(dt, collide=None)

Lets `dt` seconds pass: moves, ages and removes particles, then makes new ones. Times of 0 or less are ignored. With
`collide` (a `collide.SpatialGrid` or a `collide.World`), particles die on or bounce off its shapes as
`EmitterConfig.collision` says (see [Particle collision](#particle-collision)); particles made during the step collide
for the part of the step after their birth too. Anything else raises `TypeError`.

### Emitter.hits()

How many times the emitter's particles have hit a shape (bounces and deaths) since it was made.

### Emitter.particles()

The live particles, a list of `Particle`, oldest first.

### Emitter.count()

How many particles are live (also `len(emitter)`).

### Emitter.dropped()

How many particles were not made because `max_particles` were live.

### Emitter.clear()

Removes every live particle (emission carries on if it was on).

### particles.ParticleSet(seed=0)

A set of emitters with ids from 1, never reused. Emitters made with `spawn` take seeds drawn from `seed`.

### ParticleSet.close()

Frees the native object now, emitters and all. Particle sets also work as context managers.

### ParticleSet.add(emitter)

Adds a copy of `emitter` (yours stays separate and unchanged) until `remove`; returns its id.

### ParticleSet.spawn(config, pos)

Makes an emitter from `config` at `pos`, starts it, and removes it by itself once it is done (give it a `duration` or
it never finishes). Returns its id.

### ParticleSet.get(id)

The emitter with this id as an `Emitter` that refers to it inside the set, or None. Once it leaves the set (removed,
or a finished one-shot), using it raises `ValueError`. `id in set` tests for an id.

### ParticleSet.is_one_shot(id)

Whether the emitter came from `spawn` and so removes itself when done.

### ParticleSet.remove(id)

Takes the emitter out and returns it as a separate `Emitter`, or None for no such id.

### ParticleSet.ids()

The ids, lowest first (`len(set)` is how many).

### ParticleSet.particles()

Every live particle, emitters lowest id first, each oldest first.

### ParticleSet.particle_count()

Live particles over all emitters.

### ParticleSet.clear()

Removes every emitter; ids are still never reused.

### ParticleSet.update(dt, collide=None)

Updates every emitter (lowest id first), then removes finished one-shots. With `collide` (a `collide.SpatialGrid` or
a `collide.World`), every emitter's particles collide with it as their configs say (see `Emitter.update`).

### particles.Particle(pos=(0, 0), vel=(0, 0), age=0.0, life=1.0, size=1.0, angle=0.0, color=(255, 255, 255), size_start=None, size_end=None, spin=0.0)

One particle: a snapshot read out by `Emitter.particles`, or one you make to draw particles you move yourself.

### Particle.pos

Where it is, `(x, y)` in world coordinates.

### Particle.vel

Its velocity in units per second.

### Particle.age

Seconds since birth.

### Particle.life

Seconds it lives in all.

### Particle.size

Its size now.

### Particle.angle

Its rotation now, degrees clockwise, 0 up to 360.

### Particle.color

Its colour now, `(r, g, b, a)`.

### Particle.size_start

Its size at birth.

### Particle.size_end

Its size at death.

### Particle.spin

Its turning speed in degrees per second.

### Particle.progress

How far through its life it is: `age / life`, from 0 up to 1.

### particles.Style(shape="square", blend="alpha", image=None, sheet=None, first=0, frames=1)

How `draw_particles` draws. Without an image, each particle is a solid square or disc `size` pixels across in its
colour: a square's top-left pixel is `(round(x - s/2), round(y - s/2))` with side `s = round(size)`, a disc is
centred on pixel `(floor(x), floor(y))` with radius `round((size - 1) / 2)`. With an image (a Surface for surfaces, a
gpu.Image for canvases), each is the image, or frames `first .. first + frames` of `sheet` played once over its life,
scaled to `size` wide, turned by its angle about its centre and tinted by its colour.

### Style.shape

`"square"` or `"disc"`.

### Style.blend

`"alpha"` or `"add"`.

### Style.image

The image, or None for solid shapes.

### Style.sheet

The `SpriteSheet` cutting the image into frames, or None for the whole image.

### Style.first

The first frame shown.

### Style.frames

How many frames play over each life (0 counts as 1).

## ui

`brightkiln.ui` is brightkiln's own GUI toolkit (``from brightkiln import ui``): a retained widget tree laid out in
logical pixels and drawn by brightkiln itself onto a `Surface`, a `Canvas`, or by your own code from its draw list.
The Rust guide is the `brightkiln::ui` module docs; the C API is in [c-api.md](c-api.md#ui).

```python
import brightkiln as bk
from brightkiln import ui

menu_ui = ui.Ui(320, 240)
menu = menu_ui.add_column(menu_ui.root)
menu_ui.set_anchor(menu, "center")
menu_ui.set_gap(menu, 8)
title = menu_ui.add_label(menu, "Main menu")
play = menu_ui.add_button(menu, "Play")
volume = menu_ui.add_slider(menu, 0, 10, 5)
menu_ui.set_slider_step(volume, 1)

menu_ui.layout()
x, y, w, h = menu_ui.rect(play)
assert menu_ui.pointer_button(1, True, (x + 2, y + 2))  # consumed: the game should skip it
assert menu_ui.pointer_button(1, False, (x + 2, y + 2))
assert menu_ui.poll() == ui.UiEvent(play, "clicked")

screen = bk.Surface((320, 240))
screen.fill((10, 10, 20))
menu_ui.draw(screen)  # also ends the frame
assert not menu_ui.clicked(play)
```

Widget ids are ints from 1, never reused; a removed or never-made id raises `ui.NoSuchWidget`. Bad values (and calls
that do not apply to a widget's kind) raise ``ValueError``; wrong types raise ``TypeError``. Lengths you give (sizes,
padding, margins, gaps, offsets) are logical pixels; rectangles, positions and the draw list are physical pixels (the
same at scale 1). The [tutorial](tutorial.md#16-user-interface) walks through all of it.

A frame of a game with a UI, in short: give each window event to `Ui.handle_event` and skip the ones it used, call
`Ui.handle_actions` after `Actions.update` if pads should navigate, read `Ui.poll` until None, then draw.

### ui.ROOT

The root widget's id, 1: an anchor box that always fills the viewport.

### ui.BUILTIN_FONT

The built-in font's id, 1 (`bk_sans`).

### ui.FIT

`Size.fit()`: just big enough for the content (the default for both axes).

### ui.ALIGNS

The alignment names: ``("start", "center", "end", "stretch")``.

### ui.ANCHORS

The anchor names: ``("top_left", "top", "top_right", "left", "center", "right", "bottom_left", "bottom",
"bottom_right")``.

### ui.KINDS

The widget kind names `Ui.kind` returns: ``"row"``, ``"column"``, ``"grid"``, ``"anchor_box"``, ``"label"``,
``"button"``, ``"image"``, ``"checkbox"``, ``"slider"``, ``"text_input"``, ``"viewport"``, ``"split"``, ``"tabs"``,
``"scroll"``, ``"dock"``, ``"float"`` (a dock's floating window), ``"list"``, ``"tree"``, ``"table"``,
``"text_area"``, ``"inspector"``, ``"menu_bar"``, ``"menu"``, ``"menu_item"``, ``"menu_separator"``, ``"dialog"``, ``"color_picker"``,
``"thumbnails"`` (a thumbnail grid), ``"find_bar"`` (0.36).

### ui.EVENT_KINDS

The `UiEvent.kind` names: ``("clicked", "changed", "submitted", "back", "scrolled", "reordered", "docked",
"expanded", "collapsed", "toggled", "sorted", "column_resized", "edited", "anim_done", "command", "menu_opened",
"menu_closed", "dialog_closed", "dialog_response", "thumbnail_wanted", "row_moved", "complete",
"close_requested", "row_moved_to", "link", "drag_out")``. ``"changed"`` comes only from the user (a checkbox
toggled, a slider moved, text typed, a split's bar moved, a tab picked, a view's selection changed), never from your
own `set_*` calls; ``"submitted"`` is Enter in a text input (Ctrl+Enter in a text area) or Enter or a double click on
a view's row (read `Ui.view_cursor`); ``"back"`` is Escape or the back action (on the focused widget, or the root
when nothing has focus). ``"scrolled"`` (a scroll box), ``"reordered"`` (tabs dragged) and ``"docked"`` (a dock
rearranged; the widget is the dock) come from panels; ``"expanded"``, ``"collapsed"`` and ``"toggled"`` (a row's
check box) carry the row's `UiEvent.key`, ``"sorted"`` (a header clicked) its `column` and `ascending`, and
``"column_resized"`` its `column`. ``"edited"`` (an inspector's property edited and accepted by its source) carries
the property's `key`, and ``"anim_done"`` (an animation ended, not cancelled or replaced) its `UiEvent.anim` id.
``"command"`` (the user ran a command: chose a menu item, the widget being the item, or pressed a shortcut, the
widget being the focused one or the root) carries its `UiEvent.command` id; ``"menu_opened"`` and ``"menu_closed"``
name a menu the user opened or that closed. ``"dialog_closed"`` (a dialog closed: by a button, Enter, Escape or
`Ui.close_dialog`) and ``"dialog_response"`` (a holding dialog answered) carry its `UiEvent.result`.
``"thumbnail_wanted"`` (an item shows in a thumbnail grid without a thumbnail: answer with `Ui.set_thumbnail`)
carries the item's `UiEvent.key`. ``"row_moved"`` (a `ViewRow.movable` row dragged among its siblings) carries the
row's `UiEvent.key` and its new `UiEvent.index` among them, counted with it taken out: move it in the source's data
and call `Ui.view_invalidate`. ``"row_moved_to"`` (in a tree whose rows move anywhere: `Ui.set_rows_move_anywhere`)
carries the row's `UiEvent.key`, its new parent's key in `UiEvent.parent` (None for the top level) and its
`UiEvent.index` among that parent's rows. ``"complete"`` is Tab in a text input that completes (`Ui.set_tab_completes`). ``"link"`` (0.36: a rich label's link
opened, the widget being the label) carries the link's `UiEvent.tag`. ``"drag_out"`` (0.36: rows dragged out of a view,
`Ui.set_rows_drag_out`) carries the `UiEvent.key` of the row pressed.

### ui.BUTTONS

The buttons of a question dialog (`Ui.question_dialog`): ``("ok", "ok_cancel", "yes_no", "yes_no_cancel")``, shown
left to right; the first is the default (Enter) and Escape answers the last.

### ui.FIND_BAR_PARTS

The parts of a find bar (`Ui.find_bar_part`): ``("query", "count", "previous", "next", "close", "match_case",
"whole_word", "in_selection", "replacement", "replace", "replace_all")``.

### ui.PICKER_PARTS

The parts of a colour picker (`Ui.color_picker_part`): ``("square", "hue", "alpha", "old", "new", "red", "green",
"blue", "opacity", "hue_field", "saturation", "value", "hex")``: the HSV square, the hue and alpha strips, the old
and new colours' swatches, and the R, G, B, A, H, S, V and hex fields.

### ui.parse_color(text, depth=8)

Read colour text (``#rrggbb``, ``#rrggbbaa``, ``#rrrrggggbbbb`` or ``#rrrrggggbbbbaaaa``; the ``#`` optional, either
case, spaces around ignored) into four codes at `depth` bits (8 or 16): 8-bit digits scale up exactly (times 257),
16-bit ones round to the nearest 8-bit code, alpha left out is opaque. ``ValueError`` for text that does not read.

### ui.ANSWER_OK

1: the result of a built-in dialog's OK button. `ui.ANSWER_CANCEL` (2), `ui.ANSWER_YES` (3) and `ui.ANSWER_NO` (4)
are its Cancel, Yes and No.

### ui.PLATFORMS

The keyboard conventions `Ui.platform` takes: ``("mac", "other")``. On ``"mac"`` the primary modifier is Cmd,
labels say Cmd, Option and Control, and F10 or Ctrl+F2 reach the menu bar; on ``"other"`` primary is Ctrl, and F10,
a tap of Alt or Alt+letter (a mnemonic) reach it.

### ui.CHECK_KINDS

What a command can be (`Ui.set_command_check`): ``("none", "check", "radio")``.

### ui.ShortcutParseError

Shortcuts text that could not be read (a ``ValueError``); its `line` attribute is the line number (from 1; 0 for the
text as a whole) and the message says what is wrong.

### ui.PROP_KINDS

The `PropValue.kind` names: ``("group", "bool", "number", "text", "choice", "color", "vector")``.

### ui.ANIM_PROPS

What an `Anim` moves (its `to` values): ``"offset"`` (``(dx, dy)`` logical pixels where the widget is drawn; hit
tests and clips stay), ``"opacity"`` (``(a,)``, 0 to 1, for the widget and its children), ``"tint"``
(``(r, g, b, a)``: the background mixed toward r g b by a/255), ``"size"`` (``(w, h)`` logical pixels; its sizes
become fixed), ``"scroll"`` (a scroll box's ``(x, y)``) and ``"value"`` (a slider's ``(v,)``).

### ui.EASES

Easing curves: ``("linear", "in_quad", "out_quad", "in_out_quad", "out_back", "step")``. ``"out_quad"`` (the
default) ends slowly, ``"out_back"`` overshoots a little and settles, ``"step"`` jumps to the end at the end.

### ui.ORIENTATIONS

A split's orientations: ``("horizontal", "vertical")``.

### ui.SIDES

The sides for `DockTarget.split`: ``("left", "right", "top", "bottom")``.

### ui.SELECTION_MODES

A view's selection modes for `Ui.set_selection_mode`: ``("none", "single", "multi")``.

### ui.DRAW_KINDS

The `DrawCmd.kind` names: ``("rect", "rect_outline", "text", "image", "push_clip", "pop_clip", "layout")``.

### ui.TEXT_ALIGNS

`Ui.set_text_align`'s names: ``("start", "end", "center", "justify")`` (0.35).

### ui.TEXT_OVERFLOWS

`Ui.set_text_overflow`'s names: ``("clip", "ellipsis")`` (0.35).

### ui.NoSuchWidget

Raised (a ``ValueError``) for a widget id that is not live.

### ui.live_handles()

How many native Ui handles are open (for finding leaks).

### ui.Ui(width, height)

A tree of widgets, its layout, its look and its input state, for a `width` x `height` viewport in physical
pixels. It starts at scale 1 with the default `Theme`, holding just the root (`ROOT`) and the built-in font
(`BUILTIN_FONT`).

### Ui.close()

Free the native Ui now (it is also freed when the object is collected). Later calls raise.

### Ui.root

The root widget, `ROOT` (1): an anchor box that always fills the viewport.

### Ui.viewport

The viewport size ``(width, height)`` in physical pixels; set it when the window is resized.

### Ui.scale

Physical pixels per logical pixel, 0.25 to 16 (2.0 on most high-DPI screens).

### Ui.contains(widget)

Whether `widget` is a live widget id.

### Ui.add_row(parent)

Add a row (children side by side, left to right) at the end of `parent`'s children; returns its id.

### Ui.add_column(parent)

Add a column (children one under another); returns its id.

### Ui.add_grid(parent, columns)

Add a grid whose column tracks are `columns` (1 to 1024 sizes, each fixed, fit or fill); children fill it
row by row. Returns its id.

### Ui.add_anchor_box(parent)

Add an anchor box (children pinned to anchor points, overlapping, later ones on top); returns its id.

### Ui.add_label(parent, text)

Add a label showing `text`; returns its id.

### Ui.add_button(parent, text)

Add a button showing `text`; returns its id.

### Ui.add_image(parent, image)

Add an image widget showing registered image `image` (from `register_image`); returns its id. Along a `Fill` axis
the image asks for no room and stretches to what it is given (an image redrawn at its own `rect` is safe); along
other axes it asks for its image's size.

### Ui.add_chart(parent, chart)

Add a widget that shows a [`num.Chart`](#numcharttitle--xlabel-ylabel-xscalelinear-yscalelinear-size800-500-themelight), drawn for the size that the layout gives it, with all the pixels of a sharp
display; returns its id. Unless told otherwise it is as large as the chart's own size. It keeps the chart as it was then:
show a change with `Ui.set_chart`. (0.39)

### Ui.add_checkbox(parent, text, checked=False)

Add a checkbox with the label `text`; returns its id.

### Ui.add_slider(parent, min, max, value)

Add a slider over ``min..max`` (finite, `min` not above `max`) at `value` (limited to the range); returns
its id.

### Ui.add_text_input(parent, text='')

Add a one-line text input holding `text` (control characters dropped); returns its id.

### Ui.add_viewport(parent, image)

Add a viewport showing registered image `image` (a render target you redraw, then `update_image`),
stretched over it; pointer input over it passes through to the game. Its `Fit` size is the image's; along a
`Fill` axis the image asks for no room, so a target kept the size of the viewport's `rect` is safe. Returns
its id.

### Ui.remove(widget)

Remove a widget and everything under it (not the root); its ids are never used again.

### Ui.parent(widget)

A widget's parent id (None for the root).

### Ui.children(widget)

A widget's children ids, in order (empty for widgets that hold none).

### Ui.kind(widget)

What a widget is, one of `KINDS` (``"row"``, ``"button"``, ``"split"``, ``"tree"``, ``"text_area"`` and so on).

### Ui.text(widget)

The text of a label, button, checkbox, text input or text area.

### Ui.set_text(widget, text)

Change the text of a label, button, checkbox, text input or text area (a text input drops control
characters; both keep their character limit and put the caret at the end). A rich text area stays rich, its new text
unstyled (0.36); a rich label becomes plain. No event is queued.

### Ui.set_size(widget, width, height)

Set a widget's width and height rules (`Size`, ``ui.FIT`` or a number for fixed); not the root's.

### Ui.size(widget)

A widget's ``(width, height)`` rules as `Size` values.

### Ui.set_min_max(widget, min=(0, 0), max=(inf, inf))

Set a widget's smallest and largest ``(width, height)`` in logical pixels (padding included; the minimum
wins if they cross; ``float("inf")`` for no maximum).

### Ui.set_padding(widget, padding)

Set the space inside a widget (`Edges`, a number, ``(x, y)`` or four numbers); None goes back to its style's padding.

### Ui.set_margin(widget, margin)

Set the space outside a widget, kept free by its container (not the root's).

### Ui.set_gap(widget, gap)

Set the space between the children of a row, column or grid.

### Ui.set_align(widget, align)

Set where a row's or column's children go across it (and inside their cells in a grid): ``"start"``,
``"center"``, ``"end"`` or ``"stretch"`` (the default).

### Ui.set_columns(widget, columns)

Change a grid's column tracks.

### Ui.set_anchor(widget, anchor, offset=(0, 0))

Pin a child of an anchor box (the root is one) to `anchor` (``"top_left"``, ``"top"``, ``"top_right"``,
``"left"``, ``"center"``, ``"right"``, ``"bottom_left"``, ``"bottom"``, ``"bottom_right"``), moved by
`offset` logical pixels (right and down).

### Ui.set_visible(widget, visible)

Show or hide a widget and everything under it (hidden widgets take no space and get no input).

### Ui.is_visible(widget)

Whether a widget is set visible (False for a removed id).

### Ui.set_enabled(widget, enabled)

Enable or disable a widget and everything under it (disabled widgets look greyed and take no input).

### Ui.is_enabled(widget)

Whether a widget is set enabled (False for a removed id).

### Ui.is_hovered(widget)

Whether a widget is under the pointer.

### Ui.is_pressed(widget)

Whether a widget is held down (or a slider dragged).

### Ui.cursor()

The mouse cursor shape the UI wants now (a `CURSOR_` constant), to show with the window's `set_cursor` once a frame
after input. A drag in progress decides first: a split's bar or a table column's edge shows a resize arrow along its
axis, a floating window's edge or corner the resize arrow for it, a torn-out panel or a floating window moved by its
title `CURSOR_MOVE`, panned content `CURSOR_GRABBING` and a text selection `CURSOR_TEXT`, wherever the pointer is.
Otherwise the widget under the pointer (or the one it pressed) decides: its own cursor (`set_widget_cursor`), then its
kind's (the same resize arrows over bars and edges, `CURSOR_TEXT` over an enabled text input or text area,
`CURSOR_HAND` over a label's link), then the nearest ancestor's own cursor. Anything else, or no pointer, is
`CURSOR_ARROW`.

### Ui.hovered_link()

The link under the pointer (0.36): ``(widget, tag)``, the rich label (or rich text area, see `add_rich_text_area`)
and its link's span's tag, or None. Links are
tagged spans of a rich label (`text.RichText.push_span`'s `tag`), drawn in the theme's `link` colour where their own
style sets none (`link_hover` under the pointer) and hit tested where they were last drawn; a click on one, or Enter
(Space, accept) on the one with the keyboard focus, queues ``"link"``. A label with links takes the focus, and Tab
walks its links before moving on.

```python
import brightkiln as bk
from brightkiln import ui

u = ui.Ui(320, 200)
view = u.add_viewport(u.root, u.register_image(bk.Surface((64, 64))))
u.set_size(view, 200, 120)
u.set_widget_cursor(view, "crosshair")   # aim in the game view
u.layout()
u.pointer_moved((20, 20))
assert u.cursor() == bk.CURSOR_CROSSHAIR
u.pointer_left()
assert u.cursor() == bk.CURSOR_ARROW
```

### Ui.set_widget_cursor(widget, shape)

Give a widget a cursor shape of its own (a word or a `CURSOR_` constant), shown over it and its descendants that have none
of their own or of their kind (a text input inside keeps its I-beam). `CURSOR_AUTO` takes it away. Removing the
widget forgets it. A value that is neither raises `ValueError`.

### Ui.widget_cursor(widget)

A widget's own cursor shape, or `CURSOR_AUTO` if it has none.

### Ui.layout()

Run the layout now if anything changed (drawing and input do it themselves).

### Ui.rect(widget)

A widget's ``(x, y, width, height)`` in physical pixels as of the last layout, or None if it is not
shown.

### Ui.set_style(widget, style)

Give one widget its own `WidgetStyle`, or go back to the theme's for its kind with None.

### Ui.style(widget)

A widget's `WidgetStyle`: its own, or the theme's for its kind (a copy; change it and `set_style`).

### Ui.theme

The `Theme` (a copy: change it and assign it back; every style and length is checked). Widgets with a style of their
own (`set_style`) keep it when the theme changes.

```python
from brightkiln import ui

u = ui.Ui(200, 100)
ok = u.add_button(u.root, "OK")
theme = u.theme
theme.button.text_px = 20
theme.button.normal.background = (40, 120, 70, 255)
theme.focus = (0, 0, 0, 0)                 # no focus outline
u.theme = theme
assert u.style(ok).text_px == 20
```

### Ui.register_font(font)

Register a copy of a `Font` for widget text; returns its id (the built-in font is `BUILTIN_FONT`).

### Ui.set_font(widget, font)

Draw a widget's text with registered font `font`.

### Ui.register_image(surface)

Register a copy of a `Surface`'s pixels as an image (for image widgets and viewports); returns its id.

### Ui.update_image(image, surface)

Replace registered image `image`'s pixels with a copy of `surface`'s (any size).

### Ui.set_image(widget, image)

Show registered image `image` in an image widget or viewport.

### Ui.set_chart(widget, chart)

Show another `num.Chart`, or the same one after a change, in a chart widget.

### Ui.chart_at(widget, x, y)

The numbers `(x, y)` that a chart widget shows at a pixel of the UI, such as the pointer's; None outside the box that its data is drawn in.

### Ui.set_tint(widget, tint)

Multiply an image widget's colours by `tint`.

### Ui.set_gpu_image(image, gpu_image)

Draw registered image `image` from a `gpu.Image` (the same size) on canvases of that image's context,
instead of uploading the registered pixels. Needs a library built with the "gpu" feature.

### Ui.checked(widget)

Whether a checkbox is checked.

### Ui.set_checked(widget, checked)

Check or uncheck a checkbox (no event is queued).

### Ui.value(widget)

A slider's value.

### Ui.set_value(widget, value)

Set a slider's value (finite; limited to its range and moved onto its step). No event is queued.

### Ui.slider_range(widget)

A slider's ``(min, max)``.

### Ui.set_slider_step(widget, step)

Make a slider's values ``min + k * step`` (`step` above 0), or any value in range with None.

### Ui.slider_step(widget)

A slider's step, or None if it has none.

### Ui.caret(widget)

Where a text input's or text area's caret is, as a ``str`` index into its text (``text[:caret]`` is the text before it; C and Rust count bytes).

### Ui.set_max_chars(widget, max_chars)

Limit a text input or text area to `max_chars` characters (longer text is cut at once), or lift the limit with None.

### Ui.max_chars(widget)

A text input's or text area's character limit, or None.

### Ui.set_tab_completes(widget, on)

Make Tab in a text input queue ``"complete"`` instead of moving the focus on (True), or not (False): for completing
what was typed, as a path field does. Shift+Tab still moves back. ``ValueError`` for a widget that is not a text input.

### Ui.tab_completes(widget)

Whether Tab in a text input queues ``"complete"``.

### Ui.type_text(text)

Type `text` into the focused text input or text area at the caret, replacing its selection (a text area keeps line
breaks; other control characters are dropped), queuing ``"changed"``; or, in a focused list, tree, table or
thumbnail grid, find a row with it (type-ahead: the cursor goes to the first row from it whose first cell begins with
what was typed, case ignored, and the same letter again steps on through the rows starting with it; a pause of a
second of `Ui.step` starts again). Returns whether either took it, so the game should not take the text.
(`handle_event` does this for ``TEXTINPUT`` events.)

```python
from brightkiln import ui

u = ui.Ui(200, 60)
name = u.add_text_input(u.root, "Ad")
assert not u.type_text("a")                # nothing focused: not taken
u.focus(name)
assert u.type_text("a")
assert u.text(name) == "Ada" and u.caret(name) == 3
assert u.poll() == ui.UiEvent(name, "changed")
```

### Ui.viewport_point(widget, pos)

Where physical pixel `pos` falls in a viewport's image, as ``(x, y)`` in image pixels, or None outside
its visible content. Use it on clicks the UI did not consume: they are the game's.

### Ui.focus(widget)

Focus a shown, enabled button, checkbox, slider, text input or viewport.

### Ui.focused

The focused widget's id, or None.

### Ui.clear_focus()

Take focus away from any widget.

### Ui.key_nav

Whether keyboard navigation (Tab, the arrows, Enter and Space) is on (the default). Off leaves those keys
to the game; text editing and Escape still work.

### Ui.key(key, down, mods=0)

Key `key` (a ``K_*`` code) went down or up with modifiers `mods` (``KMOD_*`` bits, as in `Event.mods`).
Returns whether the UI consumed it (the game should skip it). With nothing focused, or a viewport focused, only Tab
(and Shift+Tab) is taken. A focused button or checkbox takes the arrows (moving the focus), Enter and Space (pressing
it) and Escape (``"back"``); a slider takes Left and Right as steps; a text input takes every key (Enter queues
``"submitted"``). With `key_nav` off, Tab, the arrows, Enter and Space are left to the game.

### Ui.handle_actions(actions, nav)

Move focus and press widgets from `actions` (an `actions.Actions`, read as of its last update) through
the actions named in `nav` (a `UiNav`): up, down, left and right move the focus to the nearest widget that way (from
nothing, to the first; left and right step a focused slider), accept presses the focused widget and back queues
``"back"``. Returns whether any of them was pressed. Call it once a frame, after `Actions.update`.

```python
import brightkiln as bk
from brightkiln import actions, ui

nav_actions = actions.Actions("button up = key up\nbutton down = key down\nbutton left = key left\n"
                              "button right = key right\nbutton ok = key return, pad south\nbutton back = key escape")
nav = ui.UiNav("up", "down", "left", "right", "ok", "back")
u = ui.Ui(200, 100)
play = u.add_button(u.root, "Play")
nav_actions.handle(bk.Event(bk.KEYDOWN, key=bk.K_DOWN, repeat=False))
nav_actions.update()
assert u.handle_actions(nav_actions, nav) and u.focused == play
nav_actions.close()
```

### Ui.pointer_moved(pos)

The pointer moved to physical pixel `pos`. Returns whether the UI consumed it.

### Ui.pointer_button(button, down, pos)

Mouse `button` (1 left, 2 middle, 3 right) went down or up at `pos`. Returns whether the UI consumed it.

### Ui.pointer_left()

The pointer left the window: nothing is hovered or held any more.

### Ui.handle_event(event)

Take a window `Event` into account (pointer motion, buttons, the wheel, leaving, focus, keys and typed
text). Returns whether the UI consumed it, so the game should skip it. Needs a library built with the
"window" feature. A press over a viewport is not consumed (it passes through to the game), and a left press focuses
the widget under it (or clears the focus).

```python no-run
for event in bk.event.get():
    if not menu_ui.handle_event(event):    # the UI did not use it: the game's
        game.handle(event)
```

### Ui.poll()

The next `UiEvent`, oldest first, or None (at most 4096 wait; older ones are dropped).

### Ui.clicked(widget)

Whether `widget` was clicked this frame (since the last draw).

### Ui.submitted(widget)

Whether the text input `widget` was submitted (Enter, or the accept action) this frame (since the last draw).

### Ui.imm(panel)

An `ui.Imm` for immediate-style frames building into the container `panel` (see below).

### Ui.imm_active

Whether an immediate-style frame is open on this Ui.

### Ui.draw(surface)

Draw the UI onto `surface` (within its clip rectangle). Ends the frame.

### Ui.draw_canvas(canvas)

Draw the UI onto a `gpu.Canvas`: the same pixels as `draw`, within 2 per channel. Ends the frame.

### Ui.draw_list()

The commands that draw the UI, as a list of `DrawCmd`, in physical pixels, back to front (for your own renderer).
Ends the frame.

```python
from brightkiln import ui

u = ui.Ui(120, 40)
u.add_label(u.root, "Hi")
cmds = u.draw_list()
assert [c.kind for c in cmds] == ["push_clip", "text", "pop_clip"]   # the root clips; a plain label is its text
assert cmds[1].text == "Hi" and cmds[1].font == ui.BUILTIN_FONT
```

### Ui.add_split(parent, orientation='horizontal')

Add a split: its children are panes side by side (``"horizontal"``) or one under another
(``"vertical"``), with a bar between each pair that the user drags (or moves with the keys) to share the
room. Returns its id.

### Ui.split_orientation(widget)

A split's orientation, ``"horizontal"`` or ``"vertical"``.

### Ui.set_pane_weight(pane, weight)

Set a split pane's weight (above 0, finite; 1 by default): panes share the split's length by weight, and
the user's drags change the weights.

### Ui.pane_weight(pane)

A split pane's weight.

### Ui.add_tabs(parent)

Add tabs: one page (child) shows at a time under a strip of headers; a click on a header picks its page
(``"changed"``), a drag along the strip reorders the pages (``"reordered"``). Returns its id.

### Ui.set_tab_title(page, title)

Set the header title of a page of tabs (its own text by default: none).

### Ui.tab_title(page)

The header title of a page of tabs.

### Ui.set_tab_closable(page, on=True)

Make a page of tabs closable (0.34): its header shows a close mark, and a click on it (or a middle click on the
header) queues ``"close_requested"`` on the page; the page stays until you remove it.

### Ui.tab_closable(page)

Whether a page of tabs is closable.

### Ui.select_tab(page)

Show a page of its tabs (no event is queued).

### Ui.selected_tab(tabs)

The page tabs show, or None if they have no pages.

### Ui.tab_rect(page)

Where a page's header is, ``(x, y, w, h)`` in physical pixels as of the last layout, or None if it is not
shown.

### Ui.add_scroll(parent)

Add a scroll box: its children (laid out as a column) scroll inside it, with scrollbars, the wheel, Page
Up/Down and dragging (``"scrolled"``). Returns its id.

### Ui.set_scroll_axes(widget, x, y)

Which axes a scroll box scrolls along (both by default); along the others its content is as wide (or
tall) as the box.

### Ui.scroll_axes(widget)

Which axes a scroll box scrolls along, ``(x, y)`` bools.

### Ui.set_scroll_offset(widget, offset)

Scroll a scroll box, view or text area to `offset` ``(x, y)`` in logical pixels (kept within its content
at the next layout). No event is queued.

### Ui.scroll_offset(widget)

How far a scroll box, view or text area is scrolled, ``(x, y)`` in logical pixels.

### Ui.scroll_content_size(widget)

The size of what a scroll box, view or text area scrolls over, ``(w, h)`` in logical pixels as of the
last layout.

### Ui.scroll_into_view(widget)

Scroll every scroll box around `widget` just enough to show it (as of the last layout).

### Ui.pointer_wheel(dx, dy, pos)

The mouse wheel turned by `dx`, `dy` lines (40 logical pixels each; positive: right / up, as window events
report it) with the pointer at `pos`: the innermost scroller there that can move that way takes it. Returns
whether the UI consumed it (the pointer is over a widget other than a viewport).

### Ui.add_dock(parent)

Add a dock: panels in a tree of splits and stacks of tabs, plus floating windows, that the user
rearranges by dragging tabs (``"docked"``). Returns its id.

### Ui.add_dock_panel(dock, name, title)

Add a panel to a dock's first stack: `name` (1 to 64 of ``A-Z a-z 0-9 _ - .``, unique in the dock) names
it in layouts, `title` is its tab's. Put its content in it as in a column. Returns its id.

```python
from brightkiln import ui

u = ui.Ui(800, 600)
dock = u.add_dock(u.root)
u.set_size(dock, ui.Size.fill(), ui.Size.fill())
scene = u.add_dock_panel(dock, "scene", "Scene")
outline = u.add_dock_panel(dock, "outline", "Outline")
props = u.add_dock_panel(dock, "props", "Properties")
u.dock_move(outline, ui.DockTarget.split(u.dock_root(dock), "left"))
u.dock_move(props, ui.DockTarget.float((480, 40, 260, 300)))
saved = u.dock_layout_text(dock)
u.dock_move(props, ui.DockTarget.tab(u.parent(scene)))   # the user moves things around...
u.set_dock_layout_text(dock, saved)                      # ...and a saved layout puts them back
assert len(u.dock_floats(dock)) == 1
try:
    u.set_dock_layout_text(dock, "brightkiln dock 1\nnonsense\n")
except ui.DockLayoutError as e:
    assert e.line == 2
```

### Ui.dock_move(panel, target)

Move a dock's panel to `target` (a `DockTarget`). No event is queued.

### Ui.dock_panel(dock, name)

A dock's panel named `name`, or None.

### Ui.dock_panel_name(panel)

A dock panel's name.

### Ui.dock_panels(dock)

A dock's panels, in the order they were added.

### Ui.dock_root(dock)

The root of a dock's main tree (a split or a stack), or None.

### Ui.dock_floats(dock)

A dock's floating windows, bottom to top.

### Ui.dock_of(widget)

The dock that manages `widget` (a panel, stack, split or floating window), or None.

### Ui.raise_float(float_window)

Put a floating window on top of its dock's others.

### Ui.set_float_rect(float_window, rect)

Move and size a floating window: `rect` is ``(x, y, w, h)`` in logical pixels, relative to its dock's
content box.

### Ui.float_rect(float_window)

A floating window's ``(x, y, w, h)``, as set.

### Ui.dock_layout_text(dock)

A dock's arrangement as layout text (``brightkiln dock 1``; see the tutorial's section 16).

### Ui.set_dock_layout_text(dock, text)

Rearrange a dock from layout text. Wrong text raises `DockLayoutError` (a ``ValueError``) with its line;
nothing changes then.

### Ui.save_dock_layout(dock, path)

Write a dock's layout text to the file at `path` (``OSError`` if it cannot be written).

### Ui.load_dock_layout(dock, path)

Rearrange a dock from the layout text file at `path` (``OSError`` if it cannot be read,
`DockLayoutError` if the text is wrong).

### Ui.add_list(parent)

Add a list: rows from a `RowSource` (`set_view_source`), only the visible ones made, so it can show
millions. Returns its id. With focus, typing finds a row (`Ui.type_text`). In views that select several, a drag from
empty space, or from a row past its text, draws a rubber band selecting what it meets (Shift adds to the selection,
Ctrl toggles, Escape puts it back; the view scrolls on `Ui.step` while the pointer is past its top or bottom), and a
plain click on empty space clears the selection. Rows with `ViewRow.movable` can be dragged among their siblings
(``"row_moved"``).

### Ui.add_tree(parent)

Add a tree: a list whose rows can have children, shown when expanded. Returns its id.

### Ui.add_table(parent)

Add a table: a tree with columns (`add_table_column`) under a header. Returns its id.

### Ui.set_view_source(view, source)

Give a view its rows: a `RowSource` (or None for none). Its methods run during layout and input calls;
an exception in one is raised after that call returns.

```python
import brightkiln as bk
from brightkiln import ui


class Files(ui.RowSource):
    """Two folders (keys 1 and 2) with 500 files each (key folder * 1000 + index)."""

    def count(self, parent):
        return 2 if parent is None else (500 if parent < 1000 else 0)

    def row(self, parent, index, row):
        if parent is None:
            row.key, row.has_children = index + 1, True
            row.cell(f"folder {index + 1}")
        else:
            row.key = parent * 1000 + index
            row.cell(f"file {index}.png").cell(f"{index * 3} KB")

    def parent(self, key):
        return None if key < 1000 else key // 1000


u = ui.Ui(400, 300)
table = u.add_table(u.root)
u.set_size(table, ui.Size.fill(), ui.Size.fill())
u.add_table_column(table, "Name", ui.Size.fill())
u.add_table_column(table, "Size", 80)
u.set_view_source(table, Files())
u.set_expanded(table, 2, True)
assert u.view_row_count(table) == 502 and u.view_row_at(table, 2) == 2000
u.focus(table)
u.set_view_cursor(table, 1)
u.key(bk.K_RIGHT, True)
assert u.poll() == ui.UiEvent(table, "expanded", key=1)
```

### Ui.view_invalidate(view)

Tell a view its data changed: it asks its source again at the next layout.

### Ui.view_row_count(view)

How many rows a view shows (expanded children included).

### Ui.view_row_at(view, index)

The key of the view's shown row `index`, or None.

### Ui.view_row_index(view, key)

Where the row with `key` shows (its index among shown rows), or None if it does not show.

### Ui.view_row_at_point(view, pos)

The key of the row at physical pixel `pos` (as of the last layout), or None.

### Ui.set_rows_move_anywhere(view, on=True)
Lets a tree's (or table's) movable rows be dragged anywhere (0.34): between any two rows, or into a row that
holds rows (`ViewRow.holds_rows`, its middle third), never into themselves or a row under them. A move under another
parent queues ``"row_moved_to"`` with `UiEvent.parent` (None for the top level) and `UiEvent.index`; one among its
siblings still ``"row_moved"``. Other views raise `BrightkilnError`.

### Ui.set_selection_mode(view, mode)

How a view's rows are selected: ``"none"``, ``"single"`` (the default) or ``"multi"`` (Ctrl+click,
Shift+click, Space, Ctrl+A). A narrower mode trims the selection.

### Ui.set_rows_drag_out(view, on=True)

Lets a view's rows (a thumbnail grid's items) be dragged out of it (0.36). A press on one that becomes a drag queues
``"drag_out"``; what is dragged is the view's selection (`Ui.selection`), several rows staying selected while one of them
is pressed. The press is over for the `Ui` then: while the button is held, give what the rows stand for to the system
([Window.drag_files](#windowdrag_filespaths) for files). Movable rows move instead, and a drag from empty space, or from a
row past its text, is still a rubber band.

### Ui.selection_mode(view)

A view's selection mode.

### Ui.selection(view)

The keys of a view's selected rows, smallest first.

### Ui.is_selected(view, key)

Whether the row with `key` is selected.

### Ui.set_selection(view, keys)

Select exactly the rows with these keys (no event is queued); more than one only in ``"multi"``.

### Ui.view_cursor(view)

The key of a view's cursor row (where the keys act; read it on ``"submitted"``), or None.

### Ui.set_view_cursor(view, key)

Move a view's cursor to the row with `key` (it must show), without selecting it.

### Ui.scroll_to_row(view, key)

Scroll a view to show the row with `key`. Returns whether it shows (its parents expanded).

### Ui.set_expanded(view, key, expanded)

Expand or collapse a tree's or table's row (no event is queued).

### Ui.is_expanded(view, key)

Whether the row with `key` is expanded.

### Ui.add_table_column(table, title, width=None)

Add a column to a table with header `title` and width rule `width` (`Size`; ``ui.FIT`` by default).
Returns its index.

### Ui.remove_table_column(table, column)

Remove a table's column (later ones move down by one).

### Ui.table_column_count(table)

How many columns a table has.

### Ui.set_column_width(table, column, width)

Set a table column's width rule (`Size`); the user can resize it by dragging its edge.

### Ui.column_size(table, column)

A table column's width rule (`Size`).

### Ui.column_width(table, column)

A table column's width in logical pixels, as of the last layout.

### Ui.set_column_title(table, column, title)

Set a table column's header title.

### Ui.column_title(table, column)

A table column's header title.

### Ui.set_sort_indicator(table, column, ascending=True)

Show the sort arrow on `column` (up when `ascending`), or on none with None.

### Ui.sort_indicator(table)

The column with the sort arrow and its direction, ``(column, ascending)``, or None.

### Ui.set_modifiers(mods)

The modifier keys held (``KMOD_*`` bits), for clicks (Ctrl+click, Shift+click). `key` and `handle_event`
keep them up to date; call this when clicks come through `pointer_button` and keys do not.

### Ui.step(dt)

Advance the UI's clock by `dt` seconds (0 or more): call it on the fixed step. It times double clicks and
text undo groups and scrolls a text drag-selection; without it no press counts as a double click.

### Ui.time

Seconds stepped so far (`step`).

### Ui.add_text_area(parent, text='')

Add a text area holding `text`: multi-line editing with selection, undo, the clipboard, wrapping and
scrolling. Returns its id.

### Ui.text_selection(widget)

A text input's or text area's selection, ``(anchor, caret)`` as ``str`` indices (equal when nothing is
selected).

### Ui.set_text_selection(widget, anchor, caret)

Select from ``str`` index `anchor` to `caret` (equal: just place the caret); ``ValueError`` past the end.

### Ui.selected_text(widget)

The selected text (empty when nothing is selected).

### Ui.text_len(widget)

The length of a text input's or text area's text as ``len()`` counts it (characters; a line break counts 1). What `set_max_chars` limits.

### Ui.text_line_count(widget)

How many lines a text input's or text area's text has (line breaks plus 1).

### Ui.replace_range(widget, start, end, text)

Replace ``str`` indices `start` to `end` with `text` (undoable on its own; no event is queued).

### Ui.set_find(widget, query, *, match_case=False, whole_word=False)

Look for `query` in a text input or text area (0.36; an empty one ends it): every match is underlaid with the theme's
`find_match` colour, the one selected with `find_current`, as the text changes. Text matches as `unicode.find_all`
says: case ignored unless `match_case`, however accents were typed, whole words only with `whole_word`; a text
area's query may hold line breaks. The selection stays: go to a match with `find_next`.

### Ui.find_query(widget)

What `set_find` looks for in a text input or text area: ``(query, match_case, whole_word)``, or None.

### Ui.find_next(widget, forward=True)

Select the next match after the selection (or the last before it), round the text's ends, and scroll to it; a
selection that is no match is searched too. Whether there is a match. No event is queued.

### Ui.find_status(widget)

``(current, count)``: which match is selected, from 1 (0 when the selection is not a match), and how many there are.

### Ui.replace_match(widget, text)

Replace the match selected with `text` and select the next one (one undo step, no event); when the selection is not a
match, only go to the next. Whether it replaced: not when `text` does not fit `set_max_chars` either. In a rich text
area `text` takes the style and link of the match's first character.

### Ui.replace_all(widget, text, *, in_selection=False)

Replace every match (with `in_selection`, those wholly inside the selection) with `text` as one undo step (no event),
stopping before the first that would take the text past `set_max_chars`: how many. The selection stays on the text
it was on.

### Ui.add_find_bar(parent, field)

Add a find bar for the text input or text area `field` under `parent` (0.36): a field for the query, the number of
matches, buttons to the next and the one before, boxes for matching case and whole words, and, opened for replacing,
a field and buttons to replace one match or all. It is hidden, taking no room, until `open_find_bar` or Ctrl+F in
`field` opens it (Command+F on a Mac; Ctrl+H or Command+Alt+F for replacing; Ctrl+G and Ctrl+Shift+G step through the
matches; Escape in the bar closes it). Its own events are not queued; replacing from it queues ``"changed"`` on
`field`. ``ValueError`` if `field` has a bar already. The text guide has more on it.

### Ui.open_find_bar(bar, replace=False)

Open a find bar (with `replace`, its replacing parts too) and give its query the focus. Text selected on one line in the
field becomes the query; text selected over several is what "In selection" keeps Replace all to.

### Ui.close_find_bar(bar)

Close a find bar: it hides, the field's matches are no longer underlaid, and the focus goes back to the field if it was
in the bar.

### Ui.is_find_bar_open(bar)

Whether a find bar is open.

### Ui.find_bar_part(bar, part)

The widget a find bar is made of for `part` (one of `FIND_BAR_PARTS`), to focus or style it, or to give its text in
another language with `set_text`.

### Ui.set_wrap(widget, wrap)

Wrap a text area's lines at its width, or let them run on (scrolling sideways; the default). A label (0.35)
wraps at the width the layout gives it, its height following its lines.

### Ui.wrap(widget)

Whether a text area or a label wraps its lines.

### Ui.set_wrap_width(widget, width)

Wrap a label at a fixed width in logical pixels (1 to 1e6), or None to stop (0.35). `Ui.wrap_width(widget)` gives
it (None for none).

### Ui.set_text_align(widget, align)

How a label's, text input's or text area's lines sit in their box: one of `ui.TEXT_ALIGNS` (0.35).
`Ui.text_align(widget)` gives it.

### Ui.set_text_overflow(widget, overflow)

`"clip"` (the default) or `"ellipsis"`, one of `ui.TEXT_OVERFLOWS`, for a label's text that does not fit (0.35).
`Ui.text_overflow(widget)` gives it.

### Ui.set_max_lines(widget, lines)

Show at most `lines` lines of a label, or None for all (0.35). `Ui.max_lines(widget)` gives it.

### Ui.is_truncated(widget)

Whether a label's text was not all shown at the last draw (0.35).

### Ui.add_rich_label(parent, rich)

Add a label showing a `text.RichText` (copied; 0.35). `Ui.set_rich_text(widget, rich)` shows one in a label or a
text area (0.36) and `Ui.rich_text(widget)` gives a copy (None for a plain label or text area; a text area's read
back flat, one span per run of one style, links as tagged spans around them).

### Ui.add_rich_text_area(parent, rich)

Add a text area showing a `text.RichText` (copied; 0.36): its spans folded into flat runs of one style and one tag
each, under its root style (over the area's font, size and colour), the same look but not the same nesting. Typed
text takes the style of the character before it (at a line's start, the one after; on an empty line, the end of the
line before), and a link's tag only inside the link. See the text guide's "Rich text areas".

### Ui.apply_text_style(widget, start, end, style)

Apply a `text.Style` (or CSS text) to `str` indices `start` to `end` of a text area, property by property: what it
sets replaces what the text had, what it leaves unset stays (`em` sizes of the area's root size, `bolder` from the
root's weight); a plain area becomes rich (0.36). One undo step (none when nothing changes); the selection stays; no
event. With `start == end` at the caret and nothing selected, the style waits for the next typed text.
`ValueError` for other widgets or a range outside the text. `Ui.style_selection(widget, style)` does it on the
selection.

### Ui.clear_text_style(widget, start, end, properties=None)

Take properties off `str` indices `start` to `end` of a text area, back to its root style's (0.36): `properties`
is a list of CSS names (`"font"` and `"text-decoration"` name all of theirs), None for every property. Links stay.
One undo step, as `apply_text_style`.

### Ui.set_text_link(widget, start, end, tag)

Make `str` indices `start` to `end` of a text area a link with `tag` (an int of the program's own), or no link with
0, as one undo step (0.36).

A rich text area's links (0.36): Ctrl+click (Command+click on a Mac), or Ctrl+Enter with the caret in one, queues
a `"link"` event with the area as its widget; `Ui.hovered_link()` reports them; the hand cursor shows only while
the modifier is held. Copying from a rich area and pasting the same text into one carries its styles and links
(Ctrl+Shift+V pastes plain).

### Ui.text_style_at(widget, start, end)

The style of `str` indices `start` to `end` of a text area, for a toolbar (0.36): a `text.Style` with every property
set to its value there, resolved (`weight` 400, the size in pixels, the theme's text colour), and unset where the
range's text differs in it. With `start == end`, the style text typed there would take.

### Ui.set_placeholder(widget, text)

A text input's or text area's text shown while it is empty (0.35). `Ui.placeholder(widget)` gives it.

### Ui.set_window_focus(focused)

Whether the window has the keyboard focus: while it does not, the caret is hidden (0.35).

### Ui.font_set()

A copy of the UI's `text.FontSet` (0.35).

### Ui.draw_layout_glyphs(index)

The glyphs (`text.Glyph`) of the `"layout"` command at `index` of the last `draw_list`, placed in physical pixels,
coloured as drawn (0.35); `Ui.glyph_bitmap(glyph)` gives each one's `text.GlyphBitmap`,
`Ui.draw_layout_decorations(index)` the line's decorations and `Ui.draw_layout_to(index, surface)` draws the line.

### Ui.set_undo_limit(widget, limit)

How many undo steps a text input or text area keeps (1000 by default; 0 keeps none).

### Ui.undo_limit(widget)

How many undo steps a text input or text area keeps.

### Ui.undo(widget)

Undo the last edit or styling (no event is queued). Returns whether there was one.

### Ui.redo(widget)

Redo the last undone edit (no event is queued). Returns whether there was one.

### Ui.can_undo(widget)

Whether there is an edit to undo.

### Ui.can_redo(widget)

Whether there is an undone edit to redo.

### Ui.set_clipboard(get=None, set=None)

Set the clipboard copy, cut and paste use: `get()` returns its text (or None) and `set(text)` puts text
on it. With neither, the Ui goes back to its own (a string kept in it, the default). An exception in one is
raised after the call that ran it.

```python
import brightkiln as bk
from brightkiln import ui

board = []
u = ui.Ui(300, 200)
u.set_clipboard(get=lambda: board[-1] if board else None, set=board.append)
area = u.add_text_area(u.root, "copy me\nand me")
u.focus(area)
u.set_text_selection(area, 0, 7)
u.key(bk.K_c, True, bk.KMOD_CTRL)
u.set_text_selection(area, 14, 14)
u.key(bk.K_v, True, bk.KMOD_CTRL)
assert board == ["copy me"] and u.text(area) == "copy me\nand mecopy me"
assert u.undo(area) and u.text(area) == "copy me\nand me"
```

### Ui.ime_wanted()

Whether the focused widget takes text (a text input or text area): turn the platform's text input (IME)
on while it does.

### Ui.ime_preedit(text, cursor=None)

Show `text` being composed by an IME at the caret of the focused text widget, with its `cursor` range
``(start, end)`` as ``str`` indices of `text` (None: at its end); empty text ends the composition. Returns whether a text
widget has focus.

### Ui.ime_commit(text)

Commit `text` from an IME into the focused text widget (replacing the composition and the selection; its
own undo step; ``"changed"``). Returns whether a text widget has focus.

### Ui.ime_cancel()

Drop the IME composition. Returns whether a text widget has focus.

### Ui.ime_rect()

The focused text widget's caret rectangle ``(x, y, w, h)`` in physical pixels (as of the last draw), for
placing the IME's window, or None.

### ui.Imm(ui, panel)

The immediate-style helper (usually made by `Ui.imm`): for panels rebuilt from your own state each frame, such as
debug overlays and quick tools, describe the panel as calls inside ``with im:`` once per frame, after input and
before drawing. The calls make ordinary widgets in the container `panel` the first time and reuse them later: a call
takes last frame's widget with the same kind and place among the same-kind calls in its scope, or the same ``id=``
(give one to list items that come and go). Widgets not called in a frame are removed, and the panel's children follow
the call order (children made otherwise are kept after them). What the user did comes back from the next frame's
call; when your value changes instead, the widget follows it. All the `Ui` calls work on the widgets too.

```python
import brightkiln as bk
from brightkiln import ui

hud = ui.Ui(320, 240)
panel = hud.add_column(hud.root)
im = hud.imm(panel)
settings = {"sound": True, "volume": 0.5, "name": "Ada", "plays": 0}


def frame():
    with im:
        im.label("Settings")
        if im.created:
            hud.set_margin(im.last, ui.Edges(0, 0, 0, 8))  # style once, when it is made
        settings["sound"] = im.checkbox("Sound", settings["sound"])
        with im.row():
            im.label("Volume")
            settings["volume"] = im.slider(0, 1, settings["volume"])
        settings["name"] = im.text_input(settings["name"])
        if im.button("Play"):
            settings["plays"] += 1
        return im.last


play = frame()
hud.layout()
x, y, w, h = hud.rect(play)
hud.pointer_button(1, True, (x + 2, y + 2))
hud.pointer_button(1, False, (x + 2, y + 2))
assert frame() == play  # the same widget, and the click was answered
assert settings["plays"] == 1
hud.draw(bk.Surface((320, 240)))
```

A call outside a frame, a second frame opened on the same Ui, or an ``id=`` used twice by same-kind calls in one
scope raises ``ValueError``.

### Imm.panel

The container the frames build into.

### Imm.begin()

Start a frame (``with im:`` does this): the calls until `Imm.end` describe the panel.

### Imm.end()

Finish the frame (``with`` does this): close open scopes, remove the widgets not called this frame and put the rest
in call order.

### Imm.label(text, id=None)

A label showing `text`; returns its widget id.

### Imm.button(text, id=None)

A button showing `text`; True when it was clicked this frame (since the last draw).

### Imm.image(image, id=None)

An image widget showing registered image `image`; returns its widget id.

### Imm.checkbox(text, checked, id=None)

A checkbox showing `checked`; returns the state to keep: the user's toggle if there was one since the last call (then
`Imm.changed` is True), else `checked` (which the checkbox then shows).

### Imm.slider(min, max, value, id=None)

A slider over `min`..`max` showing `value` (limited to the range); returns the user's value if they moved it since
the last call (`Imm.changed`), else `value`. A changed range applies at once; set a step with `Ui.set_slider_step`
on `Imm.last`.

### Imm.text_input(text, id=None)

A single-line text input showing `text`; returns the user's text if they edited it since the last call
(`Imm.changed`), else `text`. `Imm.submitted` says whether Enter was pressed this frame.

### Imm.row(id=None)

Open a row scope, ``with im.row() as row:`` (`row` is its widget id); the calls inside go into it.

### Imm.column(id=None)

Open a column scope, ``with im.column() as col:``.

### Imm.grid(columns, id=None)

Open a grid scope with these column tracks (`Size` values or `ui.FIT`), ``with im.grid([ui.FIT, ui.Size.fill()]):``.
Changed tracks apply at once.

### Imm.split(orientation, id=None)

Open a split scope (``"horizontal"``: panes side by side, ``"vertical"``: one under another; a changed orientation
applies at once): ``with im.split("horizontal") as split:``. Each call inside is a pane; the weights live in the split,
so the user's bar drags persist (give first weights with `Imm.pane_weight`).

### Imm.scroll(id=None)

Open a scroll box scope: ``with im.scroll() as box:``; the user's scrolling persists.

### Imm.tabs(id=None)

Open a tabs scope for `Imm.tab` pages: ``with im.tabs() as tabs:``. Closing it keeps the pages in their order, so the
user's tab drags persist: a new page goes at the end, a page not called this frame is removed and the selected page
stays selected.

### Imm.tab(title, id=None)

Open a tab page (a column titled `title`) in a tabs scope: ``with im.tab("Scene") as shown:``, where `shown` says
whether the tabs show this page (as of this call). Call the page's content either way (a page whose calls are skipped
loses its widgets); use `shown` to skip expensive updates. `Imm.last` is the page.

```python
from brightkiln import ui

u = ui.Ui(480, 240)
panel = u.add_column(u.root)
im = u.imm(panel)
for frame in range(2):
    with im:
        with im.tabs() as tabs:
            for title in ("Scene", "Assets"):
                with im.tab(title) as shown:
                    im.label(title + (" (shown)" if shown else ""))
    if frame == 0:
        u.select_tab(u.children(tabs)[1])  # as a click on its header would
print([u.text(u.children(p)[0]) for p in u.children(tabs)])  # ['Scene', 'Assets (shown)']
```

### Imm.pane_weight(weight)

Give the current split pane (the last call's widget if it is one, else the innermost open scope that is one) its share
of the split, if this frame made it: later frames keep the user's bar drags.

### Imm.end_scope()

Close the scope opened last (``with`` does this).

### Imm.last

The widget of the last call this frame (None before the first), for any `Ui` call: sizes, styles, focus.

### Imm.created

Whether the last call made its widget (its first frame): the time to style it once.

### Imm.changed

Whether the user changed the last checkbox, slider or text input since its previous call.

### Imm.submitted

Whether the last widget is a text input submitted this frame.

### ui.Size(kind='fit', value=0.0)

A widget's length rule along one axis: `Size.fixed` (exact logical pixels, padding included), `Size.fit`
(just big enough for its content, the default; also ``ui.FIT``) or `Size.fill` (a share of the space left, by
weight). Wherever a size is taken, a plain number means `Size.fixed`.

### Size.fixed(px)

Exactly `px` logical pixels (0 to 1e6).

### Size.fit()

Just big enough for the content.

### Size.fill(weight=1.0)

A share of the space left, by `weight` (above 0).

### ui.Edges(left=0.0, top=0.0, right=0.0, bottom=0.0)

Space on each side in logical pixels. Wherever edges are taken, a number means all four sides, a pair
``(x, y)`` means left and right, top and bottom, and four numbers are ``(left, top, right, bottom)``.

### Edges.all(v)

The same on every side.

### Edges.xy(x, y)

`x` left and right, `y` top and bottom.

### ui.StateColors(background=(0, 0, 0, 0), border=(0, 0, 0, 0), text=(255, 255, 255, 255))

The colours of a widget in one state (``(r, g, b, a)`` tuples; fully transparent parts are not drawn).

### ui.WidgetStyle(normal=None, hovered=None, pressed=None, disabled=None, padding=None, text_px=16.0, border_width=0.0)

How one kind of widget (or one widget) looks: colours for the `normal`, `hovered`, `pressed` and `disabled`
states, the default `padding` (`Edges`), `text_px` (1 to 512) and `border_width` (0 to 64), in logical pixels.
Get one with `Ui.style` or from a `Theme`, change it, and set it with `Ui.set_style`.

### ui.Theme()

One `WidgetStyle` per kind of widget (`panel` for rows, columns, grids and anchor boxes; `label`, `button`,
`image`, `checkbox`, `slider`, `text_input` (text areas too), `viewport`) and part: `split` (bars), `tabs`, `tab`
(headers), `scroll`, `scrollbar`, `dock`, `float` (floating windows), `dock_preview` (drop targets), `view`, `row`
(view rows), `column_header`, `menu_bar` (the bar and its titles: `hovered` under the pointer, `pressed` while
open), `menu` (open menus; the border is also the separators' colour) and `menu_item` (rows: `hovered` the
highlighted one, `disabled` those that cannot be chosen; its padding is also the bar titles'), `dialog` (a dialog's
background, border and padding), `dialog_title` (its title bar) and `color_picker` (a picker's background and
padding; `normal.border` frames its square and strips, `normal.text` colours its markers). Then the `focus` outline and text `selection`
colours (transparent for none), `dim` (drawn over everything under the top open dialog; black at 40% by default) and
the lengths in logical pixels: the `Fit` widths of sliders and text inputs without padding (`slider_length`,
`text_input_length`), `split_width`, `scrollbar_width`, `dock_tear` (how far a tab is dragged out before it tears
off), `float_border` (resize edges), `dock_target` (drop target size) and `tree_indent`. Last the transition
times in seconds (0, the default, for none; they run on `Ui.step`): `hover_fade` (state colours blend), `tab_slide`
(a newly shown tab page slides in) and `float_fade` (a new floating window fades in). Then `thumbnail` (a thumbnail
grid's items: selected ones `pressed`, the one under the pointer `hovered`, the cursor's outlined in its border
colour while the grid has focus; the padding is around the thumbnail and under the label, the text size the
labels'), `placeholder` (what fills a grid's box until its thumbnail comes; transparent for nothing) and
`thumbnail_gap` (the space between a grid's items, in logical pixels). Last `caret_blink` (seconds per phase of a
focused text field's blinking caret, 0.5 by default; 0 for steady; on `Ui.step`'s clock) and `caret_width` (the
caret's width in logical pixels, 1). Then `selection_inactive` (0.36: what the selection is underlaid with while
the window is unfocused), `link` and `link_hover` (0.36: rich labels' links where their style sets no colour, and the
one under the pointer), `find_match` and `find_current` (0.36: what the matches of `Ui.set_find` and the one selected
are underlaid with). `Theme()` is the default dark theme.

### Theme.to_text()

The theme as theme text: every setting, one per line in a fixed order, with numbers that read back exactly
(`Theme.from_text(t.to_text()) == t`). ``ValueError`` if the theme is not valid. The format is in the tutorial's
section 16.

### Theme.from_text(text)

A theme read from theme text (a class method); settings left out keep the default theme's values. Wrong text raises
`ui.ThemeParseError` naming the line, and nothing is read.

```python
from brightkiln import ui

t = ui.Theme.from_text("brightkiln theme 1\nbutton.text_px = 20   # bigger buttons\n")
assert t.button.text_px == 20 and t.slider == ui.Theme().slider
try:
    ui.Theme.from_text("brightkiln theme 1\nfocus = 300 0 0\n")
except ui.ThemeParseError as e:
    assert e.line == 2
```

### Theme.load(path)

A theme read from the theme text file at `path` (a class method). ``OSError`` if it cannot be read,
`ui.ThemeParseError` if the text is wrong.

### Theme.save(path)

Write the theme as theme text to the file at `path`. ``ValueError`` if the theme is not valid, ``OSError`` if the file
cannot be written.

### ui.ThemeParseError

Theme text that could not be read (a ``ValueError``); its `line` attribute is the line number (from 1) and the
message says what is wrong.

### ui.UiNav(up, down, left, right, accept, back)

The actions (names or ids in an `actions.Actions`) that move focus and press widgets, for
`Ui.handle_actions`: `up`, `down`, `left`, `right`, `accept` (as Enter) and `back` (as Escape). Button actions bound
to a pad's d-pad and face buttons (and its stick, as ``pad left_y-`` and so on) give gamepad navigation.

### ui.UiEvent(widget, kind, key=None, column=None, ascending=None, anim=None, command=None, result=None)

Something that happened to a widget, from `Ui.poll`: `widget` (an id), `kind` (one of `EVENT_KINDS`) and its data:
`key` (the row's, for ``"expanded"``, ``"collapsed"`` and ``"toggled"``), `column` (for ``"sorted"`` and
``"column_resized"``), `ascending` (for ``"sorted"``), `anim` (for ``"anim_done"``), `command` (for
``"command"``) and `result` (a dialog's, for ``"dialog_closed"`` and ``"dialog_response"``); None where they do not
apply.

### ui.DrawCmd(kind)

One drawing step from `Ui.draw_list`, in physical pixels. `kind` says which attributes are used (the rest
are None): ``"rect"`` (`rect`, `color`), ``"rect_outline"`` (`rect`, `thickness`, `color`, drawn inward),
``"text"`` (`pos` of the top-left corner, `text`, `px`, `color`, `font`), ``"image"`` (`rect`, `image`, `src`,
`tint`), ``"push_clip"`` (`rect`), ``"pop_clip"`` and ``"layout"`` (0.35: one line of laid-out text, a wrapping,
rich or cut label's, with the same attributes as ``"text"``; `Ui.draw` draws it fully, styles included).

### ui.RowSource()

Where a view's rows come from (`Ui.set_view_source`): subclass it and override `count` and `row`. `parent` is
None for the top level and a row's key for its children. The view asks only for rows it shows and asks again
after `Ui.view_invalidate`; between those calls the answers must not change. The methods run inside Ui calls,
so they must not call that Ui; an exception in one is raised after the Ui call returns.

`key`, `parent` and `find` are optional: override `key` when making a row is slow, and `parent` in trees and
tables whose rows have children.

### RowSource.count(parent)

How many rows `parent` has.

### RowSource.row(parent, index, row)

Fill `row` (a `ViewRow`, its key preset to `index`) for row `index` of `parent`.

### RowSource.key(parent, index)

The key of row `index` of `parent` (by default: fill the row and read its key).

### RowSource.parent(key)

The key of the parent of the row with `key`, or None at the top level (the default).

### RowSource.find(parent, key)

The index of the row with `key` among `parent`'s rows, or None (by default: index `key`, then a scan).

### ui.ViewRow(key=0)

One row of a view, as `RowSource.row` fills it: `key` (an int naming the row, unique in the view and stable
while the data does not change; it comes set to the row's index), `cells` (a list of str, one per column; a list
or tree shows the first), `icon` (a registered image id, or None), `check` (None for no check box, else whether
it is checked), `has_children` (whether a tree's or table's row can be expanded), `movable` (whether the
user may drag it to another place among its siblings, which queues ``"row_moved"``), `holds_rows` (whether rows may
be dropped into it, in a tree whose rows move anywhere: `Ui.set_rows_move_anywhere`) and `dim` (its text drawn
dimmed, as undone steps in a history list).

### ViewRow.cell(text)

Add a cell's text (the next column); returns the row.

### ui.DockTarget(kind, node=0, index=0, side='left', rect=(0.0, 0.0, 0.0, 0.0))

Where `Ui.dock_move` puts a panel; make one with `DockTarget.tab`, `DockTarget.split` or
`DockTarget.float`.

### DockTarget.tab(stack, index)

Into `stack` (a dock's tabs) as a page at `index` among its pages (by default, or past the end: last).
The panel becomes the selected page.

### DockTarget.split(node, side)

Into a new stack on `side` (``"left"``, ``"right"``, ``"top"`` or ``"bottom"``) of `node`: a stack or
split of the dock (taking half its room), a floating window, or the dock itself (a quarter of it).

### DockTarget.float(rect)

Into a new floating window at `rect` ``(x, y, w, h)``, logical pixels relative to the dock's content
box; it goes on top.

### ui.DockLayoutError

Dock layout text that could not be read; `line` is its line number (from 1).


### ui.PropValue(kind, value=None, min=-inf, max=inf, step=0.0, options=())

A property's value, which picks its editor in an inspector; make one with the constructors below. `kind` is one of
`PROP_KINDS`; `value` is None (a group), a bool, a float, a str, the index of the option picked (a choice), a colour
tuple or a tuple of 2 to 4 floats (a vector); `min`, `max` and `step` bound numbers and vectors (infinite for no
bound, step 0 for any value); `options` is a choice's tuple of str. The inspector limits values to their range.

### PropValue.group()

A header that folds the deeper properties after it (``"expanded"`` / ``"collapsed"`` events with its key).

### PropValue.bool(value)

A checkbox.

### PropValue.number(value, min=-inf, max=inf, step=0.0)

A slider when both bounds are finite, else a text input that takes a number (Enter or leaving it commits).

### PropValue.text(value)

A text input (Enter or leaving it commits).

### PropValue.choice(index, options)

A button showing the option picked; a click, Enter or Right picks the next one, Left the one before.

### PropValue.color(color)

A swatch and a text input taking ``#rrggbbaa`` or ``#rrggbb``.

### PropValue.vector(values, min=-inf, max=inf, step=0.0)

2 to 4 number inputs side by side, each from `min` to `max` on `step`.

### ui.Property(key, name, value, depth=0, read_only=False)

One row of an inspector: `key` (unique in the inspector, stable while the property exists; edits and events name
it), `name`, `value` (a `PropValue`), `depth` (0 to 255: rows deeper than a group just before them belong to it)
and `read_only`.

### ui.PropertySource()

Where an inspector's properties come from (`Ui.set_inspector_source`): subclass it and override `count`, `property`
and, for editable properties, `set`. The methods run inside Ui calls, so they must not call that Ui; an exception
in one is raised after the Ui call returns.

### PropertySource.count()

How many properties there are.

### PropertySource.property(index)

The `Property` at `index`.

### PropertySource.set(key, value)

The user edited property `key` to `value` (a `PropValue`; a choice's `value` is the index picked). Return True to
accept it (an ``"edited"`` event follows) or False to refuse it (the default).

### ui.Anim(prop, to, duration)

An animation: `prop` (one of `ANIM_PROPS`) moves to `to` (up to 4 floats) over `duration` seconds after
`start_delay` seconds, eased `easing` (``"out_quad"`` by default). Animations move only with `Ui.step`, so they are
deterministic. An `Anim` is a plain value: make it with the constructors below (`.ease` and `.delay` return changed
copies) and start it with `Ui.animate` or `Imm.animate`, as often as you like.

```python
from brightkiln import ui

slide = ui.Anim.offset(0, 24, 0.3).ease("out_back").delay(0.1)
print(slide.prop, slide.to[:2], slide.easing, slide.start_delay)  # offset (0.0, 24.0) out_back 0.1
```

### Anim.offset(dx, dy, duration)

Move where the widget is drawn.

### Anim.opacity(opacity, duration)

Fade the widget and its children.

### Anim.tint(color, duration)

Tint the background toward a colour (alpha 0: none).

### Anim.size(width, height, duration)

Resize (its sizes become fixed).

### Anim.scroll(x, y, duration)

Scroll a scroll box.

### Anim.value(value, duration)

Move a slider (no ``"changed"`` event).

### Anim.ease(ease)

A copy eased `ease` (one of `EASES`).

### Anim.delay(seconds)

A copy that waits `seconds` before it starts.

### Ui.add_inspector(parent)

Add a property inspector: name and editor rows for a `PropertySource`'s properties, with groups that fold.

### Ui.set_inspector_source(inspector, source)

Give an inspector its properties (a `PropertySource`, or None) and read them. The Ui keeps the source until it is
replaced, cleared or its inspector is removed.

### Ui.inspector_refresh(inspector)

Read the properties again after the data changed. Rows are matched by key, so editors, focus, hover and folding carry
over. Edits made in the inspector need no refresh (the edited property is read again).

### Ui.inspector_widget(inspector, key)

The editor widget of property `key`, or None (no such property, or hidden under a collapsed group).

### Ui.set_inspector_name_width(inspector, width)

The name column's width in logical pixels (120 by default).

### Ui.inspector_name_width(inspector)

The name column's width.

### Ui.set_inspector_expanded(inspector, key, expanded)

Expand or collapse group `key` with no event.

### Ui.inspector_expanded(inspector, key)

Whether group `key` is expanded, or None if there is no such group.

### Ui.animate(widget, anim)

Start an `Anim` on `widget` from its current value (replacing one of the same property); returns its id. An
``"anim_done"`` event comes when it ends. A zero duration lands on the next `step`. ``"value"`` works only on sliders
and ``"scroll"`` only on scroll boxes; ``"size"`` makes both sizes fixed.

### Ui.cancel_anim(widget, prop)

Stop an animation where it is, with no event.

### Ui.finish_anims(widget)

Jump every animation of `widget` to its end (``"anim_done"`` events).

### Ui.animating(widget)

Whether any animation of `widget` runs or waits (theme transitions included).

### Ui.anim_value(widget, prop)

The current value of `prop` as 4 floats, or None if the widget does not have it: ``(dx, dy, 0, 0)`` for
``"offset"``, ``(opacity, 0, 0, 0)``, ``(r, g, b, a)`` for ``"tint"``, ``(width, height, 0, 0)`` for ``"size"`` (the
laid-out size of an axis that is not fixed), ``(x, y, 0, 0)`` for ``"scroll"`` and ``(value, 0, 0, 0)``.


### Ui.add_command(name=None)

Add a command, enabled and plain, and give its id (an int from 1). A `name` (1 to 64 ASCII letters, digits, ``.``,
``_`` or ``-``, unique) lets shortcuts text name it. Menu items and shortcuts run commands; each run queues a
``"command"`` event (a checkable command has already flipped).

### Ui.command(name)

The id of the command named `name`, or None.

### Ui.command_name(command)

A command's name, or None for an unnamed one.

### Ui.command_count()

How many commands there are; their ids run from 1 to it.

### Ui.set_command_enabled(command, on)

Enable or disable a command: its menu items grey out and its shortcuts do nothing (the key goes on to the focused
widget).

### Ui.command_enabled(command)

Whether a command is enabled.

### Ui.set_command_check(command, kind, group=0)

Make a command ``"none"`` (plain), ``"check"`` (running it flips it; its items show a check mark) or ``"radio"``
(one of radio group `group`: running it checks it and unchecks the group's others; its items show a dot), unchecked.

### Ui.command_check(command)

A command's kind and group: ``("none", 0)``, ``("check", 0)`` or ``("radio", group)``.

### Ui.set_command_checked(command, on)

Check or uncheck a checkable command (checking a radio command unchecks its group's others). Queues nothing.

### Ui.command_checked(command)

Whether a command is checked.

### Ui.platform

The keyboard conventions followed, one of `PLATFORMS`: by default those of the platform the library was built for.
Set it in tests and demos that must draw the same everywhere.

### Ui.bind_shortcut(command, chord, scope=None)

Bind a shortcut to a command. `chord` is its text: modifiers and a key joined by ``+`` (``"primary+s"``,
``"ctrl+shift+z"``, ``"f5"``), the modifiers ``primary`` (Cmd on a Mac, Ctrl elsewhere), ``ctrl``, ``shift``,
``alt`` and ``super``, the key named as in bindings text (``s``, ``f10``, ``pageup``, ``quote``). `scope` is None
(global) or a widget: the shortcut works while the focus is on it or inside it, and wins there over outer scopes.
``ValueError`` (naming the other command) if the keys are already bound in that scope on either platform; a command
has at most 32 shortcuts. A focused text input or text area keeps the keys it uses: plain and Shift keys, Ctrl+A, C,
X, V, Z, Y and the editing keys (Alt keys too on a Mac).

### Ui.unbind_shortcut(command, chord, scope=None)

Remove a shortcut from a command; whether it had it.

### Ui.clear_shortcuts(command)

Remove every shortcut of a command.

### Ui.shortcuts(command)

A command's shortcuts in the order bound: ``(chord_text, scope)`` pairs, the scope a widget or None.

### Ui.shortcut_label(chord)

How a menu shows a shortcut on this Ui's platform: ``"Ctrl+Shift+Z"``, or ``"Shift+Cmd+Z"`` on a Mac.

### Ui.set_scope_name(widget, name)

Name a widget's scope for the shortcuts text (``[canvas] tool.brush = b``); None takes the name away. Names are as
command names are, and unique.

### Ui.scope_name(widget)

A widget's scope name, or None.

### Ui.shortcuts_text()

The shortcuts of every named command as shortcuts text, for user settings: one line per command and scope, ``none``
for a named command without shortcuts (the format is in the tutorial's section 16). Shortcuts in unnamed scopes and of
unnamed commands are left out.

### Ui.set_shortcuts_text(text)

Read shortcuts text: every command it lists gets exactly the shortcuts it gives (in named scopes; those in unnamed
scopes are kept), the others keep theirs. Wrong text raises `ui.ShortcutParseError` naming the line, and nothing
changes.

### Ui.add_menu_bar(parent)

Add a menu bar, a row of menu titles, as the last child of `parent` (give it a `Fill` width to span it).

### Ui.add_menu(parent, title)

Add a menu titled `title` (``&`` marks the mnemonic, ``"&File"``; ``&&`` is a plain ``&``): to a menu bar, to a menu
(a submenu: a row with an arrow) or to any other container but tabs, docks and inspectors (a menu to open as a
context menu). Menus show only while open, as popups kept inside the viewport.

### Ui.add_menu_item(menu, text, command=None)

Add an item to a menu: its text (``&`` marks the mnemonic) and the command it runs (a new unnamed one if None). It
shows the command's check mark or dot and its first shortcut, greyed out while the command or the item is disabled.

### Ui.add_menu_separator(menu)

Add a separator line to a menu (separators at its ends or next to each other are not shown).

### Ui.menu_item_command(item)

The command a menu item runs.

### Ui.set_menu_icon(item, image)

Show a registered image before a menu item's text, as tall as the text (None: none).

### Ui.menu_icon(item)

A menu item's icon, or None.

### Ui.set_context_menu(widget, menu)

Open `menu` as the context menu of `widget` and of whatever inside it has none of its own: a right click, the Menu
key or Shift+F10 opens it (at the pointer, or under the focused widget). None takes it away.

### Ui.context_menu(widget)

The context menu set on `widget` itself, or None.

### Ui.open_menu(menu, x, y)

Open a menu with its corner at (x, y) in physical pixels (moved to stay inside the viewport), closing any open one.
Queues nothing.

### Ui.close_menus()

Close every open menu. Queues nothing.

### Ui.open_menus()

The open menus, outermost first.

### Ui.menu_target(menu)

The widget an open context menu was opened on (by the user), or None.

### Ui.menu_highlight()

The highlighted row (an item or submenu) of the innermost open menu, or None.

### Ui.menus_active()

Whether menus hold the keyboard: a menu is open, or a menu bar was reached from the keyboard. Keys and typed text then
go to the menus only.

### Ui.menu_title_rect(menu)

Where a menu bar's menu has its title, ``(x, y, w, h)`` in physical pixels as of the last layout, or None.

### Ui.menu_popup_rect(menu)

Where an open menu is, ``(x, y, w, h)`` in physical pixels, or None.

### Ui.menu_row_rect(row)

Where a row of an open menu is, ``(x, y, w, h)`` in physical pixels, or None when it does not show (scrolled out).

### Ui.add_color_picker(parent, rgba=(0, 0, 0, 255), depth=8)

Add a colour picker holding `rgba` (four codes at `depth` bits, 8 or 16: a document's depth) exactly, and return its
id: an HSV square (saturation left to right, value bottom to top) beside a hue strip and an alpha strip (drawn at
their physical size, in images the UI owns), the old colour (a click goes back to it) and the new one, preset swatches
and the recent colours, and R, G, B, A fields (codes), H, S, V fields (degrees and percent, with enough decimals that
typing back what is shown gives the same codes: 2 at 8 bits, 4 at 16) and a hex field. The pointer picks on the square
and strips (a press, then a drag); the arrow keys step the focused square (1%, 10% with Shift), hue strip (a degree,
10 with Shift) or alpha strip; fields take their text on Enter or when the focus leaves them, and text that does not
read goes back. A grey or black keeps its hue (and black its saturation). Each change the user makes queues
``"changed"`` on the picker; its own widgets' events are its own. Its parts cannot be removed or added to.

### Ui.color_picker_value(picker)

A picker's colour: four codes at its depth.

### Ui.color_picker_depth(picker)

A picker's depth: 8 or 16 bits.

### Ui.set_color_picker_value(picker, rgba)

Set a picker's colour (four codes at its depth); it also becomes the old colour. Queues nothing.

### Ui.color_picker_float(picker)

A picker's colour as four floats from 0 to 1 (code / largest code): what a document's tools take, exact at both
depths.

### Ui.set_color_picker_float(picker, rgba)

Set a picker's colour from four floats from 0 to 1, each rounded to the nearest code (values outside are clamped;
NaN and infinities raise ``ValueError``).

### Ui.color_picker_hsv(picker)

A picker's hue (degrees), saturation and value (0 to 1), as it holds them.

### Ui.set_color_picker_depth(picker, depth)

Change a picker's depth (8 or 16 bits): its codes convert (8 to 16 exactly, 16 to 8 to the nearest code) and its
fields follow.

### Ui.set_color_picker_swatches(picker, colors)

A picker's preset swatches: up to 16 ``(r, g, b[, a])`` 8-bit colours; a click picks one.

### Ui.set_color_picker_display(picker, transform)

Draws a picker's square, strips and swatches through an `imaging.Transform` (None: as they are), so they show the
stored colours as a document's display does (`imaging.Transform(doc.profile, view.display_profile)`); its colour and
fields stay the stored codes. Available once `brightkiln.imaging` is imported.

### Ui.color_picker_part(picker, part)

The widget a picker is made of for `part` (one of `PICKER_PARTS`): to focus, style or test it.

### Ui.recent_colors()

The recent colours (16-bit codes, newest first, at most 16), shared by every picker of this `Ui` and shown in each.
A colour dialog closed with OK adds its colour.

### Ui.add_recent_color(rgba)

Put a colour (16-bit codes) first in the recent colours (moved there if it is in them already; past 16 the oldest
goes).

### Ui.set_recent_colors(colors)

Replace the recent colours (16-bit codes, newest first; at most 16).

### Ui.recent_colors_text()

The recent colours as text for user settings: one ``#rrrrggggbbbb`` per line, with ``aaaa`` after it when not
opaque.

### Ui.set_recent_colors_text(text)

Read the recent colours from text (one colour per line, as `ui.parse_color` reads them at 16 bits; empty lines
skipped). ``ValueError`` for a bad line, and nothing changes.

### Ui.color_dialog(title, rgba=(0, 0, 0, 255), depth=8)

Open a colour dialog: a picker holding `rgba` at `depth` bits, OK (answering 1, the default) and Cancel (2, on
Escape); the square has the focus. Read the colour from `Ui.dialog_color_picker` when ``"dialog_closed"`` comes; OK
also adds it to the recent colours. Unlike the message and question dialogs it stays after closing: remove it, or open
it again.

### Ui.dialog_color_picker(dialog)

The picker of a colour dialog, or None for other dialogs.

### Ui.image_size(image)

The size ``(w, h)`` of an image: a registered one, or one the UI made for its widgets (ids from ``0x80000000``: a
picker's square, strips and swatches). ``ValueError`` for an unknown or freed id.

### Ui.image_pixels(image)

A copy of an image's pixels as a `Surface`, registered or owned by the UI: for apps that draw `Ui.draw_list`
themselves, whose ``"image"`` steps name both kinds. The UI's own images are drawn 1:1 at their widget's physical
size, and `Ui.update_image` refuses them.

### Ui.image_owner(image)

The widget an image the UI owns was made for, or None (a registered image, a freed id). Owned images are freed with
their widget, and their ids (the lowest free one first) given out again.

### Ui.owned_image_count()

How many images the UI owns now.

### Ui.add_thumbnail_grid(parent)

Add a thumbnail grid and return its id: items from a `RowSource` (`Ui.set_view_source`; the top level only, each
row's first cell its label and its `icon` shown until the thumbnail comes) as square thumbnails with labels, in rows
that wrap to the grid's width and scroll down, of which only the rows that show are asked for, laid out and drawn.
It is a view: `Ui.selection` (``"multi"`` at first), `Ui.view_cursor`, `Ui.view_invalidate` and the events are a
list's. A click selects an item, Ctrl+click toggles one, Shift+click selects a range; Left and Right move the cursor
by an item, Up and Down by a row, Page Up and Page Down by the rows that show, Home and End to the ends (Shift
extends, Ctrl moves only the cursor); Space toggles, Ctrl+A selects all, Enter or a double click queues
``"submitted"``. A right press on an item moves the cursor there (selecting just it unless it is selected already)
before a context menu opens; the Menu key opens it at the cursor's item. Labels too wide are cut and end in
``"..."``. An item that comes into view without a thumbnail queues ``"thumbnail_wanted"`` (its `key`), once while it
shows: answer with `Ui.set_thumbnail`. Until then its box shows the icon scaled to fit, or the theme's
`placeholder`. Typing finds an item by its label (`Ui.type_text`), a drag from the space between items draws a
rubber band (as in `Ui.add_list`), and `ViewRow.movable` items can be dragged to another place.

```python
from brightkiln import ui


class Names(ui.RowSource):
    def count(self, parent):
        return 100

    def row(self, parent, index, row):
        row.cell(f"Item {index}")


app = ui.Ui(480, 320)
grid = app.add_thumbnail_grid(app.root)
app.set_size(grid, ui.Size.fill(), ui.Size.fill())
app.set_view_source(grid, Names())
app.layout()
assert app.grid_columns(grid) == 4
assert [e.key for e in iter(app.poll, None)] == list(range(12))
```

### Ui.set_thumbnail(grid, key, surface)

Give the item with `key` its thumbnail: the grid keeps a copy of `surface` that fits its box at the physical size
(the picture as it is when it fits, else shrunk keeping its shape by an area average; never enlarged), replacing
any it had, and drops older copies if the budget is passed. Any key may be given, also one that does not show yet.
The copy is made for the current scale and size: after a change to either it is dropped and asked for again.
Nothing is queued. ``ValueError`` for a surface without pixels or a widget that is not a thumbnail grid.

### Ui.set_thumbnail_display(grid, transform)

Shows a grid's thumbnails through an `imaging.Transform` (None: as they are), as `Ui.set_color_picker_display` does
a picker's images. Each copy is mapped when it is made, so a new transform (or None) drops the copies and the items
that show are asked for again; icons are not mapped. Available once `brightkiln.imaging` is imported.

### Ui.forget_thumbnail(grid, key=None)

Drop the copy of one item's thumbnail, or of all with no `key` (the pictures changed): the items that show are
asked for again at the next layout.

### Ui.set_thumbnail_size(grid, size)

Set the side of a grid's thumbnail boxes in logical pixels, 16 to 1024 (96 at first). The copies made for the old
size are dropped at the next layout and asked for again.

### Ui.thumbnail_size(grid)

The side of a grid's thumbnail boxes, in logical pixels.

### Ui.set_thumbnail_budget(grid, nbytes)

Set how many bytes a grid's copies may take (4 per pixel; 64 MiB at first), dropping the least recently shown ones
now if they take more. Copies that show are kept past it, so 0 keeps only those.

### Ui.thumbnail_budget(grid)

How many bytes a grid's copies may take.

### Ui.thumbnail_usage(grid)

``(count, nbytes)``: how many copies a grid keeps now and how many bytes they take.

### Ui.thumbnail_image(grid, key)

The id of the image the UI owns holding an item's copy (read it with `Ui.image_pixels`), or None.

### Ui.thumbnail_rect(grid, key)

An item's thumbnail box, ``(x, y, w, h)`` in physical pixels as of the last layout, or None if the item does not
show (the box may reach past the grid's edges, which clip it).

### Ui.grid_columns(grid)

How many items a grid shows across, as of the last layout.

### Ui.add_dialog(title)

Make a modal dialog titled `title`, closed (open it with `Ui.open_dialog`), and return its id: a title bar over a
body (`Ui.dialog_body`, a scroll box for your widgets) and a row of buttons (`Ui.add_dialog_button`). It is not among
the root's children, and stays until removed; it can be opened again after it closes.

### Ui.dialog_body(dialog)

The scroll box holding a dialog's own widgets: add yours to it. It cannot be removed on its own.

### Ui.dialog_button_row(dialog)

The row a dialog's buttons are in (right-aligned under the body).

### Ui.add_dialog_button(dialog, text, result)

Add a button to a dialog's row answering `result` (an int from 0 to `2**32 - 1`): clicking it, or Enter while it is the
default, queues ``"clicked"`` and then closes the dialog with ``"dialog_closed"`` carrying `result` (or, while the
dialog holds, queues ``"dialog_response"``).

### Ui.dialog_button_result(button)

The result a dialog button answers, or None for any other widget.

### Ui.set_dialog_default(dialog, button)

The button Enter presses (one of the dialog's buttons, or None). Enter presses it unless the focus is on another
button, a text area, a list, a tree or a table; a focused text input is submitted first. A disabled default takes
Enter and does nothing.

### Ui.dialog_default(dialog)

The button Enter presses, or None.

### Ui.set_dialog_cancel(dialog, result)

The result Escape (or the back action) answers; None (the default for your own dialogs): Escape does nothing.

### Ui.dialog_cancel(dialog)

The result Escape answers, or None.

### Ui.set_dialog_hold(dialog, hold)

Make a dialog hold: its buttons, Enter and Escape queue ``"dialog_response"`` and leave it open, so you can check its
fields and close it yourself with `Ui.close_dialog`.

### Ui.dialog_hold(dialog)

Whether a dialog holds.

### Ui.open_dialog(dialog)

Open a dialog over everything, on top of any open ones, centred (at most the window less 16 logical pixels each side;
taller content scrolls in its body), with the theme's `dim` drawn under it. It takes the keyboard and the pointer
until it closes: presses, the wheel and motion outside it are taken and reach nothing, Tab and the arrows stay inside,
shortcuts are its own scopes' (global ones do not run), menu bars outside cannot be reached, and context menus inside
it work. Open menus close. The focus moves to its first focusable widget (or its default button) and comes back when
it closes. Opening an open dialog does nothing.

### Ui.close_dialog(dialog, result)

Close an open dialog with `result`, queuing ``"dialog_closed"``; a built-in dialog is removed (its id is gone after
the event). ``ValueError`` if it is not open. Removing an open dialog with `Ui.remove` closes it with no event.

### Ui.dialogs()

The open dialogs, bottom first (the last holds input).

### Ui.is_dialog_open(dialog)

Whether a dialog is open.

### Ui.message_dialog(title, text)

Open a message (`text`, one label per line, and an OK button; Enter and Escape answer `ANSWER_OK`) and return its id.
It is removed once closed.

### Ui.question_dialog(title, text, buttons="ok_cancel")

Open a question with `buttons` (one of `BUTTONS`; the first is the default, Escape answers the last, each answers its
``ANSWER_*``) and return its id. It is removed once closed.
### Imm.animate(anim)

Animate the last call's widget, starting only when the target changes (so it can be called every frame): the target
is compared with where the property is going (the running animation's target, else its value).

## ecs

`from brightkiln import ecs`: entities, components, systems and events, the Python face of `brightkiln::ecs` (the
C `bk_ecs_*` API underneath). The [tutorial](tutorial.md#17-entities-and-systems) walks through it.

An entity is an int (`generation << 32 | (index + 1)`; 0 never names one). A destroyed entity's slot is reused with
a new generation, so an old id stays dead. Components are named types with fields, stored per entity; events are
named types with fields that live for two steps. Wherever a component or event type is wanted, its `ComponentType` /
`EventType` or its name works. Field kinds and their Python values:

| kind | value |
| --- | --- |
| `"bool"` | `bool` |
| `"i32"`, `"u32"` | `int` (in range) |
| `"f32"` | `float` (stored as a 32-bit float) |
| `"vec2"` | `(x, y)` |
| `"color"` | `(r, g, b, a)` (``(r, g, b)`` accepted, alpha 255) |
| `"entity"` | `int`, or `None` for none |
| `"enum"` | an option name (an index is accepted) |
| `"text"` | `str` |

Everything is deterministic: queries, lists and events come in a fixed order for the same calls.

### ecs.ComponentType(id, name)

A component type: `id` and `name`. The built-in ones, the same in every world, are module attributes:
`ecs.Name` (1: `name` text), `ecs.Transform2D` (2: `pos` vec2, `angle` f32 degrees clockwise, `scale` vec2, relative
to the parent), `ecs.GlobalTransform2D` (3: the same fields, in the world; kept by `World.propagate_transforms`),
`ecs.Velocity` (4), `ecs.Sprite` (5), `ecs.SpriteAnim` (6), `ecs.Body` (7), `ecs.Collider` (8), `ecs.Emitter` (9)
and `ecs.CameraFollow` (10); `World.fields` lists any type's fields. Registered components get ids from 11.

### ecs.EventType(id, name)

An event kind: `id` and `name`. Built in: `ecs.Spawned` (1: `entity`), `ecs.Destroyed` (2: `entity`; sent for
children first), `ecs.ComponentAdded` (3) and `ecs.ComponentRemoved` (4) (`entity`, `component`: the component id),
`ecs.Contact` (5: `a`, `b`, `begin`) and `ecs.AnimFinished` (6: `entity`).

### ecs.EventCursor(next=0)

Where a reader is in one kind's events: `next` is the sequence number read from next.

### ecs.WorldTextError

A `ValueError` for world text that could not be read, with `line` and `column` (1-based, the column in characters; 0
when unknown) and `message`. `str(e)` is `line 3, column 9: msg` (`line 3: msg` without a column).

### ecs.World()

An empty world (with the built-in types). Use it as a context manager, or `close` it, to free it at once.
`len(world)` is how many entities are alive.

### ecs.World.close()

Free the native object now (later uses raise `BrightkilnError`). Closing twice is harmless.

### ecs.World.live_handles()

How many native world handles are open (static; for finding leaks).

### ecs.World.spawn()

Make an entity (no components, last among the roots) and return it.

### ecs.World.alive(entity)

Whether `entity` is alive.

### ecs.World.destroy(entity)

Destroy `entity` and all its descendants (False if it was not alive).

### ecs.World.destroy_keep_children(entity)

Destroy `entity` only: its children move to its parent (or the roots) where it was, keeping their place in the
world. False if it was not alive.

### ecs.World.entities()

The live entities, by slot index.

### ecs.World.clear()

Destroy every entity.

### ecs.World.tick

The current tick (it starts at 1). Adding or changing a component stamps it with the tick; `Schedule.run` advances
it before each system.

### ecs.World.advance_tick()

Advance the tick by one and return the new one.

### ecs.World.register(name, fields)

Register a component and return its `ComponentType`. `fields` is a list of `(name, kind)` pairs, with
`(name, "enum", [option names])` for an enum. Names are 1 to 64 letters, digits or `_`, not starting with a digit,
and unique. Its bytes (`bytes`) are laid out like a C struct of the fields in order (text fields kept apart).

### ecs.World.component(name)

The component named `name`, or None.

### ecs.World.components()

Every component type in id order (the built-ins first).

### ecs.World.fields(type)

A component or event type's fields, as `register` takes them.

### ecs.World.components_of(entity)

The components `entity` has, in id order.

### ecs.World.has(entity, component)

Whether `entity` is alive and has `component`.

### ecs.World.add(entity, component, **fields)

Give `entity` `component` (default fields if it had none), then set the given fields; True if it was newly added.
Defaults are zero, false, empty, none and the first option; the built-ins have their own (a `Transform2D` scale of
`(1, 1)`).

### ecs.World.remove(entity, component)

Take `component` from `entity`; False if it did not have it.

### ecs.World.get(entity, component)

`entity`'s `component` as a dict of field values (ValueError if it does not have it).

### ecs.World.get_field(entity, component, field)

One field's value.

### ecs.World.set(entity, component, **fields)

Set the given fields (marking the component changed at the current tick).

### ecs.World.bytes(entity, component)

The bytes of a registered component (little-endian, like a C struct of its fields). Built-in components are Rust
types and have no bytes (ValueError).

### ecs.World.set_bytes(entity, component, data)

Replace a registered component's bytes: exactly its size, bools 0 or 1 and enum indexes in range.

### ecs.World.added_tick(entity, component)

The tick at which `entity` got `component`, or None.

### ecs.World.changed_tick(entity, component)

The tick at which `entity`'s `component` last changed, or None.

### ecs.World.query(*with_, without=(), changed=(), added=(), since=None)

The entities with every component in `with_` and none in `without`, in the dense order of the smallest `with_`
component (by slot index if there is none). `changed` and `added` hold components changed / added after `since`, or
`(component, tick)` pairs. In a system, pass ``since=ctx.last_run`` to see what changed since it last ran.

### ecs.World.commands()

New `Commands` for this world.

### ecs.World.apply(commands)

Apply `commands` in order and empty them. An exception raised in a `Commands.push` function is raised here.

### ecs.World.register_event(name, fields)

Register an event kind (fields as for `register`) and return its `EventType`.

### ecs.World.event_type(name)

The event kind named `name`, or None.

### ecs.World.event_types()

Every event kind in id order (the built-ins first).

### ecs.World.send_event(kind, **fields)

Send an event with the given fields (the rest default) and return its sequence number (they increase across all
kinds). An event is kept for the step it is sent in and the next.

### ecs.World.read_events(kind, cursor)

The events of `kind` after `cursor` (an `EventCursor`, moved past them), oldest first, as `(seq, fields)` pairs.

### ecs.World.event_field(kind, seq, field)

One field of the event `seq` (ValueError once it is dropped).

### ecs.World.update_events()

Start a new step for events, dropping those from two steps ago (`Schedule.run` does this first).

### ecs.World.parent(entity)

`entity`'s parent, or None for a root.

### ecs.World.children(entity)

`entity`'s children in order.

### ecs.World.child_count(entity)

How many children `entity` has.

### ecs.World.roots()

The entities without a parent, in order.

### ecs.World.sibling_index(entity)

Where `entity` is among its parent's children (or the roots).

### ecs.World.descendants(entity)

`entity`'s descendants in preorder, not `entity` itself.

### ecs.World.set_parent(child, parent, index=None, keep_global=False)

Move `child` under `parent` (None: to the roots) at `index` among its new siblings (None: last; counted after taking
it out). With `keep_global`, its `Transform2D` is rewritten so it stays where it is in the world. Making an entity a
child of itself or of a descendant is ValueError.

### ecs.World.transform(entity)

`entity`'s `Transform2D` as a `Transform`, or None.

### ecs.World.set_transform(entity, transform)

Give `entity` the `Transform2D` `transform` (added if missing).

### ecs.World.velocity(entity), ecs.World.set_velocity(entity, velocity)

`entity`'s `Velocity` as an `ecs.VelocityValue`, or None; set it (added if missing) from one (0.36).

### ecs.World.sprite(entity), ecs.World.set_sprite(entity, sprite)

`entity`'s `Sprite` as an `ecs.SpriteValue`, or None; set it from one.

### ecs.World.collider(entity), ecs.World.set_collider(entity, collider)

`entity`'s `Collider` as an `ecs.ColliderValue`, or None; set it from one (a physics sync applies it at its next
push).

### ecs.World.camera_follow(entity), ecs.World.set_camera_follow(entity, follow)

`entity`'s `CameraFollow` as an `ecs.CameraFollowValue`, or None; set it from one.

### ecs.World.name(entity), ecs.World.set_name(entity, name)

`entity`'s `Name` as a str, or None; give it one (added if missing).

### ecs.World.body(entity)

The id of `entity`'s physics body (its `Body`, kept by a `PhysicsSync`), or None.

### ecs.VelocityValue, ecs.SpriteValue, ecs.ColliderValue, ecs.CameraFollowValue

The built-in components' fields as attributes, with the names and values `World.get` gives, made with keywords
(those left out take the C API's defaults: `bk_ecs_sprite_init`, `bk_ecs_collider_init`, `bk_ecs_camera_follow_init`):
`ecs.VelocityValue(linear=(0, 0), angular=0)`, `ecs.SpriteValue(image=0, frame=..., pivot=..., tint=..., flip_x=...,
flip_y=..., z=..., visible=...)`, `ecs.ColliderValue(shape="rect", size=..., offset=..., kind="static",
density=..., mass=..., restitution=..., friction=..., gravity_scale=..., layer=..., mask=..., sensor=...)` with
`ecs.ColliderValue.rect(kind, width, height, **fields)` and `ecs.ColliderValue.circle(kind, radius, **fields)`, and
`ecs.CameraFollowValue(offset=(0, 0), priority=0, active=True)`. Values are checked when made (`TypeError`,
`ValueError`) and compare equal field by field.

```python
from brightkiln import ecs

w = ecs.World()
e = w.spawn()
w.set_collider(e, ecs.ColliderValue.circle("dynamic", 8, restitution=0.5))
w.set_velocity(e, ecs.VelocityValue(linear=(30, 0)))
w.set_name(e, "ball")
print(w.name(e), w.collider(e).kind, w.velocity(e).linear)
```

### ecs.World.global_transform(entity)

`entity`'s `GlobalTransform2D` as a `Transform`, or None.

### ecs.World.propagate_transforms()

Set every `GlobalTransform2D` from the `Transform2D`s down the hierarchy (added where missing): the parent's world
transform composed with the child's.

### ecs.World.to_text()

The world as text: a `brightkiln-world 1` line (`brightkiln-world 2` when it has prefabs, which come first as `prefab`
blocks, and instances, written as `entity ... from "Prefab"` with only their differences), then each entity (`entity #n "Name"`) with its component lines
(`Comp field=value ...`) indented, children indented under their parent. `GlobalTransform2D`, `Name` and `Body` are
not written as component lines.

### ecs.World.load_text(text)

Add the entities in world text after the existing roots and return the new roots. If the text is bad, nothing is
added: `WorldTextError`.

### ecs.World.save(path)

Write the world text to a file (`OSError` if that fails).

### ecs.World.load(path, control=None)

`load_text` with a file's text (`OSError` if it cannot be read). With a [`Control`](#controlthreads0) whose flag
is set (checked every 1024 lines and 256 entities), `Cancelled`, and nothing is added.

### ecs.Commands(world)

Changes to make to `world` later, with `World.apply` (a system's own commands are applied after it returns). Entities
they spawn are made at once. A changed value is copied when it is recorded. Use it as a context manager or `close`
it; `len(commands)` is how many changes wait.

### ecs.Commands.close()

Free the native object, dropping the changes it holds (a system's commands are never closed).

### ecs.Commands.live_handles()

How many native commands handles are open (static).

### ecs.Commands.spawn()

Make an entity now and return it; its `Spawned` event is sent when the commands are applied.

### ecs.Commands.destroy(entity)

Record `World.destroy`.

### ecs.Commands.destroy_keep_children(entity)

Record `World.destroy_keep_children`.

### ecs.Commands.add(entity, component, **fields)

Record `World.add`.

### ecs.Commands.remove(entity, component)

Record `World.remove`.

### ecs.Commands.set(entity, component, **fields)

Record `World.set` (skipped when it no longer applies).

### ecs.Commands.set_parent(child, parent, index=None)

Record `World.set_parent`.

### ecs.Commands.send_event(kind, **fields)

Record `World.send_event`.

### ecs.Commands.push(fn)

Record calling `fn(world)` when the commands are applied.

### ecs.Schedule()

An ordered list of named systems. A system is any `fn(world, ctx)`, run with the `World` and a `SystemCtx`. Use it
as a context manager or `close` it; `len(schedule)` counts the systems and `name in schedule` finds one.

### ecs.Schedule.close()

Free the native object now (releasing its systems).

### ecs.Schedule.live_handles()

How many native schedule handles are open (static).

### ecs.Schedule.add(name, fn, before=None, after=None)

Add a system at the end, or just before / after the one named so. Names follow the component name rules and are
unique in a schedule.

### ecs.Schedule.remove(name)

Remove a system; False if there is none.

### ecs.Schedule.names()

The system names in run order.

### ecs.Schedule.last_run(name)

The tick of the system's last run (0 before its first), or None if there is no such system.

### ecs.Schedule.run(world, dt)

Run one step of `dt` seconds (finite, not negative): start a new step for events, then for each system in order
advance the tick, run it and apply its commands. Inside a system, the world can be used freely, but not run by a
schedule, closed, or given to this schedule's methods (ValueError). An exception raised in a system is raised here,
after the step.

### ecs.SystemCtx

What a system gets besides the world, valid only while it runs.

### ecs.SystemCtx.dt

The step length in seconds.

### ecs.SystemCtx.last_run

The tick of the system's previous run (0 on its first).

### ecs.SystemCtx.this_run

The tick of this run.

### ecs.SystemCtx.commands

The system's `Commands`, applied after it returns.

### ecs.SystemCtx.read(kind)

The events of `kind` sent since this system last read them, as `(seq, fields)` pairs: each event once, if the
system runs at least every other step.

### ecs.Transform(pos=(0, 0), angle=0, scale=(1, 1))

A 2D transform: `scale` first, then `angle` (degrees, clockwise on screen), then the move to `pos`. Its math runs in
the library (32-bit floats), matching Rust and C exactly.

### ecs.Transform.apply(point)

The world position of local `point` under this world transform.

### ecs.Transform.compose(local)

The world transform of a child with transform `local` under this world transform.

### ecs.Transform.local_of(world_transform)

The local transform that puts a child at `world_transform` under this world transform.

### ecs.World.integrate_velocity(dt)

Move the `Transform2D` of every entity with a `Velocity` and no `Body` by `dt` seconds (finite, not negative) of it;
angles stay below 360 in size.

### ecs.World.sprite_draws()

The visible sprites as `ecs.SpriteDraw` values in drawing order (by z; ties in hierarchy order), with their global
transforms worked out as `propagate_transforms` would.

### ecs.VelocitySystem()

A system for `ecs.Schedule.add` that runs `World.integrate_velocity` with the step's dt.

### ecs.PropagateSystem()

A system for `ecs.Schedule.add` that runs `World.propagate_transforms`.

### ecs.PhysicsSync(physics)

Keeps a `collide.World` (shared) in step with the entities that have a `Collider`: it makes, changes and removes
their bodies, moves bodies of moved entities, and copies moving bodies back. Bodies it did not make are never
touched. Give it to `ecs.Schedule.add` to run `update` with the step's dt (the schedule keeps it even after
`close`). A context manager.

### ecs.PhysicsSync.close()

Free the native object now (later uses raise BrightkilnError). Closing twice is harmless.

### ecs.PhysicsSync.live_handles()

How many native physics sync handles are open.

### ecs.PhysicsSync.physics

The `collide.World` it drives.

### ecs.PhysicsSync.push(world)

Bring the physics world up to date with `world`.

### ecs.PhysicsSync.step(dt)

Step the physics world by `dt` seconds; the number of fixed steps taken.

### ecs.PhysicsSync.pull(world)

Copy moving bodies' positions and velocities into `world` and send `ecs.Contact` events.

### ecs.PhysicsSync.update(world, dt)

`push`, `step` by `dt`, then `pull`.

### ecs.PhysicsSync.entity_of(body)

The entity of body id `body` (an entity's `Body` `id`), or None if this sync did not make it.

### ecs.PhysicsSync.bodies()

The bodies this sync made, as `(body, entity)` pairs by body id.

### ecs.AnimSync()

Plays the clips it knows by name into the `Sprite.frame` of entities with a `SpriteAnim`: loops wrap, a `"once"`
clip stops at its end and sends `ecs.AnimFinished`, unknown clips are skipped. A system for `ecs.Schedule.add`; a
context manager.

### ecs.AnimSync.close()

Free the native object now. Closing twice is harmless.

### ecs.AnimSync.live_handles()

How many native animation sync handles are open.

### ecs.AnimSync.add_clip(name, animation)

Add (or replace) clip `name`: a copy of the `Animation`.

### ecs.AnimSync.remove_clip(name)

Remove clip `name`; False if there was none.

### ecs.AnimSync.clip(name)

A copy of clip `name` as an `Animation`, or None.

### ecs.AnimSync.clip_names()

The clip names, sorted.

### ecs.AnimSync.update(world, dt)

Advance every playing `SpriteAnim` by `dt` seconds times its speed.

### ecs.EmitterSync(particles)

Makes, moves and ends the emitters of a `particles.ParticleSet` (shared) for entities with an `Emitter`, from named
presets; unknown presets are skipped. A system for `ecs.Schedule.add`; a context manager.

### ecs.EmitterSync.close()

Free the native object now. Closing twice is harmless.

### ecs.EmitterSync.live_handles()

How many native emitter sync handles are open.

### ecs.EmitterSync.particles

The `particles.ParticleSet` it drives.

### ecs.EmitterSync.add_preset(name, config)

Add (or replace) preset `name`: a copy of the `particles.EmitterConfig` (validated).

### ecs.EmitterSync.remove_preset(name)

Remove preset `name`; False if there was none.

### ecs.EmitterSync.preset(name)

A copy of preset `name`, or None.

### ecs.EmitterSync.preset_names()

The preset names, sorted.

### ecs.EmitterSync.entity_of(emitter)

The entity that owns emitter id `emitter` (an entity's `Emitter` `id`), or None.

### ecs.EmitterSync.update(world, dt)

Make, move and end emitters for `world`, then update the particle set by `dt`.

### ecs.CameraSync(camera)

Makes a `camera.Camera` (shared) follow the entity with the highest-priority active `CameraFollow`. A system for
`ecs.Schedule.add`; a context manager.

### ecs.CameraSync.close()

Free the native object now. Closing twice is harmless.

### ecs.CameraSync.live_handles()

How many native camera sync handles are open.

### ecs.CameraSync.camera

The `camera.Camera` it drives.

### ecs.CameraSync.update(world, dt)

Follow `world`'s target and update the camera by `dt`; the entity followed, or None (the camera stops following
only if this sync made it follow).

### ecs.CameraSync.target(world)

The entity a camera sync would follow in `world` (highest priority, first on a tie), or None.

### ecs.SpriteDraw

One sprite to draw, from `World.sprite_draws` (read-only).

### ecs.SpriteDraw.entity

The sprite's entity.

### ecs.SpriteDraw.image

The image key (`Sprite.image`).

### ecs.SpriteDraw.frame

The frame of the image's sprite sheet.

### ecs.SpriteDraw.z

The drawing order key (lower first).

### ecs.SpriteDraw.pos

The world position `(x, y)` the pivot goes to.

### ecs.SpriteDraw.angle

The global angle in degrees (clockwise on screen).

### ecs.SpriteDraw.scale

The global scale `(x, y)`.

### ecs.SpriteDraw.pivot

The pivot in the frame, in pixels from its top-left corner.

### ecs.SpriteDraw.flip_x

Whether the sprite is mirrored left to right.

### ecs.SpriteDraw.flip_y

Whether the sprite is mirrored top to bottom.

### ecs.SpriteDraw.tint

The tint `(r, g, b, a)`.

### ecs.SpriteDraw.place(size, sheet=None, camera=None)

Where the sprite's top-left corner lands for an image of `size` cut by `sheet` through `camera`, or None if it is off
screen or the frame is not in the sheet.

### ecs.draw_sprites(target, draws, images, camera=None)

Draw `draws` onto a `Surface` or a `gpu.Canvas` through `camera` (None: world = screen). `images` maps each image
key to its picture (a `Surface`, or a `gpu.Image` for a canvas) or to a `(picture, SpriteSheet)` pair; sprites with
a key not there are skipped. Software and GPU agree within 2 per channel.

### ecs.EntityInspector(world, entity=None)

Shows an entity's components in a Ui inspector (`ui.Ui.set_inspector_source`): a group per component in id order,
then its fields (key `component_id << 32 | (field + 1) << 8`). `GlobalTransform2D`, `Body` and entity fields are
read-only; editing a `Transform2D` updates the global transforms below it. While the world is busy on another
thread it shows what it last read and refuses edits. A context manager.

### ecs.EntityInspector.close()

Free the native object now (an inspector it was given to keeps showing it). Closing twice is harmless.

### ecs.EntityInspector.live_handles()

How many native inspector handles are open.

### ecs.EntityInspector.world

The `ecs.World` it shows.

### ecs.EntityInspector.entity

The entity shown, or None; set it to show another, then call `ui.Ui.inspector_refresh`.

### ecs.Outliner(world)

Shows a world's hierarchy in a Ui tree (`ui.Ui.set_view_source`): the roots at the top level, a row's key is its
entity and its one cell the entity's `Name` (else `#3v1`).

### ecs.Outliner.world

The `ecs.World` it shows.

### Components as data

A component can be written as data and read back, for saving worlds or editing components in any format:
`World.component_to_data` gives a dict of fields (vec2 as `[x, y]`, color as `"#rrggbbaa"`, enums by option name,
text as strings), and `World.component_from_data` sets a component from a dict, a `data.Node` or a
`data.Document`. Entity fields are written as numbers from an `ecs.EntityMap`, so the data does not depend on the
ids of one run.

```python
from brightkiln import data, ecs

with ecs.World() as w, ecs.EntityMap() as m:
    s = w.register("Stats", [("hp", "i32"), ("home", "vec2"), ("friend", "entity")])
    a, b = w.spawn(), w.spawn()
    w.add(a, s, hp=5, home=(1.0, 2.0), friend=b)
    m.insert(b)
    saved = data.dumps_json(w.component_to_data(a, s, m))
    print(saved)  # {"hp":5,"home":[1.0,2.0],"friend":1}

    c = w.spawn()
    with data.Document.parse(saved, "json") as doc:
        w.component_from_data(c, s, doc, m)
    assert w.get(c, s)["friend"] == b
```

### ecs.World.component_to_data(entity, component, map=None)

`entity`'s `component` as a dict of its fields in order; entity fields are their number in `map` (an
`ecs.EntityMap`; None: an empty one), or None when the entity has none or is dead.

### ecs.World.component_to_node(entity, component, parent, key=None, map=None)

Writes the component into a data document and returns its `data.Node`: added to `parent` (a Node: an array, an
element, or an object with `key`), or as the new root when `parent` is a `data.Document`.

### ecs.World.component_from_data(entity, component, src, map=None, *, unknown_fields=None, from_text=None, lenient=False, strict=False)

Sets `entity`'s `component` from `src` (a `data.Node`, a `data.Document` or plain objects; an XML element works too).
The component is added if missing; fields left out keep their values; nothing changes unless every field reads.
Entity numbers are looked up in `map`; null clears an entity field. Errors raise `data.DataError` with the position
(for Nodes) and the field path (`mode: "x" is not one of: calm, angry`, `target: no entity 7 in this document`).
The keywords are those of `data.from_data`.

### ecs.EntityMap()

Numbers for entities while components are written or read as data. Use it as a context manager, or `close` it.

### ecs.EntityMap.insert(entity)

The number of `entity`, giving it the next one (one past the highest) if it has none.

### ecs.EntityMap.bind(number, entity)

Gives `entity` the number `number` (as when loading): False when `number` is 0 or either is taken already.

### ecs.EntityMap.local(entity)

The number of `entity`, or None.

### ecs.EntityMap.entity(number)

The entity numbered `number`, or None.

### ecs.EntityMap.items()

Every `(number, entity)` pair, by number. `len(m)` is how many there are.

### ecs.EntityMap.close()

Frees the native object now (later uses raise `BrightkilnError`).

### ecs.EntityMap.live_handles()

How many native entity maps are open (for finding leaks).

### Prefabs

A prefab is a named entity tree to make copies of. `World.define_prefab` makes one from an entity and its
descendants (the entity becomes its first instance); `World.instantiate` makes another instance. Each instance can
change fields, add or remove components and children; defining the prefab again updates every instance, keeping
what each changed. An instance's root made into a prefab gives a variant: a prefab made from another one. World text,
`to_data` and the data files keep prefabs and write instances as their differences.

```python
from brightkiln import ecs

with ecs.World() as w:
    w.register("Stats", [("hp", "i32"), ("target", "entity")])
    ship = w.spawn()
    w.add(ship, "Stats", hp=10)
    gun = w.spawn()
    w.add(gun, ecs.Name, name="Gun")
    w.add(gun, "Stats", hp=3, target=ship)
    w.set_parent(gun, ship)
    w.define_prefab("Ship", ship)

    a = w.instantiate("Ship")
    (a_gun,) = w.children(a)
    assert w.get(a_gun, "Stats")["target"] == a  # references stay inside each copy
    w.set(a_gun, "Stats", hp=99)  # this instance's own change

    w.set(gun, "Stats", hp=4)
    w.set(ship, "Stats", hp=20)
    w.define_prefab("Ship", ship)  # every instance is updated...
    assert w.get(a, "Stats")["hp"] == 20
    assert w.get(a_gun, "Stats")["hp"] == 99  # ...but keeps what it changed
    assert w.prefab_names() == ["Ship"] and w.prefab_of(a) == "Ship"
    print(w.to_text())
```

### ecs.World.define_prefab(name, root)

Make the prefab `name` from `root` and its descendants (`root`'s own `Name` is not part of it); `root` becomes an
instance of it. If the prefab exists it is redefined: every instance is updated, fields still equal to the old
prefab's taking the new values, and components or children an instance added or removed staying so. A `root` that is
an instance of another prefab gives a variant of that one. `ValueError` for an empty name or a dead entity.

### ecs.World.instantiate(name, parent=None)

A new instance of the prefab `name`, named after it, last among `parent`'s children (None: the roots); returns its
root entity. Entity fields that point inside the prefab point inside the new copy. `ValueError` if there is no such
prefab (`no prefab "x"`) or `parent` is dead.

### ecs.World.prefab_names()

The prefab names, in name order.

### ecs.World.prefab_of(entity)

The name of the prefab `entity` is an instance root of, or None (also for the entities inside an instance).

### ecs.World.unlink(entity)

Make the instance `entity` a plain entity, keeping its components and children: later redefinitions leave it
alone. False if it was not an instance root.

### ecs.World.remove_prefab(name)

Remove the prefab `name`; its instances become plain entities. False if there is none. `ValueError` if another
prefab is made from it (`prefab "Ship" is used by prefab "Big"`).

### ecs.World.to_text_flat()

The world as `to_text` gives it, but with no prefabs: every entity written in full (`brightkiln-world 1`).

### The world as data

A whole world, prefabs included, can be written as data and read back in JSON, XML or the binary form (not CSV).
JSON and binary hold an object:
`{"format": "brightkiln-world", "version": 1, "prefabs": {name: entity}, "entities": [entity, ...]}`, each entity an
object of `id` (when something refers to it), `name`, `prefab` (made from), `components` (`{"Stats": {"hp": 3}}`;
an instance gives only changed fields), `remove` (prefab components it removed; `"Name"` for its name), `at` (edits
to prefab children by path: names joined by `/`, or `[index]`; `{"removed": true}` for a removed child) and
`children`. XML holds a `<world format="brightkiln-world" version="1">` element with `<prefab name=..>` and
`<entity id=.. name=.. prefab=..>` elements, components as elements with their fields as attributes (a vec2 as a
child `<field x=".." y=".."/>`), `<remove component=".."/>` and `<at path=..>`. Values are written as
`World.component_to_data` writes them; entity fields are ids (null or `""` for none).

Reading checks the world's own keys, elements and attributes always; component fields follow the keywords of
`data.from_data`. `load_data` ignores unknown fields by default; `read_data`, `load_json` and `load_data_file` are
strict unless given a mapping keyword. Errors raise `data.DataError` with the line, column (or binary byte offset)
and the path (`entities[0].components.Stats.hp: expected an integer, found a string`); nothing changes on an
error. Reading has no depth limit unless `max_depth` is given, so worlds of any depth load.

```python
from brightkiln import data, ecs

with ecs.World() as w:
    w.register("Stats", [("hp", "i32"), ("speed", "f32")])
    hero = w.spawn()
    w.add(hero, ecs.Name, name="Hero")
    w.add(hero, "Stats", hp=3, speed=1.5)
    print(w.to_json())
    # {"format":"brightkiln-world","version":1,"entities":[{"name":"Hero","components":{"Stats":{...}}}]}
    xml = w.write_data("xml")
    assert xml.endswith('<entity name="Hero"><Stats hp="3" speed="1.5"/></entity></world>')
    w.save_data("world.json", pretty=True)
    w.save_data("world.bin", "binary")

with ecs.World() as v:
    v.register("Stats", [("hp", "i32"), ("speed", "f32")])
    (h,) = v.load_data_file("world.bin", "binary")
    assert v.get(h, "Stats")["hp"] == 3
    bad = '{"format": "brightkiln-world", "version": 1,\n "entities": [{"components": {"Stats": {"hp": "x"}}}]}'
    try:
        v.load_json(bad)
    except data.DataError as e:
        print(e)  # line 2, column 47: entities[0].components.Stats.hp: expected an integer, found a string
        assert (e.line, e.column, e.path) == (2, 47, "entities[0].components.Stats.hp")

    # a world inside a bigger document, such as a save file
    with data.Document({"slot": 1}) as save:
        v.to_node(save.root, "world")
        with ecs.World() as u:
            u.register("Stats", [("hp", "i32"), ("speed", "f32")])
            u.load_data(save.root["world"])
            assert u.to_text() == v.to_text()
```

### ecs.World.to_data(*, flat=False, xml=False)

The world as a new `data.Document` whose root is the world object (for JSON and binary), or the `<world>` element
with `xml=True`. `flat=True` writes every entity in full with no prefabs. `ValueError` with `xml=True` when a text
field holds a character XML cannot (such as U+0001).

### ecs.World.to_node(parent, key=None, *, flat=False, xml=False)

Writes the world (as `to_data`) into a data document and returns its `data.Node`: added to `parent` (a Node: an
array, an element, or an object with `key`), or as the new root when `parent` is a `data.Document`.

### ecs.World.load_data(src, *, unknown_fields=None, from_text=None, lenient=False, strict=False)

Add the world in `src` after the existing roots and return the new roots. `src` is a `data.Node`, a `data.Document`
(its root), or plain objects (a dict; the list `data.loads_xml` gives, or a `data.Element`). Prefabs in it are
defined, or redefined with their instances updated. The keywords are those of `data.from_data`; unknown component
fields are ignored by default. Errors raise `data.DataError`, and nothing changes.

### ecs.World.write_data(format="json", *, flat=False, **options)

The world written as `"json"`, `"xml"` or `"binary"`: str for text, bytes for binary. Takes the writing options of
the matching `data.dumps_*` call (`pretty=True`, `indent`, `checksum`, ...). A NaN field fails in JSON unless
`non_finite="null"`. CSV raises `data.DataError` (`a world cannot be written as CSV`).

### ecs.World.to_json(**options)

`write_data("json", ...)`.

### ecs.World.save_data(path, format=None, *, flat=False, **options)

Write the world to a file, replacing it. `format` may be left out for .json and .xml files (binary needs
`format="binary"`); options as for `write_data`. `OSError` if writing fails.

### ecs.World.read_data(src, format="json", **options)

Add the world in `src` (str or bytes) written in `format` and return the new roots, as `load_data`. Takes the
reading options of the matching `data.loads_*` call (with no depth limit unless `max_depth` is given) and the mapping
keywords of `data.from_data`; without a mapping keyword it is strict: unknown component fields are errors.

### ecs.World.load_json(text, **options)

`read_data(text, "json", ...)`.

### ecs.World.load_data_file(path, format=None, **options)

`read_data` with the file at `path` (`format` may be left out for .json and .xml files). `OSError` if it cannot be
read.

## data

`from brightkiln import data`: JSON, XML, CSV and brightkiln's own binary form, the Python face of
`brightkiln::data` (the C `bk_data_*` API underneath). Read and write plain Python objects with the `loads_*` /
`dumps_*` calls, keep positions and edit in place with `data.Document`, or stream with `data.Reader` and
`data.Writer`.

```python
from brightkiln import data

level = data.loads_json('{"name": "cave", "size": [64, 32], "seed": 18446744073709551616}')
assert level["seed"] == 2**64                        # ints of any size
text = data.dumps_json(level, pretty=True)
assert data.loads_binary(data.dumps_binary(level)) == level

doc = data.Document.parse(text, "json")
size = doc.root["size"]
print(size[1].value, size.pos.line, size.pos.column)  # 32 3 11
size.add(16)
assert doc.to_python()["size"] == [64, 32, 16]

try:
    data.loads_json('{"hp": 10,\n "mp": }')
except data.DataError as e:
    print(e.line, e.column, e.message)               # 2 8 expected a value, found '}'
```

Plain objects, both ways:

| data | Python |
| --- | --- |
| null, bool, string | `None`, `bool`, `str` |
| int | `int` (beyond 64 bits: a bignum, written as its digits) |
| float | `float`, bit-exact (NaN and infinities are kept by the binary form; JSON refuses them, or writes `null` with `non_finite="null"`) |
| bignum (a number neither an int nor a float holds exactly, like `1e400`) | `int` for whole numbers, else `decimal.Decimal` (finite Decimals are written as bignums) |
| bytes | `bytes` (`bytearray`, `memoryview` accepted); JSON, XML and CSV write them as base64 strings, read back as strings |
| array | `list` (tuples are written as arrays) |
| object | `dict` (any mapping is written), or `data.Pairs` with `pairs=True` |
| XML element, comment, CDATA, instruction, DOCTYPE | `data.Element`, `data.Comment`, `data.CData`, `data.Instruction`, `data.Doctype` |

Text formats are given as `str` (UTF-8 bytes are accepted) and returned as `str`; the binary form is `bytes`.
Formats are named `"json"`, `"xml"`, `"csv"`, `"binary"` and `"html"` (0.37). Options are keyword arguments; an unknown one raises
`TypeError`, a bad value `ValueError`:

- reading: `max_depth` (256, and 4,096 for the elements of HTML pages, also where 256 is given), `max_string` (64 MiB), `max_nodes`, `max_input` (None for no limit), `duplicates`
  (`"error"`, `"keep"` or `"last"`: what a repeated object key does), `multiple` (JSON Lines, or several binary
  values: the result is a list), and for XML `xml_comments`, `xml_instructions` (keep them), `xml_cdata` (CDATA as
  its own node, else plain text), `xml_whitespace` (keep whitespace-only text), `xml_trim`, `xml_namespaces`;
- writing: `indent` (spaces per level, 0 for compact), `pretty` (2 spaces), `tabs`, `sort_keys`, `ascii_only`,
  `non_finite` (`"error"` or `"null"`), `xml_declaration`, `checksum` (binary, on by default), `binary_positions`;
- CSV, both ways: `separator` (`","`), `quote` (`'"'`), `line_ending` (`"lf"` or `"crlf"`), `header`, `infer`
  (type numbers, bools and empty fields), `ragged`, `quote_all`, `skip_blank`, `comment` (a character, or None);
- HTML: `encoding` and `fallback` (any label; a page that is a `str` needs none), `max_errors` (see
  `data.Document.parse_html_report`), and both ways `scripting` (a `<noscript>` holds plain text).

### data.loads_json(text, **options)

Plain objects from JSON; `pairs=True` gives every object as a `data.Pairs` (needed with `duplicates="keep"`).
`control=`, a [`Control`](#controlthreads0), can cancel a long read (`Cancelled`; checked every 64 KiB), here and
in the other loads_* calls, `data.load`, `data.Document.parse` and `data.Document.load`.

### data.dumps_json(obj, *, lines=False, **options)

JSON text; `lines=True` writes a list as JSON Lines, one compact value per line.

### data.loads_xml(text, **options)

The list of the top-level nodes: the element, plus comments, instructions and the DOCTYPE when kept.

### data.dumps_xml(obj, **options)

XML text of a `data.Element`, or of a list of top-level nodes holding exactly one element.

### data.loads_html(text, **options)

An HTML page, as browsers read it: a list of its top-level nodes (a `data.Doctype`, comments, the `<html>` `data.Element`). Bad
markup never fails. To find things in a page, use `data.Document.parse(text, "html")` and its `query`.

### data.dumps_html(obj, **options)

HTML text of a `data.Element` or a list of nodes.

### data.loads_csv(text, **options)

A list of rows: lists of strings, or dicts with `header=True`; `infer=True` types the fields.

### data.dumps_csv(rows, **options)

CSV text of a list of rows (lists, or dicts: the header is every key in first-seen order).

### data.loads_binary(data, **options)

Plain objects from the binary form (its checksum is checked).

### data.dumps_binary(obj, *, multiple=False, **options)

The binary form (`bytes`): every value comes back exactly. `multiple=True` writes a list as several values.

### data.load(path, format=None, **options)

Plain objects from a file; `format` may be left out for `.json`, `.xml`, `.csv`, `.html` and `.htm`. A missing file raises
`OSError`.

### data.save(obj, path, format=None, **options)

Writes plain objects to a file, replacing it.

### data.DataError

A `ValueError` for data that could not be read or written: `line` and `column` (1-based, in characters; 0 when
unknown), `offset` (bytes; for the binary form the place is a byte offset), `path` (the field, when mapping;
else `""`) and `message`. `str(e)` reads `line 3, column 14: msg` (or `byte 1234: msg`).

### data.Pos

A named tuple `(line, column, offset)`: where a node or event was read from. Line 0 means made in code, or read
from the binary form without positions.

### data.Pairs

A `list` of `(key, value)` pairs that is read and written as an object, keeping order and repeated keys.

### data.Element(name, attrs=None, children=None, html_namespace=None)

An XML or HTML element: `name`, `attrs` (a dict of names to string values) and `children` (strings and nodes);
in HTML `html_namespace` is `"html"`, `"svg"` or `"mathml"`, in XML None.
Elements compare equal by value. `data.Comment(text)`, `data.CData(text)` and `data.Doctype(text)` hold a `text`;
`data.Instruction(target, data="")` a `target` and `data`.

### data.Document(obj=None)

A tree of nodes that keep where they were read from. `Document()` has a null root; `Document(obj)` holds plain
objects. Use it with `with`, or call `close`, to free it at once.

### data.Document.parse(src, format, control=None, **options)

Reads text or bytes in a format; `control` as `data.loads_json`'s.

### data.Document.parse_html_report(src, control=None, *, max_errors=100, **options)

Reads a page as `parse(src, "html")` does and gives `(document, report)`. The `data.HtmlReport` is a named tuple: the
`encoding` it was read in, its `errors` (each a `data.HtmlError` `(code, pos)`, with the standard's names) and `decode_errors`, how
many byte sequences were not valid.

```python
from brightkiln import data

doc, report = data.Document.parse_html_report("<!DOCTYPE html><ul><li>One<li a=1 a=2>Two</ul>")
assert [li.text for li in doc.query_all("li")] == ["One", "Two"]
assert (report.encoding, report.errors[0].code) == ("UTF-8", "duplicate-attribute")
doc.query("li").inner_html = "<b>1"
assert doc.dumps("html", doc.query("ul")) == '<ul><li><b>1</b></li><li a="1">Two</li></ul>'
```

### data.Document.parse_html_fragment(text, context="body", **options)

Reads a piece of HTML as what is in a `context` element (`"tr"`, `"svg g"`); the root is an array of its nodes.

### data.Document.html_quirks

How browsers treat the page by its DOCTYPE: `"no"`, `"limited"` or `"full"`.

### data.Document.query(selector)

The first element that a CSS selector (a `str` or a `web.Selector`) matches, or None; `data.Document.query_all(selector)` gives
all of them, in the document's order. For HTML and XML. Compare with `is None`: a node with nothing in it is false, as an empty
list is.

### data.Document.load(path, format=None, control=None, **options)

Reads a file; `control` as `data.loads_json`'s.

### data.Document.root

The root `data.Node`: for XML and HTML an array of the top-level nodes, for CSV an array of rows.

### data.Document.node_count

How many nodes the document holds.

### data.Document.node(id)

The node with this id (ints from 1, never reused); `ValueError` for a removed or unknown id.

### data.Document.dumps(format, node=None, **options)

The document (or the subtree at `node`) as text (`bytes` for the binary form).

### data.Document.save(path, format=None, node=None, **options)

Writes the document (or a subtree) to a file.

### data.Document.to_python(pairs=False)

The whole tree as plain objects. An object with a repeated key needs `pairs=True`.

### data.Document.same(other)

Whether another document holds the same tree (kinds, values with floats to the bit, key order, XML nodes; not
positions).

### data.Document.copy()

A new document with a copy of the tree (positions kept).

### data.Document.close()

Frees the document; its nodes stop working (`ValueError`).

### data.Document.live_handles()

How many documents the library holds (for leak checks).

### data.Node

One node of a document (`document` and `id`), valid until it is removed. Nodes compare equal when they are the same
node.

### data.Node.kind

`"null"`, `"bool"`, `"int"`, `"float"`, `"bignum"`, `"string"`, `"bytes"`, `"array"`, `"object"`, `"element"`,
`"comment"`, `"cdata"`, `"instruction"` or `"doctype"`.

### data.Node.pos

Where it was read from, a `data.Pos`.

### data.Node.parent

The parent node, or None at the root.

### data.Node.value

The value of a scalar, the text of a comment, CDATA or DOCTYPE, or a `data.Instruction`; containers raise
`ValueError`. `len(node)` counts children, `node[i]` (negative too) and `node["key"]` reach them (`IndexError`,
`KeyError`), iterating gives them in order, and `"key" in node` asks an object.

### data.Node.to_python(pairs=False)

The node and everything under it as plain objects.

### data.Node.get(key, default=None)

An object's first entry named `key`.

### data.Node.get_all(key)

Every entry named `key` (repeated keys).

### data.Node.key_at(index)

The key of an object's entry at `index`.

### data.Node.keys()

An object's keys in order.

### data.Node.items()

An object's `(key, node)` entries in order.

### data.Node.same(other)

Whether the subtree at another node (of any document) is the same.

### data.Node.name

An element's name or an instruction's target, else None.

### data.Node.text

An element's own text (its strings and CDATA joined), or the text of a string, comment, CDATA, DOCTYPE or
instruction.

### data.Node.text_content

All the text in the node, as a page's `textContent` (0.37): every string and CDATA section under it, however deep, joined.
What a `<template>` in it holds is left out.

### data.Node.attrs

An element's attributes as a dict, in order.

### data.Node.attr(name, default=None)

One attribute of an element.

### data.Node.attr_pos(name)

Where an attribute was read from (its name), or None.

### data.Node.html_namespace

`"html"`, `"svg"` or `"mathml"` for an element of an HTML document, else None.

### data.Node.query(selector)

The first element under this node that a CSS selector matches, or None; `data.Node.query_all(selector)`: all of them.
`data.Node.matches(selector)`: whether this one does; `data.Node.closest(selector)`: the nearest that does of this one and
those it is in, or None.

### data.Node.inner_html

What is in an element, as HTML text; it can be set. `data.Node.set_inner_html(text, **options)` sets it with reading options.

### data.Node.namespace

The namespace URI of an element's name, or None.

### data.Node.attr_namespace(name)

The namespace URI of a prefixed attribute, or None.

### data.Node.set_attr(name, value)

Sets an attribute (an existing one keeps its place).

### data.Node.remove_attr(name)

Removes an attribute; returns whether it was there.

### data.Node.add_class(classes)

Adds classes, separated by spaces, that an element of a page does not have yet. `data.Node.remove_class(classes)` takes them away,
`data.Node.has_class(name)` asks for one. (0.38)

### data.Node.set_style(property, value)

Sets a CSS property in an element's `style`. The value is one value and no more, which can end in `!important`; anything else is a
`data.DataError`. `data.Node.style(property)` gives the value there (style sheets are not looked at), or None, and
`data.Node.remove_style(property)` takes it out and says whether it was there. (0.38)

### data.Node.check_html()

None if browsers read this part of a page, once it is written, as the same tree; else the first place that comes out otherwise, as
text: HTML moves a `<div>` out of a `<p>`. (0.38)

### data.Node.normalize_text()

Merges adjacent text and drops empty text, through the element and everything under it.

### data.Node.set(obj)

Replaces the node's value with any plain object, in place: the node keeps its id, its old children go.

### data.Node.add(obj, key=None)

Adds a child and returns its node: pushed onto an array or element, or put in an object under `key` (an existing
entry with that key is replaced in place).

### data.Node.append(key, obj)

Adds an object entry even when the key is already there.

### data.Node.add_copy(src, key=None)

Adds a copy of the subtree at `src`, a node of any document, positions kept.

### data.Node.remove()

Removes the node and its subtree (not the root).

### data.Event

A named tuple `(kind, value, name, attrs, quoted, pos)`: one step of a stream. Kinds: `"start_object"`,
`"end_object"`, `"start_array"`, `"end_array"`, `"key"` (value: the key), `"null"`, `"bool"`, `"int"`,
`"float"`, `"bignum"`, `"string"`, `"bytes"`, `"start_element"` (`name`, `attrs`: a list of `(name, value)`
pairs), `"end_element"`, `"comment"`, `"cdata"`, `"doctype"`, `"instruction"` (`name` the target, `value` the
data); CSV read as events gives `"field"` (`value` the raw text, `quoted`) and `"end_row"`. HTML gives the tags, texts and comments as they were written, not a tree: an `"end_element"` has a
`name` and may have no start, and a `"start_element"` that ends in `/>` has True as its `value`. In the binary form of a page a
`"start_element"`'s `value` is its `html_namespace`.

### data.Reader(format, source=None, *, chunk_size=65536, **options)

A streaming reader. `source` is bytes, a `str`, or anything with a `read` method (read `chunk_size` at a time);
without one, give it input with `feed` and `finish`. Iterating gives `data.Event`s; with no source it stops when
it needs more input, and continues after the next `feed`. Errors raise `data.DataError` and stick.

```python
from brightkiln import data
import io

stream = io.BytesIO(b'{"id": 1}\n{"id": 2}\n')
ids = [d.root["id"].value for d in data.Reader("json", stream, multiple=True).documents()]
assert ids == [1, 2]
kinds = [e.kind for e in data.Reader("json", "[1, true]")]
assert kinds == ["start_array", "int", "bool", "end_array"]
```

### data.Reader.open(path, format=None, **options)

A reader over a file, closed with the reader.

### data.Reader.feed(data)

More input (bytes, or a `str` as UTF-8), split anywhere.

### data.Reader.finish()

Says the input is complete.

### data.Reader.documents()

Yields a `data.Document` per top-level value instead of events: each JSON Lines line or binary value, each
top-level XML node, each CSV row. A reader gives either events or documents, not both.

### data.Reader.html_report()

What an HTML reader found so far, as a `data.HtmlReport`.

### data.Reader.depth

How many containers are open (0 for CSV).

### data.Reader.close()

Frees the reader.

### data.Reader.live_handles()

How many readers the library holds.

### data.Writer(format, path=None, *, lines=False, multiple=False, **options)

A streaming writer, to memory or to the file at `path`: write events and values in order, then `finish`. `lines`
writes JSON Lines, `multiple` several binary values; a stream cannot sort keys. With `with`, it is finished (when
no exception was raised) and freed. Out-of-order writes raise `data.DataError` (`"1 container is still open"`).

```python
from brightkiln import data

w = data.Writer("csv")
w.columns(["name", "hp"])
w.start_array()
for row in [{"name": "bat", "hp": 3}, {"name": "ogre", "hp": 40}]:
    w.value(row)
w.end_array()
assert w.finish() == "name,hp\nbat,3\nogre,40\n"
```

### data.Writer.write(event)

Writes a `data.Event` (its `pos` is kept only with `binary_positions=True`).

### data.Writer.start_object()

Starts an object: then a `key` before each value.

### data.Writer.end_object()

Ends the innermost object.

### data.Writer.start_array()

Starts an array.

### data.Writer.end_array()

Ends the innermost array.

### data.Writer.key(key)

An object's next key.

### data.Writer.value(obj)

A whole value: a scalar or any plain object.

### data.Writer.start_element(name, attrs=None)

Starts an XML element (`attrs` a dict or a list of pairs).

### data.Writer.end_element()

Ends the innermost element.

### data.Writer.comment(text)

An XML comment.

### data.Writer.cdata(text)

An XML CDATA section.

### data.Writer.instruction(target, data="")

An XML processing instruction.

### data.Writer.doctype(text)

An XML DOCTYPE.

### data.Writer.write_node(node)

A `data.Node` and its subtree.

### data.Writer.columns(names)

A CSV writer's columns, given before the first row (the header is written even with no rows).

### data.Writer.depth

How many containers are open.

### data.Writer.finish()

Checks the stream is complete and returns the text (`bytes` for the binary form) of a memory writer, or None
for a file writer.

### data.Writer.close()

Frees the writer without finishing it.

### data.Writer.live_handles()

How many writers the library holds.

### Mapping classes

`data.from_data` reads plain objects, a `data.Node` or a `data.Document` as typed Python values, and `data.to_data`
writes them back as plain objects, with the same rules and error messages as the Rust mapping (`FromData`/`ToData`).
Types: `int` (any size), `float`, `bool`, `str`, `bytes` (a bytes value or a strict base64 string), `None`, `Any` /
`object` (the plain value), `Optional[X]` / `X | None` (null, or a missing field, is None), `list`, `tuple` (fixed
size, or `tuple[X, ...]`), `set` / `frozenset` (an item twice is an error), `dict` with `str` or `int` keys, `Enum`s
(read by value, else by name; written as their value when it is a str or int, else their name), dataclasses,
`NamedTuple`s, annotated classes, and the markers `data.Vec2` and `data.Color`, nested in any way.

```python
import dataclasses
from typing import List, Optional
from brightkiln import data


@dataclasses.dataclass
class Player:
    name: str
    hp: int = 100
    pos: data.Vec2 = dataclasses.field(default=(0.0, 0.0), metadata={"data": "position"})
    tint: data.Color = (255, 255, 255, 255)
    title: Optional[str] = None
    seen: int = dataclasses.field(default=0, metadata={"data_skip": True})


@dataclasses.dataclass
class Game:
    players: List[Player]


g = data.from_json(Game, '{"players": [{"name": "Ann", "position": [3, 4], "tint": "#ff0000"}]}')
assert g.players[0] == Player("Ann", 100, (3.0, 4.0), (255, 0, 0, 255))
assert data.to_data(g.players[0])["tint"] == "#ff0000ff"
assert data.from_xml(Player, '<player name="Bo" hp="7"><position>1</position><position>2</position></player>').hp == 7

try:
    data.from_json(Game, '{"players": [\n  {"name": "Bo", "hp": "lots"}]}')
except data.DataError as e:
    print(e)  # line 2, column 24: players[0].hp: expected an integer, found a string
```

Fields: a dataclass's fields in order (`field(metadata={"data": "name"})` renames one, `{"data_skip": True}` skips
one, which then needs a default; defaults and default factories fill missing fields, and `__post_init__` runs); a
NamedTuple's fields; an annotated class's annotations, base classes first (`__data_names__ = {"attr": "data name"}`
renames, `__data_skip__ = {"attr"}` skips; instances are made without calling `__init__`, and a class attribute of
the same name is the default). A missing field without a default is an error, unless it is Optional (then None).

Errors raise `data.DataError` with `path` (`players[2].hp`, `["max hp"]`) and, when the source is a Node, a
Document or text, the position: a missing field points at its object, an unknown field at its value, an XML
attribute at its name. A type that cannot be mapped raises `TypeError` before anything is read.

XML is read in place: a field is the attribute of its name or every child element of its name (a child with only
text is read as that text; lists, sets and variadic tuples take every one, a `Vec2` two), a field named `"#text"`
is the element's own text, and values are read from text. `data.to_xml` writes the other way: plain values as
attributes, objects as child elements, lists as repeated children, None left out.

### data.from_data(cls, src, *, unknown_fields=None, from_text=None, lenient=False, strict=False)

Reads `src` (a `data.Node`, a `data.Document`, a `data.Element` or plain objects) as a `cls`.
`unknown_fields="error"` (or `strict=True`) refuses fields the class does not have (default `"ignore"`);
`from_text=True` (or `lenient=True`) reads numbers and bools from (trimmed) strings, strings from numbers and bools,
and `""` as None for Optional. A shortcut and the keyword it sets cannot both be given (`TypeError`).

### data.to_data(obj, type=None)

`obj` as plain objects for the `dumps_*` calls: classes as dicts of their fields, enums as their value (or name),
sets as sorted lists, `int` map keys as text. `type` is needed only where `obj` itself is a marker (`data.Color`,
`list[data.Color]`); class fields go by their annotations. Other values go by their own type; a value that contains
itself raises `ValueError`, one that cannot be written `TypeError`.

### data.from_json(cls, text, **options)

`data.from_data` over JSON text; takes the mapping keywords and the reading options.

### data.to_json(obj, type=None, **options)

`data.to_data` written as JSON; takes the options of `data.dumps_json`.

### data.from_binary(cls, data, **options)

`data.from_data` over the binary form (bytes).

### data.to_binary(obj, type=None, **options)

`data.to_data` in the binary form.

### data.from_xml(cls, text, **options)

`data.from_data` over the root element of an XML document (read in place, see above).

### data.to_xml(obj, root_name, type=None, **options)

`data.to_data` written as one XML element named `root_name` (a list at the top raises `data.DataError`: wrap it in
a class); takes the options of `data.dumps_xml`.

### data.from_csv(cls, text, **options)

`data.from_data` over CSV rows, values always read from text: usually `list[Row]` with `header=True`.

### data.to_csv(obj, type=None, **options)

`data.to_data` written as CSV (a list of rows); takes the options of `data.dumps_csv`.

### data.Vec2

A type marker: a 2D vector read from `[x, y]` or `{"x": .., "y": ..}` (or x/y attributes or children in XML) as an
`(x, y)` tuple of floats, written as `[x, y]`. It cannot be instantiated.

### data.Color

A type marker: a color read from `"#rrggbbaa"`, `"#rrggbb"`, `[r, g, b]` or `[r, g, b, a]` as an `(r, g, b, a)`
tuple of 0-255 ints, written as `"#rrggbbaa"`. It cannot be instantiated.

## web

`from brightkiln import web` (0.37): the web's encodings, CSS as data, CSS selectors, URLs and international host names, as
browsers have them (`brightkiln::web` in Rust, `bk_encoding_*`, `bk_css_*`, `bk_url_*` and `bk_idna_*` in C); and what makes pages
(0.38): [elements](#webelname-children-attrs), CSS, templates, the sanitizer, Markdown, whole sites and their pictures. HTML itself
is a format of [data](#data). What is wrong in a text raises `data.DataError`. The [web guide](web.md) has it all with examples.

```python
from brightkiln import data, web

page = data.Document.parse('<nav><a href="a b.html">A</a><a class=external href="//x.example">X</a></nav>', "html")
links = [web.Url(a.attr("href"), base="https://example.com/docs/") for a in page.query_all("nav a[href]:not(.external)")]
assert [str(u) for u in links] == ["https://example.com/docs/a%20b.html"]
assert links[0].segments == ["docs", "a b.html"]

sheet = web.parse_css("a { color: red !important }").to_python()
rule = sheet["rules"][0]
assert (rule["text"], rule["items"][0]["text"], rule["items"][0]["important"]) == ("a", "red", True)

assert web.decode(b"caf\xe9", "latin1").text == "caf\u00e9"
assert web.host_to_ascii("b\u00fccher.example") == "xn--bcher-kva.example"
```

### web.el(name, *children, **attrs)

An HTML element, as a `data.Element`: `web.el("a", "Red & ", web.el("b", "blue"), href="clay/", class_="wide")`. A child is a text (it is
escaped when the page is written), a number, an element, a `data.Comment`, a `data.Document` or `data.Node`, a `web.TrustedHtml`, or a list
of these; None, True and False are left out. In the names of attributes a `_` at the end goes and others become `-`; a dict among
the children has attributes of any name. A value is a `str`, a number, True (the attribute alone), or None or False (no
attribute); `class` can be a list, and `style` a dict. `data.dumps_html` writes it.

- `web.svg(name, *children, **attrs)`: the same for SVG's elements.
- `web.TrustedHtml(html)`: ready-made HTML, read as in the place it is put and kept as it is, scripts and all.
- `web.menu_list(items)`: a menu of a site's layout as a `<ul>`.

### web.page(title, *children, lang="en", description=None, stylesheets=(), css=None, scripts=(), head=())

A whole page, as a `data.Document`: `.dumps("html")` writes it. The children go in its `<body>`, `head` in its `<head>`; `stylesheets`
and `scripts` are addresses, `css` is the text of a style sheet that is put into the page.

### web.css_rule(selectors, properties=None, *inside)

A rule of a style sheet, as text; a sheet is its rules joined. `properties` is a dict or pairs, `inside` the texts of rules in it. No value
or selector can get out of its place: that is a `data.DataError`. `web.css_at(name, prelude="", properties=None, *inside)` makes an
at-rule such as `@media`, `web.css_style_text(css)` the text for a `<style>` element.

### web.Media(width=1280, height=720, *, scale=1, print=False, **features)

The screen or paper that `@media` is about, in CSS pixels. Other features are named as in CSS with `_` for `-`: `hover="none"`,
`prefers_color_scheme="dark"`; one that there is not is a `ValueError`. `width`, `height`, `scale`, `print` and `features` read them back.
`matches(query)` says whether media queries are true there.

### web.Cascade(media=None, *, browser=True)

Style sheets in the order they count in, as a browser has them before it looks at a page. With `browser=False` it has no style sheet of HTML's own
and does not mind HTML's old attributes.

- `add(css, *, origin="author", media="", address="", files=None)`: a sheet, a `str` or a file's bytes. `origin` is `"author"`,
  `"user"` or `"browser"`. `files` finds what `@import` asks for: a dict or a function from an address to a sheet or None. What it
  raises comes out of the call, and nothing is added then.
- `add_page(page, address="", files=None)`: what is in a page's `<style>`s, and the sheets it links to, from `files`.
- `styles(document)`: a `web.Styles`, for the document as it is now.

### web.Styles

What each element of a `document` looks like: `styles[node]` is a `web.ComputedStyle`, a `KeyError` for what is no element or in a
`<template>`; `get(node, default=None)`, `node in styles` and `len(styles)`. `rich_text(node=None)` gives the text of an element, or of all of the
document, as a `web.RichPage`: `text`, a `text.RichText`, and `links`, a list of `web.TextLink` (`href`, `node`). A link's text is in a
span whose tag is its place in that list from 1, and `link(tag)` finds it.

### web.ComputedStyle

An element's values as `getComputedStyle()` has them in browsers for what is not laid out: a mapping of property names to CSS text.
Shorthands can be asked for but are not listed; `background` is not known.

- `px(name, whole=None)`: a length in pixels, a percentage being of `whole`. `number(name)`: a plain number. `color(name="color")`: red, green, blue
  and alpha, 0 to 1. Each is None for what is none.
- `custom_properties()`: a dict. `text_style()`: what it says of text, a `text.Style`.
- `declarations(name)`: the declarations that set a property, the strongest first: a list of `web.AppliedDeclaration` (`name`, `value`,
  `important`, `selector`, `specificity`, `origin`, `layer`, `sheet`, `line`, `column`, `offset`).

### web.Templates(*, schemes=None, comments=False, **limits)

Templates by name, which the [guide](web.md#making-pages-templates) describes. `add(name, text, context=None)`, `load(folder)`, `names`,
`check()`, `render(name, data=None)` (a `data.Document`) and `render_html(name, data=None)` (a `str`), from plain objects or a
`data.Document`; `web.Templates.live_handles()` counts.

### web.Sanitizer(*, relative=True, comments=False, data_attributes=False, keep_text=False, **limits)

Cleans HTML from people you do not trust, with the HTML Standard's list at first, or from `web.Sanitizer.nothing(...)` with an empty one.

- `allow_element(name, *attributes)`, `remove_element(name, keep_inside=False)`, `allow_attributes(*names)`, `remove_attributes(*names)`,
  `allow_styles(*properties)`, `allow_scheme(scheme)`, `remove_scheme(scheme)`, `link_rel(rel)`: change the list. Asking for what is
  never kept is a `data.DataError`.
- `clean(html, context="div")`: the clean text. `clean_report(html, context="div")`: with a list of `web.Removed` (`kind`, `element`, `attribute`,
  `line`, `column`, `offset`). `clean_node(node)`: what is in a `data.Node`. `allows(name)`: whether an element is kept.

### web.Markdown(*, tables=True, strikethrough=True, task_lists=True, bare_links=True, heading_ids=False, formulas=False, code_blocks=None, sanitizer=None, **limits)

Markdown as HTML: `to_html(text)`, or `to_document(text)`. `web.Markdown.commonmark(...)` has GitHub's additions off. `formulas=True` reads
`$x^2$` and `$$x^2$$` as [formulas](web.md#making-pages-formulas). `code_blocks` is a
function that gets what is behind the fence and the code, and returns what `web.el` takes as a child, or None for the usual; it can be
called twice for a block. What it raises comes out of the call. `sanitizer` is a `web.Sanitizer`, of which it takes a copy.

### web.formula(tex, *, display=False)

A formula in TeX's notation as MathML ([what can be written](web.md#making-pages-formulas)), as a `web.TrustedHtml`: its `html` is the text, and
`web.el` takes it as a child. `display=True` is for one on a line of its own. One that cannot be read is a `data.DataError` with the place.

### web.Site(address, name, *, lang="en", folder=None, search_index="search.json", sitemap="sitemap.xml")

A site to be built ([guide](web.md#whole-sites)).

- `add(address, content, title=None, *, menu_title, description, source, under, changed, data, in_menu, in_sitemap, in_search, starts_part)`: a page.
  `content` is what `web.el` takes; without a title it is the text of its first `<h1>`. `under=None` puts it under no page.
- `add_file(address, content)`, `add_files(files)` (`web.WebFiles`), `copy(path, address)`, `copy_folder(path, address="")`.
- `add_head(*elements)`, `stylesheet(address)`: in every page's `<head>`.
- `templates(templates, name)` or `layout(function)`: what is around each page's text. The function gets a dict (`site`, `page`, `body`, `menu`,
  `trail`, `previous`, `next`, `headings`) and returns a `web.page`, or None for the plain layout. `layout` and `elsewhere` can be decorators.
- `elsewhere(function)`: gets a file and what is after the `#`, and returns where the link leads, or None. `allow(start)`: does not follow
  links that start so.
- `check()`: a `web.SiteReport` (`problems`, a list of `web.Problem` with `place`, `what`, `kind` and `message`; `outside`, a list of
  `web.OutsideLink`; `links`). `page_html(address)`: one page. `build(folder)`: writes it all, a `web.Built` (`pages`, `files`, `written`,
  `removed`, `outside`, `links`), or a `data.DataError` with every problem.

### web.make_picture(raster, name, alt="", *, widths=None, sizes=None, quality=80, lossless=False, lazy=True)

A picture's files at several widths, as `web.WebFiles`; `web.open_picture(path)` opens one as pages show it, an `imaging.Raster`.

- `web.make_sprites(address, rasters, *, scale=1, png=False)`: small pictures (a dict of names to rasters) in one file, with its CSS.
- `web.make_icons(raster, name, *, short_name=None, display=None, svg=None, background=(255, 255, 255), theme=None)`: a site's icons and its
  manifest, from a square picture of 512 pixels or more.

### web.WebFiles

What these made: `files` (a list of `web.WebFile`, with `address` and `data`), `element(root="site:")` (a picture's `<picture>`),
`links(root="site:")` (for icons), `sprite(name, label="")` (what shows one) and `sprites` (where each is). `Site.add_files` adds them.

### web.Url(text, base=None, *, encoding="utf-8")

A URL; `base` (a `web.Url` or a `str`) is what a relative one is relative to, `encoding` that of the page it is in. Text that
is no URL raises `web.UrlError`. Its parts are those of JavaScript's `URL`, and can be set: `href`, `origin` (only read),
`protocol`, `username`, `password`, `host`, `hostname`, `port`, `pathname`, `search` and `hash`, all `str`. `str(url)` is the
`href`; two URLs are equal if those are.

- `params`: the query as `(name, value)` pairs; set it to pairs or a dict.
- `segments`: the path's segments, decoded. `port_or_default`: the port to connect to, or None.
- `host_kind`: `"domain"`, `"ipv4"`, `"ipv6"`, `"opaque"`, `"empty"` or None; `address`: an `ipaddress` object, or None.
- `is_special` (http, https, ws, wss, ftp, file), `is_opaque` (as `mailto:`).
- `join(text)`: another URL relative to this one; `copy()`; `display()`: for showing it, in Unicode and without a password.
- `web.Url.live_handles()`: how many the library holds.

### web.UrlError

A `data.DataError` with the error's name in the URL Standard as `code` and the byte where it is as `offset`.

### web.check_url(text, base=None, *, encoding="utf-8", max_errors=100)

What is wrong with a URL, though browsers may repair it: `(whether it is one, a list of web.UrlIssue)`. A `web.UrlIssue` is a
named tuple `(code, offset, message)`.

### web.parse_query(text)

A query (without its `?`) as `(name, value)` pairs. `web.format_query(pairs, encoding="utf-8")` writes one from pairs or a
dict.

### web.percent_encode(text)

A text as one value in a URL, like JavaScript's `encodeURIComponent`. `web.percent_decode(text)` gives the bytes back.

### web.Selector(text, namespaces=None, *, max_length=None, max_depth=None)

Selectors read once, to be used often; `Document.query` and the like take one or a `str`. `namespaces` is a dict of prefixes
(`{"svg": "http://www.w3.org/2000/svg"}` for `svg|a`). `str(selector)` writes them. `query(where)` and `query_all(where)` look in
a `data.Document` or under a `data.Node`; `specificities` has a `web.Specificity` (`ids`, `classes`, `types`; they compare) for
each; `web.Selector.live_handles()` counts.

### web.parse_css(src, **options)

A style sheet (`str` or `bytes`) as a `data.Document`: an object with `encoding`, `rules` and `errors`. Everything in it is an
object with a `type`:

| type | the rest |
| --- | --- |
| `rule` | `at` (an at-rule's name, else None), `text` and `prelude` (what is before the block, as text and as components), `items` (its declarations and rules; None without a block) |
| `declaration` | `name`, `text`, `important`, `value` (components) |
| `function`, `block` | `name` and `args`; `bracket` and `items` |
| `number`, `percentage`, `dimension` | `value`, `text` (as written), and a dimension's `unit` |
| `ident`, `string`, `url`, `at-keyword`, `delim`, `hash` | `value`, and a hash's `id` (whether it could be one) |
| `unicode-range`, `close` | `start` and `end`; `bracket` |
| `whitespace`, `colon`, `semicolon`, `comma`, `cdo`, `cdc`, `bad-string`, `bad-url` | nothing |

Bad CSS never fails, only the limits (`max_depth`, `max_string`, `max_nodes`, `max_input`). `max_errors` (0) is how many errors to
list; `encoding` and `fallback` are for bytes. `web.parse_css_declarations(text, **options)` reads a `style` attribute, into an
object with `items` and `errors`; `web.parse_css_components(text, **options)` a value, into an array.

### web.quote_ident(text)

Any text as a CSS name, for ids and classes in a selector. `web.quote_string(text)`: as a string in double quotes.

### web.decode(data, encoding="utf-8", *, strict=False)

Bytes as text, as browsers read them: a `web.Decoded` `(text, encoding, errors)`. A byte order mark wins over `encoding`; bytes
that are not valid are U+FFFD, and counted. `strict=True` raises at the first.

### web.encode(text, encoding="utf-8", *, strict=False)

Text as bytes: a `web.Encoded` `(data, encoding, errors)`. Characters that the encoding lacks are written as `&#1234;`, and
counted. `strict=True` raises at the first.

### web.Decoder(encoding="utf-8")

`web.decode` a piece at a time: `feed(data)` and `finish()` give text, `errors` counts. `web.Encoder(encoding="utf-8")` is the
same for `web.encode`. After `finish` they can be used again; `live_handles()` counts both.

### web.encodings()

The names of the web's 40 encodings. An encoding is named by any of its labels, whatever the case:

- `web.encoding_name(label)`: the name that a label stands for, or None. `web.encoding_labels(encoding)`: all its labels.
- `web.encoding_output(encoding)`: the encoding to write in, UTF-8 for UTF-16.
- `web.encoding_from_bom(data)`: `(name, length)` of a byte order mark, or None.
- `web.encoding_from_html(data)`: what a page's `<meta>` declares, or None.

### web.host_to_ascii(name, *, strict=False, ...)

A host name in ASCII; `data.DataError` if it is none. The checks are those of browsers, or with `strict=True` all of them, and
each can be turned on or off: `check_hyphens`, `check_bidi`, `check_joiners`, `std3` (only letters, digits and hyphens in ASCII)
and `check_length`. `web.host_to_unicode(name, *, strict=False, ...)` gives `(text, what is wrong or None)`, for showing it.

### web.punycode_encode(text)

Punycode without `xn--`; `web.punycode_decode(code)` reads it.

## num

`from brightkiln import num`: numerics (0.39). Functions with the same bits on every system, arrays of numbers in any
number of dimensions, linear algebra, Fourier transforms, random numbers, statistics, searches, integrals, curves, and
NumPy's files: the Python face of `brightkiln::num`. NumPy is not needed; what both have goes by NumPy's names and rules. The
[numerics guide](numerics.md) has it all with examples.

```python
from brightkiln import num

table = num.array([[1.0, 2.0, 3.0], [4.0, 5.0, 9.0]])
off = table - table.mean(axis=0)               # each row less the mean of the columns
assert off[:, -1].tolist() == [-3.0, 3.0]
off[off < 0] = 0
num.save("off.npy", off)                       # numpy.load reads it too
assert num.load("off.npy").same(off)
```

Three things differ from NumPy:

- **An array is a value.** `b = a[0]` copies no numbers, but a change to `b` never shows in `a`; `a[0] = b` puts it back.
- **Whole numbers never go wrong quietly.** One that does not fit its type, or a division by 0, is a `num.NumError`.
  `num.wrapping_add` and its like wrap.
- **A float does not go into an array of whole numbers** unless asked: `Array.astype` cuts it off.

Types go by NumPy's names: `"bool"`, `"int8"` to `"int64"`, `"uint8"` to `"uint64"`, `"float32"`, `"float64"`,
`"complex64"`, `"complex128"`; `bool`, `int`, `float`, `complex` and NumPy's own types are taken too. Wherever a function
takes an array it takes numbers and lists as well. An `axis` below 0 counts from the last.

### num.NumError

What cannot be worked out, or a file that cannot be read: a `BrightkilnError` and a `ValueError`. `kind` is `"invalid"`
(shapes that do not match, a place that is not there, a division of whole numbers by 0), `"limit"` (a whole number that
does not fit, or no memory), `"decode"` (a damaged file), `"unsupported"` (a file with things that are not read) or `"io"`.

### num.array(data, dtype=None)

An `Array` from a number, lists in lists, another array, or anything with the buffer protocol (NumPy's arrays, `bytes`,
`array.array`). Without `dtype`, booleans give `"bool"`, whole numbers `"int64"`, floats `"float64"`, complex numbers
`"complex128"`, and a buffer its own type.

### num.zeros(shape, dtype="float64"), num.ones(shape, dtype="float64"), num.full(shape, value, dtype=None)

Arrays of one value. `shape` is a length or several.

### num.eye(n, dtype="float64")

A square table with ones from the top left to the bottom right.

### num.arange(start, stop=None, step=1, dtype=None), num.linspace(start, stop, n=50, dtype="float64")

The numbers from `start` up to but not including `stop`, `step` apart; or `n` numbers evenly apart, both ends included.

### num.Array

Made by the functions above. `+ - * / // % **`, comparisons, `& | ^ ~` and `abs` go element by element, and match
shapes as NumPy does. `a[1]`, `a[:, -1]`, `a[::2, None]` and `a[..., 0]` are parts, `a[a > 0]` the elements where a mask is
true, and `a[[2, 0]]` rows by their places; all can be assigned to but the last. A part with no axes left is a Python
number. `len`, `in` and `for` go along the first axis, `str` shortens long arrays, and `numpy.asarray(a)` copies one to NumPy.

- `Array.dtype`, `Array.shape`, `Array.ndim`, `Array.size`: the type by its name, the length of each axis, how many axes
  and how many elements.
- `Array.T`: the axes in the opposite order. `Array.real`, `Array.imag`: the parts of complex numbers.
- `Array.tolist()`: Python numbers, lists in lists. `Array.item()`: the one element there is. `Array.tobytes()`: the
  elements' bytes in order.
- `Array.copy()`, `Array.same(other)`: the same type, shape and elements?
- `Array.astype(dtype, clamp=False)`: the same numbers in another type, fractions cut off. One that does not fit is a
  `NumError`, or with `clamp=True` the nearest that does (NaN: 0).
- `Array.reshape(*shape)` (one length can be -1: it is worked out), `Array.flatten()`, `Array.transpose(*axes)`,
  `Array.swapaxes(a, b)`, `Array.squeeze(axis=None)`.
- `Array.take(places, axis=0)`: parts by their places. `Array.diagonal(k=0)`: `k` columns to the right.
- Of the whole array or along an `axis`: `Array.sum`, `Array.prod`, `Array.mean`, `Array.min`, `Array.max`,
  `Array.argmin`, `Array.argmax`, `Array.any`, `Array.all`, and `Array.var(axis=None, ddof=0)` and
  `Array.std(axis=None, ddof=0)`, which divide by the number of elements less `ddof`. NaN goes through all of them.
- `Array.cumsum(axis=None)`, `Array.cumprod(axis=None)`: the sums and products so far.
- `Array.round()` (halfway between two, the even one), `Array.clip(low=None, high=None)`, `Array.conj()`.
- `Array.live_handles()`: how many arrays are alive, for finding leaks.

### num.concat(arrays, axis=0), num.stack(arrays, axis=0)

Arrays one after the other along an axis, or side by side along a new one.

### num.flip(a, axis=0), num.roll(a, by, axis=0), num.expand_dims(a, axis), num.broadcast_to(a, shape)

The elements in the opposite order; moved on, those that leave coming in at the other end; with a new axis of length 1;
or repeated to fill a larger shape.

### num.sort(a, axis=-1), num.argsort(a, axis=-1)

The elements along an axis in order, or the places they come from. NaN comes last, and equal ones keep their order.

### num.unique(a, counts=False), num.searchsorted(a, values, side="left")

The different elements in order, with `counts=True` also how often each is there; and where `values` go into a sorted
list, before their equals or after them (`side="right"`).

### num.where(mask, yes, no), num.nonzero(a), num.count_nonzero(a, axis=None)

One or the other by a mask; the places that are not 0, a row for each (NumPy's `argwhere`); and how many there are.

### num.isclose(a, b, rtol=1e-05, atol=1e-08), num.allclose(a, b, rtol=1e-05, atol=1e-08)

Where, or whether everywhere, `a` is within `atol + rtol * abs(b)` of `b`.

### num.minimum(a, b), num.maximum(a, b)

The smaller or larger of each two; NaN if one is.

### num.wrapping_add(a, b), num.wrapping_sub(a, b), num.wrapping_mul(a, b)

Sums, differences and products of whole numbers, wrapped around where they do not fit.

### Functions of numbers and arrays

Each takes a number and gives a `float`, or takes an array and gives one. `num.sqrt`, `num.exp` and `num.log` take complex
numbers too. Where there is no answer, it is NaN.

- `num.sqrt`, `num.cbrt`, `num.hypot`, `num.pow`, `num.exp`, `num.exp2`, `num.exp10`, `num.expm1` (`exp(x) - 1`), `num.log`, `num.log2`, `num.log10`,
  `num.log1p` (`log(1 + x)`).
- `num.sin`, `num.cos`, `num.tan`, `num.asin`, `num.acos`, `num.atan`, `num.atan2(y, x)`; `num.sin_pi` and `num.cos_pi` of half turns, exact
  at whole numbers; `num.sinh`, `num.cosh`, `num.tanh`, `num.asinh`, `num.acosh`, `num.atanh`.
- `num.erf`, `num.erfc`, `num.gamma`, `num.ln_gamma`, `num.beta(a, b)`, `num.ln_beta(a, b)`, and the incomplete ones as
  parts of the whole: `num.gamma_p(a, x)`, `num.gamma_q(a, x)`, `num.beta_inc(a, b, x)` (three numbers).
- `num.floor`, `num.ceil`, `num.trunc`, `num.isnan`, `num.isfinite`, `num.angle` (of complex numbers).

### num.matmul(a, b), num.outer(a, b), num.trace(a)

The matrix product, which `a @ b` is too (a list counts as one row in `a` and as one column in `b`); the product of each
element of `a` with each of `b`; and the sum from the top left to the bottom right.

### num.convolve(a, b, mode="full"), num.correlate(a, b, mode="full")

The convolution and the correlation, in any number of dimensions: every place at which the two overlap (`"full"`), the
middle of that, as large as `a` (`"same"`), or only where one lies wholly within the other (`"valid"`). Large ones go
through Fourier transforms; whole numbers are exact still. (NumPy's `"same"` is as long as the longer of the two, and its
`correlate` is `"valid"` by default.)

### num.quantile(a, q, axis=None), num.median(a, axis=None)

The number that the part `q` of the elements is under, of the whole array or of each line along an axis; for several `q`,
an array with one part for each. The median is the one for 0.5.

### num.histogram(a, bins=10, range=None, density=False)

`(counts, edges)`: how many elements fall into each of `bins` bins, all as wide, or as many as suit the numbers
(`"auto"`), or between the edges of a list.

### num.interp(x, xp, fp), num.roots(coefficients)

Values on straight lines between the points `(xp, fp)`; and all roots of a polynomial, real and complex, from its
coefficients, the one of the highest power first.

### Linear algebra: num.linalg

By `numpy.linalg`'s names, for `float32`, `float64` and complex numbers (others become `float64`). A matrix too nearly
singular for a solution to mean anything is a `NumError`, where NumPy gives numbers. Decompositions take one matrix, not a stack.

```python
from brightkiln import num

a = num.array([[2.0, 1.0], [1.0, 3.0]])
x = num.linalg.solve(a, [3.0, 5.0])
assert num.allclose(a @ x, [3.0, 5.0])
values, vectors = num.linalg.eigh(a)
```

- `num.linalg.solve(a, b)`, `num.linalg.inv(a)`, `num.linalg.det(a)`, and `num.linalg.slogdet(a)`: the determinant's sign and the
  logarithm of its size, for one too large or small for a number.
- `num.linalg.lstsq(a, b, rcond=None)`: the nearest there is to a solution, an `num.linalg.Lstsq` (`x`, `residuals`, `rank`, `S`);
  `num.linalg.pinv(a, rcond=None)`.
- `num.linalg.lu(a)`: an `num.linalg.Lu` (`order`, `lower`, `upper`) with `lower @ upper` the rows of `a` in that `order`.
  `num.linalg.cholesky(a)`; `num.linalg.qr(a, mode="reduced")`, or `"complete"`.
- `num.linalg.svd(a, full_matrices=True)`: an `num.linalg.Svd` (`U`, `S`, `Vh`); `num.linalg.svdvals(a)` only the singular values.
- `num.linalg.eigh(a)` and `num.linalg.eigvalsh(a)` for a symmetric (Hermitian) matrix, `num.linalg.eig(a)` and
  `num.linalg.eigvals(a)` for any other: eigenvalues, always complex for `eig`, and eigenvectors in columns.
- `num.linalg.matrix_rank(a, rcond=None)`, `num.linalg.cond(a)`, `num.linalg.matrix_power(a, n)`, and
  `num.linalg.norm(a, ord=None)` with `ord` `None`, `"fro"`, 1, 2 or infinity.

### Fourier transforms: num.fft

By `numpy.fft`'s names, of any length. `n` or `s` cuts or fills up with zeros first. There is no `norm`: the way back divides by the length.

- `num.fft.fft(a, n=None, axis=-1)`, `num.fft.ifft`, and for real numbers, without the half that mirrors the other,
  `num.fft.rfft` and `num.fft.irfft`.
- Along several axes: `num.fft.fftn(a, s=None, axes=None)`, `num.fft.ifftn`, `num.fft.rfftn`, `num.fft.irfftn`, `num.fft.fft2`
  and `num.fft.ifft2`.
- `num.fft.fftfreq(n, d=1.0)` and `num.fft.rfftfreq(n, d=1.0)`: the frequency at each place.
  `num.fft.fftshift(a, axes=None)` moves frequency 0 to the middle, and `num.fft.ifftshift` back.
- `num.fft.fast_length(n)`: the next length from `n` up that is quick to transform.

### num.random.Generator(seed=None, stream=None), num.random.default_rng(seed=None)

A generator of random numbers: NumPy's PCG64, with the same raw draws and the same `random()` for a seed. The other draws are
made in another way than NumPy's, so their numbers differ; they are the same on every system. Without a seed it is a
new one each time. `stream` is a whole number: each gives numbers of its own for the same seed, as for threads. `size` is a
length or a shape; `None` gives one number.

```python
from brightkiln import num

rng = num.random.default_rng(42)
heights = rng.normal(178.0, 7.0, size=1000)
test = num.stats.ttest_1samp(heights, 178.0)
assert test.pvalue > 0.01
```

- `Generator.random(size=None)`: from 0 up to but not including 1. `Generator.integers(low, high=None, size=None)`: whole
  numbers from `low` up to but not including `high`, or below `low` if it stands alone. `Generator.bits()`: 64 random bits.
- `Generator.normal(mean, std, size)`, `Generator.uniform(low, high, size)`, `Generator.exponential(scale, size)`,
  `Generator.gamma(shape, scale, size)`, `Generator.beta(a, b, size)`, `Generator.binomial(n, p, size)`,
  `Generator.poisson(mean, size)`, and `Generator.draw(distribution, size=None)` for any of `num.stats`.
- `Generator.permutation(x)`: an array's rows, or the numbers below `x`, in a random order.
  `Generator.choice(a, size=None, replace=True, p=None)`: some of them, with `p` some more often than others.
- `Generator.state`, and `Generator.from_state(state)` for one that goes on from there. Generators can be copied and pickled.

### num.random.Noise(seed, layers=1, finer=2.0, weaker=0.5)

Smooth random hills in one to three dimensions (gradient noise), from -1 to 1, for landscapes and textures. Each further
layer is `finer` times as fine and `weaker` times as strong. Call it with a place, `noise(x, y)`;
`Noise.grid(shape, start=None, step=0.0625)` gives an array of places `step` apart. The last axis is `x`.

### num.random.live_handles()

How many generators and running statistics are alive, for finding leaks.

### num.stats.Distribution

Made by `num.stats.normal(mean, std)`, `num.stats.uniform(low, high)`, `num.stats.exponential(mean)`, `num.stats.gamma(shape, scale)`,
`num.stats.beta(a, b)`, `num.stats.student_t(df)`, `num.stats.chi_squared(df)`, `num.stats.f(df1, df2)`, `num.stats.binomial(n, p)`
and `num.stats.poisson(mean)`. Its functions take a number or an array.

- `Distribution.pdf(x)`: the density, or the chance of a whole number. `Distribution.cdf(x)`: the chance of `x` or less.
  `Distribution.sf(x)`: the chance of more, exact also when it is tiny.
- `Distribution.quantile(p)` and `Distribution.quantile_above(p)`: the way back from `cdf` and `sf` (SciPy's `ppf` and `isf`).
- `Distribution.mean`, `Distribution.var`, `Distribution.std`, `Distribution.support` (the smallest and largest number) and
  `Distribution.discrete` (whole numbers only?).

### Summaries, correlation and regression: num.stats

- `num.stats.describe(a)`: a `num.stats.Summary` (`count`, `mean`, `std`, `min`, `quarter`, `median`, `three_quarters`, `max`, `skew`,
  `kurtosis`).
- `num.stats.covariance(a, ddof=1)` and `num.stats.correlations(a)` of a table with a row for each thing measured, as
  `numpy.cov` and `numpy.corrcoef`.
- `num.stats.pearsonr(x, y)` and `num.stats.spearmanr(x, y)`: a `num.stats.Correlation` (`statistic`, `pvalue`).
- `num.stats.linregress(x, y)`: a `num.stats.LinearFit` (`slope`, `intercept`, `rvalue`, `pvalue`, `stderr`, `intercept_stderr`).
- `num.stats.regression(x, y, constant=True)`: how much each column of `x` makes up of `y`, a `num.stats.Regression` (`coefficients`,
  the constant first, with their `errors`, `t` and `p`; `residuals`, `residual_std`, `r_squared`, `adjusted_r_squared`, `f`, `f_p`, `df`).

### Tests: num.stats

By SciPy's names. Each gives a `num.stats.Test` (`statistic`, `pvalue`, `df`, NaN where there are none).
`alternative="less"` or `"greater"` counts only differences to that side.

- Means: `num.stats.ttest_1samp(a, mean)`, `num.stats.ttest_ind(a, b, equal_var=True)` (Welch's test with `False`),
  `num.stats.ttest_rel(a, b)`, `num.stats.f_oneway(*samples)`, and `num.stats.mean_interval(a, confidence=0.95)`, the interval that has
  the true mean with this chance.
- Counts: `num.stats.chisquare(observed, expected=None)`, and `num.stats.chi2_contingency(counts, correction=True)`, a
  `num.stats.TableTest` that has the `expected` counts too.
- Ranks: `num.stats.mannwhitneyu(a, b)` and `num.stats.wilcoxon(differences)`.
- Shapes: `num.stats.kstest(a, b)`, with `b` a distribution or another sample.

### num.stats.Running(numbers=()), num.stats.RunningQuantiles(numbers=(), size=200)

Statistics of numbers that come one at a time, in little memory however many come. `Running.push(numbers)` takes one or
several, and `Running.merge(other)` all that another has had, as from another thread. `Running.count`, `Running.mean`,
`Running.min`, `Running.max`, `Running.skew`, `Running.kurtosis`, `Running.var(ddof=0)` and `Running.std(ddof=0)` are exact but for rounding.

`RunningQuantiles.quantile(q)` and `RunningQuantiles.part_under(x)` are near the true ones, nearest at both ends; a larger `size` is
more exact. `RunningQuantiles.push`, `RunningQuantiles.merge` and `RunningQuantiles.count` are as above.

### Roots and least values: num.optimize

Functions here take a float, or a list of floats if there are several unknowns, and give a number. A search gives a
`num.optimize.Found` (`x`, `value`, `calls`), or a `NumError` with the reason. An exception in the function ends the search and comes out as it is.

```python
from brightkiln import num

r = num.optimize.root(lambda x: num.cos(x) - x, 0, 1)
assert abs(r.x - 0.7390851332151607) < 1e-15
low = num.optimize.minimize(lambda p: (p[0] - 3) ** 2 + (p[1] + 1) ** 2, [0, 0])
assert num.allclose(low.x, [3, -1])
```

- `num.optimize.root(f, low, high)`: where `f` is 0, between two places at which its signs differ; always finds one.
  `num.optimize.root_near(f, start)` looks for such places itself. `num.optimize.root_newton(f, slope, start)` is the
  quickest near a root.
- `num.optimize.root_system(f, start, slope=None, exact=False)`: where several functions are 0 at once; `f` gives a list of their values.
- `num.optimize.minimize_between(f, low, high)` and `num.optimize.minimize_near(f, start)`: the least value of a function of one number.
- `num.optimize.minimize(f, start, slope=None, method="slopes", tolerance=None, max_calls=None, exact=False)`: of several numbers.
  `slope` gives a list of slopes, and saves calls; `method="simplex"` is for functions with edges.
- `num.optimize.minimize_within(f, start, low=None, high=None, linear=(), conditions=(), slope=None, exact=False, method="slopes", tolerance=None, max_calls=None)`: the same within
  limits (since 0.40). `low` and `high` are for each unknown; `linear` has `(by, low, high)` for sums of the unknowns, each times its number in `by`; `conditions` has
  `(g, low, high)` for any function `g` of the place. Limits that are against each other are an error that names them.

`exact=True` has `num.autodiff` work out the slopes: fewer calls, and more digits. It needs functions made of operators and the functions of `num`, not those of `math`.

### Curves through measured values: num.optimize.fit

`num.optimize.fit(model, x, y, start, low=None, high=None, noise=None, noise_is_known=False, outliers=None, outlier_size=None, slope=None, exact=False, tolerance=None, max_calls=None)`
finds the parameters for which `model(x, a, b, ...)` comes nearest to `y`, and how sure each of them is (since 0.40). The model gets all of `x` at once.

```python
from brightkiln import num

times = [0, 5, 10, 15, 20, 25, 30]
heat = [902, 548, 331, 200, 123, 73, 46]                     # a part that cools down
fit = num.optimize.fit(lambda t, a, k: a * num.exp(-k * t), times, heat, start=[500, 0.05])
assert abs(fit.x[0] - 902.3) < 0.1 and abs(fit.errors[0] - 1.0) < 0.1
heat[3] = 700                                                # one reading goes wrong
again = num.optimize.fit(lambda t, a, k: a * num.exp(-k * t), times, heat, start=[500, 0.05], outliers="ignore")
assert again.weights[3] == 0 and abs(again.x[0] - 902.3) < 0.5
```

- The search begins at `start`, and for a bent model it can matter where that is: take a rough guess of the right size. `low` and `high` are limits, for each parameter or all of them.
- `noise` is how uncertain each value is. `outliers="soften"` makes values far from the curve pull less, and `"ignore"` not at all.
- It gives a `num.optimize.Fit`: `x`, `errors`, `covariance`, `residuals`, `weights`, `squares`, `deviation` and `calls`.
- `num.optimize.least_squares(f, start, ...)`, with the arguments of `fit`, makes the numbers that `f` gives as small as they can be together: for what is not a curve, such as the joints of an arm.

### Exact slopes: num.autodiff

How much the result of a function changes with what goes in, for functions written as ordinary Python (since 0.40). It is as exact as the function itself, and a gradient takes the time of a few calls, for a few unknowns or thousands.

```python
from brightkiln import num

def far(p):                     # how far three points are from a line, squared
    return sum((p[0] + p[1] * x - y) ** 2 for x, y in [(0, 1), (1, 3), (2, 4)])

value, slopes = num.autodiff.gradient(far, [1.0, 1.0])
assert value == 2 and slopes == [-4, -6]

w = num.ones((3, 3))            # the same for whole arrays, which is much quicker than number by number
value, slopes = num.autodiff.gradient(lambda w: num.tanh(w @ w).sum(), w)
assert slopes.shape == (3, 3)
```

- `num.autodiff.slope(f, x)` is for one number, `num.autodiff.gradient(f, x)` for a list or an array of them; both give the value and the slopes.
- `num.autodiff.jacobian(f, x)` is for functions that give several numbers, and `num.autodiff.hessian(f, x)` gives the value, the slopes, and how those change.
- The function gets a `num.autodiff.Var` for each number or array. It has the operators, `@`, slices, `Var.sum`, `Var.mean`, `Var.reshape`, `Var.flatten`, `Var.transpose`, `Var.T`, `Var.clip`,
  `Var.shape`, `Var.ndim`, `Var.size` and `Var.value`, and goes into the functions of `num`, `num.where`, `num.concat` and `num.stack`. Comparisons go by the value.
- `Var.known(value, slope)` is the result of a function of your own, whose slope you know.

### Integrals: num.integrate

- `num.integrate.quad(f, low, high, within=None)`: the integral of a function, to about 11 digits, over infinite ranges too, as an
  `num.integrate.Integral` (`value`, `error`, `calls`). `num.integrate.quad_2(f, low, high, sides)`: of `f(x, y)`, with `y` between
  two numbers, or the two that `sides(x)` gives.
- `num.integrate.trapezoid(y, x=None, dx=1.0, axis=-1)` and `num.integrate.simpson(y, x=None, dx=1.0, axis=-1)`: the area under measured
  values; `num.integrate.running_trapezoid(y, x=None, dx=1.0)`: the area so far at each of them.

### Differential equations: num.ode

`num.ode.solve(f, start_time, end_time, start, events=(), method=None, within=None, least=None, longest=None, max_steps=None, slope=None, exact=False)` follows
values from one time to another, given how quickly each of them changes (since 0.40). It chooses its steps by how exact the result is to be.

```python
from brightkiln import num

def fly(t, y):                                       # the height and the speed of a ball, with the drag of the air
    return [y[1], -9.81 - 0.01 * y[1] * abs(y[1])]

lands = num.ode.Event(lambda t, y: y[0], "falling", stops=True)
ball = num.ode.solve(fly, 0, 60, [0, 20], events=[lands])
assert abs(ball.end_time - 3.735) < 1e-3
heights = ball.at(num.linspace(0, ball.end_time, 50))[:, 0]
assert heights.shape == (50,) and abs(heights.max() - 17.1) < 0.1
```

- `f` gets the values as a list, or as an array if `start` is one, and gives their changes in the same form.
- A `num.ode.Event(of, way=None, stops=False)` happens when `of(t, y)` goes through 0, `"rising"`, `"falling"` or either way.
- Equations in which something would settle very quickly beside what is of interest are stiff. They are noticed, and `method` can say `"stiff"` or `"steps"` from the beginning. `exact=True` makes the stiff method surer.
- `within` (1e-8) is how exact each step is, as a part of each value, and mistakes below `least` (1e-10) do not matter.

`num.ode.motion(force, start_time, end_time, places, speeds, steps, keep=1)` is for planets, pendulums and whatever else moves without friction: it keeps the energy over any number of rounds, and gives a
`num.ode.Motion` (`times`, `places`, `speeds`).

### num.ode.Solution

What `num.ode.solve` gives: `Solution.at(time)`, the values at any time or times between, `Solution.end` and `Solution.end_time`, `Solution.times` and `Solution.values` at the steps, and `Solution.events`, a list of
`num.ode.Happened` (`event`, `time`, `values`). `Solution.stopped` says whether an event ended it, `Solution.stiff` which method it went by, and `Solution.calls` how often `f` was asked. `Solution.live_handles()` counts
those that are alive.

### num.sparse.Sparse

A matrix that is nearly all 0, of which only the other numbers are kept (since 0.40): a million equations fit where a full matrix would take terabytes.
It does not change once it is made. The type is `float32`, `float64`, `complex64` or `complex128`; whole numbers become `float64`.

```python
from brightkiln import num

# a hundred springs in a row, each pulled by its neighbours
a = num.sparse.diags([-1.0, 2.0, -1.0], [-1, 0, 1], shape=(100, 100))
x = num.sparse.solve(a, num.ones(100))
assert abs(x[50] - 1275) < 1e-6 and num.allclose(a @ x, 1)
```

- `a @ b` is the matrix product with a list, a full matrix or a sparse one; `+`, `-` and `*` go place by place with another sparse matrix, and `*` and `/` take a number.
- `a[i, j]` is a number, `a[i]` and `a[:, j]` a row and a column in full, and `a[2:5]`, `a[:, [3, 1]]` and `a[mask]` are sparse again.
- `Sparse.shape`, `Sparse.dtype`, `Sparse.nnz` (how many numbers are stored), `Sparse.T`, `Sparse.conj()`, `Sparse.diagonal()`, `Sparse.toarray()`, `Sparse.astype(dtype)`.
- `Sparse.indptr`, `Sparse.indices` and `Sparse.data` are the parts, as in SciPy, and `Sparse.triplets()` the values, rows and columns.
- `Sparse.scale_rows(by)` and `Sparse.scale_columns(by)` take a number for each; `Sparse.prune()` leaves out zeros that are stored. `Sparse.live_handles()` counts matrices and
  factors that are alive.

### Making sparse matrices: num.sparse

- `num.sparse.array(a)`: from a full matrix, or one of SciPy's in any layout.
- `num.sparse.triplets(values, rows, columns, shape)`: numbers and their places, in any order; numbers for the same place are added up.
- `num.sparse.diags(diagonals, offsets=(0,), shape=None)` and `num.sparse.eye(n, dtype="float64")`; `num.sparse.from_parts(indptr, indices, data, shape)`.
- `num.sparse.block_array(blocks)`: put together from others, with `None` for zeros; `num.sparse.kron(a, b)`: each number of `a` becomes a block, `b` times that number.
- `num.sparse.load_npz(file, max_bytes=None)`, `num.sparse.save_npz(path, a, compressed=True)` and `num.sparse.npz_bytes(a, compressed=True)`: SciPy's files.

### Sparse equations: num.sparse

`num.sparse.solve(a, b)` solves `a @ x == b` at once. For one right side after another, `num.sparse.lu(a)`, or for symmetric matrices whose eigenvalues are above 0
`num.sparse.cholesky(a)`, gives a `num.sparse.Factors`: `Factors.solve(b)`, `Factors.slogdet()`, `Factors.nnz`, and the triangles `Factors.lower` and
`Factors.upper`, whose product is `a[f.rows][:, f.columns]` with `Factors.rows` and `Factors.columns`.

For very large ones, these go step by step and give a `num.sparse.Solved` (`x`, `steps`, `residual`). One that does not get there is a `NumError`.

- `num.sparse.cg(a, b, x0=None, rtol=1e-10, maxiter=None, help="diagonal")`: for symmetric matrices whose eigenvalues are above 0, such as grids, springs and heat.
- `num.sparse.gmres(a, b, x0=None, rtol=1e-10, maxiter=None, help="diagonal", restart=None)`: for any square matrix. `maxiter` counts steps, not rounds.
- `num.sparse.bicgstab(a, b, x0=None, rtol=1e-10, maxiter=None, help="diagonal")`: for any square matrix, with little memory.
- `num.sparse.lsqr(a, b, damp=0.0, x0=None, rtol=1e-10, maxiter=None, help="diagonal")`: the `x` for which `a @ x` comes nearest to `b`, for a matrix of any shape.

`help="incomplete"` often needs a third of the steps, each about twice as long; `None` is no help.

### Points: num.geometry

Hulls, nearest neighbours, triangles, cells and contour lines (since 0.40). Points are rows of an array or a list of pairs, and results that say which points are their places in that.

```python
from brightkiln import num

stars = num.geometry.scatter(num.random.Generator(1), (0, 0), (640, 480), 20)     # nowhere nearer than 20
sky = num.geometry.triangulate(stars)
which, far = num.geometry.Neighbours(stars).nearest((320, 240))
assert far < 20 and sky.triangles.shape[1] == 3
```

- `num.geometry.turn(a, b, c)`: 1 if it turns left at `b` (with y going up), -1 right, 0 straight on. `num.geometry.side(a, b, c, d)`: on which side of a plane a point is; `num.geometry.in_circle(a, b, c, d)`: whether `d` is in the circle
  through three points. All three are never wrong by rounding.
- `num.geometry.hull(points)`: the corners of the convex shape around points on a plane. `num.geometry.hull_3(points)`: that in space, a `num.geometry.Hull3` (`corners`, `faces`, `triangles`, `volume`, `area`).
- `num.geometry.scatter(random, low, high, apart)`: random points that keep their distance and fill a box evenly, in one to three dimensions.
- `num.geometry.Neighbours(points)`, in any number of dimensions: `Neighbours.nearest(at, many=None)` gives where the nearest point is and how far away, or arrays of `many`; `Neighbours.within(at, radius)` all up to a distance,
  and `Neighbours.pairs(radius)` all pairs that are so near to each other. `at` may be one place or several.
- `num.geometry.triangulate(points, edges=None)`: a `num.geometry.Triangulation` (Delaunay's), with `Triangulation.points`, `Triangulation.triangles`, `Triangulation.beyond` (the triangle beyond each side, or -1) and
  `Triangulation.edges`; `Triangulation.find(at)` says which triangle a place is in, with the shares of its corners. `edges` have to be there as sides.
- `num.geometry.voronoi(points, low, high)`: for each point the part of a box that is nearest to it, as an outline.
- `num.geometry.contours(values, x, y, level)`: the lines on which a table has a level, a list of `num.geometry.Contour` (`points`, `closed`). For a chart there is `Chart.contours`.
- `num.geometry.live_handles()`: how many of these and of `num.interpolate.Surface` are alive, for finding leaks.

### Shapes: num.geometry.combine

Shapes on a plane, joined, cut, grown and shrunk (since 0.40). A shape is a list of outlines, each a list of corners without the first again at the end; an outline within another is a hole.

```python
from brightkiln import num

wall = [(0, 0), (6, 0), (6, 3), (0, 3)]
window = [(1, 1), (2, 1), (2, 2), (1, 2)]
left = num.geometry.combine([wall], [window], "subtract")
assert num.geometry.area(left) == 17 and num.geometry.inside(left, (1.5, 1.5)) == -1
border = num.geometry.grow(left, 0.1, "sharp")
triangles = num.geometry.triangulate_outlines(left)          # for drawing it
```

- `num.geometry.combine(a, b, how="join")`: `"join"`, `"overlap"`, `"subtract"` or `"differ"`. What comes out never crosses itself: it goes counterclockwise (with y going up) around what is filled, and clockwise around holes.
- `num.geometry.untangle(outlines, fill="even-odd")`, or `"non-zero"`: takes the crossings out. `num.geometry.grow(outlines, by, corners="round")`, or `"sharp"` or `"cut"`: larger by a distance, or smaller by a negative one.
- `num.geometry.inside(outlines, at)`: 1 inside, 0 on an outline, -1 outside, for one place or several. `num.geometry.area(outlines)`.
- `num.geometry.triangulate_outlines(outlines)`: rows of three places in the corners of all outlines, one after the other.

### Filters: num.signal.Filter

A filter lets some frequencies of a signal through and holds back others (since 0.40). Which, is said by one of `below=`, `above=`, `between=(low, high)` and `without=(low, high)`, in the units of `rate`, the numbers in a unit of time.

```python
from brightkiln import num

t = num.arange(1000) / 250                                   # 250 numbers a second
heart = num.sin(t * 7.5) + 0.5 * num.sin(t * 314)            # with the hum of the mains
slow = num.signal.Filter.butterworth(4, below=10, rate=250)
clean = slow.apply_both(heart)
assert abs(clean - num.sin(t * 7.5))[100:900].max() < 0.01
live = slow.run(settled=0.0)
first = live.push(0.1)                                       # number by number
```

- `Filter.butterworth(order, ..., rate)` is flattest; `Filter.chebyshev(order, ripple, ..., rate)` cuts more sharply, with ripples of so many decibels; `Filter.chebyshev_stop(order, hold, ..., rate)` holds back the rest by so many decibels.
- `Filter.weights(many, ..., rate, window="hamming")` weighs the last `many` numbers, and delays all frequencies by the same time. `Filter.notch(frequency, quality=30.0, rate)` takes out one frequency.
- `Filter.ratio(b, a=(1.0,))` and `Filter.from_sections(sections)` take SciPy's `b, a` and `sos`; `Filter.coefficients` and `Filter.sections` give them, or None.
- `Filter.apply(x)` is late, as any filter; `Filter.apply_both(x)` goes both ways and is not, for signals that are there as a whole. `Filter.response(frequencies, rate)` gives complex numbers, whose `abs` is how much comes through.
  `Filter.is_stable` says whether it comes to rest.
- `Filter.run(settled=0.0)`: a `num.signal.RunningFilter` for live numbers, with `RunningFilter.push(x)`, `RunningFilter.settle(x)` and `RunningFilter.clear()`.

### Spectra, peaks and smoothing: num.signal

- `num.signal.power_spectrum(x, rate, length=256, step=None, window="hann")`: how strong each frequency is, a `num.signal.PowerSpectrum` (`frequencies`, `power`), as the mean over pieces of `length` numbers (SciPy's `welch`).
  `num.signal.spectrogram(x, rate, length=256, step=None, window="hann")`: that over time, a `num.signal.Spectrogram` (`frequencies`, `times`, `power`), which a chart's heat map shows.
- `num.signal.stft(x, length=256, step=None, window="hann")` takes a signal apart into the transforms of its pieces, and `num.signal.istft(transforms, n, length=256, step=None, window="hann")` puts `n` numbers together again.
- `num.signal.window(window, n, periodic=False)`: `"hann"`, `"rectangle"`, `"hamming"`, `"blackman"`, `"blackman-harris"`, `"flat-top"`, or with a number `("kaiser", strength)`, `("gauss", deviation)`, `("tukey", part)`, `("hiding", decibels)`.
- `num.signal.peaks(x, height=None, prominence=None, width=None, distance=0)`: a `num.signal.Peaks` of arrays (`index`, `height`, `prominence`, `width`, `left`, `right`).
- `num.signal.smooth(x, window, degree=2, derivative=0, spacing=1.0)`: smooths without flattening peaks (Savitzky and Golay's way), or gives the slope of noisy numbers.

```python
from brightkiln import num

x = num.sin(num.arange(4000) * 0.314159265)                  # 50 Hz, 1,000 numbers a second
s = num.signal.power_spectrum(x, 1000, 500)
assert s.frequencies[s.power.argmax()] == 50
assert num.signal.peaks([0, 3, 1, 1.5, 1, 7, 7, 7, 2, 4], prominence=2).index.tolist() == [1, 6]
```

### num.signal.Kalman(step, sees, drift, noise)

Follows something that moves or changes by noisy measurements, and says how sure that is (since 0.40).

```python
from brightkiln import num

k = num.signal.Kalman.motion(1, 1.0, 0.1, 0.5)                # along a line, once a second, measured to half a unit
track = k.smooth([0.1, 2.3, 3.8, 6.2, float("nan"), 9.9])    # once it was not seen
assert track.states[4].round().tolist() == [8, 2]            # where it was then, and how fast it went
```

- `Kalman.motion(dims, time, drift, noise)` is for things that move: a state is `x, vx, y, vy`. For another model, a state times `step` is the next, and times `sees` a measurement; `drift` and `noise` are covariances.
- Live: `Kalman.predict()` and `Kalman.update(seen)`, and then `Kalman.state`, `Kalman.spread` and `Kalman.likelihood`. `Kalman.start(state, spread)` says what is known at the beginning. `Kalman.copy()`.
- All at once: `Kalman.follow(seen)` and `Kalman.smooth(seen)`, which also uses later measurements, give a `num.signal.Track` (`states`, `spreads`, `likelihood`).

### num.signal.live_handles()

How many filters and `Kalman`s are alive, for finding leaks.

### num.interpolate.Spline

A smooth curve through points: `Spline.cubic(x, y, ends="smooth")` (or `"natural"`, `"periodic"`, or the slopes at the two ends),
or `Spline.monotone(x, y)`, which never goes beyond neighbouring points. Call it with a place or an array; `Spline.slope(x)` and
`Spline.bend(x)` are its derivatives, `Spline.area(low, high)` its integral.

### num.interpolate.Bezier(points), num.interpolate.BezierPath(curves)

One Bézier curve from its four points, in two or three dimensions, and curves one after the other. `Bezier.line(start, end)` is a
straight one, `Bezier.quadratic(points)` one of three points; `BezierPath.through(points, closed=False)` goes smoothly through points.

```python
from brightkiln import num

path = num.interpolate.BezierPath.through([(0, 0), (100, 50), (200, 0)])
place = path(path.t_at(path.length / 2))       # half of the way along
beads = path.even(20)                          # an array of 20 places, equally far apart
```

- Called with `t`, from 0 to 1, a curve gives the place there. `Bezier.velocity(t)`, `BezierPath.velocity(t)`, `Bezier.acceleration(t)`.
- `Bezier.length`, `BezierPath.length`; `Bezier.t_at(distance)`, `BezierPath.t_at(distance)`: the `t` so far along the curve.
- `Bezier.bounds()`, `BezierPath.bounds()`: the corners of the smallest upright box. `Bezier.nearest(point)`,
  `BezierPath.nearest(point)`: a `num.interpolate.Nearest` (`t`, `point`, `distance`).
- `Bezier.even(n)`, `BezierPath.even(n)`: places equally far apart. `Bezier.flat(within=0.25)`, `BezierPath.flat(within=0.25)`: points for
  straight lines that are nowhere further off than that, for drawing.
- `Bezier.split(t)`, `Bezier.part(start, end)`, `Bezier.reversed()`, `Bezier.points`; `BezierPath.curves`, a list of `Bezier`.

### num.interpolate.Surface(points, values, smooth=False)

A surface through values at scattered places on a plane (since 0.40): of flat triangles, or with `smooth=True` without edges. Called with `x` and `y`, numbers or arrays, it gives the values there, NaN outside the hull of the places.
`Surface.grid(x, y)` gives a table with a row for each `y`, for a heat map and contours.

```python
from brightkiln import num

s = num.interpolate.Surface([(0, 0), (4, 0), (0, 4), (4, 4)], [1.0, 2.0, 3.0, 4.0])
assert s(2, 1) == 2.0
```

### num.interpolate.live_handles()

How many splines and paths are alive, for finding leaks.

### num.Chart(title="", *, xlabel="", ylabel="", xscale="linear", yscale="linear", size=(800, 500), theme="light")

A chart of numbers. Each kind of numbers is added with a call, then the chart is saved, drawn or shown in a UI.

```python
from brightkiln import num

runs = num.array([[3.1, 2.9, 3.4], [4.0, 4.4, 4.1], [3.6, 3.7, 3.2]])
chart = num.Chart("Speed by run", xlabel="run", ylabel="m/s")
chart.line(runs.mean(axis=1), label="mean", marker="circle", yerr=runs.std(axis=1))
chart.line(runs.max(axis=1), label="best", dashed=True)
svg = chart.to_svg()                # chart.save("speed.svg") writes it to a file, and .png a picture
at = chart.layout()
x, y = at.position(1, 4)            # where run 1 with 4 m/s is, in pixels
assert at.plot[0] < x < at.plot[2] and "best" in svg
```

Numbers may be lists, arrays or NumPy's arrays. Those that are not finite are left out (a line has a gap there), and so is what is
0 or less on a logarithmic axis. The calls that add take the same options where they make sense: `label`, the name in the
legend; `color`, instead of the next of eight that are easy to tell apart; `width` in pixels, of the line, the markers or the
bars; `marker`, one of `"circle"`, `"square"`, `"triangle"` and `"diamond"`; `dashed`; and `yerr` and `xerr`, how far error bars reach:
a number for all, a list with one for each point, or a pair `(below, above)` of these. Every call that changes the chart gives the chart
back. `len(chart)` is how many series it has. A notebook shows a chart by itself.

- `Chart.line(x, y=None, ...)`: a line through points; with one list, that is `y`, and `x` counts from 0.
- `Chart.scatter(x, y, ...)`: a marker at each point.
- `Chart.bar(x, height, ...)`: bars; `x` holds where they stand, or their names. Several calls give bars side by side.
- `Chart.histogram(a, bins=10, range=None, density=False, ...)`: the numbers in `a`, counted as by `num.histogram`.
- `Chart.heat_map(values, extent=None)`: a matrix as colours, its first row at the top. `extent`, `(x0, x1, y0, y1)`, says where
  the first column begins and the last ends, then the same for the rows; the y axis then goes up.
- `Chart.contours(values, levels=None, label="", color=None, width=None, dashed=False, extent=None)`: lines along which a matrix has each of the `levels`, or some eight round numbers; over a heat map, or by themselves (since 0.40).
- `Chart.clear()`: takes out what was added. `Chart.copy()`: a chart of its own, which shares the numbers.

### Chart.set_title(text) and the rest of a chart's looks

- `Chart.set_label(axis, text)`, for `"x"`, `"y"` or `"color"` (the scale beside a heat map); `Chart.set_scale(axis, scale)`, `"linear"` or
  `"log"`; `Chart.set_range(axis, low=None, high=None)`, None for an end that follows the numbers; `Chart.set_names(axis, names)`, names at 0,
  1, 2 and so on instead of numbers.
- `Chart.set_middle(middle)`: heat maps get two colours, blue below that number and red above it; None for one, darker for more.
- `Chart.set_theme(theme)`, `"light"` or `"dark"`; `Chart.set_background(color)`, also a see-through one, None for the theme's.
- `Chart.set_legend(shown)`: None, as from the start, shows it for two or more named series. `Chart.set_grid(shown)`.
- `Chart.set_sideways(on=True)`: x goes down the side and y along the bottom, which leaves room for the names of bars.
- `Chart.set_size(size)` and `Chart.size`: the size of pictures, 1 to 16,384 pixels each way.
- `Chart.set_fonts(fonts)`: a `text.FontSet` for scripts that the built-in font has no letters for. In SVG, texts are text, in the reader's own font.

### Chart.save(path), Chart.to_svg(), Chart.to_png(scale=2.0), Chart.to_surface(scale=1.0)

The chart as a file (`.svg`, or `.png` with twice its size in pixels), as SVG text, as the bytes of a PNG file, and as a new `Surface`; `scale` is
how many pixels one of the chart's own takes, up to 16.

### Chart.draw(target, rect=None, scale=1.0)

Draws the chart on a `Surface` or a `gpu.Canvas`, into a rectangle or all of it. To show one in every frame, draw it once
with `Chart.to_surface`, or use [`Ui.add_chart`](#uiadd_chartparent-chart).

### Chart.layout(size=None)

Where the numbers lie when the chart has a size (its own, if None), as a `num.ChartLayout`, which later changes to the chart do not
touch: `ChartLayout.plot`, the edges `(left, top, right, bottom)` of the box that the data is drawn in; `ChartLayout.x_range` and
`ChartLayout.y_range`; `ChartLayout.position(x, y)`, the pixels of a point, None for one without a place; and
`ChartLayout.numbers(px, py)`, the way back.

### num.save(path, a), num.load(file, max_bytes=None)

An `.npy` file written, with the bytes NumPy 2 would write, and an `.npy` or `.npz` file read, from a path or from
`bytes`. Which of the two it is says the file, not its name. Nothing in a file is ever run: files with Python objects are a
`NumError`. `max_bytes` limits what an `.npz` file unpacks to.

### num.Npz

An `.npz` file open for reading, a mapping of names to arrays, each read when it is asked for: `npz["x"]`, `list(npz)`,
`with num.load(path) as npz`. `Npz.keys()`, `Npz.values()`,
`Npz.items()` and `Npz.get(name, default=None)` are a dictionary's. `Npz.close()` closes it, and `Npz.live_handles()` counts the open ones.

### num.save_npz(path, arrays, compressed=False), num.npz_bytes(arrays, compressed=False), num.npy_bytes(a)

An `.npz` file from a mapping of names to arrays, and either kind of file as `bytes`.

## compress

`from brightkiln import compress`: DEFLATE in the raw, zlib and gzip wrappers, CRC-32 and Adler-32, and zip
archives read and written, the Python face of `brightkiln::compress` (the C `bk_deflate` and `bk_zip_*` API
underneath), with the Rust library's bytes. The [compression guide](compress.md) has the whole story.

```python
from brightkiln import compress

w = compress.ZipWriter()
w.add("mimetype", b"image/openraster", method="stored")
w.add("data/a.txt", b"hello " * 100)
r = compress.ZipReader(w.finish())
assert r.names() == ["mimetype", "data/a.txt"] and r.read("data/a.txt") == b"hello " * 100
assert compress.inflate(compress.deflate(b"abc" * 50, "gzip")) == b"abc" * 50
```

### compress.deflate(data, format="zlib", level=6, control=None)

`data` (bytes-like) compressed: `format` `"raw"`, `"zlib"` or `"gzip"`, `level` 0 (stored) to 9. With a
[`Control`](#controlthreads0), setting its flag (from any thread) stops the call with `Cancelled`; the bytes are the
same either way.

### compress.inflate(data, format="auto", max_output=None, control=None)

`data` decompressed: `format` `"raw"`, `"zlib"`, `"gzip"` or `"auto"` (gzip or zlib, from the first byte); at most
`max_output` bytes (default 1 GiB), else `CompressError` of kind `"limit"`. `control` as `compress.deflate`'s.

### compress.crc32(data, crc=0)

The CRC-32 of `data`, continuing from `crc`, as `zlib.crc32`.

### compress.adler32(data, adler=1)

The Adler-32 of `data`, continuing from `adler`, as `zlib.adler32`.

### compress.safe_path(name)

An entry's name as a relative path (parts joined by `/`, empty and `.` parts dropped) that stays inside the folder
it is extracted to; `ValueError` for `..`, absolute paths, drive letters, backslashes and control characters.

### compress.CompressError

A `ValueError` for data or an archive that cannot be read: `kind` (`"format"`, `"checksum"`, `"truncated"`,
`"limit"`, `"dictionary"`, `"unsupported"`) and `offset` (the byte where it was found). Bad arguments raise
`ValueError`, file problems `OSError`.

### compress.ZipEntry

One entry (a named tuple): `name` (decoded) and `raw_name` (bytes as stored), `method` (`"stored"`, `"deflated"`
or another method's number), `flags`, `version_made_by`, `version_needed`, `time` (the DOS time as `(year, month,
day, hour, minute, second)`), `modified` (the extended timestamp, seconds since 1970, or `None`), `crc32`,
`compressed_size`, `size`, `offset`, `internal_attributes`, `external_attributes`, `local_extra` and
`central_extra` (bytes), `comment`, `is_dir`, `encrypted`, `zip64`.

### compress.ZipReader(source, max_entries=None, max_entry_size=None, max_total=None, control=None)

An archive open for reading from bytes (copied) or a path (data read from the file when asked for). `entries` is
the list of `ZipEntry` in the central directory's order, `comment` the archive's comment (bytes), `zip64` whether
it has ZIP64 end records, `prefix_len` the bytes before it. Limits: `max_entries` (65 536), `max_entry_size`
(1 GiB), `max_total` (all reads together, 4 GiB). `len(r)` and iterating give the entries; it is a context
manager. Opened from a path, a [`Control`](#controlthreads0) can cancel listing the entries (`Cancelled`; a
`TypeError` with bytes, which are listed at once).

### compress.ZipReader.read(which, control=None)

An entry's data, by name (the last entry of that name) or index, inflated and checked against its size and CRC.
Other methods and encrypted entries raise `CompressError` of kind `"unsupported"`. With a
[`Control`](#controlthreads0), setting its flag stops the call with `Cancelled`; the reader stays usable.

### compress.ZipReader.raw(which)

An entry's data as stored (compressed, perhaps encrypted).

### compress.ZipReader.index(name)

The index of the last entry named `name`, or `None`.

### compress.ZipReader.names()

The entries' names.

### compress.ZipReader.close()

Frees the archive and closes its file; later reads raise `ValueError`.

### compress.ZipWriter()

An archive written in memory. Names are unique and stored as UTF-8.

### compress.ZipWriter.add(name, data, method="deflated", level=6, zip64="auto", time=None, modified=None, attributes=None, comment="", control=None)

Adds an entry holding `data`: `method` `"deflated"` or `"stored"`, `level` 0 to 9, `zip64` `"auto"` or
`"always"`, `time` `(year, month, day, hour, minute, second)` (default 1980-01-01), `modified` (seconds since 1970,
for an extended timestamp), `attributes` (the external attributes; default Unix mode 0o100644), `comment`. With a
[`Control`](#controlthreads0), setting its flag stops compressing with `Cancelled`, and nothing is added.

### compress.ZipWriter.add_dir(name, zip64="auto", time=None, modified=None, attributes=None, comment="")

Adds a directory (`/` is added to the name when missing).

### compress.ZipWriter.add_raw(reader, which, name=None)

Copies an entry of a `ZipReader` without recompressing it, everything about it kept (so entries of other methods
and encrypted ones can be carried over); with `name`, renamed.

### compress.ZipWriter.set_comment(comment)

Sets the archive's comment (bytes or str, at most 65 535 bytes).

### compress.ZipWriter.finish()

Ends the archive and gives its bytes; the writer takes nothing more.

### compress.ZipWriter.save(path, control=None)

Ends the archive and writes it at `path` (beside it first, then renamed onto it). With a
[`Control`](#controlthreads0) already cancelled, `Cancelled` and the writer is as it was; cancelled while the archive
is being ended, nothing is written and the writer takes nothing more.

## imaging

`from brightkiln import imaging`: rasters in any pixel format, their metadata, every codec brightkiln has (PNG and
APNG, JPEG, WebP, TIFF, GIF, BMP, QOI and the PNM family), operations, pipelines and batch runs, the Python face of
`brightkiln::imaging` (the C `bk_img_*` API underneath), with the same results byte for byte as the Rust library.
[docs/imaging.md](imaging.md) explains how the parts fit together, with examples in Python, Rust and C.

```python
from brightkiln import imaging

r = imaging.Raster.new(64, 48, imaging.RGBA8)
r.fill((1.0, 0.5, 0.0, 1.0))
png = imaging.encode(r, "png")
pic = imaging.decode(png)                                 # upright, as its EXIF orientation says
small = pic.raster.resize(long_edge=32).sharpen()
webp = imaging.encode(small, "webp", lossy={"quality": 80}, meta=pic.meta)
assert imaging.probe(webp).width == 32
```

Options are keyword arguments named as the keys of brightkiln's option text, the schema batch documents use
(`quality=90`, `limits={"max_width": 4096}`, `lossy={"quality": 75}`); the Rust documentation of
`brightkiln::imaging::batch` lists every key. A key or value the library refuses raises `brightkiln.data.DataError`
with its line, column and path; other failures raise `imaging.ImagingError`. Long calls take `control=`, an
`imaging.Control`, which is [`brightkiln.Control`](#controlthreads0) (threads, cancelling, progress). Pixels: a raster is stored in shared tiles, so `to_numpy`,
`tobytes` and `edit` give copies, and `from_numpy` and `from_bytes` copy in; 16-bit and float samples are in the
machine's byte order. numpy is needed only by the numpy methods.

### Pixel formats

`imaging.PixelFormat(mode, depth, space=None)`: `mode` (`"grey"`, `"grey_alpha"`, `"rgb"`, `"rgba"`, `"indexed"`,
`"cmyk"`), `depth` (`"u8"`, `"u16"`, `"f32"`) and `space` (`"srgb"` or `"linear"`; by default sRGB for 8 and 16
bits, linear for floats); indexed pixels are 8-bit. `imaging.PixelFormat.channels` is the samples per pixel (1 for
indexed) and `imaging.PixelFormat.bytes_per_pixel` the bytes. Presets: `imaging.GREY8`, `imaging.GREY16`,
`imaging.RGB8`, `imaging.RGBA8`, `imaging.RGBA16`, `imaging.RGBA_F32`, `imaging.INDEXED8`.

### Formats

`imaging.Format`: `Format.PNG`, `Format.JPEG`, `Format.WEBP`, `Format.TIFF`, `Format.GIF`, `Format.BMP`,
`Format.QOI`, `Format.PNM`, `Format.PSD` (read only: the flattened image), ... each with `name` (`"PNG"`), `key` (the option text key, `"png"`) and
`extension` (`"png"`, `"jpg"`). Wherever a format is taken, its key or name works too.

- `imaging.Format.all()`: every format, in a fixed order.
- `imaging.Format.get(f)`: a `Format` from itself, its key or name.
- `imaging.Format.detect(data)`: the format of a file from its first bytes (16 are enough), or None.
- `imaging.Format.from_extension(ext)`: the format a file name extension stands for (`"png"`, `".JPG"`), or None.
- `imaging.Format.can_decode`, `imaging.Format.can_encode`, `imaging.Format.can_animate`: what brightkiln does with
  it.

### imaging.Control(threads=0)

The package root's [`Control`](#controlthreads0), under its 0.35 name: threads, cancelling and `progress`. Calls
given a cancelled one raise `imaging.Cancelled` (a `brightkiln.Cancelled`).

### imaging.Raster

An image in any pixel format. Copies are cheap (tiles are shared until one is changed); two rasters are equal when
their size, format, palette and every pixel byte are.

- `imaging.Raster.new(width, height, format=RGBA8)`: all zero (transparent black, or index 0).
- `imaging.Raster.from_bytes(width, height, format, data, stride=0)`: from pixels in `format`, row `i` at byte
  `i * stride` (0: packed). Any bytes-like object is read in place.
- `imaging.Raster.from_numpy(array, mode=None, space=None)`: from an array of shape (height, width) or (height,
  width, channels), dtype uint8, uint16 or float32; the mode follows the channels (give `mode` for `"cmyk"` or
  `"indexed"`).
- `imaging.Raster.from_surface(surface)`: a copy of a `Surface`; `imaging.Raster.to_surface(**options)` gives one
  (converted to 8-bit sRGB RGBA with `convert`'s options).
- `imaging.Raster.width`, `imaging.Raster.height`, `imaging.Raster.size`, `imaging.Raster.format` (its
  `PixelFormat`), `imaging.Raster.byte_size` (the bytes its pixels take, packed).
- `imaging.Raster.tobytes(format=None, rect=None)`: the pixels of `rect` (`(x, y, width, height)`; default all),
  rows packed, in `format` (default its own).
- `imaging.Raster.write(data, format=None, rect=None, stride=0)`: copies pixels in; colours written to an indexed
  raster take the nearest palette entry.
- `imaging.Raster.to_numpy(format=None, rect=None)`: a numpy copy; `imaging.Raster.edit(format=None, rect=None)`:
  `with r.edit() as a:` gives one and writes it back when the block ends without an exception.
- `imaging.Raster.get_pixel(x, y)` / `imaging.Raster.set_pixel(x, y, color)` (also `r[x, y]`): one pixel as
  normalized RGBA floats.
- `imaging.Raster.fill(color)`: every pixel set to one normalized RGB or RGBA colour.
- `imaging.Raster.palette`: the palette as (r, g, b, a) byte tuples (empty unless indexed); settable.
- `imaging.Raster.convert(format, control=None, **options)`: a copy in another format, with the convert step's
  options (`background`, `luma_weights`, `luma_linear`, `palette`, `dither`).
- `imaging.Raster.index(palette, dither="none", control=None)`: an indexed copy mapped onto `palette`;
  `imaging.Raster.dither(format, dither, control=None, **options)`: a copy in `format`, dithered where precision
  shrinks (`{"ordered": {"size": 8}}`, `{"diffusion": {"kernel": "atkinson", "serpentine": False}}`).
- `imaging.Raster.copy()`; `imaging.Raster.close()` frees it now (else when collected).
- `imaging.Raster.apply(step, meta=None, control=None)`: one step, a dict with one key (the step's name) holding
  its options as the pipeline document writes them, or that JSON text: a new Raster, or `(Raster, Meta)` when `meta`
  is given. Rasters and bytes anywhere in the options are the step's pictures and data (an overlay's `image`, a
  mask, an ICC profile).

Every step is also a method, with the step's keys as keyword arguments, `meta=` and `control=`, giving what
`apply` gives: `imaging.Raster.auto_orient`, `imaging.Raster.orient`, `imaging.Raster.rotate`,
`imaging.Raster.crop`, `imaging.Raster.pad`, `imaging.Raster.pad_to`, `imaging.Raster.resize`,
`imaging.Raster.resize_by`, `imaging.Raster.crop_subpixel`, `imaging.Raster.transform`,
`imaging.Raster.gaussian_blur`, `imaging.Raster.box_blur`, `imaging.Raster.sharpen`, `imaging.Raster.unsharp_mask`,
`imaging.Raster.convolve`, `imaging.Raster.median`, `imaging.Raster.morphology`, `imaging.Raster.add_noise`,
`imaging.Raster.detect_edges`, `imaging.Raster.brightness_contrast`, `imaging.Raster.exposure`,
`imaging.Raster.gamma`, `imaging.Raster.levels`, `imaging.Raster.curves`, `imaging.Raster.invert`,
`imaging.Raster.posterize`, `imaging.Raster.threshold`, `imaging.Raster.hsl`, `imaging.Raster.vibrance`,
`imaging.Raster.color_balance`, `imaging.Raster.white_balance`, `imaging.Raster.greyscale`,
`imaging.Raster.channel_mixer`, `imaging.Raster.auto_levels`, `imaging.Raster.auto_contrast`,
`imaging.Raster.equalize`, `imaging.Raster.set_alpha`, `imaging.Raster.multiply_alpha`,
`imaging.Raster.alpha_to_grey`, `imaging.Raster.alpha_from_grey`, `imaging.Raster.overlay`,
`imaging.Raster.quantize`, `imaging.Raster.project` (0.34: a perspective, `matrix=` an `imaging.Projective` or
nine numbers, or `quad=`), `imaging.Raster.convert_profile` (0.34: colours from the image's profile to
`to=` (`"srgb"`, `"linear_srgb"`, `"display_p3"`, an `imaging.Profile` or `{"file": icc_bytes}`), and `source=`,
`assume=`, `embed=`, `keep_unsupported=`; see `imaging.Profile`)
(`r.resize(long_edge=1200, only_shrink=True)`). `imaging.step_names()` lists every step
name in order and `imaging.normalize_step(step)` gives a step's normal form (one line, defaults left out).

### imaging.Projective

A projective map (a perspective) from source to output coordinates (0.34), immutable: nine numbers `(a, b, c,
d, e, f, g, h, i)` row by row, x' = (a·x + b·y + c) / w, y' = (d·x + e·y + f) / w, w = g·x + h·y + i, mapping only
points where w > 0 (in front of the horizon). `imaging.Projective(matrix=identity)` from the nine numbers,
`imaging.Projective.matrix` gives them back; `imaging.Projective.from_affine(a, b, c, d, e, f)`;
`imaging.Projective.quad(rect, corners)` takes the rectangle `(x, y, width, height)` onto four `(x, y)` corners
(top left, top right, bottom right, bottom left; affine exactly for a parallelogram; raises for a rectangle
without area, three corners on a line or a quad that folds over); `imaging.Projective.then(other)` (this map, then
`other`), `imaging.Projective.inverse()` (raises when singular), `imaging.Projective.apply(x, y)` (raises behind
the horizon). Maps compare equal by their numbers.

### imaging.Profile

An ICC colour profile brightkiln can apply (0.34): RGB matrix/TRC or grey TRC, version 2 or 4. Two profiles are
equal when they map colours the same way, whatever their names and other tags; a Profile can be given wherever an
option or step takes a profile (`to=`, `profile=`), as can a built-in name.

- Making one: `imaging.Profile(data)` and `imaging.Profile.parse(data)` read a profile's bytes (other kinds raise
  `ImagingError`: describe any profile first with `imaging.profile_header`); `imaging.Profile.builtin(name)`
  (`"srgb"`, `"linear_srgb"`, `"display_p3"`), `imaging.Profile.srgb()`, `imaging.Profile.linear_srgb()`,
  `imaging.Profile.display_p3()`; `imaging.Profile.rgb(primaries, curve, name="")` (four `(x, y)` chromaticities,
  white, red, green, blue, such as `imaging.SRGB_PRIMARIES` or `imaging.DISPLAY_P3_PRIMARIES`, and one
  `imaging.Curve`; written as an ICC version 4 profile and read back) and `imaging.Profile.grey(curve, name="")`;
  `imaging.Profile.from_meta(meta)` (an `imaging.Meta`'s ICC profile, else its sRGB chunk, else gamma and
  chromaticities; None when it gives none).
- Reading one: `imaging.Profile.icc` (its bytes, to embed), `imaging.Profile.name`, `imaging.Profile.version`
  (`(major, minor)`), `imaging.Profile.is_grey`, `imaging.Profile.matrix` (linear RGB to D50 XYZ, three rows; None
  for grey), `imaging.Profile.curves` (three `imaging.Curve`s, or one), `imaging.Profile.fingerprint` (the FNV-1a of
  its bytes).

`imaging.Curve` is a tone curve (`kind`, `params`, `samples`; equal curves compare equal): `imaging.Curve.identity()`,
`imaging.Curve.gamma(g)`, `imaging.Curve.sampled(samples)` (2 or more values 0 to 65535), `imaging.Curve.parametric(
function, params)` (ICC function 1 to 4, `g, a, b, c, d, e, f`) and `imaging.Curve.srgb()`.

`imaging.profile_header(data)` describes any ICC profile's bytes as an `imaging.ProfileHeader` (`version`, `cls`,
`space`, `pcs`, `name`, `supported`), raising only for bytes that are not a profile at all.

### imaging.Transform

`imaging.Transform(src, dst)`: a colour transform between two profiles (or built-in names), relative colorimetric.
`imaging.Transform.apply(raster, control=None)` gives a new `imaging.Raster` (its size, depth and tag kept; grey
becomes RGB with an RGB destination), `imaging.Transform.apply_pixels(fmt, data)` changes packed pixels of a
`PixelFormat` in a writable buffer in place, and `imaging.Transform.is_identity` says the two profiles are equal.

### imaging.Meta

An image's metadata; `imaging.Meta()` is empty, `imaging.Meta.copy()` copies. Each field is a property that reads
and writes the library's copy:

- `imaging.Meta.orientation`: EXIF 1 (normal) to 8.
- `imaging.Meta.gamma`: times 100 000 (PNG's gAMA), or None.
- `imaging.Meta.chromaticities`: white, red, green and blue points `(wx, wy, rx, ry, gx, gy, bx, by)`, each times
  100 000, or None.
- `imaging.Meta.srgb_intent`: `"perceptual"`, `"relative"`, `"saturation"`, `"absolute"` or None.
- `imaging.Meta.density`: `(x, y, unit)`, the unit `"unknown"` (aspect only), `"meter"` or `"inch"`, or None. Each
  format stores what it can: PNG and BMP store pixels per metre (300 dpi reads back as 11 811 per metre).
- `imaging.Meta.modified`: `(year, month, day, hour, minute, second)` in UTC, or None.
- `imaging.Meta.significant_bits`: 4 ints (PNG's sBIT), or None.
- `imaging.Meta.background`: `("index", i)`, `("grey", g)`, `("rgb", (r, g, b))` or None.
- `imaging.Meta.icc`: `(name, bytes)` or None; `imaging.Meta.exif`: the raw EXIF block, or None.
- `imaging.Meta.text`: the text entries in file order, a list of `imaging.TextEntry` (`key`, `value`, `language`,
  `translated_key`, `kind` `"latin1"` or `"utf8"`, `compressed`); a copy, so set the property, or use
  `imaging.Meta.add_text(key, value, language="", translated_key="", kind=None, compressed=False, index=None)`,
  `imaging.Meta.remove_text(index)` and `imaging.Meta.find_text(key)` (an index or None). XMP is the entry
  `"XML:com.adobe.xmp"`.
- `imaging.Meta.png_chunks`: raw PNG chunks the decoder did not know, as `imaging.Chunk` (`name`, `data`, `place`
  `"before_plte"`, `"before_idat"` or `"after_idat"`); `imaging.Meta.jpeg_segments`: raw JPEG APP segments as
  `imaging.Segment` (`marker`, 0xE0 to 0xEF, and `data`). Copies: set the property to change them.

### Reading and writing files

- `imaging.decode(data, control=None, **options)`: a file's bytes decoded into an `imaging.Decoded` (`raster`,
  `meta`, `format`, `warnings`: a list of `imaging.ImagingWarning` with `kind`, `message` and `offset`). Options are
  the open keys: `limits`, `keep_metadata`, `strict`, `allow_partial`, `expand_palette`, `max_file_bytes`, `page`,
  and `apply_orientation` (default True: turned upright).
- `imaging.open(path, control=None, **options)`: the same from a file.
- `imaging.encode(raster, format, meta=None, control=None, **options)`: the bytes, with that format's keys as
  keyword arguments (`quality=90, progressive=True` for JPEG; `lossy={"quality": 75}` for WebP).
- `imaging.save(path, raster, meta=None, format=None, control=None, **options)`: encoded and written; with no
  `format` the path's extension names it.
- `imaging.probe(data)`: the header only, an `imaging.Probe` (`format`, `width`, `height`, `bytes_per_pixel` of the
  decoded image, `animated`, `frames` or None).
- `imaging.default_options(kind, format=None)`: the defaults of an option kind (`"open"`, `"encode"` with a
  format, `"convert"`, `"compose"`, `"blend"`, `"composite"`, `"histogram"`, `"edges"`, `"auto_levels"`,
  `"quantize"`) as text; `imaging.normalize_options(kind, text)`: a text (or dict) in its normal form.

### Animations and TIFF pages

`imaging.Animation(width, height)`: a canvas with frames (`len(anim)`, `anim[i]`, `anim[i] = frame`, `del
anim[i]`, iteration; frames are copies, so change one by setting it back). An `imaging.Frame(raster, x=0, y=0,
delay=(1, 10), dispose="none", blend="source")` (or `delay_ms=`) places a raster on the canvas: `dispose`
(`"none"`, `"background"`, `"previous"`) says what happens to its rectangle after it is shown, `blend`
(`"source"` or `"over"`) how it is drawn.

- `imaging.Animation.from_raster(raster, meta=None)`: one frame filling the canvas.
- `imaging.Animation.from_canvases(pictures, delays, crop=False)`: from whole pictures of one size, each shown for
  its delay (`(num, den)` seconds or milliseconds); with `crop`, each frame after the first keeps only what changed.
- `imaging.Animation.width`, `imaging.Animation.height`, `imaging.Animation.size`, `imaging.Animation.plays`
  (0: forever), `imaging.Animation.background` (RGBA bytes or None), `imaging.Animation.still` (an image for
  readers that do not animate, or None), `imaging.Animation.meta` (a copy; set it to change it).
- `imaging.Animation.append(frame)`, `imaging.Animation.insert(i, frame)`, `imaging.Animation.copy()`.
- `imaging.Animation.validate()`: raises `InvalidError` (or `LimitError`) when it cannot be composed or written.
- `imaging.Animation.compose(index, control=None, **options)`: the canvas after frame `index` (options `format`,
  `background` `"transparent"` or `"file_colour"`, `over` `"exact"` or `"libwebp"`);
  `imaging.Animation.canvases(control=None, **options)`: every canvas, quicker than one at a time.
- `imaging.decode_animated(data, control=None, **options)` / `imaging.open_animated(path, ...)`: an
  `imaging.DecodedAnimation` (`animation`, `format`, `warnings`); a still file gives one frame.
- `imaging.encode_animated(anim, format, control=None, **options)` / `imaging.save_animated(path, anim,
  format=None, ...)`: GIF, APNG (`"png"`) or WebP; other formats take the first image.
- `imaging.tiff_pages(data)`: a TIFF file's pages as `imaging.TiffPage` (size, samples, tag values); decode page
  `i` with `decode(data, page=i)`. `imaging.encode_pages(pages, control=None, **options)`: several rasters (or
  `(raster, meta)` pairs) in one TIFF file.

### Two images and data out

- `imaging.blend(dst, src, mode="normal", control=None, **options)`: `src` blended over `dst` (the same size) with
  a blend mode (`"multiply"`, `"screen"`, ...).
- `imaging.composite(dst, src, mask=None, control=None, **options)`: `src` composited onto `dst` (any sizes) with
  the overlay step's compositing keys (`x`, `y`, `op`, `blend`, `opacity`, ...); `mask` a Raster or `{"image":
  raster, "offset": (x, y), "channel": "alpha"}`.
- `imaging.histogram(raster, numpy=None, control=None, **options)`: an `imaging.Histogram` (`depth`, `range`,
  `pixels`, `channels`: one `imaging.ChannelCounts` per channel with `bins`, `below`, `above`, `nan`, `total`; and
  `luma`); keys `bins`, `range`, `skip_transparent`, `luma`. Bins are numpy arrays when numpy is there (or
  `numpy=True`).
- `imaging.auto_levels_settings(raster, control=None, **options)` / `imaging.auto_contrast_settings(...)`: the
  levels auto levels (or auto contrast) would apply, as a levels step for `Raster.apply`.
- `imaging.edges(raster, control=None, **options)`: `(magnitude, direction)` with the detect_edges step's keys
  (`direction` a float Raster of radians with `direction=True`, else None).
- `imaging.quantize(rasters, control=None, **options)`: one palette for a raster or a list of them (`colors`,
  `refine`, `reserve`, ...); `imaging.uniform_palette(r, g, b)` and `imaging.grey_palette(n)`: fixed palettes.

### imaging.Pipeline(steps=())

Steps applied in order; `steps` are dicts (or JSON text) as the pipeline document writes them, Rasters and bytes in
them being their pictures and data.

- `imaging.Pipeline.then(name, **options)`: adds a step and gives the pipeline, to chain;
  `imaging.Pipeline.append(step)`, `imaging.Pipeline.insert(i, step)`.
- `imaging.Pipeline.custom(fn, name="custom", index=None)`: a step of Python code, `fn(raster, meta)` giving a
  Raster, `(Raster, Meta)` or None (keep the image); an exception fails the step. Batch runs may call it from
  worker threads (one at a time: each call takes the interpreter lock). It has no text form.
- `imaging.Pipeline.names()`: every step's name, in order; `imaging.Pipeline.copy()` (custom steps shared).
- `imaging.Pipeline.apply(raster, meta=None, control=None, **options)`: a new Raster, or `(Raster, Meta)` when
  `meta` is given (apply options `limits`, `compose`); an error names the step (`step 2 (resize): ...`).
- `imaging.Pipeline.apply_animated(anim, control=None, **options)`: every step on the composed canvases, the
  frames rebuilt: a new `Animation`.
- `imaging.Pipeline.from_text(text, base="", pictures=None)` / `imaging.Pipeline.load(path, pictures=None)`: from
  a `brightkiln_pipeline` document, relative paths joined to `base` (or the file's folder), `pictures` (a dict of
  name to Raster or bytes) taken for the names the steps give before files are read.
- `imaging.Pipeline.to_text(base="")` / `imaging.Pipeline.save(path)`: the document, paths relative to `base`
  (pictures given as Rasters are written as `"@0"`, ...).

### imaging.Batch(pipeline=None, output="memory", inputs=(), base="")

A pipeline run over many inputs. `output` is `"memory"` (the bytes stay in the report) or the batch document's
output (`{"folder": {"path": "out", "template": "{stem}_{width}.{ext}"}}`). A document
(`imaging.Batch.from_text(text, base="", pictures=None)`, `imaging.Batch.load(path, pictures=None)`) also sets the
output format, what to do with files already there and the open options; `imaging.Batch.to_text(base="")` and
`imaging.Batch.save(path)` write it (inputs in memory have no text form).

- `imaging.Batch.add_input(source, name=None, meta=None, base="")`: a path, a dict as the document writes inputs
  (`{"folder": {"path": "in", "select": {"extensions": ["jpg"]}}}`), bytes, a Raster (with `meta`) or an
  Animation (bytes, rasters and animations need a `name`, which the output template sees);
  `imaging.Batch.clear_inputs()`, `imaging.Batch.input_count`.
- `imaging.Batch.pipeline`: a copy of its pipeline; settable. `imaging.Batch.set_output(output, base="")`;
  `imaging.Batch.copy()`.
- `imaging.Batch.settings` (0.36): the batch document's `output_format`, `existing`, `animation_in`,
  `animation_out` and `open`, as a dict with every key; `imaging.Batch.set_settings(**keys)` sets any of them in
  one call (checked whole: nothing changes when one is refused), and `imaging.Batch.output_format`,
  `imaging.Batch.existing`, `imaging.Batch.animation_in`, `imaging.Batch.animation_out` and `imaging.Batch.open`
  read and set one each (`batch.existing = "skip"`, `batch.output_format = {"fixed": {"webp": {}}}`).
- `imaging.Batch.run(control=None, on_item=None, **options)`: runs it and gives an `imaging.Report`. Keyword
  arguments are the run options (`in_flight`, `max_in_flight_bytes`, `stop_on_error`, `dry_run`); the control
  gives threads, cancelling and `progress`. `on_item(item)` is called with each `imaging.Item`, in item order, on
  this thread (its `outputs` and `warnings` are counts there); a true return cancels the run, and an exception
  cancels it and is raised again when it has stopped, with the report as its `report`.

### imaging.Report

What a batch run did (made by `Batch.run`): `items` (a list of `imaging.Item`), `totals` (an `imaging.Totals`:
`items`, `done`, `planned`, `processed`, `skipped`, `failed`, `not_run`, `outputs`, `bytes`, `warnings`,
`ignored`), `summary` (`"3 items: 2 done, 1 failed"`), `cancelled`, `error` and `error_kind` (why the run could not
start, or None) and `warnings` (the run's own). An `imaging.Item` has `index`, `name`, `status` (`"done"`,
`"planned"`, `"processed"`, `"skipped"`, `"failed"`, `"not_run"`), `skip` (`"exists"`, `"up_to_date"` or None),
`error`, `error_kind`, `format`, the failing `step` and `frame`, `outputs` (a list of `imaging.Output`: `name`,
`path`, `format`, `width`, `height`, `frame`, `size`, and `data`, a memory output's bytes), `warnings` and `path`.
`imaging.Report.to_text(base="")` and `imaging.Report.save(path)` write the `brightkiln_report` document.

### imaging.Document

A layered image (0.34; [the editor guide](editor.md) shows it from Rust, C and Python): a canvas of a fixed size at
8 or 16 bits, holding a stack of layers drawn bottom up onto a transparent canvas. The rules for drawing are in the
guide and the Rust documentation of `brightkiln::imaging::doc`; every result is the Rust one, byte for byte.

- `imaging.Document.new(width, height, depth=8)`: an empty canvas (`depth` 8 or 16).
- `imaging.Document.width`, `imaging.Document.height`, `imaging.Document.size`; `imaging.Document.depth` (setting
  it converts every layer's pixels and masks); `imaging.Document.meta` (a copy of the `Meta` kept for export; set a
  `Meta` or None).
- `imaging.Document.layers`: the document's own layers, bottom first (`imaging.Layer` objects);
  `imaging.Document.layer(id)` (a KeyError when there is none); `imaging.Document.all_layers()`: every layer,
  depth first (a group before the layers in it).
- `imaging.Document.add_pixels(raster, name="", x=0, y=0, parent=None, index=None)`: a layer of pixels (a copy of
  the raster, converted to sRGB RGBA at the document's depth) with its top-left pixel at (`x`, `y`), at `index` (0
  the bottom; None the top) of `parent`'s stack (a group `Layer`; None the document's own); gives the `Layer`.
  `imaging.Document.add_group(name="", pass_through=False, parent=None, index=None)`;
  `imaging.Document.add_adjustment(step, name="", parent=None, index=None)`: a colour adjustment step (a dict such
  as `{"levels": {...}}`, or its JSON text) applied to what is below.
- `imaging.Document.render(rect=None, control=None)`: a rectangle `(x, y, width, height)` of the canvas (None: all
  of it) drawn into a new `Raster`; `imaging.Document.flatten(control=None)`: all of it.
- `imaging.Document.stamp`: the stamp of the latest change; `imaging.Document.changed_since(stamp)`: the canvas
  tiles (256 pixels square) changed since, as `(x, y, w, h)`.
- `imaging.Document.copy()` (cheap: tiles are shared), `imaging.Document.close()` (or a `with` block); `==`
  compares size, depth, metadata and layers.
- Files (the [editor guide](editor.md#files) has the options): `imaging.Document.from_image(raster, meta=None)`
  (one layer, `Background`); `imaging.Document.to_bkimage(control=None, **options)` (the `.bkimage` file's bytes;
  `preview`, `level`) and `imaging.Document.save(path, control=None, **options)`;
  `imaging.Document.to_ora(control=None, **options)` (an OpenRaster file as an `imaging.OraFile`: `data` and
  `warnings`, one for each thing baked into pixels or left out; `level`) and `imaging.Document.save_ora(path,
  control=None, **options)` (the warnings); `imaging.Document.to_psd(control=None, **options)` (a PSD file as an
  `imaging.PsdFile`: `data` and `warnings`; `compression`: `"rle"`, `"raw"` or `"zip"`; `grey`: `"rgb"`,
  `"auto"` or `"grey"`) and `imaging.Document.save_psd(path, control=None, **options)` (the warnings);
  `imaging.Document.save_as(path, format=None, control=None)` (0.36.1: in a save dialog's `format`, a dict such as
  `{"ora": {}}` or `{"image": {"format": {"jpeg": {"quality": 90}}}}`; None: the one of the path's extension; gives the
  warnings);
  `imaging.Document.export(format="png", background=None, control=None, profile=None, **options)` (flattened,
  through a codec with that format's options; `profile` converts to that profile and embeds it) and
  `imaging.Document.export_to(path, format=None, background=None, control=None, profile=None, **options)` (no
  format: from the extension); `imaging.Document.export_layers(format="png", background=None, names=None,
  trim=False, groups=False, hidden=True, control=None, profile=None, **options)` (a list of `imaging.LayerFile`:
  `id`, `name`, `data`) and `imaging.Document.export_layers_to(folder, ...)` (the paths it wrote, a list of
  `str`; before 0.36 how many).
- Colour (0.34): `imaging.Document.profile` (the working profile, an `imaging.Profile`: the metadata's, sRGB when
  none; raises for one brightkiln cannot apply), `imaging.Document.assign_profile(profile)` (None: none; the pixels
  keep their values), `imaging.Document.convert_profile(profile)` (every pixel layer and text colour converted, then
  assigned), `imaging.Document.linear_light` (True draws the document in linear light: layers composite, and
  painting, gradients and resampling work, in the working profile's linear values; False, the default, on stored
  values); each change is a step when the history is on.
- Guides (0.34): `imaging.Document.guides` (a list of `{"vertical": x}` and `{"horizontal": y}` dicts, canvas
  pixels; set such dicts or `("vertical", x)` pairs, at most 4096 within 1e9 of the origin; a step named
  `"guides"` when the history is on; crops, canvas and image sizes and quarter turns move them; `.bkimage` and PSD
  files keep them).
- `imaging.load_document(data, control=None, **options)` and `imaging.open_document(path, control=None,
  **options)`: a `.bkimage` file read whole, an OpenRaster or PSD file read, or an image file imported, as an
  `imaging.LoadedDocument` (`document`, `format`: `"bkimage"`, `"openraster"`, `"psd"` or the image's `Format`,
  `warnings`); options are `decode`'s, then `max_layers`, `max_document_bytes`, `frames_as_layers`, `zip` (the
  archive limits of an OpenRaster file), `profile` (convert what is loaded to it). `imaging.read_preview(data, **options)`: a `.bkimage`
  file's preview as an 8-bit RGBA `Raster`, or None.
- History (the [editor guide](editor.md#history)): `imaging.Document.history_on(max_bytes=1 << 30,
  max_steps=100)` turns it on (or changes its limits), after which every change is a step of its own, or part of
  the open step, and can be undone; `imaging.Document.history_off()` drops it, `imaging.Document.clear_history()`
  drops its steps. `imaging.Document.undo()` and `imaging.Document.redo()` (False when there was nothing to
  undo or redo). `with imaging.Document.step(name, merge=None):` puts the block's changes into one step named
  `name` (an exception cancels it; a `merge` key continues the newest step when it has the same key), and
  `imaging.Document.begin_step(name, merge=None)`, `imaging.Document.end_step()`,
  `imaging.Document.cancel_step()` do it by hand. `imaging.Document.history` is an `imaging.HistoryInfo`: `on`,
  `in_step`, `undo_steps`, `redo_steps`, `bytes`, `max_bytes`, `max_steps`, `oversize` (steps dropped because each
  alone held more than `max_bytes`), `undo_name`, `redo_name` and `steps` (`imaging.HistoryStep`: `name`,
  `bytes`; those to undo first, oldest first, then those to redo, the next first).
- Session scripts (the [editor guide](editor.md#session-scripts)): `imaging.Document.start_recording(hashes=False)`
  starts recording the changes (dropping the history's steps so far; with `hashes`, each step carries a hash of
  the document's tiles after it, checked when played), `imaging.Document.recording`,
  `imaging.Document.take_script()` stops and gives the `imaging.Script`, and `with imaging.Document.record(hashes=False)
  as rec:` records the block (`rec.script` afterwards).
- Selections (the [editor guide](editor.md#selections); each change a step when the history is on; `combine` is
  `"replace"`, `"add"`, `"subtract"` or `"intersect"`, `layer` a pixel `imaging.Layer` or its id, None for the
  merged image): `imaging.Document.selection` (a grey `imaging.Raster` at the document's depth, or None; set a
  raster or None), `imaging.Document.selection_stamp`, `imaging.Document.set_selection(mask, combine)`,
  `imaging.Document.select_rect(x, y, width, height, combine, antialias)`, `imaging.Document.select_ellipse(...)`
  (the same arguments), `imaging.Document.select_polygon(points, combine, antialias)`,
  `imaging.Document.select_lasso(points, combine, antialias)`, `imaging.Document.select_wand(x, y, tolerance=32,
  contiguous=True, diagonal=False, layer=None, combine)`, `imaging.Document.select_color_range(color,
  tolerance=32, softness=0, layer=None, combine)`, `imaging.Document.select_from_layer(layer, source="alpha",
  combine)` (`"alpha"` or `"mask"`), `imaging.Document.select_all()`, `imaging.Document.deselect()`,
  `imaging.Document.invert_selection()`, `imaging.Document.grow_selection(radius)`,
  `imaging.Document.shrink_selection(radius)`, `imaging.Document.feather_selection(radius)`,
  `imaging.Document.border_selection(width)`, `imaging.Document.selection_to_mask(layer)`,
  `imaging.Document.selection_to_alpha(layer)`, and `imaging.Document.set_threads(threads)` (the tools' threads;
  results never depend on it).
- Painting (the [editor guide](editor.md#painting); inside the selection, a step each when the history is on;
  points are `(x, y)` or `(x, y, pressure)`; `**brush` is `size` (0 to 4096, default 10), `hardness`, `opacity`,
  `flow` (0 to 1, default 1), `spacing` (0.01 to 10, default 0.25), `size_pressure`, `opacity_pressure` (0 to 1,
  default 0); `tip` an image tip `imaging.Raster` or None; `mask` paints the layer's mask):
  `imaging.Document.stroke(layer, points, color=(0, 0, 0, 1), blend="normal", tip=None, mask=False, **brush)`,
  `imaging.Document.erase(layer, points, tip=None, mask=False, **brush)`,
  `imaging.Document.clone_stamp(layer, points, offset, source=None, blend="normal", tip=None, mask=False,
  **brush)` (`source` a pixel layer, None for the merged image), `with imaging.Document.live_stroke(layer,
  tool="brush", color=..., blend=..., source=None, offset=(0, 0), tip=None, mask=False, **brush) as s:` (an
  `imaging.LiveStroke`: `s.add(points)`, `s.end()`, `s.cancel()`; ended when the block ends, cancelled when it
  raises), `imaging.Document.stroke_active`, and `imaging.Document.pick(x, y, radius=0, layer=None)` (straight
  RGBA floats). Fills, gradients and shapes (each a step; `mask`, `opacity=1` and `blend="normal"` as above):
  `imaging.Document.fill(layer, x, y, color, tolerance=32, contiguous=True, diagonal=False, sample=None)`
  (`sample` None for the layer itself, `"merged"`, or a pixel `imaging.Layer`),
  `imaging.Document.gradient(layer, start, end, stops, kind="linear", spread="pad")` (`stops` as `(position,
  color)` pairs; `kind` `"linear"` or `"radial"`; `spread` `"pad"`, `"repeat"` or `"reflect"`),
  `imaging.Document.draw_rect(layer, x, y, width, height, fill=None, stroke=None, line_width=1, join="miter",
  miter_limit=4, cap="butt", antialias=True)`, `imaging.Document.draw_ellipse(...)` (the same arguments),
  `imaging.Document.draw_polygon(layer, points, fill=None, stroke=None, ...)` and
  `imaging.Document.draw_line(layer, points, stroke=(0, 0, 0, 1), ...)`.
- Geometry (0.34; each a step, changing every layer, mask and the selection with the canvas):
  `imaging.Document.selection_bounds` (`(x, y, width, height)` holding every selected pixel, or None),
  `imaging.Document.crop(x, y, width, height, delete=False)` (the rectangle may reach outside the canvas; with
  `delete` the parts of rasters outside the new canvas are dropped),
  `imaging.Document.crop_to_selection(delete=False)`, `imaging.Document.canvas_size(width, height, anchor="centre", delete=False)` (`anchor` one of `"top_left"`,
  `"top"`, `"top_right"`, `"left"`, `"centre"`, `"right"`, `"bottom_left"`, `"bottom"`, `"bottom_right"`),
  `imaging.Document.image_size(width, height, sampler="lanczos3")`, `imaging.Document.orient(orientation)`
  (`"rotate90"`, `"rotate180"`, `"rotate270"`, `"mirror_horizontal"`, `"mirror_vertical"`, `"transpose"`,
  `"transverse"`, `"normal"`; exact), `imaging.Document.rotate(degrees, sampler="lanczos3")` (clockwise, the
  canvas growing to fit), `imaging.Document.flip_horizontal()` and `imaging.Document.flip_vertical()`.
- Layer transforms (0.34; each a step; `parts` `"both"` (the default: a mask moves with its layer),
  `"content"` or `"mask"`; groups move every layer in them, adjustment layers only their mask; maps are
  `imaging.Projective`s or nine numbers, canvas to canvas): `imaging.Document.content_bounds(layer, parts="both")`
  (`(x, y, width, height)` of what the layer shows, or None), `imaging.Document.translate_layer(layer, dx, dy,
  parts="both")` (whole pixels), `imaging.Document.transform_layer(layer, projective, sampler="lanczos3",
  parts="both")` (every raster resampled into its fitted bounds), `imaging.Document.orient_layer(layer,
  orientation, parts="both")` (exact, about `content_bounds`, the turned box's corner rounded down),
  `imaging.Document.flip_layer_horizontal(layer, parts="both")`, `imaging.Document.flip_layer_vertical(layer,
  parts="both")`, `imaging.Document.move_selected(layer, dx, dy, mask=False)` and
  `imaging.Document.transform_selected(layer, projective, sampler="lanczos3", mask=False)` (the selected part
  lifted, mapped and composited over what is left, the selection with it), `imaging.Document.move_selection(dx,
  dy)` and `imaging.Document.transform_selection(projective, nearest=False)` (the selection itself).
- Text layers (0.34; each change a step): `imaging.Document.add_text(text="", font=None, face=0, size=None,
  color=None, align="left", line_spacing=None, placement=None, antialias=True, name="", parent=None, index=None,
  style=None, spans=None, frame=None)` (a `Layer` of kind `"text"`; `font` None for the built-in bk_sans, or a font file's bytes or path;
  `placement` six numbers `(a, b, c, d, e, f)`, text space to canvas), `imaging.Document.set_text(layer, text=None,
  size=None, color=None, align=None, line_spacing=None, placement=None, antialias=None, style=None, spans=None,
  frame=None)` (those given change),
  `imaging.Document.set_text_font(layer, font=None, face=0)`, `imaging.Document.text(layer)`,
  `imaging.Document.text_settings(layer)` (a dict, defaults left out), `imaging.Document.text_font(layer)` (`(bytes,
  face, built_in)`), `imaging.Document.text_layout(layer)` (a dict of `width`, `height`, `shown` and `lines` with
  their `start`, `end`, `top`, `height`, `baseline`, `x`, `width`, `offsets` and `carets`; 0.35) and
  `imaging.Document.rasterize(layer)` (a pixel layer of the same pixels). Since 0.35 a text layer is rich text:
  `text_settings` gives its `style` and `spans` (CSS declarations; spans' `start` and `end` as str indices) and
  `frame`; `size`, `color` and `line_spacing` (None by default since 0.35) set its root style. `add_text` and
  `set_text` take `style` (a `text.Style` or CSS text), `spans` (`(start, end, style)` tuples or `text.Span` values
  in str indices) and `frame` (`"point"` or `(width, height)`, height None for no limit).
  `imaging.Document.add_text_font(layer, family, font, face=0)` adds a font under a family name its styles can
  name, `imaging.Document.text_fonts(layer)` lists them (`imaging.TextFontInfo`: `family`, `data`, `face`,
  `stand_in`), and `imaging.Document.text_layout_object(layer)` gives an `imaging.TextLayoutInfo` (`layout`, a
  `text.Layout`; its `offset` in text space; the lines `shown`; the `placement`).
- Merges and groups (0.34): `imaging.Document.merge(layers, name="Merged")` (what the layers draw by themselves
  over transparency, trimmed, as one pixel layer at the topmost's place; a step "merge layers"; returns its id),
  `imaging.Document.merge_down(layer)` (with the layer below, named after it), `imaging.Document.merge_visible()`
  (the visible layers of the document's own stack), `imaging.Document.flatten_layers()` (hidden layers removed, the
  rest merged into "Background"; a step "flatten"), `imaging.Document.group_layers(layers, name="Group")` (a new
  group passing through at the topmost's place; returns its id) and `imaging.Document.ungroup(group)`.
  `imaging.Document.state` (0.34) is a number that changes with every change (undo and redo too) and comes back
  with the document: keep the one saved at to know whether there are unsaved changes.
- Filters and previews (0.34): `imaging.Document.filter(layer, steps, mask=False)` (0.33's steps, a `Pipeline`,
  a list of step dicts or one, on the layer's pixels or mask inside the selection; one step named after the step,
  `"filter"` for several), `imaging.Document.preview(layer, steps, mask=False, region=None)` (an
  `imaging.FilterPreview` computed on a thread of its own, only the canvas tiles meeting `region`; a newer preview of
  the document cancels the older) and `imaging.Document.apply_preview(preview)` (the preview as the filter's step;
  refused once the layer's pixels or mask, the selection or the canvas changed). `imaging.FilterPreview`:
  `imaging.FilterPreview.progress` (`(done, total)` canvas tiles), `imaging.FilterPreview.state` (`"running"`,
  `"done"`, `"failed"`, `"cancelled"`), `imaging.FilterPreview.done`, `imaging.FilterPreview.cancel()`,
  `imaging.FilterPreview.wait(timeout=None)` (gives the state), `imaging.FilterPreview.is_current(doc)`,
  `imaging.FilterPreview.render(doc, rect=None, control=None)` (a `Raster` of the document showing it) and
  `imaging.FilterPreview.close()` (cancels and waits for its thread; also at the end of a `with` block).

### imaging.Layer

A layer of a document, by its id: reading a property asks the document, setting one changes it there (a value the
document refuses raises `imaging.InvalidError`, changing nothing).

- `imaging.Layer.id`, `imaging.Layer.document`, `imaging.Layer.kind` (`"pixels"`, `"group"`, `"adjustment"`,
  `"text"`),
  `imaging.Layer.parent` (the group holding it, or None), `imaging.Layer.index`, `imaging.Layer.children` (a
  group's layers, bottom first).
- Settings: `imaging.Layer.name`, `imaging.Layer.visible`, `imaging.Layer.locked` (for editors; the document does
  not check it), `imaging.Layer.opacity` (0 to 1), `imaging.Layer.blend` (a name from `imaging.BLEND_MODES`:
  `"normal"`, `"multiply"`, `"screen"`, ...), `imaging.Layer.clip` (clipped to the base below),
  `imaging.Layer.pass_through` (groups).
- Pixel layers: `imaging.Layer.offset` (`(x, y)` on the canvas), `imaging.Layer.size`, `imaging.Layer.pixels` (a
  copy of the `Raster`; set one to replace it), `imaging.Layer.write(data, format=RGBA8, rect=None, stride=0)`
  (pixels into a rectangle of the layer, marking only that part of the canvas changed).
- Adjustment layers: `imaging.Layer.step` (the step as a dict; set a dict or JSON text).
- `imaging.Layer.mask`: an `imaging.LayerMask(raster, x=0, y=0, reveal_outside=False, enabled=True)` or None (set
  one, a `Raster` for a mask at the canvas origin, or None to remove it). The mask is stored as grey at the
  document's depth; outside its rectangle the layer is hidden, or shown with `reveal_outside`.
  `imaging.Layer.write_mask(data, format=GREY8, rect=None, stride=0)` writes values into a rectangle of the mask,
  marking only that part of the canvas changed.
- `imaging.Layer.remove()`, `imaging.Layer.move(parent=None, index=None)` (index counted once the layer has left
  its place; None: the top), `imaging.Layer.duplicate()` (a copy right above, with new ids).

### imaging.Script

A recorded session (`brightkiln_session`): `imaging.Script.from_text(text, base=None)` (pictures given as files read
from the folder `base`) and `imaging.Script.load(path)` read one (errors are `brightkiln.data.DataError`s with
their position); `imaging.Script.to_text()` (every picture inline), `imaging.Script.save(path, files=False)`
(with `files`, pictures in `pixels/NNNN.png` beside it); `imaging.Script.play(doc, control=None)` plays it onto a
`Document` of its canvas (its steps join the document's history when that is on; a failing script changes
nothing; a step whose hash differs from the recording is an error); `imaging.Script.canvas` (`(width, height,
depth)`), `len(script)` (its entries), `imaging.Script.new_document()`, `imaging.Script.has_hashes` and
`imaging.Script.drop_hashes()`.

### imaging.Renderer

`imaging.Renderer()` draws documents and keeps the canvas tiles it drew: `imaging.Renderer.render(doc, rect=None,
control=None)` is `Document.render`, drawing again only the tiles that changed since. `imaging.Renderer.clear()`,
`imaging.Renderer.tiles_drawn` (in all) and `imaging.Renderer.tiles_kept`. `imaging.Renderer(cache)` keeps its tiles
in an `imaging.RenderCache` instead (0.34), and `imaging.Renderer.render_level(doc, level, rect=None,
control=None)` draws a rectangle of a level of the document's tile pyramid (each level the one below halved, in the
document's format; level 0 is `render`).

### imaging.View

A canvas view (0.34): `imaging.View(width, height, scale=1.0)` shows a document zoomed and panned on a screen of
`width` x `height` physical pixels at a device `scale` (0.25 to 16). It holds no document: `update`, `render` and
the fits take one, copying it as it is then.

- Size: `imaging.View.size`, `imaging.View.scale`, `imaging.View.set_size(width, height, scale=None)`,
  `imaging.View.threads` (write only; 0 is one per core; the pixels never depend on it).
- Zoom and pan: `imaging.View.zoom` (logical pixels per canvas pixel; setting it zooms about the centre),
  `imaging.View.set_zoom(zoom, anchor=None)` (clamped to 1/128 to 128, the canvas point under logical point `anchor`
  kept), `imaging.View.zoom_step(n, anchor=None)`, `imaging.View.zoom_steps()` (1/128 to 128),
  `imaging.View.actual_size(anchor=None)` (100%), `imaging.View.actual_pixels(anchor=None)` (one canvas pixel per
  physical pixel), `imaging.View.fit(doc)`, `imaging.View.fit_rect(doc, rect)`, `imaging.View.fit_selection(doc)`
  (False when nothing is selected), `imaging.View.origin` (where canvas point (0, 0) falls, in physical pixels; set
  it to move there, clamped so the view's centre stays over the canvas), `imaging.View.pan_by(dx, dy)` (logical
  pixels).
- The mapping: `imaging.View.to_canvas(x, y)` and `imaging.View.to_screen(x, y)` (logical pixels),
  `imaging.View.to_canvas_px(x, y)` and `imaging.View.to_screen_px(x, y)` (physical pixels),
  `imaging.View.pixel_at(x, y)` (the canvas pixel a physical pixel shows).
- Settings: `imaging.View.settings` (a dict with the keys of `imaging.VIEW_DEFAULTS`: `checker_size`,
  `checker_light`, `checker_dark`, `background`, `edge` (or None), `pixel_grid` (the zoom it shows from, or None),
  `pixel_grid_color`, `grid` (None or `{"spacing", "subdivisions", "color"}`), `outline` (`"ants"`, `"none"` or
  `{"static": [r, g, b]}`), `bounds` (a layer or its id, or None), `bounds_color`, `guide_color`; keys left out of a
  dict set take their defaults; the guides drawn are the document's, `imaging.Document.guides`; bad values raise
  `brightkiln.data.DataError`), `imaging.View.configure(**changes)` (only the keys given change),
  `imaging.View.ants_phase` (0 to 7: advance it about every 100 ms to march the ants), `imaging.View.cache` (the
  `imaging.RenderCache` it draws through; set a document's `render_cache` to share its tiles).
- Drawing: `imaging.View.update(doc)` (starts drawing on a thread of its own, returns at once),
  `imaging.View.state` (`"current"`, `"working"`, `"failed"`), `imaging.View.progress` (`(done, total)` chunks),
  `imaging.View.wait(timeout=None)` (gives the state; other threads' calls on the view work meanwhile),
  `imaging.View.cancel()`, `imaging.View.error` (the `ImagingError` that stopped it, or None),
  `imaging.View.render(doc)` (the exact view, an 8-bit RGBA `Raster`), `imaging.View.pixels()` (what is in now),
  `imaging.View.draw(surface)` (into a `brightkiln.Surface`), `imaging.View.show(ui, image)` (into a registered
  image of a `brightkiln.ui.Ui`, a viewport's say), `imaging.View.draw_gpu(canvas, pos=(0, 0))` (onto a
  `brightkiln.gpu.Canvas`, with a library built with the `gpu` feature), `imaging.View.close()` (stops the drawing
  and waits for its thread; also at the end of a `with` block and when collected).
- Turning and overlays (0.34): `imaging.View.rotation` (degrees clockwise, 0 up to 360, about the view's centre;
  set any finite angle), `imaging.View.flipped` (mirrored left to right), `imaging.View.overlay` (the shapes drawn
  over the canvas, a list of dicts in canvas coordinates: `{"path": {"points", "closed", "line"}}`, `{"ellipse":
  {"rect", "line"}}`, `{"handle": {"at", "kind", "hot"}}`, `{"shade": {"points"}}`, a line `"ants"`, `"contrast"`
  or `{"solid": [r, g, b, a]}`; a `Tools` sets them; bad shapes raise `brightkiln.data.DataError`).
- Display (0.34): `imaging.View.display_profile` (the monitor `imaging.Profile` the canvas is drawn through,
  converted from the document's working profile; None, the default, shows the stored values as they are),
  `imaging.View.display_color(doc, codes)` (the 8-bit `(r, g, b, a)` a swatch of a document colour, four codes at its
  depth, should show in this view).
- Rulers (0.34; the [editor guide](editor.md#guides-rulers-and-snapping)): `imaging.View.ruler_marks(doc,
  vertical=False, units="pixels")` (the marks of the ruler along the view's top edge, or its left edge with
  `vertical=True`, for the view as it is and `doc`'s density: `imaging.RulerMark` tuples `(at, value, major,
  label)`, `at` in logical pixels from the view's edge, `label` a major mark's number as text or None; units from
  `imaging.RULER_UNITS`: `"pixels"`, `"inches"`, `"centimeters"`, `"millimeters"`; none for a turned view).

### imaging.Tools

The tool controller (0.34; Rust's `imaging::doc::tools::Tools`): `imaging.Tools(platform=None)` turns pointer,
pen, wheel and key events in a `View`'s logical pixels into commands on a `Document`'s history (which must be on) and
changes of the view. It holds no document and no view: each call that needs them takes both.

- Events (positions in logical pixels, `mods` as `KMOD_*` bits, times in seconds on the caller's clock):
  `imaging.Tools.press(doc, view, x, y, time=0.0, mods=0, button="primary", pointer=0, device="mouse",
  pressure=1.0, tilt=(0.0, 0.0))`, `imaging.Tools.move(doc, view, samples, buttons=1, mods=0, pointer=0,
  device="mouse")` (`(x, y, time[, pressure[, tilt]])` tuples, oldest first; `buttons` 0 to hover),
  `imaging.Tools.release(doc, view, x, y, time=0.0, mods=0, button="primary", pointer=0)`,
  `imaging.Tools.wheel(doc, view, dx, dy, x, y, lines=True, mods=0)`, `imaging.Tools.key(doc, view, key, down=True,
  time=0.0, mods=0, repeat=False)` (Space, Escape, Enter, arrows, Backspace and the number keys),
  `imaging.Tools.set_mods(doc, view, mods)`, `imaging.Tools.leave(doc, view)`, `imaging.Tools.focus_lost(doc,
  view)`, `imaging.Tools.deactivated(doc, view)`, `imaging.Tools.modal_opened(doc, view)` and
  `imaging.Tools.event(doc, view, kind, ...)` (any of them by kind). Devices `"mouse"`, `"pen"`, `"eraser"` (a pen's
  eraser end: the eraser while it is used), `"touch"`; buttons `"primary"`, `"secondary"`, `"middle"`.
- What it tells the app: `imaging.Tools.poll()` (the next `imaging.ToolEvent`, or None), `imaging.Tools.events()`
  (all waiting). `imaging.ToolEvent` has a `kind` from `imaging.TOOL_EVENT_KINDS` (`"status"`, `"step_made"`,
  `"tool_changed"`, `"cursor_changed"`, `"layer_chosen"`, `"guides_changed"`, `"view_changed"`,
  `"options_changed"`, `"refused"`, `"color_picked"`, `"colors_changed"`, `"text_wanted"`, `"sampled"`) and the
  data it holds:
  `text`, `tool`, `temporary`, `cursor`, `shape`, `layer`, `color`, `background`, `at`, `position`, `pixel`,
  `selection` (None where they do not apply).
- Tools and commands: `imaging.TOOLS` (the tools' names), `imaging.Tools.tool`, `imaging.Tools.active_tool`,
  `imaging.Tools.set_tool(doc, view, name)`, `imaging.Tools.busy`, `imaging.Tools.finish(doc, view)`,
  `imaging.Tools.cancel(doc, view)`, `imaging.Tools.run_command(doc, view, name)` (False for a name it does not
  know), `imaging.Tools.install(ui, scope=0)` (the commands and their shortcuts on a `brightkiln.ui.Ui`),
  `imaging.Tools.set_platform(platform)` (`"mac"` or `"other"`), `imaging.Tools.live_handles()`,
  `imaging.Tools.close()` (also at the end of a `with` block and when collected).
- Options: `imaging.Tools.options` (the `brightkiln tools 1` text with every option and preset; set text),
  `imaging.Tools.configure(**changes)` (keyword arguments `group_key`), `imaging.Tools.apply_preset(name)`.
- State: `imaging.Tools.layer` (the current layer's id, or None; set a `Layer`, an id or None), `imaging.Tools.mask`
  (painting the layer's mask), `imaging.Tools.foreground`, `imaging.Tools.background` (straight `(r, g, b, a)` 0 to
  1), `imaging.Tools.cursor` (`(name, shape)`: a name of `imaging.TOOL_CURSORS` and a `CURSOR_*` shape),
  `imaging.Tools.set_text(doc, view, text)` (answers a `"text_wanted"`),
  `imaging.Tools.wanted_rich_text(doc)` (0.36: the `text.RichText` wanted: the layer's, or for a new one no text
  under the root style the options give; None when none is wanted) and `imaging.Tools.set_rich_text(doc, view,
  rich)` (answers with styled text), `imaging.Tools.update_view(doc, view)`
  (draws what the view should show: a free transform's preview while one is open), `imaging.Tools.last_stroke`
  (`(x, y, pressure)` tuples), `imaging.Tools.gradient_ends`, `imaging.Tools.transform_quad`,
  `imaging.Tools.crop_box` (None when there is none).
- Guides, numbers and sampling (0.34): `imaging.Tools.guide_from_ruler(doc, view, vertical, at, pointer=0)`
  (a new guide dragged out of a ruler pressed at logical point `at`; the moves and release follow as events),
  `imaging.Tools.transform_numbers` (an open free transform's box as an `imaging.TransformNumbers` tuple `(x, y,
  width, height, angle, rectangle)`, or None), `imaging.Tools.set_transform_numbers(doc, view, x, y, width, height,
  angle=0.0)`, `imaging.Tools.set_crop_box(doc, view, centre, width, height, angle=0.0)` (the crop tool in use or a
  box open), `imaging.Tools.sample_once(doc, view)` (the next press gives a `"sampled"` event with its `color`) and
  `imaging.Tools.sampling`. Snapping and a crop ratio are options: `general.snap` (off by default),
  `general.snap_to_guides`, `general.snap_to_canvas`, `general.snap_distance`, `crop.ratio` (`"free"` or `"w:h"`).

### imaging.RenderCache

`imaging.RenderCache(budget=imaging.CACHE_DEFAULT_BUDGET)` (0.34) is a cache of drawn tiles (canvas tiles, the
tile pyramid's levels, composed groups) shared by documents, renderers and views, keeping at most `budget` bytes of
pixels (512 MiB by default): `imaging.RenderCache.stats` (an `imaging.CacheStats`: `budget`, `bytes`, `tiles`,
`level_tiles`, `groups`, `tiles_drawn`, `tiles_reused`, `levels_drawn`, `levels_reused`, `groups_drawn`,
`groups_reused`), `imaging.RenderCache.budget` (set it to drop the least recently used past it),
`imaging.RenderCache.clear()` and `imaging.RenderCache.same(other)`. A document's: `imaging.Document.render_cache`
(the one its tools read the merged image through; set another to change it). The tile pyramid:
`imaging.Document.level_count` and `imaging.Document.level_size(level)`.

### Errors

`imaging.ImagingError` (a `BrightkilnError`): `kind` (`"limit"`, `"format"`, `"io"`, `"invalid"`, `"cancelled"`),
`message` and `offset` (the byte in a file, or None). Its subclasses: `imaging.LimitError`, `imaging.FormatError`,
`imaging.ImagingIOError` (also an `OSError`), `imaging.InvalidError` (also a `ValueError`) and `imaging.Cancelled`.
Option and document text errors are `brightkiln.data.DataError`.

## editor

`from brightkiln import editor` (0.34): the image editor app.

- `editor.run(settings=None, open=(), threads=0, platform="native")` opens the editor in a window and runs it until
  it quits (the close button is Quit; unsaved documents are asked about first), keeping its settings (the layout,
  recent files, the window's size, the tools' choices, the file dialogs' state) in the `settings` folder (None:
  nothing is kept); `open` lists files to open at start. Call it on the main thread. Raises `imaging.ImagingError`
  in a build without window support.
- `editor.run_script(script, out, settings=None, base=None, width=1280, height=800, scale=1.0, threads=0,
  platform="other")` runs an app script (a str starting with `editor.SCRIPT_HEADER`, ``"brightkiln editor script 1"``;
  [the editor guide](editor.md#the-app-script) lists its lines) with no window: screenshots (PNG from the software
  renderer), files answered to file dialogs and the settings folder (``settings`` inside `out` unless given) go into
  `out`; ``open`` paths are relative to `base`. Returns an `editor.ScriptReport` (`lines` run, `screenshots` written,
  whether it `quit`); an error (`imaging.ImagingError`) names the line.
- Both take (0.36) `files_root` (a folder the file dialogs keep to and start in; None: anywhere),
  `thumbnail_cache` (a folder for the thumbnails' disk cache; None: memory only), `utc_offset` (seconds from UTC
  for the dialogs' dates, within 26 hours; None: the system's time zone, and UTC in a script) and `places` (a list of `browse.Place`; None: the system's), as keywords.
- `editor.PLATFORMS`: ``("native", "mac", "other")``, whose shortcuts the app follows.

## browse

`from brightkiln import browse` (0.34): the image browser's parts. Paths go in as str, bytes or path-like and
come back as str (`os.fsdecode`); options are keywords named as in the option text; answers from worker threads are
polled, `poll()` giving one or None. Every handle class frees its native object on `close()` (also when collected,
or at the end of a `with` block); later calls raise `imaging.ImagingError`. Failures are `imaging.ImagingError`s,
bad option text `data.DataError`.

- `browse.Folder(path, watch=0.0, **options)`: a folder listed in order; options `filter` (`"openable"`, the
  default, `"images"`, `"documents"`, `"all"` or extensions as `"png,jpg"`), `hidden`, `max_entries`, `sort` (one of
  `browse.SORT_KEYS`: `"name"`, `"size"`, `"date"`, `"kind"`, `"dimensions"`), `descending`, `folders_first`;
  `watch` seconds between reads on a thread of its own (0: only `refresh`). `len(f)`, `f[i]` (slices too) and
  `iter(f)` give `browse.Entry`s (`key`, `name`, `kind` `"file"`, `"folder"` or `"other"`, `size`, `modified`
  seconds or None, `link`, `hidden`, `error`). `browse.Folder.path`, `browse.Folder.index_of(key)` (or None),
  `browse.Folder.path_of(key)`, `browse.Folder.sort(key="name", descending=False, folders_first=True)`,
  `browse.Folder.set_dims(key, width, height)` (for sorting by dimensions), `browse.Folder.poll()` (what watching
  found) and `browse.Folder.refresh()` (reads now), both giving `browse.Changes` (`added`, `removed`, `changed`
  keys), `browse.Folder.error` (why it cannot be read now, or None), `browse.Folder.truncated`,
  `browse.Folder.close()`.
- `browse.file_info(path)`: what a file is, from its first bytes: a `browse.FileInfo` (`kind` `"bkimage"`,
  `"openraster"`, `"psd"` or `"image"`, `format` an `imaging.Format` or None, `stored_size`, `size` as shown,
  `orientation`, `animated`, `frames` or None, `extension_matches`). `browse.Infos(threads=0)` reads them on
  workers: `browse.Infos.request(key, path, priority="visible")` (one of `browse.PRIORITIES`: `"visible"`,
  `"soon"`, `"later"`), `browse.Infos.poll()` (`(key, FileInfo)`, `(key, error)` or None),
  `browse.Infos.cancel(key=None)` (None: all), `browse.Infos.pending`, `browse.Infos.wait(timeout=1.0)`,
  `browse.Infos.close()`.
- `browse.thumbnail(path, side, **options)` and `browse.folder_thumbnail(path, side, **options)` (up to four of a
  folder's pictures in a drawn folder) make one now: `(imaging.Raster, browse.ThumbInfo)` with `source`
  (`"memory"`, `"disk"`, `"embedded"`, `"decoded"`), `profile` (`"converted"`, `"assumed"`, `"unsupported"`) and the
  picture's `size` or None. `browse.Thumbnailer(**options)` makes them on workers with a memory and a disk cache
  (options `threads`, `memory_bytes`, `disk` a folder, `""` for none, left out for the system's usual place,
  `disk_bytes`, `disk_min_file`, `embedded`, `max_file_bytes`, `max_pixels`, `flatten_documents`):
  `browse.Thumbnailer.request(key, path, side, priority="visible", folder=False)`, `browse.Thumbnailer.poll()`
  (`(key, Raster, ThumbInfo)`, `(key, error, None)` or None), `browse.Thumbnailer.cancel(key=None)`,
  `browse.Thumbnailer.wait(timeout=1.0)`, `browse.Thumbnailer.usage` (`(pending, thumbnails, bytes)`),
  `browse.Thumbnailer.forget(path)`, `browse.Thumbnailer.close()`. One may be shared with dialogs and panels: each
  polls only its own.
- `browse.DiskCache(folder, max_bytes=256 MiB)`: the disk cache by itself, its files named by the MD5 of the path, a
  0 byte and the size bucket (128, 256, 512 or 1024): `browse.DiskCache.default_dir()` (or None),
  `browse.DiskCache.file_for(path, bucket)`, `browse.DiskCache.get(path, bucket)` (a raster when kept at the file's
  size and date now, else None), `browse.DiskCache.put(path, bucket, raster)`, `browse.DiskCache.remove(path=None)`
  (None: all), `browse.DiskCache.usage` (`(files, bytes)`), `browse.DiskCache.prune()` (a `browse.Pruned`: `old`,
  `gone`, `temporary`, `files`, `bytes`), `browse.DiskCache.close()`.
- `browse.places()`: the system's places that exist, as `browse.Place`s (`name`, `path`, `kind`).
  `browse.format_time(seconds, utc_offset=0)`: `"YYYY-MM-DD HH:MM"` (`utc_offset=None`: in the system's [time
  zone](#platform)).
- `browse.FileDialog(ui, thumbnailer=None, display=None, **options)`: an open or save dialog on a `ui.Ui` (options
  `mode` `"open"` or `"save"`, `title`, `browser` a dict of the panel's options, `filters`, `formats`, `name`,
  `size`; `display` an `imaging.Transform` for the thumbnails). `browse.FileDialog.open()`,
  `browse.FileDialog.dismiss()` (closes it from code), `browse.FileDialog.is_open`, `browse.FileDialog.update()`
  (each frame), `browse.FileDialog.busy`, `browse.FileDialog.handle(event)` (each `ui.UiEvent`: a
  `browse.DialogResult` when the user is done, with `kind` `"opened"`, `"saved"` or `"cancelled"`, `paths` and the
  save `format` as a dict, for `imaging.Document.save_as`, else None), `browse.FileDialog.take_drag()` (0.36: the paths of
  what the user has begun to drag out of the dialog, mostly []: ask after `handle`, and give them to
  `Window.drag_files` while the button is held), `browse.FileDialog.parts` (a `browse.DialogParts` holding
  `browse.BrowserParts`), `browse.FileDialog.overlay(which)` (`"options"`, `"confirm"`, `"name"`,
  `"completions"`: a widget id or None), `browse.FileDialog.choice` (the format or filter's index; settable),
  `browse.FileDialog.folder`, `browse.FileDialog.go(path)`, `browse.FileDialog.refresh()`,
  `browse.FileDialog.state()` and `browse.FileDialog.set_state(state)` (a dict to keep between runs),
  `browse.FileDialog.user_places` (bookmarks and recent folders), `browse.FileDialog.close()`.
- `browse.Browser(ui, parent, thumbnailer=None, display=None, **options)`: the browser as a panel filling `parent`
  (options `folder`, `view` `"list"` or `"grid"`, `sort`, `descending`, `folders_first`, `hidden`, `filter`,
  `multiple`, `places`, `system_places`, `utc_offset` (seconds; left out: the system's time zone), `thumbnail_size`, `watch_ms`). `browse.Browser.update()`,
  `browse.Browser.busy`, `browse.Browser.handle(event)` (a `browse.BrowserEvent`: `kind` `"activated"`,
  `"selected"`, `"folder_changed"` or
  `"drag_out"` (0.36: files and folders dragged out, to give to `Window.drag_files`) and its `paths`, or None), `browse.Browser.parts`, `browse.Browser.folder`,
  `browse.Browser.go(path)`, `browse.Browser.state()`, `browse.Browser.set_state(state)`,
  `browse.Browser.new_folder()` (as Ctrl+Shift+N), `browse.Browser.rename()` (as F2), `browse.Browser.user_places`,
  `browse.Browser.close()`.

## audio

```python no-run
from brightkiln import audio
```

Sound: buffers, files, synthesis, a mixer with buses, a limiter and effects, a soundboard, and output to the sound card.
It is a thin layer over the C audio API, so it gives exactly the samples the Rust API gives. To start, read the
tutorial's [Sound and music](tutorial.md#21-sound-and-music) chapter and run `python3 demos/audio/audio_demo.py`; the
[audio guide](audio.md#from-python) has the formats, more examples and how it is checked.

- **Native objects.** `AudioBuffer`, `AudioStream`, `Mixer`, `Soundboard` and `AudioOutput` hold a native object. It is freed when the
  Python object is garbage-collected, or at once by `close()` or a `with` block; using it afterwards raises
  `BrightkilnError`. Closing twice is harmless.
- **Ids.** Sounds, voices and effects are integer ids; buses are numbers (`audio.MASTER` is 0). An id that no longer
  refers to anything (a voice that has ended, an unloaded sound) is harmless: methods report it as not there (`False`,
  `None`).
- **Threads.** Every object can be used from any thread; each native call locks the object it works on.
- **Errors.** The library's checks raise `audio.AudioError` (a `BrightkilnError`) with its message ("invalid
  argument", "not a live handle", "sound device error", "file error", "decode error", "not supported", "limit
  exceeded") and a `kind` (`"invalid"`, `"handle"`, `"device"`, `"io"`, `"decode"`, `"unsupported"`, `"limit"`,
  `"cancelled"`); a call given a cancelled `Control` raises `audio.Cancelled`, which is also `brightkiln.Cancelled`. Numbers that cannot reach C (negative counts, integers too large,
  a `bool` or a string for a number) raise `ValueError` or `TypeError` first.
- **Choices** are strings: `audio.WAVEFORMS` (`"sine"`, `"square"`, `"triangle"`, `"saw"`, `"pulse"`), `audio.NOISES`
  (`"white"`, `"pink"`, `"brown"`), `audio.SWEEPS` (`"linear"`, `"exponential"`), `audio.WAV_FORMATS` (`"pcm16"`,
  `"pcm24"`, `"float32"`), `audio.FILTERS`, `audio.SHAPES`, `audio.PAD_MODES` (`"one-shot"`, `"loop"`, `"hold"`) and
  `audio.STREAM_READING` (`"thread"`, `"manual"`). Each is a dict from the name to the C constant.

### audio.load(path, control=None)

Read an audio file (WAV, AIFF, CAF, FLAC, Ogg Vorbis or MP3; the contents decide) into an `AudioBuffer`. A
[`Control`](#controlthreads0) given as `control` can cancel the decode from another thread (`audio.Cancelled`; the
decoders check it between frames, packets and blocks of samples); with its flag not set the result is the same.

### audio.loads(data, control=None)

Decode audio file bytes (`control` as in `audio.load`).

### audio.detect_format(data)

`"wav"`, `"aiff"`, `"caf"`, `"flac"`, `"ogg"` or `"mp3"`, or `None`.

### audio.tone(freq, secs, wave="sine", sample_rate=48000, amplitude=0.5, pulse_width=0.5)

A mono tone. `pulse_width` (0 to 1) is used by `"pulse"`.

### audio.sweep(from_hz, to_hz, secs, wave="sine", sample_rate=48000, amplitude=0.5, curve="exponential", pulse_width=0.5)

A mono tone gliding from one frequency to another.

### audio.noise(secs, kind="white", sample_rate=48000, amplitude=0.5, seed=1)

Mono noise; the same seed gives the same noise.

### audio.midi_frequency(note)

The frequency of a MIDI note number (69 is A4, 440 Hz; fractions are cents).

### audio.note_frequency(name)

The frequency of a note name such as `"A4"`, `"C#3"` or `"Bb2"` (middle C is `"C4"`).

### audio.spectrum(samples, size)

The magnitude of each frequency in the first `size` samples (zero-padded if there are fewer): an `array('f')` of
`size // 2 + 1` values, for 0 Hz, rate / size, 2 * rate / size, ... up to half the sample rate. `samples` is a mono
`AudioBuffer` or one channel's samples (any sequence of numbers); `size` is a power of two from 2 to `2**20`. A full-scale
sine reads about 1.0. A buffer of more than one channel is a `ValueError`: measure `buffer.to_channels(1)`.

### audio.goertzel(samples, freq, sample_rate=None)

The strength at `freq` Hz (any frequency, not only those of `spectrum`); a full-scale sine there reads about 1.0. `samples` is
as for `spectrum`: a buffer has its own rate, bare samples are at `sample_rate` (48000 if not given).

### audio.live_handles()

How many native audio objects are alive, of every kind (for finding leaks).

## AudioBuffer

Interleaved 32-bit float samples with a sample rate and a channel count (1 to 8).

```python
from brightkiln import audio

beep = audio.tone(880, 0.2).fade_out(2000)
beep.save_wav("beep.wav")
again = audio.load("beep.wav")
assert (again.sample_rate, again.channels, again.frames) == (48000, 1, 9600)
assert len(again.slice(0, 4800)) == 4800
```

### AudioBuffer(sample_rate=48000, channels=1, frames=0)

Silence. `AudioBuffer.from_samples(samples, sample_rate=48000, channels=1)` copies interleaved floats (any sequence of
numbers or an `array('f')`); `AudioBuffer.from_i16(samples, sample_rate=48000, channels=1)` takes 16-bit integers.

`AudioBuffer.sample_rate`, `AudioBuffer.channels`, `AudioBuffer.frames` and `AudioBuffer.duration` (seconds) are
read-only; `len(buffer)` is the number of frames.

### AudioBuffer.samples()

Every sample, interleaved, as an `array('f')`. `AudioBuffer.to_i16()` gives them as an `array('h')` (clipped, rounded).

### AudioBuffer.peak()

The largest absolute sample. `AudioBuffer.rms()` is the root-mean-square level.

### AudioBuffer.dominant_frequency()

The strongest frequency in Hz (the channels averaged, over up to 65536 frames from the middle), or `None` for a buffer that is
silent or shorter than 256 frames. It is the strongest component, which in the sound of an instrument can be an overtone
rather than the note played.

### AudioBuffer.gain(factor)

Multiply every sample (0 to 1000). `AudioBuffer.gain_db(db)` does it in decibels. These and the other editing methods
change the buffer and return it, so they can be chained.

### AudioBuffer.normalize(peak=1.0)

Scale so the loudest sample is `peak`; returns the factor used.

### AudioBuffer.remove_dc()

Remove any constant offset from each channel. `AudioBuffer.reverse()` reverses the buffer in time.

### AudioBuffer.fade_in(frames)

Fade the first `frames` frames in from silence; `AudioBuffer.fade_out(frames)` fades the last ones out.

### AudioBuffer.envelope(attack, decay, sustain, release)

Shape with an ADSR envelope (times in seconds, sustain 0 to 1).

### AudioBuffer.append(other)

Add `other` (same rate and channels) to the end. `AudioBuffer.mix_in(other, offset=0, gain=1.0)` adds it into this buffer
from frame `offset`, growing it if need be.

### AudioBuffer.copy()

A new buffer with the same contents. These also return new buffers: `AudioBuffer.slice(start, end=None)` (frames, clamped),
`AudioBuffer.trim_silence(threshold=0.001)`, `AudioBuffer.to_channels(channels)` and `AudioBuffer.resampled(sample_rate)`.

### AudioBuffer.to_wav(format="pcm16")

The buffer as WAV file bytes. `AudioBuffer.save_wav(path, format="pcm16")` writes a file.

### AudioBuffer.close()

Free the native buffer now.

## Mixer

Plays many sounds at once: voices, buses, a limiter and effects. It renders into buffers; to hear it, use an
`AudioOutput`'s mixer.

```python sound
from brightkiln import audio

with audio.AudioOutput.default() as speakers:                   # an output's mixer is what you hear
    mixer = speakers.mixer
    music = mixer.add_bus("music")
    mixer.set_bus_volume(music, 0.5)
    song = mixer.play_stream(audio.AudioStream("song.ogg"), bus=music, loops=0)
    jump = mixer.load(audio.load("jump.wav"))
    voice = mixer.play(jump, pan=-0.3)
    assert mixer.is_playing(song) and mixer.is_playing(voice)
    mixer.stop(song, fade=4800)
```

### Mixer(sample_rate=48000, channels=2)

A mixer with 1 or 2 channels. `Mixer.sample_rate`, `Mixer.channels`, `Mixer.frames_rendered` and `Mixer.voice_count` are
read-only; `Mixer.max_voices` (1 to 1024) can be set.

### Mixer.load(buffer)

Load a sound (converted once to the mixer's rate, mono or stereo); returns its id. `Mixer.unload(sound)` frees it and
stops its voices (False if it was not loaded); `Mixer.sound_frames(sound)` is its length, or `None`.

### Mixer.play(sound, volume=1.0, pan=0.0, pitch=1.0, loops=1, bus=MASTER, priority=128, loop_start=0, loop_end=None, delay=0, start=0, fade_in=0)

Start a sound and return the voice id. `loops` is how many times to play (0: until stopped). `delay`, `start`, `fade_in`,
`loop_start` and `loop_end` are in frames. When every voice is busy, the new voice takes the lowest-priority one, or is
refused (`BrightkilnError`) if every voice matters more.

### Mixer.play_stream(stream, volume=1.0, pan=0.0, pitch=1.0, loops=1, bus=MASTER, priority=128, loop_start=0, loop_end=None, delay=0, start=0, fade_in=0, buffer=0.5, reading="thread")

Play an `AudioStream` while it is read, and return the voice id: the voice is like any other (stop, pause, volume, pan,
pitch, effects, buses, `Mixer.seek`). The options are those of `Mixer.play`, in frames at the mixer's rate. `buffer` is how
many seconds are read ahead (0.05 to 30): more survives longer stalls, less starts sooner. `reading` is `"thread"` (a
reader thread the library starts and stops) or `"manual"` (call `stream.pump()` from your loop, a few times per buffer's
length). The start of the stream is read before this returns, without holding the mixer, so an output's sound is not
interrupted. Options the library refuses leave the stream as it was; a stream plays once (open it again to play it
again).

### Mixer.seek(voice, frame)

Move a voice to frame `frame` of its sound; False if the voice has ended, `BrightkilnError` for a frame past the end. A
stream voice reads again from there and waits (silently, without losing its place) until it has.

### Mixer.is_playing(voice)

Whether the voice is still there (playing, waiting to start, or paused). `Mixer.position(voice)` is where it is in its
sound, in frames, or `None`.

### Mixer.stop(voice, fade=0)

Stop a voice, fading out over `fade` frames; False if it had already ended. `Mixer.stop_all(fade=0)` stops every voice.

### Mixer.pause(voice)

Pause a voice; `Mixer.resume(voice)` lets it go on. Both return whether the voice was there.

### Mixer.set_volume(voice, volume)

Change a playing voice (it glides). `Mixer.set_pan(voice, pan)` and `Mixer.set_pitch(voice, pitch)` likewise.

### Mixer.events()

What happened to voices since the last call: a list of `("finished", voice)` and `("stolen", voice)`.

### Mixer.add_bus(name, parent=MASTER)

Add a bus (a name of 1 to 64 bytes, unique) and return its number. `Mixer.bus(name)` finds one (or `None`),
`Mixer.bus_count` counts them (the master included), and `Mixer.bus_info(bus)` is `{"name", "parent", "volume", "muted"}`.

### Mixer.set_bus_volume(bus, volume)

0 to 16. `Mixer.set_bus_muted(bus, muted)` mutes; `Mixer.set_master_volume(volume)` sets the master's.

### Mixer.set_limiter(on, ceiling=1.0, release=0.1)

The limiter on the master: its ceiling (linear) and release time in seconds.

### Mixer.add_effect(effect, *, voice=None, bus=None, index=None)

Put an effect on a voice or a bus (exactly one of the two), at `index` among its effects (the end by default); returns
the effect's id. At most 16 effects per voice or bus.

### Mixer.set_effect(effect_id, effect)

Change an effect's settings (it must stay the same kind; they glide). `Mixer.get_effect(effect_id)` reads them back (as
clamped), or `None`.

### Mixer.set_bypassed(effect_id, bypassed=True)

Bypass an effect or bring it back; `Mixer.is_bypassed(effect_id)` says which (`None` if gone).

### Mixer.remove_effect(effect_id)

Take an effect out (it fades out). `Mixer.effects(voice=None, bus=None)` lists the ids on a voice or bus, in order.

### Mixer.render(frames)

The next `frames` frames as a new `AudioBuffer`. `Mixer.render_into(out)` fills an `array('f')` (whole frames) instead.

### Mixer.close()

Free the native mixer (a `Soundboard` keeps its mixer's native object alive until it is closed too).

## Effects

`audio.Filter(kind="low_pass", freq_hz=1000.0, **settings)`, `audio.Delay(**settings)`, `audio.Reverb(**settings)`,
`audio.Compressor(**settings)`, `audio.Distortion(**settings)` and `audio.Chorus(**settings)`, and `Chorus.flanger(**settings)`.
Each starts from the library's defaults; settings are attributes, named as in the Rust API:

- `Filter`: `filter_kind` (a name from `audio.FILTERS`), `freq_hz`, `q`, `gain_db`, `mix`;
- `Delay`: `time_secs`, `feedback`, `damping_hz`, `ping_pong`, `mix`;
- `Reverb`: `decay_secs`, `pre_delay_secs`, `damping`, `width`, `mix`;
- `Compressor`: `threshold_db`, `ratio`, `knee_db`, `attack_secs`, `release_secs`, `makeup_db`, `mix`;
- `Distortion`: `shape` (`"soft_clip"`, `"hard_clip"`, `"foldback"`, or a list of 2 to 4096 numbers), `drive_db`,
  `output_db`, `mix`;
- `Chorus`: `rate_hz`, `depth_secs`, `delay_secs`, `feedback`, `voices`, `spread`, `mix`.

The ranges are those of [the audio guide](audio.md#effects); values outside them are clamped by the mixer. `Effect.settings()`
(also `Filter.settings()`, `Delay.settings()`, `Reverb.settings()`, `Compressor.settings()`, `Distortion.settings()`,
`Chorus.settings()`) is the settings as a dict.

## Soundboard

Pads over one mixer.

```python
from brightkiln import audio

mixer = audio.Mixer()
board = audio.Soundboard(mixer, "kit")
board.add_pad(audio.Pad("kick", key=ord("a")), audio.tone(60, 0.15, amplitude=0.8))
assert board.press_key(ord("a")) == [0]                         # the pads it pressed
assert board.is_active(0)
```

### Soundboard(mixer, name="soundboard")

An empty soundboard. `Soundboard.load(mixer, path, trusted=False)` builds one from a layout file: its buses are added to the
mixer and each pad's sound is read from next to the layout (unless `trusted`, paths must stay in that folder).
`Soundboard.from_json(mixer, text, base_dir=".", trusted=False)` does the same from JSON text. A pad whose file cannot be
read is kept without a sound; `Soundboard.problems` lists those. `len(board)` is the number of pads.

### Soundboard.add_pad(pad, sound=None)

Add a pad (a `Pad`, or a name for the usual settings) with an optional `AudioBuffer`; returns its number.

### Soundboard.pad(index)

A pad's settings as a `Pad`. `Soundboard.set_pad(index, pad=None, **changes)` replaces or changes them (checked: nothing
changes if they are not valid); `Soundboard.set_pad_sound(index, sound)` gives it a sound; `Soundboard.has_sound(index)`
says whether it has one; `Soundboard.remove_pad(index)` removes it (later pads move up).

### Soundboard.press(index)

Press a pad: the voice it started, or `None` (no sound, or a loop pad this press stopped). `Soundboard.release(index)`
releases it (a hold pad stops).

### Soundboard.press_key(key)

Press every pad bound to `key` (any int; the `K_` constants will do); returns their numbers. `Soundboard.release_key(key)`
releases them.

### Soundboard.stop_pad(index)

Stop a pad (with its fade-out). `Soundboard.stop_all()` stops every pad; `Soundboard.is_active(index)` says whether a pad is
sounding.

### Soundboard.to_json()

The setup as layout JSON. `Soundboard.save(path)` writes it to a file.

### Soundboard.close()

Free the native soundboard (its voices keep playing).

## Pad

A pad's settings: `name`, `file`, `key` (`None` or an int), `mode` (`"one-shot"`, `"loop"`, `"hold"`), `volume`, `pan`,
`pitch` (semitones, -48 to 48), `polyphony` (1 to 32), `choke_group` (`None` or 0 to 255), `bus` (a bus name) and
`fade_out_ms`. `Pad(name, **settings)` starts from the usual settings; `Pad.settings()` is them as a dict.

## AudioStream

A sound file read a piece at a time instead of decoded whole: memory use does not grow with the file's length. WAV, AIFF,
CAF, FLAC, Ogg Vorbis and MP3 all stream (the formats `audio.load` reads, except those it refuses).

### AudioStream(path, control=None)

Open a file for streaming; only its headers are read now (`AudioStream.open(path, control=None)` is the same).
`AudioStream.from_bytes(data, control=None)` streams file bytes already in memory (they are copied). `audio.AudioError`
(`kind` `"io"`, `"decode"` or `"unsupported"`) if the file cannot be opened or is not audio this library streams. A
`Control` given as `control` can cancel finding an MP3's first frame past junk (`audio.Cancelled`). `AudioStream.format` (`"wav"`,
`"aiff"`, `"caf"`, `"flac"`, `"ogg"`, `"mp3"`), `AudioStream.sample_rate`, `AudioStream.channels`, `AudioStream.frames`
and `AudioStream.duration` (seconds) are the file's; the last two are `None` if the file does not say.

### AudioStream.read(frames=4096)

Before it is played, a stream is a decoder: the next `frames` frames (1 to `2**20`) as a new `AudioBuffer`, or `None` at the
end. The samples are exactly those `audio.load` gives. `AudioStream.position` is the next frame `read` gives.

### AudioStream.seek(frame, control=None)

Before it is played: go to frame `frame` (at the file's rate; past the end goes to the end). A playing stream is moved with
`Mixer.seek`. A `Control` given as `control` can cancel walking to the frame (`audio.Cancelled`): one cancelled under way
leaves the stream at frame 0, one cancelled before it starts where it was.

### AudioStream.state

`"decoder"` (not played yet), `"playing"`, or `"closed"` (its voice has ended).

### AudioStream.status()

`{"state", "finished", "error", "buffered_frames", "capacity_frames", "underruns", "frames"}`: whether the reading has
reached the end (until a seek or a loop starts it again), what ended it early, how much is read ahead and how much fits,
how many frames the voice had to wait for (silence, with its place held), and the length at the mixer's rate.

### AudioStream.error

What ended the stream early (the file is damaged or cut short there, or reading it failed), or `None`. The sound up to
that point plays (or is read) as usual.

### AudioStream.pump()

Read until the stream's buffer is full. Needed with `reading="manual"`; harmless with a reader thread. Returns whether
there may be more to do later (False once everything has been read, until a seek asks for more, or once the voice has
ended).

### AudioStream.close()

Free the native stream. A voice playing it goes on (with a reader thread, to the end; with `reading="manual"` nothing
reads it any more, so it soon waits in silence until stopped).

## AudioOutput

A mixer playing through the sound card.

### AudioOutput.default()

Open the system's default output (CoreAudio on macOS, ALSA on Linux, WASAPI on Windows); `BrightkilnError` ("sound device
error") if there is none. `AudioOutput.silent(sample_rate=48000, channels=2)` needs no sound card: blocks are pulled in real
time and thrown away. Its `mixer` attribute is a `Mixer`: what you do to it is what plays. Keep those calls short: while one
runs, the audio thread's next block is silent. `AudioOutput.sample_rate` and `AudioOutput.channels` are the device's.

### AudioOutput.status()

`{"callbacks", "frames", "contended", "panics"}`: blocks asked for, frames rendered, blocks that were silent because your
thread held the mixer, and blocks lost to a panic (always 0, we hope).

### AudioOutput.stop()

Stop the sound (the same as `AudioOutput.close()`). Its mixer stays usable for rendering by hand.

## Limits

- A surface has at most `2**28` pixels; a decoded image at most 16384 pixels per side.
- Font sizes are 1 to 512 pixels.
- Coordinates must fit a signed 32-bit integer.
- Transformed blits sample the nearest pixel (no smoothing), and scales outside 1/1024 to 1024 draw nothing.
- Windows open on the main thread.
- Keys the operating system keeps for itself are not delivered: on a Mac that is, by default, the top row (F1 to F12
  arrive only while Fn is held, and F11 not at all on the test Mac) and the media and volume keys; see the note under
  "Key constants".
- Not supported yet: touch screens, input-method (IME) composition coming from the window for languages like Chinese
  and Japanese (the UI's text widgets accept a composition through `Ui.ime_preedit` and `Ui.ime_commit`), and the state
  of the lock keys (Caps Lock and the like: you see them being pressed).
- Text input is limited to 511 bytes per event. Dropped file paths are given in full, however long.
- Timers run when your loop runs them, so they cannot be more precise than your frame rate, and they stop while the program is
  blocked.

# brightkiln tutorial (Rust)

This walks you from your first picture to a small game, then shows how to open windows (several of them,
fullscreen, sharp on high-DPI screens), how to draw on the GPU, how to animate, turn and scale sprites, how to read
input through actions, how to make things collide, how to scroll a camera over a tile map, and how to make particle
effects. The same tutorial exists for [Python](tutorial.md) and for [C](tutorial-c.md), with the same chapters.
Chapters 16 to 22 are written for Python only so far; until they are here, the guides and `cargo doc` show each area
from Rust (listed at the end of chapter 15).

Every example is a complete program: copy it into `src/main.rs` and run it. They are all built by the test suite, and
the ones that open no window are run as well, so they work as written.

## Before you start

1. Make a program that uses the library, with a path to where you have it:

   ```toml
   # Cargo.toml
   [dependencies]
   brightkiln = { path = "../brightkiln" }                          # windows and sound are on by default
   # brightkiln = { path = "../brightkiln", features = ["gpu"] }    # with the GPU parts of this tutorial
   ```

2. Run it with `cargo run --release`: drawing in software is many times faster in a release build.
3. The text examples use the built-in font, `Font::builtin()`: bk_sans, which covers ASCII, Latin-1,
   Latin Extended-A, Greek, Cyrillic and common punctuation and symbols. For other characters or another look, load any
   TrueType or OpenType file with `Font::from_bytes(&std::fs::read("path/to/font.ttf")?)`.
4. The examples save their pictures in the system's temporary folder and print where, so trying them leaves nothing
   behind in your project. Any other path works as well.

Pixels are numbered from the **top-left** corner: `x` grows to the right and `y` grows **downwards**.
A colour is `Color::new(red, green, blue, alpha)`, each from 0 to 255; alpha 255 is solid and 0 is invisible.

Calls that can fail return a `Result` whose error says what went wrong in words, so most examples have a `main` that
returns `Result<(), Box<dyn std::error::Error>>` and use `?`.

## 1. Your first picture

A `Surface` is a grid of pixels in memory. You draw on it with its methods, and you can encode it as a PNG. No window
is needed.

```rust
use brightkiln::{imageio, Color, Rect, Surface};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut picture = Surface::new(320, 200); // 320 pixels wide, 200 tall, fully transparent
    picture.fill(Color::new(20, 24, 40, 255)); // a dark blue background
    picture.circle(160, 100, 50, Color::new(240, 170, 60, 255)); // centre (160, 100), radius 50
    picture.rect(Rect { x: 20, y: 20, w: 80, h: 40 }, Color::new(200, 60, 60, 255));

    assert_eq!(picture.get(160, 100), Some(Color::new(240, 170, 60, 255))); // the pixel at the circle's centre
    let file = std::env::temp_dir().join("brightkiln_first.png");
    std::fs::write(&file, imageio::encode_png(&picture)?)?;
    println!("saved {}, {} x {}", file.display(), picture.width(), picture.height());
    Ok(())
}
```

Open the file it names to see the result. Drawing happens in the order you write it: later shapes cover earlier ones.

`get` returns an `Option` because a position can lie outside the picture. `Surface::new` panics if the size is too
large to hold (more than 2^28 pixels); `Surface::try_new` returns `None` instead, for sizes that come from a file or
a user.

## 2. Colours, alpha and shapes

Each shape has a filled method (`rect`, `circle`, `polygon`) and, where it makes sense, an outline (`rect_outline`,
`circle_outline`); `line` is one pixel wide and `line_thick` as wide as you say. A colour with alpha below 255 blends
over what is already there.

```rust
use brightkiln::{imageio, Color, Rect, Surface};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut canvas = Surface::new(360, 240);
    canvas.fill(Color::new(16, 18, 28, 255));

    canvas.rect(Rect { x: 10, y: 10, w: 100, h: 60 }, Color::new(200, 60, 60, 255)); // filled
    canvas.rect_outline(Rect { x: 120, y: 10, w: 100, h: 60 }, 3, Color::new(240, 200, 80, 255)); // 3 pixels thick
    canvas.circle(60, 140, 40, Color::new(80, 200, 140, 255)); // filled circle
    canvas.circle_outline(160, 140, 40, Color::new(120, 160, 255, 255)); // a ring, one pixel thick
    canvas.line(10, 200, 350, 230, Color::new(255, 255, 255, 255)); // one-pixel line
    canvas.line_thick(10, 230, 350, 200, 6.0, Color::new(200, 120, 255, 255)); // thick line
    let star = [(260, 20), (290, 90), (235, 50), (285, 50), (230, 90)];
    canvas.polygon(&star, Color::new(255, 160, 40, 255));

    canvas.circle(100, 100, 50, Color::new(255, 255, 255, 90)); // translucent: alpha 90 of 255
    canvas.rect(Rect { x: -50, y: -50, w: 100, h: 100 }, Color::new(255, 0, 0, 255)); // partly off: clipped

    assert_eq!(canvas.get(60, 160), Some(Color::new(80, 200, 140, 255))); // inside the green circle
    let under = canvas.get(100, 100).unwrap(); // under the translucent circle
    assert!(under.a == 255 && under.r > 16); // background, lightened by the white

    let file = std::env::temp_dir().join("brightkiln_shapes.png");
    std::fs::write(&file, imageio::encode_png(&canvas)?)?;
    println!("saved {}", file.display());
    Ok(())
}
```

Nothing outside the surface is an error: shapes are simply clipped. A polygon fills with the *even-odd rule*,
so concave and self-crossing shapes (like the star's overlap) work. For a thicker ring draw a filled circle, then a
smaller one in the background's colour, or several outlines of growing radius.

`Color` is a plain value: name the ones you use often with `const NIGHT: Color = Color::new(16, 18, 28, 255);`.
`Color::from_u32(0xF0AA3CFF)` reads one written as red, green, blue and alpha in hexadecimal.

## 3. Images

`imageio::decode` makes a `Surface` of a PNG's or JPEG's bytes; `imageio::encode_png` gives a PNG's bytes. Where the
bytes come from and go to is yours to say: a file, `include_bytes!`, the network. `blit` copies one surface onto
another, keeping transparent parts transparent.

```rust
use brightkiln::{imageio, Color, Surface};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // Build a small sprite and save it.
    let mut sprite = Surface::new(32, 32);
    sprite.circle(16, 16, 14, Color::new(240, 170, 60, 255));
    sprite.circle(11, 12, 4, Color::new(255, 255, 255, 255));
    let file = std::env::temp_dir().join("brightkiln_sprite.png");
    std::fs::write(&file, imageio::encode_png(&sprite)?)?;

    let same = imageio::decode(&std::fs::read(&file)?)?; // and read it back
    assert_eq!(same, sprite); // PNG is lossless

    let mut scene = Surface::new(200, 120);
    scene.fill(Color::new(16, 18, 28, 255));
    for x in (10..170).step_by(40) {
        scene.blit(&sprite, x, 40); // the sprite's top-left corner goes at (x, 40)
    }
    scene.blit(&sprite, -16, -16); // partly off the edge: clipped

    let raw = scene.as_bytes().to_vec(); // width * height * 4 bytes of RGBA
    let again = Surface::from_rgba(200, 120, raw).expect("the length matches the size"); // a surface from raw bytes
    assert_eq!(again, scene);
    let mut backup = scene.clone(); // an independent copy
    backup.fill(Color::new(0, 0, 0, 255));
    assert_ne!(backup, scene);
    Ok(())
}
```

To put a picture into the program itself, decode what `include_bytes!` gives:
`imageio::decode(include_bytes!("sprite.png"))?`. Other formats, photos' metadata and every way of changing a
picture are in the [imaging guide](imaging.md).

## 4. Text

`measure` says how large a text will be and `draw` paints it onto a surface. Sizes are in pixels (1 to 512). Both take
`&mut self`, because a font keeps the glyphs it has drawn, so make it once and keep it.

```rust
use brightkiln::{imageio, Color, Font, Surface};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let white = Color::new(255, 255, 255, 255);
    let mut font = Font::builtin();

    let (width, height) = font.measure("Hello, brightkiln!", 32.0); // measure before drawing
    let mut card = Surface::new(width as u32 + 40, height as u32 + 80);
    card.fill(Color::new(16, 18, 28, 255));
    font.draw(&mut card, "Hello, brightkiln!", 20, 20, 32.0, white); // top-left of the text at (20, 20)

    let score = format!("score: {}", 42);
    let (w, h) = font.measure(&score, 20.0);
    let mut label = Surface::new(w as u32, h as u32); // a surface sized to fit, transparent round the letters
    font.draw(&mut label, &score, 0, 0, 20.0, Color::new(240, 170, 60, 255));
    card.blit(&label, 20, height + 30);
    font.draw(&mut card, "two\nlines", width - 20, height + 26, 16.0, white); // "\n" starts a new line

    let file = std::env::temp_dir().join("brightkiln_text.png");
    std::fs::write(&file, imageio::encode_png(&card)?)?;
    println!("saved {}", file.display());
    Ok(())
}
```

`Font` draws one font, in one size and colour, with no kerning: the quick way to put a score or a label on screen.
Characters the font does not have show the font's placeholder glyph.

For more, `brightkiln::text` is the text engine: rich text styled as CSS styles it (several fonts, weights, colours
and decorations in one paragraph), fallback to other fonts for missing characters, kerning, wrapping at a width,
alignment, and finding the character under the mouse:

```rust
use brightkiln::text::{Align, DecorationLine, FontSet, FontWeight, LayoutOptions, RichText, Style};
use brightkiln::{imageio, Color, Surface};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fonts = FontSet::new();
    let root: Style = Style::from_css("font-size: 18px; color: #f0aa3c")?; // CSS, or Style's methods as below
    let mut story = RichText::new("Score: 42. The kiln is hot, keep going!", root);
    story.push_span(7..9, Style::new().weight(FontWeight::bold()).decoration(DecorationLine::underline()))?;

    // wrapped at 150 pixels, lines centred
    let layout = fonts.layout(&story, &LayoutOptions::new().width(150.0).align(Align::Center));
    let mut card = Surface::new(170, 80);
    card.fill(Color::new(16, 18, 28, 255));
    layout.draw(&fonts, &mut card, 10, 10);

    let (offset, _) = layout.offset_at(40.0, 5.0); // the character boundary nearest a point
    println!("{} lines; under (40, 5): {:?}", layout.lines().len(), &story.text()[offset..]);
    assert!(layout.lines().len() > 1);

    let file = std::env::temp_dir().join("brightkiln_story.png");
    std::fs::write(&file, imageio::encode_png(&card)?)?;
    Ok(())
}
```

Ranges and offsets count bytes of the text, as Rust's own string slices do, and always fall on character boundaries.
The [text guide](text.md) has the rest: font sets and matching, styles, hit testing and carets, Unicode's rules, and
the UI's and the image editor's text.

## 5. Opening a window

`Display::open` opens a window with a `Surface` to draw on, which `surface()` lends you. The classic game loop is:
handle events, update, draw, `flip()` to show the frame, and wait for the next one.

```rust,no_run
use brightkiln::{Color, Display, BK_EV_QUIT};
use std::time::{Duration, Instant};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut window = Display::open(640, 360, "My first window")?;
    let frame = Duration::from_secs(1) / 60;
    let mut x = 0;
    let mut running = true;
    while running {
        let started = Instant::now();
        while let Some(event) = window.poll() { // always drain the events, or the window stops responding
            if event.kind == BK_EV_QUIT { // the window's close button
                running = false;
            }
        }

        x = (x + 4) % 640;
        let screen = window.surface();
        screen.fill(Color::new(16, 18, 28, 255));
        screen.circle(x, 180, 30, Color::new(240, 170, 60, 255));
        window.flip()?; // show what we drew
        std::thread::sleep(frame.saturating_sub(started.elapsed())); // so we run at about 60 frames per second
    }
    Ok(()) // the window closes when `window` is dropped
}
```

Open windows on the **main thread**. You can have more than one: see [More than one window](#more-than-one-window)
below. If a window cannot be opened (for example on a machine with no display) `open` returns a `WindowError`.

An `InputEvent` has the same fields whatever happened, and its `kind` (a `BK_EV_*` number) says which of them mean
something: the example of chapter 6 uses the common ones, and the type's documentation lists them all.

### Windows that follow their size

A window's surface keeps the size you opened it at and is scaled to fill the window, so a game drawn for 640 x 360
looks the same however the window is resized. For tools and UIs that should use the space instead, open the window with
`WindowOptions` whose `surface` is `BK_SURFACE_FOLLOW`: the surface then takes the window's size, and a
`BK_EV_RESIZED` event tells you when it changed. On a high-DPI screen (a Retina display, say) the surface has one pixel
per screen pixel, so it is sharp; scale what you draw by `scale_factor()`, which is 2.0 there.

```rust,no_run
use brightkiln::{Color, Display, Rect, WindowOptions, BK_EV_QUIT, BK_EV_RESIZED, BK_SURFACE_FOLLOW};
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options =
        WindowOptions { surface: BK_SURFACE_FOLLOW, min_width: 320, min_height: 180, ..WindowOptions::new(640, 360) };
    let mut window = Display::open_with(&options, "Resize me")?;
    let mut scale = window.scale_factor();
    println!("scale {scale}, surface {} x {}", window.surface().width(), window.surface().height());
    loop {
        while let Some(e) = window.poll() {
            match e.kind {
                BK_EV_QUIT => return Ok(()),
                BK_EV_RESIZED => {
                    scale = f64::from(e.fx);
                    println!("the surface is now {} x {}", e.a, e.b); // it already has that size
                }
                _ => {}
            }
        }
        let screen = window.surface();
        let (w, h) = (screen.width() as i32, screen.height() as i32);
        let panel = (120.0 * scale) as i32;
        screen.fill(Color::new(16, 18, 28, 255));
        // a side panel that stays on the right edge
        screen.rect(Rect { x: w - panel, y: 0, w: panel, h }, Color::new(60, 64, 80, 255));
        window.flip()?;
        std::thread::sleep(Duration::from_millis(16));
    }
}
```

`set_surface_mode()` switches at any time, `set_resizable`, `set_min_size` and `set_max_size` change the window's
limits, and `window_size()` gives its size in screen pixels. A GPU window takes the same options
(`GpuDisplay::open_with(&options, "Resize me")`), and its canvas follows the window the same way.

### Fullscreen and monitors

A window's `WindowMode` is `Windowed`, `Borderless` (covering its monitor at the monitor's own video mode: quick to
switch and kind to other windows), `Maximized`, or `Exclusive` (the monitor switched to a video mode you pick from
`video_modes()`). Open it in a mode with the options' `window_mode`, or change it at any time; the window answers with
a `BK_EV_RESIZED` event, so a following surface takes the new size like after any resize. On macOS borderless is
instant, on the current desktop, with no animation (the title bar's fullscreen button still gives the system's
animated kind). F11 is the usual toggle:

```rust,no_run
use brightkiln::keys::BK_K_F11;
use brightkiln::{Color, Display, WindowMode, WindowOptions, BK_EV_KEYDOWN, BK_EV_QUIT, BK_SURFACE_FOLLOW};
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = WindowOptions { surface: BK_SURFACE_FOLLOW, ..WindowOptions::new(640, 360) };
    let mut window = Display::open_with(&options, "Press F11")?;
    for i in 0..window.monitor_count() {
        let m = window.monitor_info(i)?;
        let hz = f64::from(m.refresh_millihertz) / 1000.0;
        println!("{i} {:?}: {} x {}, {hz} Hz", window.monitor_name(i)?, m.width, m.height);
    }
    if let Some(m) = window.current_monitor() {
        if let Some(mode) = window.video_modes(m)?.first() { // largest first
            println!("largest mode: {} x {}", mode.width, mode.height);
        }
    }

    loop {
        while let Some(e) = window.poll() {
            if e.kind == BK_EV_QUIT {
                return Ok(());
            }
            if e.kind == BK_EV_KEYDOWN && e.a == BK_K_F11 {
                let full = window.window_mode() != WindowMode::Windowed;
                let next = if full { WindowMode::Windowed } else { WindowMode::Borderless };
                window.set_window_mode(next, None, None)?; // on the window's own monitor
            }
        }
        window.surface().fill(Color::new(16, 18, 28, 255));
        window.flip()?;
        std::thread::sleep(Duration::from_millis(16));
    }
}
```

For exclusive fullscreen pass one of the listed modes: `window.set_window_mode(WindowMode::Exclusive, None,
Some(&modes[0]))`. Pressing F11 twice quickly is fine: a change asked for while another is still under way (a fullscreen
animation) waits for the window to settle, and the window ends in the mode asked for last; `mode_changing()` is true
until then.

A GPU window has the same calls, and also chooses how frames reach the screen: `VsyncMode::Fifo` (the default) waits
for the display's refresh, `Mailbox` waits too but always shows the newest frame, and `Immediate` shows frames at once
(the least delay, but it can tear). Open it with `vsync: VsyncMode::Mailbox.into()` in its options, or switch at any
time with `set_vsync(mode)`, which returns the mode it got: a system without the one you asked for gives `Fifo`.

`python3 python/window_demo.py` shows all of this live: a panel that reflows as the window changes, with the mode,
sizes, scale, vsync and monitors, and the monitor's video modes to pick from.

### More than one window

A tool window or a second view is another `Display` (or `GpuDisplay`). Each window has its own events, so poll each
one; the `window` field of an event is the `id()` of the window it came from, and polling any window fetches everything
that is waiting, so nothing is lost while you handle the others:

```rust,no_run
use brightkiln::{Color, Display, Rect, BK_EV_MOUSEDOWN, BK_EV_QUIT};
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut game = Display::open(320, 180, "game")?;
    let mut palette = Some(Display::open(160, 120, "palette")?);
    let mut picked = Color::new(200, 80, 40, 255);
    loop {
        while let Some(e) = game.poll() {
            if e.kind == BK_EV_QUIT {
                return Ok(()); // the game window's close button: both windows close
            }
        }
        let mut close = false;
        if let Some(p) = palette.as_mut() {
            while let Some(e) = p.poll() {
                match e.kind {
                    BK_EV_MOUSEDOWN => picked = p.surface().get(e.b, e.c).unwrap_or(picked), // b and c: where
                    BK_EV_QUIT => close = true,
                    _ => {}
                }
            }
            p.surface().fill(Color::new(90, 90, 110, 255));
            p.surface().rect(Rect { x: 0, y: 60, w: 160, h: 60 }, Color::new(60, 140, 110, 255));
            p.flip()?;
        }
        if close {
            palette = None; // dropping a window closes it: the palette only
        }
        game.surface().fill(picked);
        game.flip()?;
        std::thread::sleep(Duration::from_millis(16));
    }
}
```

Two GPU windows share one GPU device, so an image uploaded for one draws in the other.

The callback loop, `run()` ([chapter 7](#7-the-callback-loop-run)), can drive all of them. Give each extra window a
frame callback with `set_on_frame`: the loop calls it whenever a frame is due and shows the result, and the window's
events come to the loop's one handler, tagged with `event.window`. The loop and your code both need to reach such a
window, so it lives in an `Rc<RefCell<...>>`. Windows opened from the handler can join the same way, and closing one
takes it out of the loop:

```rust,no_run
use brightkiln::{Color, Display, Rect, RunEvent, BK_EV_MOUSEDOWN, BK_EV_QUIT};
use std::{cell::RefCell, rc::Rc};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut game = Display::open(320, 180, "game")?;
    let mut picked = Color::new(200, 80, 40, 255);

    let palette = Rc::new(RefCell::new(Display::open(160, 120, "palette")?));
    let palette_id = palette.borrow().id();
    Display::set_on_frame(&palette, |window| { // use the window it is handed, not `palette`
        window.surface().fill(Color::new(90, 90, 110, 255));
        window.surface().rect(Rect { x: 0, y: 60, w: 160, h: 60 }, Color::new(60, 140, 110, 255));
        true
    })?;
    let mut palette = Some(palette);

    game.run(60, |game, event| match event {
        RunEvent::Frame => { // the game window
            game.surface().fill(picked);
            true
        }
        RunEvent::Input(e) if e.window == palette_id => {
            if e.kind == BK_EV_MOUSEDOWN {
                if let Some(p) = &palette {
                    picked = p.borrow_mut().surface().get(e.b, e.c).unwrap_or(picked);
                }
            } else if e.kind == BK_EV_QUIT {
                palette = None; // closes the palette only; the loop goes on
            }
            true
        }
        RunEvent::Input(e) => e.kind != BK_EV_QUIT,
    })?;
    Ok(())
}
```

Every window is drawn at the loop's pace, but a hidden, minimised or covered window is skipped, so keep the game's
logic in the main window's `Frame` and only draw in the others.

## 6. Keyboard, mouse and focus

There are two ways to learn what the player is doing, and they answer different questions:

- **Events** tell you *what happened*, once: a key went down, a button was clicked, the wheel turned.
  `poll()` returns them one by one. Use them for things that happen once (a click, a jump, a menu choice).
- **State** tells you *what is true right now*: is this key held (`key_down`), where is the pointer
  (`pointer_state`). Use it for things that last (walking while an arrow is held).

State follows the events you have been given, so take every event every frame (or use a `run()` loop).
Here both are used together:

```rust,no_run
use brightkiln::keys::{BK_K_DOWN, BK_K_ESCAPE, BK_K_LEFT, BK_K_RIGHT, BK_K_UP};
use brightkiln::{Color, Display, Font, BK_EV_KEYDOWN, BK_EV_MOUSEDOWN, BK_EV_QUIT, BK_EV_RESIZED};
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let white = Color::new(255, 255, 255, 255);
    let mut window = Display::open(640, 360, "Input")?;
    let mut font = Font::builtin();

    let (mut x, mut y) = (320, 180);
    let mut last_click = None;
    loop {
        while let Some(e) = window.poll() { // events: things that happened
            match e.kind {
                BK_EV_QUIT => return Ok(()),
                BK_EV_KEYDOWN if e.a == BK_K_ESCAPE => return Ok(()), // a: the key
                BK_EV_MOUSEDOWN if e.a == 1 => last_click = Some((e.b, e.c)), // a: the button (1 is left)
                BK_EV_RESIZED => println!("the window is now {} x {}", e.a, e.b),
                _ => {}
            }
        }

        let held = |key| i32::from(window.key_down(key)); // state: what is held right now, as 1 or 0
        x += 5 * (held(BK_K_RIGHT) - held(BK_K_LEFT));
        y += 5 * (held(BK_K_DOWN) - held(BK_K_UP));

        let screen = window.surface();
        screen.fill(Color::new(16, 18, 28, 255));
        screen.circle(x, y, 20, Color::new(240, 170, 60, 255));
        if let Some((cx, cy)) = last_click {
            screen.circle_outline(cx, cy, 8, white);
        }
        font.draw(screen, "arrows move, click marks, Esc quits", 12, 10, 20.0, white);
        window.flip()?;
        std::thread::sleep(Duration::from_millis(16));
    }
}
```

### Keys are positions

A key code such as `BK_K_A` names a *position* on the keyboard, not the character it types: it is the key in the
"A" place on a US keyboard, so WASD controls work on every layout. Every key has a constant in `brightkiln::keys` (all
194 are listed in [keys.md](keys.md) by their Python names; Rust's are the same in capitals after `BK_`): letters
`BK_K_A`...`BK_K_Z`, digits `BK_K_0`...`BK_K_9`, `BK_K_SPACE`, `BK_K_RETURN`, `BK_K_ESCAPE`, the arrows,
`BK_K_F1`...`BK_K_F35`, the keypad (`BK_K_KP0`...), the modifiers (`BK_K_LSHIFT`, `BK_K_RCTRL`, `BK_K_LALT`,
`BK_K_LSUPER`...), the media keys and more. The table `KEYS` holds each key's code and its readable name
("left shift"), which is handy for settings files:
`KEYS.iter().find(|k| k.code == code).map(|k| k.name)` goes one way, and a search by `name` the other. A key the library
does not know has code 0; its scancode is still there, in the event's `b`.

One platform note: on a Mac the top row of the keyboard normally controls the system (brightness, Mission Control,
playback, volume), and a program sees F1 to F12 only while **Fn is held**; F11 may stay with the system even then (it
shows the desktop). A program that must run on a Mac should not depend on the top row alone. The
[Python tutorial](tutorial.md#keys-are-positions) tells which keys were tried.

### Modifiers

Every event carries `mods`, a bit mask of `BK_MOD_SHIFT`, `BK_MOD_CTRL`, `BK_MOD_ALT` and `BK_MOD_SUPER` (the Command
key on macOS, the Windows key elsewhere): test one with `e.mods & BK_MOD_CTRL != 0`. `pointer_state().mods` gives the
current mask.

### Typed text is not the same as keys

To read what someone *types* (a name box, a chat line) use `BK_EV_TEXTINPUT` events, whose `text_str()` is the
characters produced with the person's layout, shift state and key repeat; there are none for keys like Enter or for
Ctrl and Command shortcuts. Use `BK_EV_KEYDOWN` for the keys themselves (Backspace, Enter, shortcuts):

```rust,no_run
use brightkiln::keys::{BK_K_BACKSPACE, BK_K_RETURN, BK_K_S};
use brightkiln::{Color, Display, Font, RunEvent, BK_EV_KEYDOWN, BK_EV_QUIT, BK_EV_TEXTINPUT, BK_MOD_CTRL};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut window = Display::open(640, 200, "Typing")?;
    let mut font = Font::builtin();
    let mut text = String::new();

    window.set_key_repeat(true); // also deliver held-key repeats as key events (so Backspace can repeat)
    window.run(60, |window, event| {
        match event {
            RunEvent::Input(e) => match e.kind {
                BK_EV_QUIT => return false,
                BK_EV_TEXTINPUT => text.push_str(e.text_str()), // the characters typed
                BK_EV_KEYDOWN if e.a == BK_K_BACKSPACE => {
                    text.pop();
                }
                BK_EV_KEYDOWN if e.a == BK_K_RETURN => {
                    println!("you typed: {text}");
                    text.clear();
                }
                BK_EV_KEYDOWN if e.a == BK_K_S && e.mods & BK_MOD_CTRL != 0 => println!("save!"), // Ctrl+S
                _ => {}
            },
            RunEvent::Frame => {
                let screen = window.surface();
                screen.fill(Color::new(16, 18, 28, 255));
                font.draw(screen, "type something, Enter to finish:", 16, 16, 20.0, Color::new(170, 180, 210, 255));
                font.draw(screen, &format!("{text}_"), 16, 60, 32.0, Color::new(255, 255, 255, 255));
            }
        }
        true
    })?;
    Ok(())
}
```

By default a held key gives one `BK_EV_KEYDOWN`; `set_key_repeat(true)` delivers the operating system's auto-repeat as
more of them, with 1 in the event's `c`. Typed text always repeats.

### The mouse

Mouse events carry the pointer position in your surface's coordinates (even if the window has been resized), and
`BK_EV_MOUSEMOTION` also carries the movement since the previous one, in `c` and `d`. `BK_EV_MOUSEWHEEL` carries `fx`
and `fy`, in lines (positive is right and up), and `BK_EV_MOUSEENTER` and `BK_EV_MOUSELEAVE` tell you when the pointer
crosses the window's edge. Touchpads scroll smoothly, so the wheel can be fractional there (`c` is 1):

```rust,no_run
use brightkiln::{Color, Display, RunEvent, BK_EV_MOUSEMOTION, BK_EV_MOUSEWHEEL, BK_EV_QUIT};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut window = Display::open(640, 360, "Mouse")?;
    let (mut x, mut y) = (320, 180);
    let mut zoom = 1.0f32;

    window.run(60, |window, event| {
        let pointer = window.pointer_state(); // state: where the pointer is now, and what is held
        match event {
            RunEvent::Input(e) => match e.kind {
                BK_EV_QUIT => return false,
                BK_EV_MOUSEWHEEL => zoom = (zoom * 1.1f32.powf(e.fy)).clamp(0.2, 5.0), // scroll to zoom
                BK_EV_MOUSEMOTION if pointer.buttons & 1 != 0 => { // drag with the left button
                    x += e.c;
                    y += e.d;
                }
                _ => {}
            },
            RunEvent::Frame => {
                let screen = window.surface();
                let night = if pointer.focused { 16 } else { 8 }; // darker while the window is not the active one
                screen.fill(Color::new(night, night, night + 10, 255));
                screen.circle(x, y, (30.0 * zoom) as i32, Color::new(240, 170, 60, 255));
                let line = Color::new(255, 255, 255, 90);
                screen.line(pointer.x, 0, pointer.x, 360, line);
                screen.line(0, pointer.y, 640, pointer.y, line);
            }
        }
        true
    })?;
    Ok(())
}
```

`pointer_state().buttons` has one bit for each button: 1 for the left, 2 for the middle, 4 for the right, 8 and 16 for
back and forward. `inside` says whether the pointer is over the window. `set_cursor_visible(false)` hides the cursor,
and `set_cursor_grab(CursorGrab::Confined)` keeps it inside the window (`Locked` holds it still so you can steer with
the movement, as a first-person camera does). Not every platform supports every grab mode; an unsupported one is an
error.

### Cursor shapes and dropped files

`set_cursor` changes the cursor's shape while it is over the window: `CursorShape::Text` over text, `Hand` over
something to click, `Crosshair` for aiming, the `Resize...` arrows over edges, `Grab` and `Grabbing` for panning, and
more. Each window has its own. It is cheap to call every frame, which is the easy way to keep it right.

Files dragged from the desktop onto a window arrive as events. `BK_EV_DROPHOVER` comes for each file as a drag enters
the window (to show that a drop is welcome), `BK_EV_DROPFILE` for each file dropped, and `BK_EV_DROPCANCEL` if the drag
leaves without a drop. `drop_path(e.c as u32)` gives the file's full path, and the event's `a` numbers the files of one
drop from 0:

```rust,no_run
use brightkiln::{Color, CursorShape, Display, Font, RunEvent};
use brightkiln::{BK_EV_DROPCANCEL, BK_EV_DROPFILE, BK_EV_DROPHOVER, BK_EV_QUIT};
use std::path::PathBuf;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut window = Display::open(640, 360, "Drop files here")?;
    let mut font = Font::builtin();
    let mut dropped: Vec<PathBuf> = Vec::new();
    let mut hovering = false;

    window.run(60, |window, event| {
        match event {
            RunEvent::Input(e) => match e.kind {
                BK_EV_QUIT => return false,
                BK_EV_DROPHOVER => hovering = true,
                BK_EV_DROPCANCEL => hovering = false,
                BK_EV_DROPFILE => {
                    hovering = false;
                    if e.a == 0 { // a new drop: forget the last one
                        dropped.clear();
                    }
                    dropped.extend(window.drop_path(e.c as u32));
                }
                _ => {}
            },
            RunEvent::Frame => {
                window.set_cursor(if hovering { CursorShape::Grabbing } else { CursorShape::Arrow });
                let screen = window.surface();
                screen.fill(if hovering { Color::new(40, 60, 40, 255) } else { Color::new(16, 18, 28, 255) });
                for (path, y) in dropped.iter().take(15).zip((10..).step_by(22)) {
                    font.draw(screen, &path.display().to_string(), 10, y, 16.0, Color::new(255, 255, 255, 255));
                }
            }
        }
        true
    })?;
    Ok(())
}
```

A drop carries no pointer position (no system reports it during a drag). Drops work on macOS, Windows and X11, not
yet on Wayland. The other way, `drag_files` drags files out of the window to another program.

### Focus

`BK_EV_FOCUSLOST` and `BK_EV_FOCUSGAINED` events (and `pointer_state().focused`) tell you when the player clicks away.
While the window is not focused, key-up events never arrive, so the library treats every key and mouse button as
released when focus is lost, and your "held" state can never get stuck. A good game pauses on `BK_EV_FOCUSLOST`.

### Try it

`python3 python/input_demo.py` shows everything above live: every key you press (by name, code and scancode), the
modifiers, the pointer, the wheel, the typed text and a log of events. It is the quickest way to see what a particular
keyboard or mouse reports. Add `--gpu` for the GPU window.

## 7. The callback loop: `run()`

The loop of chapter 5 is *polling*: your code asks the window for events. On macOS the operating system takes over
while you hold a window by its edge or title bar, so a polling loop **freezes** until you let go. The callback loop
avoids this: you hand a closure to `run()` and the window system calls it, with a `RunEvent::Input` for each event and
a `RunEvent::Frame` whenever a frame is due.

```rust,no_run
use brightkiln::keys::BK_K_ESCAPE;
use brightkiln::{Color, Display, RunEvent, BK_EV_KEYDOWN, BK_EV_QUIT};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut window = Display::open(640, 360, "Callbacks")?;
    let mut x = 0;

    window.run(60, |window, event| match event { // returns when the loop stops
        RunEvent::Frame => {
            x = (x + 4) % 640;
            let screen = window.surface();
            screen.fill(Color::new(16, 18, 28, 255));
            screen.circle(x, 180, 30, Color::new(240, 170, 60, 255));
            true // no flip() here: the loop shows the frame for you
        }
        RunEvent::Input(e) => {
            let escape = e.kind == BK_EV_KEYDOWN && e.a == BK_K_ESCAPE;
            !(e.kind == BK_EV_QUIT || escape) // false stops the loop
        }
    })?;
    println!("stopped at {x}");
    Ok(())
}
```

The rules: return `false` to stop, and do so for `BK_EV_QUIT`, or the close button does nothing; do not call `flip()`
yourself; draw on the window the closure is handed, since the loop has borrowed yours. The first argument is the
frames per second; 0 means "as fast as possible". To stop with an error, keep it in a variable outside the closure,
return `false`, and look at it after `run()`. Use whichever style you like: both do the same job.

## 8. A small game

Here is everything together: catch the falling stars with the paddle. Move with the left and right arrows.
Miss five and the game ends. The state is a struct with a method for a step and one for a frame, which is how a Rust
game stays easy to test: neither needs a window.

```rust,no_run
use brightkiln::keys::{BK_K_ESCAPE, BK_K_LEFT, BK_K_RIGHT};
use brightkiln::rng::Rng;
use brightkiln::{Color, Display, Font, Rect, RunEvent, Surface, BK_EV_KEYDOWN, BK_EV_QUIT};

const W: i32 = 640;
const H: i32 = 400;
const PADDLE: Rect = Rect { x: 0, y: H - 30, w: 90, h: 14 }; // x is the game's to say

struct Star {
    x: i32,
    y: f32,
    speed: f32,
}

struct Game {
    rng: Rng,
    paddle_x: i32,
    stars: Vec<Star>,
    score: u32,
    misses: u32,
}

impl Game {
    fn step(&mut self, direction: i32) {
        self.paddle_x = (self.paddle_x + 8 * direction).clamp(PADDLE.w / 2, W - PADDLE.w / 2);

        if self.rng.chance(0.04) { // now and then, drop a new star
            let x = 20 + self.rng.below(W as u32 - 40) as i32;
            self.stars.push(Star { x, y: -10.0, speed: self.rng.range(2.0, 5.0) });
        }
        let paddle_x = self.paddle_x;
        let (mut caught, mut missed) = (0, 0);
        self.stars.retain_mut(|star| { // keeps the stars it returns true for
            star.y += star.speed;
            let level = star.y > (PADDLE.y - 12) as f32 && star.y < (PADDLE.y + PADDLE.h) as f32;
            if level && (star.x - paddle_x).abs() < PADDLE.w / 2 + 8 {
                caught += 1;
                return false;
            }
            if star.y > (H + 10) as f32 {
                missed += 1;
                return false;
            }
            true
        });
        self.score += caught;
        self.misses += missed;
    }

    fn draw(&self, screen: &mut Surface, font: &mut Font) {
        screen.fill(Color::new(16, 18, 28, 255));
        const POINTS: [(i32, i32); 10] =
            [(0, -9), (3, -3), (9, -3), (4, 2), (6, 9), (0, 5), (-6, 9), (-4, 2), (-9, -3), (-3, -3)];
        for star in &self.stars {
            let points = POINTS.map(|(x, y)| (star.x + x, star.y as i32 + y));
            screen.polygon(&points, Color::new(255, 220, 90, 255));
        }
        screen.rect(Rect { x: self.paddle_x - PADDLE.w / 2, ..PADDLE }, Color::new(80, 200, 140, 255));
        let line = format!("score {}   misses {}/5", self.score, self.misses);
        font.draw(screen, &line, 12, 10, 22.0, Color::new(255, 255, 255, 255));
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut window = Display::open(W as u32, H as u32, "Catch the stars")?;
    let mut font = Font::builtin();
    let mut game = Game { rng: Rng::new(1), paddle_x: W / 2, stars: Vec::new(), score: 0, misses: 0 };

    window.run(60, |window, event| match event {
        RunEvent::Input(e) => e.kind != BK_EV_QUIT && !(e.kind == BK_EV_KEYDOWN && e.a == BK_K_ESCAPE),
        RunEvent::Frame => {
            game.step(i32::from(window.key_down(BK_K_RIGHT)) - i32::from(window.key_down(BK_K_LEFT)));
            game.draw(window.surface(), &mut font);
            game.misses < 5 // false ends the game
        }
    })?;
    println!("final score: {}", game.score);
    Ok(())
}
```

`Rng` is brightkiln's own random number generator: the same seed gives the same numbers on every machine (and in C and
Python), so a game that uses it can be replayed.

## 9. Timers

Things that should happen "in two seconds" or "every half second" (a respawn, a blinking cursor, a cooldown) are
timers. A `Timers` holds them: `add(delay, repeat)` starts one that is due in `delay` milliseconds and then, if `repeat`
is not 0, every `repeat` milliseconds, and returns its id. Ask `poll` each frame which ids are due, and do what they
stand for.

```rust,no_run
use brightkiln::{Color, Display, Font, RunEvent, Timers, BK_EV_QUIT};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut window = Display::open(640, 360, "Timers")?;
    let mut font = Font::builtin();
    let (mut lit, mut seconds, mut message) = (true, 0, "");

    let mut timers = Timers::new(false); // on the real clock
    let blink = timers.add(500, 500)?; // twice a second
    let clock = timers.add(1000, 1000)?;
    let hello = timers.add(2000, 0)?; // once

    window.run(60, |window, event| {
        let RunEvent::Frame = event else {
            return !matches!(event, RunEvent::Input(e) if e.kind == BK_EV_QUIT);
        };
        for id in timers.poll(16) { // the ids due now, at most 16 of them, earliest first
            if id == blink {
                lit = !lit;
            } else if id == clock {
                seconds += 1;
            } else if id == hello {
                message = "two seconds have passed";
            }
        }
        let screen = window.surface();
        screen.fill(Color::new(16, 18, 28, 255));
        if lit {
            screen.circle(320, 150, 40, Color::new(240, 170, 60, 255));
        }
        font.draw(screen, &format!("seconds: {seconds}"), 20, 20, 24.0, Color::new(255, 255, 255, 255));
        font.draw(screen, message, 20, 300, 24.0, Color::new(140, 220, 160, 255));
        true
    })?;
    Ok(())
}
```

Timers do not run in the background. They are only looked at when you call `poll`, **on your own thread, between your
own frames**, so what they do can use your game's data freely, with no locks, and their precision is that of your loop:
a 60 fps loop checks about every 16 milliseconds.

A few rules worth knowing:

- If the program falls behind, a repeating timer is reported **once** for the ticks it missed and then carries on at
  its original rhythm, so there is never a burst of catch-up work.
- `poll` gives each timer at most once, so a timer added while handling the list waits for the next `poll`, and nothing
  can trap the program in a loop.
- Timers come out in the order they were due, and those due together in the order they were made.
- `cancel(id)` stops one and `clear()` all of them; an id is never used again, so keeping an old one is harmless.
- A program with no frames can sleep until the next one: `next_due_in_ms()` says how long.

When there are many timers, or they are made while the game runs, keep what each one means beside its id. A map from ids
to closures gives timers that call functions:

```rust,no_run
use brightkiln::{Color, Display, RunEvent, Timers, BK_EV_QUIT};
use std::collections::HashMap;

type Task = Box<dyn FnMut(&mut Vec<i32>)>; // a task may change the stars

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut window = Display::open(400, 200, "Timed tasks")?;
    let mut stars = Vec::new();

    let mut timers = Timers::new(false);
    let mut tasks: HashMap<u32, Task> = HashMap::new();
    let spawn = timers.add(300, 300)?;
    tasks.insert(spawn, Box::new(|stars| stars.push(stars.len() as i32 * 40 + 20)));

    window.run(60, |window, event| {
        let RunEvent::Frame = event else {
            return !matches!(event, RunEvent::Input(e) if e.kind == BK_EV_QUIT);
        };
        for id in timers.poll(16) {
            if let Some(task) = tasks.get_mut(&id) {
                task(&mut stars);
            }
        }
        if stars.len() == 8 {
            timers.cancel(spawn); // enough
        }
        let screen = window.surface();
        screen.fill(Color::new(16, 18, 28, 255));
        for &x in &stars {
            screen.circle(x, 100, 12, Color::new(255, 220, 90, 255));
        }
        true
    })?;
    Ok(())
}
```

For tests, and for simulations that should run at any speed, make a scheduler with a **manual clock**. It moves only
when you say so, so timing becomes exact and instant:

```rust
use brightkiln::Timers;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut clock = Timers::new(true); // time stands still until we advance it
    let half = clock.add(500, 0)?;
    let ticker = clock.add(200, 200)?;

    let mut log = Vec::new();
    for _ in 0..10 {
        clock.advance(100)?; // pretend 100 ms went by...
        for id in clock.poll(16) { // ...and see what came due
            log.push(if id == half { "half a second" } else { "tick" });
        }
    }
    clock.cancel(ticker);

    assert_eq!(log, ["tick", "tick", "half a second", "tick", "tick", "tick"]); // ticks at 200, 400, 600, 800, 1000
    assert_eq!(clock.now_ms(), 1000);
    assert!(clock.is_empty());
    Ok(())
}
```

## 10. Using the GPU

With the `gpu` feature, you can draw on the GPU instead. A `gpu::Canvas` has the same drawing methods as a `Surface`
and produces the same pixels (translucent blending can differ by a rounding step). Those that fill say so
(`fill_rect`, `fill_circle`, `fill_polygon`), `fill` is `clear`, and text is the canvas's `draw_text`, given the font;
the outlines, lines and `blit` keep their names.

A canvas needs no window, only a `GpuContext`, which is the GPU itself. `read_pixels()` copies the canvas back to an
ordinary `Surface`:

```rust
use brightkiln::gpu::{Canvas, GpuContext};
use brightkiln::{imageio, Color, Rect};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let gpu = match GpuContext::new_headless() {
        Ok(gpu) => gpu,
        Err(e) => { // a program that should work without a GPU draws on a Surface here
            println!("no GPU: {e}");
            return Ok(());
        }
    };
    let mut canvas = Canvas::new(&gpu, 320, 200)?; // a GPU drawing surface
    canvas.clear(Color::new(20, 24, 40, 255));
    canvas.fill_circle(160, 100, 50, Color::new(240, 170, 60, 255));
    canvas.fill_rect(Rect { x: 20, y: 20, w: 80, h: 40 }, Color::new(200, 60, 60, 255));

    let picture = canvas.read_pixels()?; // back to a normal Surface
    assert_eq!(picture.get(160, 100), Some(Color::new(240, 170, 60, 255)));
    let file = std::env::temp_dir().join("brightkiln_gpu.png");
    std::fs::write(&file, imageio::encode_png(&picture)?)?;
    println!("rendered on {}", gpu.adapter_name());
    Ok(())
}
```

A `GpuDisplay` is a window whose canvas is drawn by the GPU. Pictures to draw are uploaded once as `GpuImage`s, then
drawn as often as you like:

```rust,no_run
use brightkiln::gpu::{GpuDisplay, GpuImage};
use brightkiln::{Color, Font, RunEvent, Surface, BK_EV_QUIT};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut font = Font::builtin();
    let mut window = GpuDisplay::open(640, 360, "GPU window")?;

    let mut picture = Surface::new(32, 32);
    picture.circle(16, 16, 14, Color::new(240, 170, 60, 255));
    let sprite = GpuImage::from_surface(window.context(), &picture)?; // upload once

    let mut x = 0;
    window.run(0, |window, event| match event { // 0: paced by the display's refresh rate
        RunEvent::Input(e) => e.kind != BK_EV_QUIT,
        RunEvent::Frame => {
            x = (x + 4) % 640;
            let canvas = window.canvas();
            canvas.clear(Color::new(16, 18, 28, 255));
            canvas.blit(&sprite, x, 160); // draw it as often as you like
            canvas.draw_text(&mut font, &format!("x = {x}"), 12, 10, 24.0, Color::new(255, 255, 255, 255));
            true
        }
    })?;
    Ok(())
}
```

Two things to remember. Images and canvases belong to one GPU context: an image made on `window.context()` only draws
on canvases of that context, and drawing it on another is an error of your program (it panics). And the canvas keeps
the size you asked for even if the window is resized: it is scaled to fit.

## 11. Sprites and transforms

`blit_ex` can do more than copy a picture. Its `BlitOptions` pick part of the picture, and scale, turn, mirror and
fade it, on a `Surface` and on a GPU `Canvas` alike. Set the fields you need and take the rest from
`BlitOptions::default()`, which draws the picture as it is:

| Field | What it does |
|---|---|
| `area: Some(rect)` | draw only that part of the picture, e.g. one frame of a sprite sheet |
| `pivot: (x, y)` | the point of the drawn part that lands on the position; scaling and turning happen about it (default: the top-left corner) |
| `scale: (2.0, 0.5)` | make it bigger or smaller, across and down |
| `angle: 30.0` | turn it 30 degrees clockwise |
| `flip_x: true`, `flip_y: true` | mirror it left-right, or upside down, in place |
| `alpha: 128` | fade it (0 invisible, 255 as it is) |
| `tint: Color::new(255, 120, 120, 255)` | multiply its colours (and alpha) by these: white leaves it as it is, red makes it redder |
| `blend: BlendMode::Add` | add it to what is there instead of covering it, so it glows (`Alpha`, the usual see-through mix, is the default) |

The position is a pair of `f32`s, so a sprite can move smoothly by less than a pixel a frame. Pixels are not smoothed:
each one shows the nearest pixel of the picture, which keeps pixel art crisp.

### A sprite sheet

A **sprite sheet** keeps the frames of an animation side by side in one picture. Draw frame `n` by giving its
rectangle as `area`; to make a character face the other way, flip it instead of drawing a second set of frames:

```rust
use brightkiln::{imageio, BlitOptions, Color, Rect, Surface};

const FRAME: i32 = 16;

fn walker() -> Surface { // four frames of a little walker
    let mut sheet = Surface::new(FRAME as u32 * 4, FRAME as u32);
    let trousers = Color::new(60, 70, 120, 255);
    for (step, x) in [-3, 0, 3, 0].into_iter().zip((0..).step_by(FRAME as usize)) {
        sheet.rect(Rect { x: x + 5, y: 3, w: 6, h: 7 }, Color::new(230, 120, 60, 255)); // body
        sheet.line(x + 8, 10, x + 8 + step, 15, trousers); // legs
        sheet.line(x + 8, 10, x + 8 - step, 15, trousers);
        sheet.rect(Rect { x: x + 9, y: 4, w: 2, h: 2 }, Color::new(255, 255, 255, 255)); // an eye: it faces right
    }
    sheet
}

fn frame(n: i32) -> Option<Rect> {
    Some(Rect { x: n % 4 * FRAME, y: 0, w: FRAME, h: FRAME }) // where frame n is on the sheet
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let sheet = walker();
    let mut screen = Surface::new(160, 40);
    screen.fill(Color::new(22, 26, 40, 255));
    for n in 0..4 {
        let x = n as f32 * 20.0;
        let right = BlitOptions { area: frame(n), ..BlitOptions::default() };
        screen.blit_ex(&sheet, x, 4.0, &right); // the walk cycle, facing right
        screen.blit_ex(&sheet, 80.0 + x, 4.0, &BlitOptions { flip_x: true, ..right }); // and facing left
    }
    let file = std::env::temp_dir().join("brightkiln_walk.png");
    std::fs::write(&file, imageio::encode_png(&screen)?)?;

    // Flipping mirrors the frame in place: the eye moves from the right side to the left.
    let eye = Some(Color::new(255, 255, 255, 255));
    assert_eq!(screen.get(9, 8), eye);
    assert_eq!(screen.get(80 + 15 - 9, 8), eye);
    Ok(())
}
```

### Turning, scaling and the pivot

The pivot decides what stays put. Turn about the centre and a sprite spins on the spot; scale with the pivot at
the bottom middle and its feet stay on the ground while it grows. Quarter turns and whole-number scales are
exact:

```rust
use brightkiln::{BlitOptions, Color, Rect, Surface};

fn main() {
    let (green, white) = (Color::new(80, 200, 140, 255), Color::new(255, 255, 255, 255));
    let mut arrow = Surface::new(8, 4);
    arrow.fill(green);
    arrow.rect(Rect { x: 6, y: 0, w: 2, h: 4 }, white); // a white tip at the right end

    let mut screen = Surface::new(100, 100);
    let down = BlitOptions { pivot: (0.0, 2.0), angle: 90.0, ..BlitOptions::default() };
    screen.blit_ex(&arrow, 50.0, 50.0, &down); // turned clockwise about its left middle: points down
    assert_eq!(screen.get(50, 57), Some(white)); // the tip is now at the bottom

    let mut screen = Surface::new(100, 100);
    let big = BlitOptions { pivot: (4.0, 4.0), scale: (4.0, 4.0), ..BlitOptions::default() };
    screen.blit_ex(&arrow, 50.0, 90.0, &big); // bottom middle on (50, 90), four times the size
    assert_eq!(screen.get(50 - 16, 90 - 1), Some(green)); // the left edge, standing on the line y = 90
    assert_eq!(screen.get(50, 90), Some(Color::new(0, 0, 0, 0))); // and nothing below it

    // any mix works; the centre of a picture is half its size
    let centre = (arrow.width() as f32 / 2.0, arrow.height() as f32 / 2.0);
    let mix = BlitOptions { pivot: centre, angle: 33.5, scale: (3.0, 1.5), alpha: 200, ..BlitOptions::default() };
    screen.blit_ex(&arrow, 20.0, 20.0, &mix);
    assert_eq!(screen.get(20, 20).map(|c| c.a), Some(200));
}
```

### Clipping

A **clip rectangle** limits every drawing call (`fill`, the shapes, `blit`, text) to part of the target, which is
handy for panels, mini-maps and scrolling strips. `set_clip(None)` lifts it:

```rust
use brightkiln::{Color, Rect, Surface};

fn main() {
    let mut screen = Surface::new(200, 100);
    screen.set_clip(Some(Rect { x: 50, y: 20, w: 100, h: 60 })); // the panel
    screen.fill(Color::new(30, 34, 56, 255)); // fills only the panel
    for x in (0..200).step_by(30) {
        screen.circle(x, 50, 14, Color::new(240, 170, 60, 255)); // circles near the edges are cut off
    }
    screen.set_clip(None);
    let round = Rect { x: 48, y: 18, w: 104, h: 64 };
    screen.rect_outline(round, 2, Color::new(120, 130, 180, 255)); // a frame round the panel, outside the clip

    assert_eq!(screen.get(10, 50), Some(Color::new(0, 0, 0, 0))); // nothing was drawn outside the panel
}
```

### Animating it

Put it together in a window: pick the frame from the time, and the direction from where the walker is going.
On the GPU the calls are the same; upload the sheet once with `GpuImage::from_surface` and draw that.

```rust,no_run
use brightkiln::{BlitOptions, Color, Display, Rect, RunEvent, Surface, BK_EV_QUIT};

const W: i32 = 480;
const H: i32 = 200;
const FRAME: i32 = 16;

fn walker() -> Surface {
    let mut sheet = Surface::new(FRAME as u32 * 4, FRAME as u32);
    let trousers = Color::new(60, 70, 120, 255);
    for (step, x) in [-3, 0, 3, 0].into_iter().zip((0..).step_by(FRAME as usize)) {
        sheet.rect(Rect { x: x + 5, y: 3, w: 6, h: 7 }, Color::new(230, 120, 60, 255));
        sheet.line(x + 8, 10, x + 8 + step, 15, trousers);
        sheet.line(x + 8, 10, x + 8 - step, 15, trousers);
        sheet.rect(Rect { x: x + 9, y: 4, w: 2, h: 2 }, Color::new(255, 255, 255, 255));
    }
    sheet
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut window = Display::open(W as u32, H as u32, "Walker")?;
    let sheet = walker();
    let (mut x, mut direction, mut time) = (40.0f32, 1.0f32, 0.0f32);

    window.run(60, |window, event| {
        let RunEvent::Frame = event else {
            return !matches!(event, RunEvent::Input(e) if e.kind == BK_EV_QUIT);
        };
        let dt = 1.0 / 60.0;
        time += dt;
        x += direction * 90.0 * dt; // 1.5 pixels a frame: fractional is fine
        if !(30.0..=W as f32 - 30.0).contains(&x) {
            direction = -direction; // turn round at the edges
        }
        let n = (time * 8.0) as i32 % 4; // eight frames a second
        let part = BlitOptions {
            area: Some(Rect { x: n * FRAME, y: 0, w: FRAME, h: FRAME }),
            ..BlitOptions::default()
        };

        let screen = window.surface();
        screen.fill(Color::new(22, 26, 40, 255));
        screen.rect(Rect { x: 0, y: 150, w: W, h: H - 150 }, Color::new(40, 60, 50, 255));
        let walking = BlitOptions { pivot: (8.0, 16.0), scale: (4.0, 4.0), flip_x: direction < 0.0, ..part };
        screen.blit_ex(&sheet, x, 150.0, &walking);
        let spinning = BlitOptions { pivot: (8.0, 8.0), scale: (3.0, 3.0), angle: time * 120.0, ..part };
        screen.blit_ex(&sheet, W as f32 - 60.0, 50.0, &spinning); // one spinning on the spot
        true
    })?;
    Ok(())
}
```

### Sheets and animations, without the arithmetic

Working out frame rectangles and frame numbers by hand gets old quickly. A `SpriteSheet` cuts a picture into
equal frames (`with_gaps` for a margin and spacing), and an `Animation` keeps track of which frame to show: give it
the frame numbers and how long each lasts, call `update(dt)` every frame, and draw `sheet.frame(anim.frame())`. It can
loop, play once and stop (`Playback::Once`, with `is_finished()` to tell you), or go back and forth
(`Playback::PingPong`), and each frame can have its own time:

```rust
use brightkiln::{Animation, BlitOptions, Color, Playback, SpriteSheet, Surface};

fn main() {
    let picture = Surface::new(64, 16); // the 4-frame walker from above, say
    let sheet = SpriteSheet::grid(picture.width(), picture.height(), 16, 16).expect("a frame fits");
    let all: Vec<u32> = (0..sheet.len()).collect();
    let mut walk = Animation::new(&all, 0.125, Playback::Loop).unwrap(); // every frame, eight a second
    let idle = Animation::with_times(&[(0, 1.5), (3, 0.1)], Playback::Loop).unwrap(); // still, with a quick blink
    let wave = Animation::new(&[1, 2, 3], 0.1, Playback::PingPong).unwrap(); // 1, 2, 3, 2, 1, 2, ...
    assert_eq!((idle.frame(), wave.frame()), (0, 1));

    let mut screen = Surface::new(100, 40);
    for _ in 0..25 { // 25 frames: about 0.42 seconds
        walk.update(1.0 / 60.0);
        screen.fill(Color::new(22, 26, 40, 255));
        let options = BlitOptions {
            area: sheet.frame(walk.frame()), // already an Option<Rect>
            pivot: (8.0, 16.0),
            scale: (2.0, 2.0),
            ..BlitOptions::default()
        };
        screen.blit_ex(&picture, 50.0, 36.0, &options);
    }
    assert_eq!(walk.frame(), 3); // 0.42 s at eight frames a second: the fourth frame
}
```

`Animation::new` returns `None` for no frames, or a time that is not above 0. The time is counted in whole
microseconds, so a game that feeds the same `dt`s always shows the same frames.

### Drawing into an image (GPU)

On the GPU, `canvas.to_image()` turns what a canvas shows into a `GpuImage` without leaving the GPU: draw a
mini-map, a fancy background or a whole scene once, then blit it scaled, turned or faded like any other image. In a
window, make the offscreen canvas on the window's context so its images can be drawn on the window:

```rust,no_run
use brightkiln::gpu::{Canvas, GpuDisplay};
use brightkiln::{BlitOptions, Color, RunEvent, BK_EV_QUIT};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut window = GpuDisplay::open(320, 200, "Render to texture")?;
    let mut radar = Canvas::new(window.context(), 64, 64)?; // an offscreen canvas the window can use
    let mut spin = 0.0;
    let mut failed = None;

    window.run(0, |window, event| {
        let RunEvent::Frame = event else {
            return !matches!(event, RunEvent::Input(e) if e.kind == BK_EV_QUIT);
        };
        spin += 3.0;
        radar.clear(Color::new(10, 40, 20, 255)); // draw the radar...
        radar.circle_outline(32, 32, 30, Color::new(60, 200, 90, 255));
        radar.fill_circle(44, 24, 3, Color::new(240, 220, 80, 255));
        let image = match radar.to_image() { // ...turn it into an image...
            Ok(image) => image,
            Err(e) => {
                failed = Some(e);
                return false;
            }
        };
        let centred = BlitOptions { pivot: (32.0, 32.0), ..BlitOptions::default() };
        let canvas = window.canvas();
        canvas.clear(Color::new(22, 26, 40, 255));
        canvas.blit_ex(&image, 90.0, 100.0, &BlitOptions { angle: spin, scale: (2.0, 2.0), ..centred }); // ...and use
        canvas.blit_ex(&image, 240.0, 100.0, &BlitOptions { scale: (1.5, 0.75), alpha: 160, ..centred }); // it twice
        true
    })?;
    match failed {
        Some(e) => Err(e.into()),
        None => Ok(()),
    }
}
```

`python/sprite_demo.py` is a larger version of all this, in a software or GPU window (`--gpu`).

## 12. Input actions

So far the games have asked about keys: "is the right arrow held?". That works until a player wants to use WASD, a
gamepad, or a key of their own choosing. **Actions** put a name between the game and the input: the game asks "how
far is `move` pushed?" and "was `jump` pressed?", and which keys, mouse buttons and pad controls count is a list of
bindings that can change while the game runs.

There are two kinds. A **button** action is down, pressed or released, like a key. An **axis** action has a value from
-1 to 1: from a stick, from a trigger, or from two keys (the first gives -1, the second +1). `load` reads actions and
their bindings from text, and `id` finds one by its name; look the ids up once, and the reads each frame are quick.
Here is the star catcher from chapter 8 again, steered by an axis that listens to the arrows, A and D, the left stick
and the d-pad:

```rust,no_run
use brightkiln::actions::Actions;
use brightkiln::gamepad::Gamepads;
use brightkiln::rng::Rng;
use brightkiln::{Color, Display, Font, Rect, RunEvent, BK_EV_QUIT};

const W: f32 = 640.0;
const H: f32 = 400.0;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut controls = Actions::new();
    controls.load(
        "axis move (deadzone 0.1) = keys left right, keys a d, pad left_x, pads dpad_left dpad_right
         button quit = key escape, pad back",
    )?;
    let steer = controls.id("move").ok_or("no action called move")?;
    let quit = controls.id("quit").ok_or("no action called quit")?;

    let mut window = Display::open(W as u32, H as u32, "Catch the stars (with actions)")?;
    let mut font = Font::builtin();
    let mut pads = Gamepads::new();
    let mut rng = Rng::new(1);
    let (mut paddle_x, paddle_w) = (W / 2.0, 90.0);
    let mut stars: Vec<(f32, f32, f32)> = Vec::new(); // x, y, speed
    let mut score = 0;

    window.run(60, |window, event| {
        if let RunEvent::Input(e) = event {
            controls.handle_event(&e); // every event: the actions keep what they use
            return e.kind != BK_EV_QUIT;
        }
        pads.update();
        while let Some(e) = pads.poll_event() { // and every gamepad event
            controls.handle_pad(&e);
        }
        controls.update(); // once a frame, after the events; the reads answer for this frame
        if controls.pressed(quit) {
            return false;
        }

        paddle_x += 9.0 * controls.value(steer); // keys give -1 or 1; a stick half-way gives about 0.5
        paddle_x = paddle_x.clamp(paddle_w / 2.0, W - paddle_w / 2.0);
        if rng.chance(0.04) {
            stars.push((rng.range(20.0, W - 20.0), -10.0, rng.range(2.0, 5.0)));
        }
        stars.retain_mut(|(x, y, speed)| {
            *y += *speed;
            let caught = *y > H - 42.0 && *y < H - 16.0 && (*x - paddle_x).abs() < paddle_w / 2.0 + 8.0;
            score += i32::from(caught);
            !caught && *y <= H + 10.0
        });

        let screen = window.surface();
        screen.fill(Color::new(16, 18, 28, 255));
        for &(x, y, _) in &stars {
            screen.circle(x as i32, y as i32, 7, Color::new(255, 220, 90, 255));
        }
        let paddle = Rect { x: (paddle_x - paddle_w / 2.0) as i32, y: H as i32 - 30, w: paddle_w as i32, h: 14 };
        screen.rect(paddle, Color::new(80, 200, 140, 255));
        font.draw(screen, &format!("score {score}"), 12, 10, 22.0, Color::new(255, 255, 255, 255));
        true
    })?;
    Ok(())
}
```

The pattern is the same in every loop and both kinds of window: give the actions every event, call `update()` once a
frame, then read. With the polling loop it looks like this (with a `GpuDisplay`, you draw on `window.canvas()`;
nothing else changes):

```rust,no_run
use brightkiln::actions::Actions;
use brightkiln::gamepad::Gamepads;
use brightkiln::{Color, Display, BK_EV_QUIT};
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut controls = Actions::new();
    controls.load(
        "axis move_x = keys left right, keys a d, pad left_x
         axis move_y = keys up down, keys w s, pad left_y
         button grow = key space, mouse left, pad south",
    )?;
    let id = |name: &str| controls.id(name).ok_or(format!("no action called {name}"));
    let (move_x, move_y, grow) = (id("move_x")?, id("move_y")?, id("grow")?);

    let mut window = Display::open(480, 320, "Actions in a polling loop")?;
    let mut pads = Gamepads::new();
    let (mut x, mut y) = (240.0, 160.0);
    loop {
        while let Some(e) = window.poll() {
            if e.kind == BK_EV_QUIT {
                return Ok(());
            }
            controls.handle_event(&e);
        }
        pads.update();
        while let Some(e) = pads.poll_event() {
            controls.handle_pad(&e);
        }
        controls.update();

        let (dx, dy) = controls.vector(move_x, move_y); // a direction, never longer than 1: diagonals are not faster
        x += 4.0 * dx;
        y += 4.0 * dy;
        if controls.pressed(grow) {
            println!("grow pressed"); // once per press, however long it is held
        }
        let radius = if controls.down(grow) { 30 } else { 18 };

        let screen = window.surface();
        screen.fill(Color::new(16, 18, 28, 255));
        screen.circle(x as i32, y as i32, radius, Color::new(240, 170, 60, 255));
        window.flip()?;
        std::thread::sleep(Duration::from_millis(16));
    }
}
```

`pressed` and `released` are true for exactly one frame per press and release, even for a tap shorter than a frame.
Losing the window focus releases every key, and a pad that is unplugged releases its controls, so nothing gets stuck.

Bindings can be made without text too: `let jump = controls.add_button("jump")?;` adds an action and gives its id, and
`controls.bind(jump, Binding::Key(BK_K_SPACE))?` binds it. A `Binding` is a small enum (`Key`, `Mouse`, `PadButton`,
`PadAxis`, `Keys`, ...); `"key space".parse()` reads one from text, and `to_string()` writes it.

### A controls screen

Players like to choose their own controls. The pieces a controls screen needs are all on `Actions` and `Binding`:

- `binding.label_for(kind)` shows a binding the way the player's pad prints it: "A" on an Xbox pad, "Cross" on a
  PlayStation pad. The kind is the connected pad's `PadInfo::kind`.
- `listen_for(action)` waits for the player to press something, on any device; `take_listened()` gives it as a binding.
  Whatever was used to pick the row is already held, so it is not heard; and the input heard fires nothing in the
  game, so binding Space to "jump" does not make the player jump.
- `conflicts(binding)` says which actions already use an input, so the screen can warn and move it.
- `save()` and `load(text)` keep the bindings in a file, as text a player could even edit.

This example plays the player's part with made-up input and a virtual pad, so it runs without a window; in a game
the events come from the loop as above.

```rust
use brightkiln::actions::{ActionId, Actions, Binding, RawInput};
use brightkiln::gamepad::{Gamepads, BK_PAD_AXIS_RIGHTX, BK_PAD_KIND_XBOX};
use brightkiln::keys::BK_K_F;

const DEFAULTS: &str = "
    axis move_x = keys left right, pad left_x
    button jump = key space, pad south
    button fire = key f, mouse left, pad right_shoulder
";

fn frame(controls: &mut Actions, pads: &mut Gamepads) {
    pads.update();
    while let Some(e) = pads.poll_event() {
        controls.handle_pad(&e);
    }
    controls.update();
}

fn labels(controls: &Actions, action: ActionId, kind: u32) -> Vec<String> {
    controls.bindings(action).iter().map(|b| b.label_for(kind)).collect()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut controls = Actions::new();
    controls.load(DEFAULTS)?;
    let mut pads = Gamepads::virtual_only();
    let player_pad = pads.add_virtual("the player's pad", BK_PAD_KIND_XBOX);
    frame(&mut controls, &mut pads);

    let kind = pads.info(pads.pads()[0]).map_or(0, |pad| pad.kind); // BK_PAD_KIND_XBOX
    for id in controls.ids() {
        println!("{:7} {}", controls.name(id).unwrap_or(""), labels(&controls, id, kind).join(", "));
    }
    let (move_x, jump) = (controls.id("move_x").unwrap(), controls.id("jump").unwrap());
    let fire = controls.id("fire").unwrap();

    // The player picks "jump" and presses F.
    controls.listen_for(jump)?;
    controls.handle(RawInput::Key { key: BK_K_F, down: true });
    controls.handle(RawInput::Key { key: BK_K_F, down: false });
    frame(&mut controls, &mut pads);
    let heard = controls.take_listened().expect("a key was pressed");
    assert_eq!(heard, Binding::Key(BK_K_F));
    assert!(!controls.pressed(fire)); // heard, and it fired nothing

    for other in controls.conflicts(heard) { // a real screen would ask; this one moves it
        if other != jump {
            println!("{} is used by {:?}", heard.label(), controls.name(other)); // F is used by Some("fire")
            controls.unbind(other, heard);
        }
    }
    controls.bind(jump, heard)?;
    assert_eq!(labels(&controls, jump, kind), ["Space", "A", "F"]);

    // Listening for an axis action hears a stick as the whole axis.
    controls.listen_for(move_x)?;
    pads.virtual_axis(player_pad, BK_PAD_AXIS_RIGHTX, 0.8)?;
    frame(&mut controls, &mut pads);
    let stick = controls.take_listened().expect("a stick was pushed"); // "pad right_x"
    controls.clear_bindings(move_x);
    controls.bind(move_x, stick)?;
    assert_eq!(labels(&controls, move_x, kind), ["Right Stick X"]);

    // Keep the player's choice, and load it next time.
    let file = std::env::temp_dir().join("brightkiln_controls.txt");
    std::fs::write(&file, controls.save())?;
    let mut next_time = Actions::new();
    next_time.load(DEFAULTS)?;
    next_time.load(&std::fs::read_to_string(&file)?)?;
    assert_eq!(next_time.bindings(jump), controls.bindings(jump)); // the ids follow the order of the text

    if let Err(e) = next_time.load("button jump = key spcae") { // a typo in a hand-edited file
        println!("{e}"); // names the line; nothing changed
    }
    assert_eq!(next_time.bindings(jump), controls.bindings(jump));
    Ok(())
}
```

`unbind` removes one binding exactly as given. When the clash is part of a binding (one key of a pair such as
`keys a d`, or half of a stick), find the one that `overlaps` it among `bindings(id)` and remove that.
`python/actions_demo.py` is a complete controls screen: it rebinds with the keyboard, the mouse or a pad, takes an axis
as a stick or as two keys or buttons, asks what to do about a clash, saves, loads and resets to the defaults. The
[reference](reference.md#bindings-text) has the bindings text in full.

### Two players, and shortcuts

For two players on one screen, give each their own set of actions and limit it to their pad. Feed both sets every
event: each reads only its own pad (and the keyboard and mouse, so you can also give one player the keyboard and not
the other).

```rust
use brightkiln::actions::Actions;
use brightkiln::gamepad::{Gamepads, BK_PAD_BUTTON_SOUTH, BK_PAD_EV_ADDED, BK_PAD_KIND_XBOX};

const CONTROLS: &str = "button jump = pad south; axis move_x = pad left_x, pads dpad_left dpad_right";

fn frame(players: &mut [Actions; 2], pads: &mut Gamepads) {
    pads.update();
    while let Some(e) = pads.poll_event() {
        if e.kind == BK_PAD_EV_ADDED {
            // "Press a button to join" is friendlier; here each new pad goes to the first player without one.
            if let Some(p) = players.iter_mut().find(|p| p.pad().is_none() || p.pad_lost()) {
                p.set_pad(Some(e.pad));
            }
        }
        for p in players.iter_mut() {
            p.handle_pad(&e);
        }
    }
    for p in players {
        p.update();
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut pads = Gamepads::virtual_only(); // a real game: Gamepads::new()
    let mut players = [Actions::new(), Actions::new()];
    for p in &mut players {
        p.load(CONTROLS)?;
    }
    let jump = players[0].id("jump").unwrap(); // the same id in both: they loaded the same text
    let _first = pads.add_virtual("one", BK_PAD_KIND_XBOX); // stand-ins for two real pads
    let second = pads.add_virtual("two", BK_PAD_KIND_XBOX);

    frame(&mut players, &mut pads);
    pads.virtual_button(second, BK_PAD_BUTTON_SOUTH, true)?;
    frame(&mut players, &mut pads);
    assert_eq!([players[0].pressed(jump), players[1].pressed(jump)], [false, true]);

    pads.remove_virtual(second)?; // player 2's pad goes away
    frame(&mut players, &mut pads);
    assert!(players[1].pad_lost()); // show "reconnect", and assign the next pad that joins
    Ok(())
}
```

A set with no pad (the default) reads every pad, as before. A pad that comes back has a new id, which is why the
code above hands it out again.

**Shortcuts** such as Ctrl+S are chords: `key ctrl+s`. When the player presses Ctrl+S, the chord wins over a plain
`key s` bound in the same set, so "save" does not also walk backwards; a plain key with no chord on it still fires with
modifiers held, so Shift to run and W to walk work together. `listen` hears chords too, and `label` shows them as
"Ctrl+S".

```rust
use brightkiln::actions::{Actions, Binding, Mods, RawInput};
use brightkiln::keys::{BK_K_LCTRL, BK_K_S};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut editor = Actions::new();
    editor.load("button back = key s; button save = key ctrl+s; button run = key lshift")?;
    let (back, save) = (editor.id("back").unwrap(), editor.id("save").unwrap());
    editor.handle(RawInput::Key { key: BK_K_LCTRL, down: true });
    editor.handle(RawInput::Key { key: BK_K_S, down: true });
    editor.update();
    assert!(editor.pressed(save) && !editor.down(back));

    let chord: Binding = "key ctrl+s".parse()?;
    assert_eq!(chord, Binding::KeyChord(Mods::CTRL, BK_K_S));
    println!("{}", chord.label()); // Ctrl+S
    Ok(())
}
```

## 13. Collision

The games so far have kept things apart with a few comparisons: "is the star below the paddle and within its width?".
That stops working once there are slopes, round things and walls everywhere. `brightkiln::collide` answers the
questions a game asks of its shapes: do these two overlap, and how; what does this ray meet first; where does this
moving shape first touch something; and, for a character, how far can it move, and does it end up on the floor?

### Shapes and contacts

A `Shape` is one of four kinds: `Shape::rect(x, y, w, h)`, `Shape::circle(centre, radius)`, `Shape::polygon(&points)?`
(convex, 3 to 8 points) and `Shape::segment(a, b)` (a line with no thickness). Coordinates are the screen's, with y
down, and points are `Vec2`s: two `f32`s that add, subtract and multiply as you would expect. A shape is a small `Copy`
value, and `translated` gives a moved copy.

`collide(&a, &b)` returns `None` when the shapes are apart, or a `Contact`: the `normal`, a unit vector pointing from
`a` toward `b`; the `depth`, how far to move `b` along the normal (or `a` against it) to separate them; and the
`points()` where they meet. Every shape includes its edge, so shapes that only touch overlap with depth 0.

```rust
use brightkiln::collide::{collide, overlaps, Polygon, Shape, Vec2};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let wall = Shape::rect(100.0, 100.0, 50.0, 50.0);
    let ball = Shape::circle(Vec2::new(160.0, 125.0), 15.0); // its left edge at x = 145, inside the wall's at 150
    let hit = collide(&wall, &ball).expect("they overlap");
    println!("{:?} {}", hit.normal, hit.depth); // (1, 0) and 5: push the ball 5 pixels right to separate them
    assert!(hit.normal == Vec2::new(1.0, 0.0) && (hit.depth - 5.0).abs() < 1e-4);

    let ball = ball.translated(hit.normal * hit.depth); // now they only touch
    assert!(overlaps(&wall, &ball) && collide(&wall, &ball).unwrap().depth == 0.0);
    assert!(!overlaps(&wall, &ball.translated(Vec2::new(0.5, 0.0))));

    // turned 30 degrees clockwise, and a hexagon
    let roof = Polygon::rotated_rect(Vec2::new(300.0, 100.0), Vec2::new(120.0, 20.0), 30.0)?;
    let gem = Polygon::regular(Vec2::new(300.0, 300.0), 20.0, 6, 0.0)?;
    println!("{:?} {:?}", roof.points(), Shape::Polygon(gem).aabb());
    Ok(())
}
```

### Rays

`shape.raycast(from, to)` follows the segment from `from` to `to` and returns the first `RayHit`: `t` (0 at `from`, 1
at `to`), the `point` and the surface's `normal`, facing back toward the start. Line of sight, a laser, or "what is
under the mouse" are rays.

```rust
use brightkiln::collide::{Shape, Vec2};

fn main() {
    let wall = Shape::rect(200.0, 0.0, 20.0, 400.0);
    let start = Vec2::new(0.0, 100.0);
    let hit = wall.raycast(start, Vec2::new(400.0, 100.0)).expect("the wall is in the way");
    assert_eq!((hit.point, hit.normal, hit.t), (Vec2::new(200.0, 100.0), Vec2::new(-1.0, 0.0), 0.5));
    assert!(wall.raycast(start, Vec2::new(150.0, 100.0)).is_none()); // stops short
}
```

### A world of shapes: the grid

A game has many shapes, and testing every one against every other gets slow. A `SpatialGrid` files each shape
under the square cells it covers, so a question only looks at the shapes nearby. `insert` returns a `ShapeId` (a number
from 1 up, never reused) and keeps a `u64` of yours with the shape, here what kind of thing it is. Every list comes
back sorted by id, so the same world always gives the same answers.

```rust
use brightkiln::collide::{Aabb, Shape, SpatialGrid, Vec2};

const WALL: u64 = 1;
const COIN: u64 = 2;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut world = SpatialGrid::new(64.0)?; // cells about the size of a typical shape work well
    let floor = world.insert(Shape::rect(0.0, 400.0, 640.0, 40.0), WALL)?;
    let mut coins = Vec::new();
    for x in [100.0, 200.0, 300.0] {
        coins.push(world.insert(Shape::circle(Vec2::new(x, 380.0), 8.0), COIN)?);
    }

    assert_eq!(world.query_point(Vec2::new(200.0, 380.0)), [coins[1]]); // the shapes holding a point
    assert_eq!(world.query_aabb(&Aabb::new(90.0, 370.0, 120.0, 20.0)), coins[..2]); // whose boxes overlap a rectangle
    assert!(world.pairs().is_empty()); // no two shapes overlap

    let hand = Shape::circle(Vec2::new(205.0, 385.0), 10.0);
    for id in world.query_shape(&hand) {
        if world.user_data(id) == Some(COIN) {
            world.remove(id); // picked up
        }
    }
    let left: Vec<_> = world.iter().map(|(id, _)| id).collect();
    assert_eq!(left, [floor, coins[0], coins[2]]);
    let (first, _) = world.raycast(Vec2::new(0.0, 380.0), Vec2::new(640.0, 380.0)).expect("coins are in the way");
    assert_eq!(first, coins[0]); // the first shape along the ray, with its RayHit
    Ok(())
}
```

### Moving a character: move-and-slide

To move a player, don't just add the velocity to its position and then fix overlaps: a fast player would go through
a thin wall. `world.move_and_slide_with(&shape, motion, &options, &filter)` sweeps the shape along `motion`, stops it a
hair (the `skin`, 0.01 pixel) short of whatever it meets, and slides it along that surface for the rest of the way, the
way a player slides along a wall or walks up a gentle slope. It returns a `SlideResult`: `delta`, how far the shape
went (move your shape by it), the `hits`, and whether one of them was floor, wall or ceiling. A hit is floor when its
normal is within 45 degrees (`floor_max_angle` in the `SlideOptions`) of up, ceiling when it is within that of down, and
wall otherwise.

The grid is not changed: the player's own shape is in the grid too (so bullets and rays can hit it), so move it
yourself, and slide with `QueryFilter::new().ignoring(player)` so the player does not collide with itself. Last,
`result.clip(velocity)` takes out the part of the velocity pushing into what was hit: standing builds up no falling
speed, and a ceiling stops a jump.

```rust,no_run
use brightkiln::collide::{QueryFilter, Shape, SlideOptions, SpatialGrid, Vec2};
use brightkiln::keys::{BK_K_A, BK_K_D, BK_K_LEFT, BK_K_RIGHT, BK_K_SPACE};
use brightkiln::{Color, Display, Rect, RunEvent, BK_EV_QUIT};

const W: f32 = 640.0;
const H: f32 = 400.0;
const DT: f32 = 1.0 / 60.0;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut window = Display::open(W as u32, H as u32, "Move and slide")?;
    let mut world = SpatialGrid::new(64.0)?;
    let slope = [(150.0, 360.0), (290.0, 280.0), (330.0, 280.0), (330.0, 360.0)].map(Vec2::from); // 30 degrees
    for shape in [
        Shape::rect(0.0, 360.0, W, 40.0),
        Shape::rect(0.0, 0.0, 20.0, 360.0),
        Shape::rect(W - 20.0, 0.0, 20.0, 360.0),
        Shape::rect(380.0, 300.0, 120.0, 20.0), // a ledge
        Shape::polygon(&slope)?,
    ] {
        world.insert(shape, 0)?;
    }
    let player = world.insert(Shape::rect(60.0, 200.0, 24.0, 36.0), 0)?;
    let (mut velocity, mut on_floor) = (Vec2::ZERO, false);

    window.run(60, |window, event| {
        let RunEvent::Frame = event else {
            return !matches!(event, RunEvent::Input(e) if e.kind == BK_EV_QUIT);
        };
        let held = |a, b| f32::from(u8::from(window.key_down(a) || window.key_down(b)));
        velocity.x = 220.0 * (held(BK_K_RIGHT, BK_K_D) - held(BK_K_LEFT, BK_K_A));
        if on_floor && window.key_down(BK_K_SPACE) {
            velocity.y = -520.0; // jump
        }
        velocity.y = (velocity.y + 1400.0 * DT).min(800.0); // gravity, with a top speed
        let shape = *world.get(player).expect("the player is never removed");
        let filter = QueryFilter::new().ignoring(player);
        let slide = world.move_and_slide_with(&shape, velocity * DT, &SlideOptions::default(), &filter);
        world.translate(player, slide.delta);
        velocity = slide.clip(velocity);
        on_floor = slide.on_floor;

        let screen = window.surface();
        screen.fill(Color::new(16, 18, 28, 255));
        let level = Color::new(60, 70, 100, 255);
        for (id, shape) in world.iter() {
            match shape {
                Shape::Polygon(p) => {
                    let points: Vec<_> = p.points().iter().map(|p| (p.x as i32, p.y as i32)).collect();
                    screen.polygon(&points, level);
                }
                other => {
                    let b = other.aabb();
                    let r = Rect { x: b.min.x as i32, y: b.min.y as i32, w: b.width() as i32, h: b.height() as i32 };
                    screen.rect(r, if id == player { Color::new(240, 170, 60, 255) } else { level });
                }
            }
        }
        for hit in &slide.hits { // where the player touched, and the surface normal there
            let (from, to) = (hit.point, hit.point + hit.normal * 20.0);
            screen.line(from.x as i32, from.y as i32, to.x as i32, to.y as i32, Color::new(120, 230, 140, 255));
        }
        true
    })?;
    Ok(())
}
```

Two things this small version leaves out, which `python/collide_demo.py` shows. Standing on a slope, gravity pulls
the player a little into it each frame and the slide turns that into creeping down the slope; the demo keeps a
standing player on the ground with a short cast straight down instead of gravity. And a slide turns walking into a
too-steep slope into climbing it slowly; the demo walks with a plain cast there, which just stops.

Seen from above, there is no gravity, no floor and no ceiling: move in any direction and slide along whatever is in
the way, and treat every hit as a wall (the floor flags then mean nothing). This is all a top-down game needs:

```rust
use brightkiln::collide::{QueryFilter, Shape, SlideOptions, SpatialGrid, Vec2};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut room = SpatialGrid::new(64.0)?;
    room.insert(Shape::rect(100.0, 0.0, 20.0, 300.0), 0)?; // a wall
    room.insert(Shape::circle(Vec2::new(60.0, 200.0), 20.0), 0)?; // a pillar
    let mut player = Shape::circle(Vec2::new(80.0, 50.0), 10.0);
    let step = Vec2::new(200.0, 200.0) / 60.0; // right and down at 200 pixels a second
    for _ in 0..60 { // for one second
        let slide = room.move_and_slide_with(&player, step, &SlideOptions::default(), &QueryFilter::new());
        player = player.translated(slide.delta);
    }
    let at = player.center();
    assert!(at.x > 89.9 && at.x < 90.0 && at.y > 100.0); // stopped by the wall, slid down along it
    assert!(room.query_shape(&player).is_empty()); // and never ends up inside anything
    Ok(())
}
```

### Fast things: swept casts

A bullet that moves 15 pixels a frame jumps over a 10 pixel wall if you only test where it is each frame. Ask where
it first touches something along the way instead: `world.cast(&shape, motion)` returns the id and `CastHit` of the first
shape it meets, with `t` the fraction of the motion it got through (or `None`).

```rust
use brightkiln::collide::{Shape, SpatialGrid, Vec2};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut world = SpatialGrid::new(64.0)?;
    let thin = world.insert(Shape::rect(100.0, 0.0, 4.0, 200.0), 0)?;
    let mut bullet = Shape::circle(Vec2::new(50.0, 100.0), 3.0);
    let step = Vec2::new(900.0 / 60.0, 0.0); // 15 pixels a frame
    let mut found = None;
    for frame in 0..10 {
        found = world.cast(&bullet, step);
        if let Some((id, hit)) = found {
            println!("frame {frame}: hit {} at {:?}", id.get(), hit.point); // frame 3: hit 1 at (100, 100)
            break;
        }
        bullet = bullet.translated(step);
    }
    let (id, hit) = found.expect("it does not slip through");
    assert!(id == thin && hit.normal == Vec2::new(-1.0, 0.0));
    Ok(())
}
```

### Layers and masks: who meets whom

Bullets should fly through coins, and ghosts through walls. Every shape is on one or more layers (a bit set, at first
`DEFAULT_LAYER`, which is 1) and has a mask of the layers it meets (at first `ALL_LAYERS`). Two shapes meet only if
each one's mask holds a layer of the other: `a.mask & b.layer` and `b.mask & a.layer` are both nonzero. That decides
`pairs()` and `contacts()`. Queries, casts and slides with a `QueryFilter` (their names end in `_with`) take a mask too:
only shapes on a layer in it are looked at, and the ignored shape's own mask applies as well, so a moving shape that
ignores itself sees only what it meets.

```rust
use brightkiln::collide::{QueryFilter, Shape, SpatialGrid, Vec2, ALL_LAYERS};

const WALLS: u32 = 1; // one bit each
const PLAYER: u32 = 2;
const COINS: u32 = 4;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut world = SpatialGrid::new(64.0)?;
    let wall = world.insert(Shape::rect(300.0, 0.0, 20.0, 400.0), 0)?;
    let coin = world.insert(Shape::circle(Vec2::new(200.0, 100.0), 8.0), 0)?;
    world.set_layers(wall, WALLS, ALL_LAYERS);
    world.set_layers(coin, COINS, PLAYER); // coins only notice the player

    let bullet = Shape::circle(Vec2::new(50.0, 100.0), 3.0);
    let motion = Vec2::new(400.0, 0.0);
    let sees_walls = QueryFilter::new().with_mask(WALLS); // not coins
    assert_eq!(world.cast_with(&bullet, motion, &sees_walls).map(|(id, _)| id), Some(wall));
    assert_eq!(world.cast(&bullet, motion).map(|(id, _)| id), Some(coin)); // without the mask, the coin is first
    Ok(())
}
```

### Rigid bodies: the World

So far, nothing moved unless you moved it. A `World` adds bodies that move themselves: crates that fall and stack,
balls that bounce, things that get knocked about. It is a grid with physics on top (`world.grid()` is that grid, for
queries, casts and slides), stepped at a fixed rate, and each body is one of three kinds:

- `BodyKind::Static`: level geometry. It never moves.
- `BodyKind::Kinematic`: moves only by the velocity you give it, pushes dynamic bodies and is never pushed back. Moving
  platforms and characters are kinematic.
- `BodyKind::Dynamic`: falls with gravity, bounces, rubs, and is pushed by everything else.

`world.add(&def)` takes a `BodyDef` and returns the body's id, which every other call takes: `position` (the shape's
centre), `velocity`, `shape`, `mass`, `material` and their setters. `BodyDef::new(kind, shape)` has the defaults; its
fields set the `restitution` (bounciness, 0 to 1), `friction` (0 for ice), `gravity_scale`, `sensor`, layers and
`user_data` (a number of yours). Getters return an `Option`, `None` for a body that is gone. Bodies do not rotate: a
crate stays upright.

```rust
use brightkiln::collide::{BodyDef, BodyKind, Shape, Vec2, World};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut world = World::new(64.0)?; // gravity (0, 980) by default: down the screen
    world.add(&BodyDef::new(BodyKind::Static, Shape::rect(0.0, 400.0, 640.0, 40.0)))?; // the floor, its top at y = 400
    let square = Shape::rect(100.0, 300.0, 40.0, 40.0);
    let crate_ = world.add(&BodyDef { friction: 0.6, ..BodyDef::new(BodyKind::Dynamic, square) })?;
    let round = Shape::circle(Vec2::new(300.0, 100.0), 15.0);
    let ball = world.add(&BodyDef { restitution: 0.7, ..BodyDef::new(BodyKind::Dynamic, round) })?;
    let mass = world.mass(crate_).unwrap();
    println!("{mass} {:?}", world.mass(ball)); // 1600 and 706.85...: area times density (1)

    let mut bounced = false;
    for _ in 0..300 { // five seconds at 60 frames a second
        world.step(1.0 / 60.0);
        bounced |= world.velocity(ball).unwrap().y < 0.0;
    }
    assert!(bounced);
    assert!((world.position(crate_).unwrap().y - 380.0).abs() < 0.5); // resting on the floor
    assert!((world.position(ball).unwrap().y - 385.0).abs() < 0.5); // bounced, then settled
    world.apply_impulse(crate_, Vec2::new(mass * 300.0, 0.0)); // a kick: 300 pixels a second to the right
    world.step(1.0 / 60.0);
    assert!(world.velocity(crate_).unwrap().x > 250.0); // friction already slowing it
    Ok(())
}
```

#### Stepping

`world.step(dt)` takes the frame's time and runs as many fixed steps (1/60 s by default) as that adds up to, saving
the rest for the next frame, so the physics behaves the same at any frame rate. It runs at most `max_substeps` (8) in
one call and drops the time beyond that, so a long stall does not freeze the game while it catches up. `world.alpha()`
says how far the saved-up time is into the next step; to draw smoothly when the frame rate and step rate differ, draw
each body at `previous + (current - previous) * alpha`. A game that already runs its own fixed step, as the collision
demo does, calls `world.step_once()` once per tick instead.

`apply_impulse` changes a dynamic body's velocity at once (a hit, a jump); `apply_force` pushes through the steps of the
next `step` (wind, a thruster: call it every frame). The same calls in the same order give the same world, bit for
bit, on the same machine.

#### Contacts, sensors and events

`world.contacts()` lists what touched in the last fixed step: `BodyContact`s with the two bodies, the `Contact` (its
normal points from `a` to `b`, so a floor `a` under a crate `b` gives `(0, -1)`), and the impulses the solver used,
large for a landing. `world.events()` lists what started and stopped touching: a `ContactEvent` has `a`, `b` and
`begin`. A sensor body is reported like any other and pushes nothing, which makes pickups, triggers and damage zones.

```rust
use brightkiln::collide::{BodyDef, BodyKind, Shape, Vec2, World};

const PLAYER: u32 = 2;
const COINS: u32 = 4;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut world = World::new(64.0)?;
    world.set_gravity(Vec2::ZERO); // seen from above: nothing falls
    let disc = Shape::circle(Vec2::new(200.0, 100.0), 8.0);
    let coin = BodyDef { sensor: true, layer: COINS, mask: PLAYER, ..BodyDef::new(BodyKind::Static, disc) };
    let coin = world.add(&coin)?;
    let body = Shape::circle(Vec2::new(100.0, 100.0), 12.0);
    let hero = BodyDef { velocity: Vec2::new(240.0, 0.0), layer: PLAYER, ..BodyDef::new(BodyKind::Kinematic, body) };
    let hero = world.add(&hero)?;

    let mut coins = 0;
    for _ in 0..60 {
        world.step(1.0 / 60.0);
        if world.events().iter().any(|e| e.begin && (e.a == coin || e.b == coin)) {
            coins += 1;
            world.remove(coin); // collected
        }
    }
    assert!(coins == 1 && !world.contains(coin));
    assert!(world.position(hero).unwrap().x > 330.0); // the sensor never slowed the hero down
    Ok(())
}
```

`world.remove(id)` reports no end event for the contacts the body had: you removed it, so you already know.

#### A character in a world

A character should not be a dynamic body: it would be shoved by every crate and bounce off slopes. Make it kinematic
and slide its shape through `world.grid()`, exactly like the slide in the section above, with a filter that ignores
the body itself and a mask of the layers that stop it. The slide does not move the body. Set its position yourself
and, for the step, give it the velocity of that move so the solver sees it coming and pushes the crates it walks into.
Leave the crates out of the slide's mask and the character walks through them, shoving them along.

```rust
use brightkiln::collide::{BodyDef, BodyKind, QueryFilter, Shape, SlideOptions, Vec2, World};

const LEVEL: u32 = 1;
const HERO: u32 = 2;
const CRATES: u32 = 4;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut world = World::new(64.0)?;
    let mut add = |kind, shape, layer| world.add(&BodyDef { layer, ..BodyDef::new(kind, shape) });
    add(BodyKind::Static, Shape::rect(0.0, 400.0, 640.0, 40.0), LEVEL)?;
    let hero = add(BodyKind::Kinematic, Shape::rect(100.0, 364.0, 24.0, 36.0), HERO)?;
    let pushed = add(BodyKind::Dynamic, Shape::rect(160.0, 370.0, 30.0, 30.0), CRATES)?;

    let step = world.fixed_step();
    let filter = QueryFilter::new().ignoring(hero).with_mask(LEVEL); // the floor and walls stop it; crates do not
    for _ in 0..60 { // walk right for a second
        let shape = *world.shape(hero).unwrap();
        let motion = Vec2::new(200.0 * step, 0.0);
        let slide = world.grid().move_and_slide_with(&shape, motion, &SlideOptions::default(), &filter);
        let start = shape.center();
        world.set_velocity(hero, slide.delta / step); // the step moves it by exactly that much
        world.step_once();
        world.set_position(hero, start + slide.delta); // and put it exactly where the slide said
    }
    let at = world.position(hero).unwrap().x;
    assert!(at > 300.0); // walked on through
    assert!(world.position(pushed).unwrap().x > at + 20.0); // with the crate shoved along in front
    Ok(())
}
```

The collision demo does this for its platformer and its top-down room, and adds a moving platform (kinematic too),
coins (sensors) and bullets whose cast mask leaves out the coins and the player.

### Pitfalls

- y grows downwards, so up is `(0, -1)` and a floor's normal points up the screen: `(0, -1)`.
- A contact's normal points from the first shape to the second: `collide(&a, &b)` gives the way to push `b` out.
- Slide and cast with a filter that ignores the moving shape's own id, or it hits itself and goes nowhere.
- `move_and_slide_with` does not move anything in the grid: translate the shape by `delta` yourself.
- Ids are never reused, even after `clear()`: an old id never names a new shape, so a stale id just answers `None` (or
  `false`, from the setters: they say whether they did anything).
- Shapes that only touch overlap with depth 0; the slide keeps a 0.01 pixel skin, so a player standing on the floor
  does not overlap it.
- Layers are bits: give each kind of thing its own (1, 2, 4, 8, ...) and combine them with `|`. Both masks must agree
  for two shapes to meet.
- A `World`'s bodies do not rotate, and a dynamic body needs an area (or a mass): a dynamic segment without a mass is
  refused.
- `World::step` drops the time beyond `max_substeps` steps, so after a stall things do not jump far ahead.
- A static body never moves by itself: `set_velocity` on one returns `false`. Use a kinematic body for anything that
  moves on a path.
- Teleporting a body with `set_position` keeps its velocity; set that to zero too if it should arrive still.
- Pairs of static bodies are never reported in `World::contacts()`: level pieces that overlap are fine.

`python3 python/collide_demo.py` puts all of this together: a platformer and a top-down room (Tab switches; F1 shows
the grid cells, outlines, contacts and normals). B drops crates and balls into the world, coins are sensors, and the
player is a kinematic body moved with move-and-slide that pushes the crates it walks into.

## 14. Camera and tilemaps

So far the screen has been the world: a point at (100, 50) was drawn at pixel (100, 50). A level bigger than the
window needs a camera to decide which part of the world shows, and a grid of tiles to build the level from.

### The camera

A `Camera2D` draws into a screen rectangle, its `viewport`. It shows world point `center` at the viewport's middle,
`zoom` screen pixels per world unit. `world_to_screen` and `screen_to_world` convert, and `visible_world` is the part of
the world on screen now. A new camera shows world point (width / 2, height / 2) at the middle, so the world and the
viewport agree until it moves. Its setters return a `Result`, since a NaN or a zoom of 0 is refused.

```rust
use brightkiln::collide::Vec2;
use brightkiln::{Camera2D, Rect};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    // a 320 x 180 view, 40 pixels down the screen
    let mut cam = Camera2D::new(Rect { x: 0, y: 40, w: 320, h: 180 })?;
    cam.set_center(Vec2::new(1000.0, 300.0))?; // look at this world point
    assert_eq!(cam.world_to_screen(Vec2::new(1000.0, 300.0)), Vec2::new(160.0, 130.0)); // the viewport's middle
    cam.set_zoom(2.0)?; // twice as big: the view shows half as much
    let seen = cam.visible_world();
    assert_eq!((seen.width(), seen.height()), (160.0, 90.0));
    cam.scroll(Vec2::new(10.0, 0.0))?; // ten world units to the right
    assert_eq!(cam.screen_to_world(Vec2::new(160.0, 130.0)), Vec2::new(1010.0, 300.0));
    Ok(())
}
```

Set the target's clip to `cam.viewport()` before drawing through the camera, so nothing spills outside it.

### Bounds and pixel snapping

`set_bounds` keeps the view inside a world rectangle, usually the level's. On an axis where the level is smaller than
the view, the view is centred on it instead. Pixel snapping (on by default) rounds the drawing `origin`, the screen
point that world (0, 0) lands on, to whole pixels, so scrolling pixel art moves by whole pixels and does not shimmer.
Snapping never shows anything outside the bounds.

```rust
use brightkiln::collide::{Aabb, Vec2};
use brightkiln::{Camera2D, Rect};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 320, h: 180 })?;
    cam.set_bounds(Some(Aabb::new(0.0, 0.0, 2000.0, 120.0)))?; // a long, low level
    cam.set_center(Vec2::new(-500.0, 0.0))?; // asks for too far left and up
    assert_eq!(cam.center(), Vec2::new(160.0, 60.0)); // left edge on the level; centred up and down (it is shorter)
    cam.set_center(Vec2::new(400.3, 60.0))?;
    assert_eq!(cam.origin(), Vec2::new(-240.0, 30.0)); // snapped: 160 - 400.3 is -240.3, rounded
    cam.set_pixel_snap(false);
    assert!((cam.origin().x + 240.3).abs() < 1e-3);
    Ok(())
}
```

### Following

`follow(point)` tells the camera where the player is, and `update(dt)` moves it. Call both every step. With a dead
zone, the player can move around the middle of the view without the camera moving at all; the camera moves only when
the player pushes past the zone's edge. With a follow speed, it catches up smoothly instead of at once: each update
moves it `follow_speed * dt` of the way, never past the target. A dead zone a little narrower than the jump height
keeps the view still while the player hops on the spot.

```rust
use brightkiln::collide::Vec2;
use brightkiln::{Camera2D, Rect};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 320, h: 180 })?;
    cam.set_center(Vec2::ZERO)?;
    cam.set_dead_zone(Vec2::new(64.0, 32.0))?; // 32 either side, 16 above and below
    cam.set_follow_speed(10.0)?;
    let mut player = Vec2::ZERO;
    for _ in 0..60 { // run right at 2 units a step for a second
        player.x += 2.0;
        cam.follow(player)?;
        cam.update(1.0 / 60.0);
    }
    let lag = player.x - cam.center().x;
    assert!(lag > 32.0 && lag < 45.0); // past the dead zone's edge, catching up
    for _ in 0..120 { // stand still: it settles on the edge
        cam.follow(player)?;
        cam.update(1.0 / 60.0);
    }
    assert!((player.x - cam.center().x - 32.0).abs() < 0.01);
    Ok(())
}
```

### Zoom

`zoom_about(screen_point, zoom)` changes the zoom while keeping the world point under `screen_point` where it is:
pass the mouse position for wheel zoom, the way maps do. Plain `set_zoom` keeps the centre instead. Zooms are held
between 1/1024 and 1024. With bounds, the view can't zoom out past the level, so the bounds win over the point when
they disagree.

```rust
use brightkiln::collide::Vec2;
use brightkiln::{Camera2D, Rect};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 400, h: 300 })?;
    let mouse = Vec2::new(50.0, 40.0);
    let under = cam.screen_to_world(mouse);
    cam.zoom_about(mouse, 3.0)?;
    assert!(cam.screen_to_world(mouse) == under && cam.zoom() == 3.0);
    Ok(())
}
```

### Shake

`shake(amplitude, duration, frequency)` wobbles the view by up to `amplitude` pixels for `duration` seconds, `frequency`
times a second (20 suits a thump). It fades with the square of the time left, so it starts with a jolt and dies away.
It comes from seeded noise, not the clock: call `set_shake_seed`, and the same calls give the same shake every run,
which keeps replays and tests honest. A weaker shake than the one running is ignored, so a small bump can't cut short a
big one. `shake_offset` is the wobble now; `origin` and everything drawn through the camera include it.

```rust
use brightkiln::collide::Vec2;
use brightkiln::{Camera2D, CameraError, Rect};

fn shaken(seed: u32) -> Result<(Vec2, bool), CameraError> {
    let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 320, h: 180 })?;
    cam.set_shake_seed(seed);
    cam.shake(8.0, 0.4, 20.0)?; // a hard landing
    cam.update(0.1);
    Ok((cam.shake_offset(), cam.is_shaking()))
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (offset, shaking) = shaken(42)?;
    assert!(shaking && offset.x.abs().max(offset.y.abs()) <= 8.0);
    assert_eq!(shaken(42)?, (offset, shaking)); // the same seed, the same shake
    Ok(())
}
```

### Sprites through the camera

`place(image_size, pos, &options)` works out how to draw an image at a world point: it returns the `x`, `y` and options
for `blit_ex`, with the pivot on `pos` and the zoom multiplied into the scale. It returns `None` when no part of the
image can show, so off-screen sprites cost nothing.

```rust
use brightkiln::collide::Vec2;
use brightkiln::{BlitOptions, Camera2D, Color, Rect, Surface};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut coin = Surface::new(12, 12);
    coin.circle(6, 6, 6, Color::new(255, 210, 60, 255));
    let mut screen = Surface::new(320, 180);
    let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 320, h: 180 })?;
    cam.set_zoom(2.0)?;
    screen.set_clip(Some(cam.viewport()));

    let centred = BlitOptions { pivot: (6.0, 6.0), ..BlitOptions::default() };
    let mut drawn = 0;
    for pos in [(150.0, 80.0), (170.0, 95.0), (5000.0, 80.0)] {
        if let Some((x, y, options)) = cam.place((coin.width(), coin.height()), Vec2::from(pos), &centred) {
            screen.blit_ex(&coin, x, y, &options);
            drawn += 1;
        }
    }
    assert_eq!(drawn, 2); // the far coin was skipped
    Ok(())
}
```

### Tiles and tile ids

A `TileLayer` is a grid of tile ids: `TileLayer::new(width, height, tile_w, tile_h)` makes an empty one, and `get`,
`set`, `fill_rect` and `clear` change the cells. Id 0 is an empty cell, and id n shows frame n - 1 of the tile set.
Three high bits turn the tile without needing more frames: `BK_TILE_FLIP_X` mirrors it left to right, `BK_TILE_FLIP_Y`
top to bottom, and `BK_TILE_DIAG` mirrors it across its main diagonal (before the flips).
`tile_id(frame, flip_x, flip_y, diag)` builds an id (`None` if the frame number is too big for one) and
`tile_frame(id)` reads the frame back. The quarter turns combine `BK_TILE_DIAG` with a flip:

| Tile | Flags |
|---|---|
| a quarter turn clockwise | `BK_TILE_DIAG \| BK_TILE_FLIP_X` |
| a half turn | `BK_TILE_FLIP_X \| BK_TILE_FLIP_Y` |
| a quarter turn anticlockwise | `BK_TILE_DIAG \| BK_TILE_FLIP_Y` |

So one grass tile with grass on top makes floors (as it is), ceilings (`BK_TILE_FLIP_Y`) and walls facing either way
(the quarter turns).

```rust
use brightkiln::collide::Vec2;
use brightkiln::tiles::{tile_frame, tile_id, TileLayer, BK_TILE_DIAG, BK_TILE_FLIP_X, BK_TILE_FLIP_Y};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let grass = tile_id(0, false, false, false).unwrap(); // frame 0 is id 1
    let ceiling = grass | BK_TILE_FLIP_Y;
    let wall_facing_right = grass | BK_TILE_DIAG | BK_TILE_FLIP_X;
    assert_eq!(tile_id(0, true, false, true), Some(wall_facing_right)); // the same, from the flags
    assert_eq!(tile_frame(wall_facing_right), Some(0));

    let mut layer = TileLayer::new(10, 4, 16.0, 16.0)?; // 10 x 4 cells of 16 x 16 world units
    layer.fill_rect(0, 3, 10, 1, grass); // a floor
    layer.set(4, 0, ceiling)?;
    assert_eq!((layer.get(4, 0), layer.get(0, 0), layer.get(10, 0)), (Some(ceiling), Some(0), None));
    assert_eq!(layer.world_bounds().width(), 160.0); // good bounds for a camera
    assert_eq!(layer.cell_at(Vec2::new(70.0, 50.0)), Some((4, 3))); // which cell is under this world point
    Ok(())
}
```

### Tile text

A layer saves to a small text format and loads back from it, so levels can be written by hand or by an editor of
your own. The first line is `brightkiln tiles 1`, then `size W H` and `tile TW TH`, then optional `offset X Y`,
`opacity A` and `visible 0|1` lines, then `rows` and one line per row. A cell is `.` (empty) or an id followed by the
flag letters `x`, `y` and `d`, in that order, and `#` starts a comment. `to_text`/`from_text` and `save`/`load` use it.
A mistake is a `TileError::Parse` whose `line` says where.

```rust
use brightkiln::tiles::{TileError, TileLayer, BK_TILE_DIAG, BK_TILE_FLIP_X};

const LEVEL: &str = "brightkiln tiles 1
size 5 3
tile 32 32
rows
.  .   .  .   .
1  1   .  .   1xd    # grass; grass on a wall facing right (a quarter turn)
2  2   1  1   2      # 2 is dirt
";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let layer = TileLayer::from_text(LEVEL)?;
    assert_eq!(layer.get(4, 1), Some(1 | BK_TILE_FLIP_X | BK_TILE_DIAG));
    assert_eq!(TileLayer::from_text(&layer.to_text())?.tiles(), layer.tiles());

    let wrong = TileLayer::from_text("brightkiln tiles 1\nsize 2 1\ntile 8 8\nrows\n1 2q\n");
    assert!(matches!(wrong, Err(TileError::Parse { line: 5, .. })));
    Ok(())
}
```

For a level that ships inside the program, `TileLayer::from_text(include_str!("level1.txt"))` does it.

### Drawing tiles

A `TileSet` pairs an image with the `SpriteSheet` that cuts it into frames. `target.draw_tiles(&layer, &tileset, &cam)`
draws the cells the camera can see, and nothing else, inside the viewport and the target's clip. Each frame is
stretched to fill its cell, and neighbouring cells share their edges exactly, so there are no seams at any zoom. A
layer's opacity fades every tile, and `set_visible(false)` skips it. Draw several layers in order for a background,
the level and things in front.

On the GPU, make the tile set from a `GpuImage` of the canvas's context; it draws the same pixels, each layer in
one batch.

```rust
use brightkiln::collide::Vec2;
use brightkiln::{Camera2D, Color, Rect, SpriteSheet, Surface, TileLayer, TileSet};

const GRASS: u32 = 1; // the ids of frames 0 and 1
const DIRT: u32 = 2;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let green = Color::new(70, 170, 70, 255);
    let mut picture = Surface::new(32, 16); // two 16 x 16 frames: grass and dirt
    picture.fill(Color::new(130, 84, 50, 255));
    picture.rect(Rect { x: 0, y: 0, w: 16, h: 5 }, green);
    let tileset = TileSet::new(picture, SpriteSheet::grid(32, 16, 16, 16).expect("the frames fit"));

    let mut level = TileLayer::new(40, 12, 16.0, 16.0)?;
    level.fill_rect(0, 10, 40, 1, GRASS);
    level.fill_rect(0, 11, 40, 1, DIRT);
    let mut fog = TileLayer::new(40, 12, 16.0, 16.0)?;
    fog.fill_rect(10, 8, 5, 2, DIRT);
    fog.set_opacity(100); // a faded layer in front

    let mut screen = Surface::new(320, 180);
    let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 320, h: 180 })?;
    cam.set_bounds(Some(level.world_bounds()))?;
    cam.follow(Vec2::new(300.0, 160.0))?;
    cam.update(1.0 / 60.0);
    screen.fill(Color::new(110, 170, 230, 255));
    screen.draw_tiles(&level, &tileset, &cam);
    screen.draw_tiles(&fog, &tileset, &cam);
    let at = cam.world_to_screen(Vec2::new(300.0, 162.0)); // in the grass at the top of a floor cell
    assert_eq!(screen.get(at.x as i32, at.y as i32), Some(green));
    Ok(())
}
```

```rust
use brightkiln::gpu::{Canvas, GpuContext, GpuImage};
use brightkiln::{Camera2D, Color, Rect, SpriteSheet, Surface, TileLayer, TileSet};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Ok(gpu) = GpuContext::new_headless() else {
        println!("no GPU here");
        return Ok(());
    };
    let green = Color::new(70, 170, 70, 255);
    let mut picture = Surface::new(16, 16);
    picture.fill(green);
    let mut layer = TileLayer::new(8, 8, 16.0, 16.0)?;
    layer.fill_rect(0, 0, 8, 8, 1);

    let mut canvas = Canvas::new(&gpu, 64, 64)?;
    let image = GpuImage::from_surface(&gpu, &picture)?; // on the canvas's GPU context
    let tileset = TileSet::new(image, SpriteSheet::grid(16, 16, 16, 16).expect("the frame fits"));
    let cam = Camera2D::new(Rect { x: 0, y: 0, w: 64, h: 64 })?;
    canvas.draw_tiles(&layer, &tileset, &cam);
    assert_eq!(canvas.read_pixels()?.get(10, 10), Some(green));
    Ok(())
}
```

### Tile collision

A `TileCollider` turns a layer's solid cells into rectangles for the `collide` module and keeps them in a `SpatialGrid`
(as shapes) or a `World` (as static bodies), so a character can move and slide over the level.
`TileCollider::new(&layer, solid, chunk)` says which cells are solid with a `SolidTiles`: `frames(&[...])` (each in any
flip or turn), `ids(&[...])` for exact ids, `from_fn` for a function of the id, or `any()` for every non-empty cell.
`sync_grid` and `sync_world` add the rectangles, with the same `TileBodyOptions` (layers, friction, restitution, user
data) for all of them.

The rectangles are merged, so a long floor is one shape rather than a hundred. The layer is cut into **chunks** of
`chunk` x `chunk` cells (16 suits most levels) and each chunk is merged on its own: no rectangle crosses a chunk's edge,
and a character slides over those seams without catching. Within a chunk each free solid cell, row by row, takes the
longest run of free solid cells to its right and then grows down while the whole span below is free and solid. The
same cells always give the same rectangles, whatever order they were edited in.

When cells change, say which with `invalidate(x, y, w, h)` and sync again: only the chunks the change touched are
merged again, and only their shapes are replaced. A chunk that comes out the same keeps its shapes and their ids.
This is how a block crumbles away or a door opens.

The level's shapes are mixed in with everything else in the grid or world, so `owns(id)` tells them apart: whether a
slide hit, a contact or a query found the level or something else.

```rust
use brightkiln::collide::{BodyDef, BodyId, BodyKind, QueryFilter, Shape, SlideOptions, SlideResult, Vec2, World};
use brightkiln::{SolidTiles, TileBodyOptions, TileCollider, TileLayer};

const LEVEL: &str = "brightkiln tiles 1
size 10 4
tile 16 16
rows
1 . . . . . . . . 1
1 . . . . . . . . 1
1 . . . . . . . . 1
1 1 1 1 2 2 1 1 1 1     # 2 is a crumbling block
";
const CRUMBLE: u32 = 1; // its frame

fn press_down(world: &World, player: BodyId) -> SlideResult {
    let filter = QueryFilter::new().ignoring(player);
    let shape = world.shape(player).expect("the player is in the world");
    world.grid().move_and_slide_with(shape, Vec2::new(0.0, 2.0), &SlideOptions::default(), &filter)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut level = TileLayer::from_text(LEVEL)?;
    let mut walls = TileCollider::new(&level, SolidTiles::frames(&[0, CRUMBLE]), 16)?;
    let mut world = World::new(32.0)?;
    let options = TileBodyOptions::default();
    walls.sync_world(&level, &mut world, &options)?;
    assert_eq!(walls.rects().len(), 3); // two walls, and one floor across the crumbling blocks

    let feet = Shape::rect(70.0, 34.0, 10.0, 12.0); // standing on the crumbling blocks
    let player = world.add(&BodyDef::new(BodyKind::Kinematic, feet))?;
    let slide = press_down(&world, player);
    assert!(slide.on_floor && slide.hits.iter().all(|h| walls.owns(h.id))); // the floor it stands on is the level

    level.fill_rect(4, 3, 2, 1, 0); // they crumble...
    walls.invalidate(4, 3, 2, 1);
    walls.sync_world(&level, &mut world, &options)?; // ...and only that chunk is redone
    assert_eq!((walls.rects().len(), world.len()), (4, 5));
    assert!(!press_down(&world, player).on_floor); // nothing under the player now

    level.fill_rect(4, 3, 2, 1, CRUMBLE + 1); // they grow back
    walls.invalidate(4, 3, 2, 1);
    walls.sync_world(&level, &mut world, &options)?;
    assert_eq!(walls.rects().len(), 3);
    Ok(())
}
```

A function is asked at most once per distinct id each time the collider rebuilds, so it can be as clever as you
like. With a `SpatialGrid` the shapes are plain shapes: give the options a `layer` of your own, so other things can
ignore the level by their mask. A collider feeds one grid or world, so always sync it with the same one; `detach_grid`
or `detach_world` takes its shapes out again before you move it to another.

### Parallax

Distant things move less than near ones as the view scrolls. `cam.parallax(fx, fy)` makes a camera for a layer that
scrolls `fx` times as fast as `cam` across and `fy` times as fast down: 0 stays put (a sky), 0.5 is far behind (hills),
1 is `cam` itself, and above 1 is in front of the level (foliage close to the screen). It looks at `cam`'s centre
times the factors, so every layer lines up at world (0, 0); move a layer with its offset to line it up elsewhere.
It keeps `cam`'s viewport, zoom, pixel snapping and shake, and leaves out its bounds and target.

Draw a parallax layer, and place its sprites, through that camera, and make it again each frame after `cam.update`,
since it is a snapshot: a small value that costs nothing to make. A parallax view covers less of its layer than the
main view covers of the level, so a far layer can be smaller, but make it wide enough to fill the view at the smallest
zoom you allow.

```rust
use brightkiln::collide::Vec2;
use brightkiln::{BlitOptions, Camera2D, Color, Rect, SpriteSheet, Surface, TileLayer, TileSet};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut slate = Surface::new(16, 16);
    slate.fill(Color::new(90, 130, 170, 255));
    let tileset = TileSet::new(slate, SpriteSheet::grid(16, 16, 16, 16).expect("the frame fits"));
    let mut hills = TileLayer::new(40, 3, 16.0, 16.0)?;
    hills.set_offset(Vec2::new(-160.0, 120.0))?; // starts left of world x 0, as the view can look there
    hills.fill_rect(0, 1, 40, 2, 1);
    let mut cloud = Surface::new(24, 8);
    cloud.fill(Color::new(240, 245, 255, 255));

    let mut screen = Surface::new(320, 180);
    let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 320, h: 180 })?;
    cam.set_center(Vec2::new(600.0, 90.0))?;
    cam.update(1.0 / 60.0);
    screen.set_clip(Some(cam.viewport()));
    screen.fill(Color::new(110, 170, 230, 255));

    let sky = cam.parallax(0.25, 0.25)?; // the clouds: barely moving
    let centred = BlitOptions { pivot: (12.0, 4.0), ..BlitOptions::default() };
    if let Some((x, y, options)) = sky.place((24, 8), Vec2::new(160.0, 20.0), &centred) {
        screen.blit_ex(&cloud, x, y, &options);
    }
    let far = cam.parallax(0.5, 0.5)?;
    screen.draw_tiles(&hills, &tileset, &far);
    // ...then the level, through cam

    let before = far.world_to_screen(Vec2::ZERO).x;
    cam.scroll(Vec2::new(40.0, 0.0))?;
    let far = cam.parallax(0.5, 0.5)?;
    assert_eq!(far.world_to_screen(Vec2::ZERO).x, before - 20.0); // half as far
    Ok(())
}
```

### Pitfalls

- World and screen both have y down. The camera has no rotation in this version.
- Set the clip to `cam.viewport()` before drawing sprites or shapes through the camera. `draw_tiles` keeps inside the
  viewport by itself, but a `blit_ex` does not.
- Call `follow` and `update` once per fixed step, not once per frame, so a fast or slow machine follows the same way.
- The bounds win: with bounds set, `set_center` and `zoom_about` may not land exactly where you asked.
- A tile set made from a `Surface` draws on surfaces, and one made from a `GpuImage` draws on canvases of that image's
  context. The compiler catches mixing the two; an image of another context panics.
- Id 0 is empty, so frame 0 is id 1: use `tile_id`, or name your ids, rather than writing frame numbers into cells.
- `cells_in` may return one more cell on each side than you expect; treat it as "these might touch", not "these do".
- After changing cells, `invalidate` them before the next sync, or the collision keeps the old shapes. Changing a
  tile to another solid tile (a flip, say) changes nothing the collider sees, so it needs no `invalidate`.
- `World::clear()` removes the collider's bodies too; make a new collider afterwards rather than syncing the old one.
- A parallax camera is a copy: make it again after every `update`, or the backdrop lags a frame behind.

`python3 python/tilemap_demo.py` puts it all together: a scrolling platformer whose level is tile text with flipped
and turned tiles, a faded background layer and covers over a secret room and a hidden attic that fade and hide. The
camera follows with a dead zone and a follow speed inside the level's bounds, zooms about the mouse and shakes on hard
landings. A tile collider keeps the level in a physics world; crumbling blocks (a bridge over a chasm, stepping stones
over spikes, and a roof that drops you into the attic) fall when stood on and grow back. Hills and distant clouds
scroll behind it through `parallax`.

## 15. Particles

Sparks, smoke, dust, rain, snow: effects made of many small things that live for a moment. `brightkiln::particles`
makes them. An **emitter** makes particles from an `EmitterConfig` (where they appear, how many a second, which way and
how fast they go, how long they live, and how their size and colour change); you `update` it once per step and draw
it with `draw_particles`. A **particle set** holds many emitters, updates and draws them together, and plays
fire-and-forget effects that remove themselves when they are done.

Positions are world coordinates with y down, and angles are degrees clockwise on screen, as everywhere else: 0 points
right, 90 down and 270 up.

### One-shot effects

Most effects happen once: a puff of dust, a burst of sparks. Give the config a `burst` (made at once), a `rate` of 0
(no stream after it) and a short `duration` (so the emitter knows it has stopped), and `spawn` it into a set. The set
starts it and takes it out by itself once its last particle has died.

```rust
use brightkiln::collide::Vec2;
use brightkiln::{Color, EmitterConfig, ParticleSet, ParticleShape, ParticleStyle, Surface};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let gone = Color::new(200, 30, 0, 0);
    let sparks = EmitterConfig {
        rate: 0.0,
        burst: 40, // 40 at once, then nothing more
        duration: 0.05,
        spread: 360.0,
        speed: (40.0, 120.0), // every direction, each its own speed
        gravity: Vec2::new(0.0, 200.0),
        drag: 1.0, // falling, and slowing down
        life: (0.3, 0.7),
        size_start: (4.0, 5.0),
        size_end: (1.0, 1.0),
        colors: [Color::new(255, 240, 160, 255), Color::new(255, 120, 20, 255), gone, gone],
        color_count: 3, // hot, then orange, then gone
        ..EmitterConfig::default()
    };

    let mut effects = ParticleSet::new(1); // its seed
    let mut screen = Surface::new(160, 120);
    effects.spawn(sparks, Vec2::new(80.0, 60.0))?;
    assert_eq!(effects.particle_count(), 40);
    let discs = ParticleStyle::solid(ParticleShape::Disc);
    for _ in 0..60 { // one second at 60 steps a second
        effects.update(1.0 / 60.0);
        screen.fill(Color::new(10, 10, 30, 255));
        screen.draw_particles(effects.particles(), &discs, None);
    }
    assert!(effects.is_empty()); // it removed itself
    Ok(())
}
```

Pairs like `speed: (40.0, 120.0)` are a range: each particle picks its own value in it, which is what makes an effect
look natural. The same number twice means the same for every particle. The first `color_count` of the four `colors` are
spread over a life, first at birth and last at death, and blended in between, alpha included, so fading out is just a
last colour with alpha 0.

### A looping emitter that moves

A torch, an engine, a fountain: an emitter that keeps going. Leave `duration` at 0 so it emits until you `stop` it, and
`add` it to a set, which takes it over and gives you its id. `get_mut(id)` lends it back to be moved: do that every
step, before `update`.

```rust
use brightkiln::collide::Vec2;
use brightkiln::{Color, Emitter, EmitterConfig, ParticleSet};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let (yellow, red) = (Color::new(255, 220, 120, 255), Color::new(255, 80, 0, 0));
    let mut flame = Emitter::new(
        EmitterConfig {
            rate: 60.0,
            direction: 270.0,
            spread: 30.0,
            speed: (20.0, 50.0),
            life: (0.3, 0.6),
            colors: [yellow, red, red, red],
            color_count: 2,
            ..EmitterConfig::default()
        },
        7,
    )?;
    flame.start();

    let mut effects = ParticleSet::new(1);
    let torch = effects.add(flame)?; // the set owns it now; this is its id
    let mut player = Vec2::new(40.0, 100.0);
    for _ in 0..60 {
        player.x += 2.0; // the player walks right...
        if let Some(e) = effects.get_mut(torch) {
            e.set_position(player + Vec2::new(0.0, -16.0))?; // ...carrying the torch
        }
        effects.update(1.0 / 60.0);
    }
    let e = effects.get_mut(torch).expect("an added emitter stays");
    assert_eq!(e.position(), Vec2::new(160.0, 84.0));
    assert!((15..=40).contains(&e.count())); // about half a second's worth of flame is alive
    e.stop(); // the flame dies down
    for _ in 0..60 {
        effects.update(1.0 / 60.0);
    }
    assert!(effects.get(torch).is_some_and(|e| e.count() == 0 && e.is_done()));
    assert_eq!(effects.len(), 1); // it stays until you remove it
    effects.remove(torch); // which gives the emitter back
    assert!(effects.get(torch).is_none());
    Ok(())
}
```

An `Emitter` can also be used on its own, without a set: `update` it and draw its `particles()` the same way.

### Local and world space

When an emitter moves, what happens to the particles it has already made? With `Space::World` (the default) they stay
where they are in the world, so a moving emitter leaves a trail: smoke behind a rocket. With `Space::Local` they move
along with the emitter: a flame on a torch that a player is carrying.

```rust
use brightkiln::collide::Vec2;
use brightkiln::particles::{Emitter, EmitterConfig, Space};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let config = EmitterConfig { rate: 0.0, burst: 1, speed: (0.0, 0.0), ..EmitterConfig::default() };
    let mut trail = Emitter::new(config, 0)?;
    let mut carried = Emitter::new(EmitterConfig { space: Space::Local, ..config }, 0)?;
    for e in [&mut trail, &mut carried] {
        e.start(); // one particle, at (0, 0)
        e.set_position(Vec2::new(50.0, 0.0))?; // then the emitter moves
    }
    assert_eq!(trail.particles()[0].pos, Vec2::ZERO); // left behind
    assert_eq!(carried.particles()[0].pos, Vec2::new(50.0, 0.0)); // came along
    Ok(())
}
```

Changing an emitter's config with `set_config` (to switch space, say) keeps its live particles; new ones follow the new
settings.

### Sprites and sheet frames

Solid squares and discs are cheap and look fine small. For anything else, make the style of a `ParticleSprite`: each
particle is drawn as the image scaled to the particle's `size` (its width in pixels), turned by its `angle` and tinted
by its colour. Draw the image in white and let the colours tint it. With a `SpriteSheet`, frames `first` up to
`first + frames` play once over each particle's life: a raindrop that splashes, a spark that fades through four
pictures.

```rust
use brightkiln::collide::Vec2;
use brightkiln::{Color, Emitter, EmitterConfig, ParticleSprite, ParticleStyle, Rect, SpriteSheet, Surface};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let white = Color::new(255, 255, 255, 255);
    let mut drops = Surface::new(32, 8); // four 8 x 8 frames, from a drop to a splash
    for (i, (w, h)) in (0..).zip([(4, 6), (6, 5), (7, 3), (8, 2)]) {
        drops.rect(Rect { x: i * 8 + (8 - w) / 2, y: (8 - h) / 2, w, h }, white);
    }
    let sheet = SpriteSheet::grid(32, 8, 8, 8).expect("the frames fit");

    let faded = Color::new(120, 180, 255, 0);
    let mut fountain = Emitter::new(
        EmitterConfig {
            rate: 80.0,
            spread: 20.0,
            speed: (150.0, 190.0),
            gravity: Vec2::new(0.0, 400.0),
            life: (1.0, 1.0),
            size_start: (8.0, 8.0), // the frame's own size...
            size_end: (12.0, 12.0), // ...growing to half as big again
            rotation: (-20.0, 20.0), // each turned a little
            colors: [white, faded, faded, faded],
            color_count: 2,
            ..EmitterConfig::default()
        },
        3,
    )?;
    fountain.set_position(Vec2::new(80.0, 110.0))?;
    fountain.start();
    let style = ParticleStyle::sprite(ParticleSprite::frames(&drops, &sheet, 0, 4)); // first 0, 4 frames

    let mut screen = Surface::new(160, 120);
    for _ in 0..45 {
        fountain.update(1.0 / 60.0);
        screen.fill(Color::new(20, 20, 40, 255));
        screen.draw_particles(fountain.particles(), &style, None);
    }
    assert!(fountain.count() > 40);
    Ok(())
}
```

On a GPU canvas the image must be a `GpuImage` of that canvas's context; the sheet can be the same one.

### Glow: additive blending

`with_blend(BlendMode::Add)` adds each particle's colour (times its alpha) to what is already there instead of covering
it. Where particles overlap they get brighter, up to white, so fire, sparks, magic and light look like they glow. It
looks best on a dark background; on white it shows nothing. Smoke and dust, which should darken and hide what is
behind them, keep the usual `BlendMode::Alpha`.

```rust
use brightkiln::collide::Vec2;
use brightkiln::{BlendMode, Color, Emitter, EmitterConfig, ParticleShape, ParticleStyle, Surface};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut dot = Emitter::new(
        EmitterConfig {
            size_start: (10.0, 10.0),
            size_end: (10.0, 10.0),
            colors: [Color::new(200, 80, 0, 255); 4],
            ..EmitterConfig::default()
        },
        0,
    )?;
    dot.set_position(Vec2::new(20.0, 20.0))?;
    dot.burst(1); // one particle, now

    let mut screen = Surface::new(40, 40);
    screen.fill(Color::new(0, 0, 60, 255));
    let glow = ParticleStyle::solid(ParticleShape::Square).with_blend(BlendMode::Add);
    screen.draw_particles(dot.particles(), &glow, None);
    assert_eq!(screen.get(20, 20), Some(Color::new(200, 80, 60, 255))); // added to the blue
    screen.draw_particles(dot.particles(), &glow, None);
    assert_eq!(screen.get(20, 20), Some(Color::new(255, 160, 60, 255))); // twice as bright, and red stops at 255
    Ok(())
}
```

`draw_particles` takes anything that gives `&Particle`s, so particles you make yourself can be drawn too, from a `Vec`
or a filtered iterator.

The same `tint` and `blend` work on any sprite: they are fields of `BlitOptions` (chapter 11).

### Through the camera

Pass a camera, and particles are drawn as the camera sees them: world positions go to the screen, sizes grow with the
zoom, nothing is drawn outside the camera's viewport, and particles outside it are skipped quickly. Keep the
particles in world coordinates, like everything else in the level.

```rust
use brightkiln::collide::Vec2;
use brightkiln::{Camera2D, Color, EmitterConfig, ParticleSet, ParticleShape, ParticleStyle, Rect, Surface};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let faded = Color::new(160, 150, 130, 0);
    let dust = EmitterConfig {
        rate: 0.0,
        burst: 10,
        duration: 0.02,
        spread: 180.0,
        speed: (20.0, 40.0),
        life: (0.5, 0.5),
        colors: [Color::new(200, 190, 170, 200), faded, faded, faded],
        color_count: 2,
        ..EmitterConfig::default()
    };
    let puff = Vec2::new(1000.0, 300.0); // world coordinates: far right of the start of the level
    let mut effects = ParticleSet::new(2);
    effects.spawn(dust, puff)?;

    let mut screen = Surface::new(320, 180);
    let mut cam = Camera2D::new(Rect { x: 0, y: 0, w: 320, h: 180 })?;
    cam.set_center(Vec2::new(1000.0, 280.0))?;
    cam.set_zoom(2.0)?; // each particle is drawn twice as big
    cam.update(1.0 / 60.0);
    effects.update(1.0 / 60.0);
    screen.fill(Color::new(0, 0, 0, 255));
    screen.draw_particles(effects.particles(), &ParticleStyle::solid(ParticleShape::Square), Some(&cam));
    assert_eq!(cam.world_to_screen(puff), Vec2::new(160.0, 130.0)); // where the puff is on screen
    Ok(())
}
```

### Replays: the same seed, the same particles

Every random choice an emitter makes comes from its own seeded generator: give the same seed and the same steps, and
you get the same particles, bit for bit, every run on the same machine. That makes replays, recorded demos, tests
and networked games that only send inputs possible. A set seeds the emitters it `spawn`s from its own seed, in order,
so a set too replays exactly. Keep to whole fixed steps (`update(1.0 / 60.0)`) rather than the frame time, which varies.

For your own random choices (which colour this explosion is, where the next spark flies) use `brightkiln::rng::Rng`,
which gives the same numbers as the emitters do in Rust, C and Python. An emitter's `rng_state()` can be saved and put
back with `set_rng_state` to replay its randomness from a point.

```rust
use brightkiln::collide::Vec2;
use brightkiln::rng::Rng;
use brightkiln::{Emitter, EmitterConfig, Particle, ParticleError, ParticleSet};

fn play(seed: u32) -> Result<Vec<Particle>, ParticleError> {
    let burst = EmitterConfig {
        rate: 0.0,
        burst: 20,
        duration: 0.02,
        spread: 360.0,
        speed: (10.0, 60.0),
        life: (0.2, 0.8),
        ..EmitterConfig::default()
    };
    let mut effects = ParticleSet::new(seed);
    let mut rng = Rng::new(seed);
    for step in 0..120 {
        if step % 30 == 0 { // every half a second, a burst somewhere
            effects.spawn(burst, Vec2::new(rng.range(0.0, 320.0), rng.range(0.0, 180.0)))?;
        }
        effects.update(1.0 / 60.0);
    }
    Ok(effects.particles().copied().collect())
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    assert_eq!(play(5)?, play(5)?); // the same seed: the very same particles
    assert_ne!(play(5)?, play(6)?);

    let mut fountain = Emitter::new(EmitterConfig { spread: 90.0, ..EmitterConfig::default() }, 1)?;
    let saved = fountain.rng_state();
    fountain.burst(5);
    let first = fountain.particles().to_vec();
    fountain.clear();
    fountain.set_rng_state(saved); // back to where it was...
    fountain.burst(5);
    assert_eq!(fountain.particles(), first); // ...the same five again
    Ok(())
}
```

### Presets: effects in files

Tuning an effect is easier in a text file than in code. A config saves to a **particle preset**, one setting per line,
named as the `EmitterConfig` fields are, and loads back exactly:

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
starts a comment. `EmitterConfig::load(path)` and `EmitterConfig::from_text(text)` read one; `save(path)` and
`to_text()` write every setting, with numbers that read back to the very same value. A mistake is a
`PresetError::Parse`, whose `line` says where.

```rust
use brightkiln::{Color, EmitterConfig, PresetError};

const DUST: &str = "brightkiln particles 1
shape rect 24 2
rate 0
burst 12
duration 0.02
life 0.3 0.6
speed 20 60
spread 120
gravity 0 120
colors c8b496c8 a0826400
";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dust = EmitterConfig::from_text(DUST)?;
    assert!(dust.burst == 12 && dust.color_count == 2 && dust.colors[1] == Color::new(160, 130, 100, 0));

    let heavy = EmitterConfig { burst: 30, ..dust }; // a variant: tweak a preset in code
    assert_eq!(EmitterConfig::from_text(&heavy.to_text())?, heavy);

    match EmitterConfig::from_text("brightkiln particles 1\nburst 12\nspread 400\n") {
        Err(PresetError::Parse { line, message }) => {
            println!("line {line}: {message}"); // line 3: ... must be 0 to 360, not 400
            assert_eq!(line, 3);
        }
        other => panic!("a spread of 400 was taken: {other:?}"),
    }
    Ok(())
}
```

The particles demo keeps all its effects this way, in `python/presets/`, and P reads the files again, so you can tune
an effect while it runs. The files are the same in Rust, C and Python.

### Collision: sparks that bounce

Particles can hit things. Set `collision` to `Collision::Die` (removed where they hit) or `Collision::Bounce`, and
update with `update_colliding(dt, &grid)`, given the level's collision shapes: a `SpatialGrid` (a `TileCollider` keeps
one in step with a tile layer) or a physics world's `world.grid()`. Bouncing keeps `restitution` of the speed into the
surface (0 to 1) and takes `friction` of the speed along it (0 to 1) each bounce.

```rust
use brightkiln::collide::{SpatialGrid, Vec2};
use brightkiln::particles::{Collision, EmitterConfig, ParticleSet};
use brightkiln::{SolidTiles, TileBodyOptions, TileCollider, TileLayer};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut level = TileLayer::new(20, 6, 16.0, 16.0)?;
    level.fill_rect(0, 5, 20, 1, 1); // the ground: y 80 to 96
    level.fill_rect(12, 3, 3, 2, 1); // a block on it
    level.fill_rect(0, 0, 1, 5, 1); // walls at both ends
    level.fill_rect(19, 0, 1, 5, 1);
    let mut ground = SpatialGrid::new(32.0)?;
    let mut solid = TileCollider::new(&level, SolidTiles::any(), 16)?;
    solid.sync_grid(&level, &mut ground, &TileBodyOptions::default())?;

    let sparks = EmitterConfig {
        rate: 0.0,
        burst: 40,
        duration: 0.01,
        spread: 140.0,
        speed: (80.0, 260.0),
        gravity: Vec2::new(0.0, 600.0),
        life: (1.5, 2.5),
        collision: Collision::Bounce,
        restitution: 0.45,
        friction: 0.25,
        ..EmitterConfig::default()
    };
    let mut effects = ParticleSet::new(3);
    effects.spawn(sparks, Vec2::new(120.0, 60.0))?;
    for _ in 0..60 { // a second of the fixed step
        effects.update_colliding(1.0 / 60.0, &ground);
    }
    assert!(effects.particles().all(|p| p.pos.y < 80.0)); // none fell through the ground
    println!("{} sparks still bouncing", effects.particle_count());
    Ok(())
}
```

Each particle is a point, and every step its move is cast as a line through the grid, so even a spark crossing several
tiles in one step stops at the first wall, and a zero-thickness segment stops it too. That costs one grid ray per
particle per step (plus one per bounce, at most four a step), so collision is cheap for hundreds of particles, less so
for tens of thousands. `collision_mask` picks which layers count, so particles can ignore, say, one-way platforms or
the player's body. A particle born inside a wall dies with `Die` and moves freely with `Bounce`, so it can fly out; a
`Space::Local` emitter carrying its particles into a wall is not swept, so its particles may end up inside.
`Emitter::hits()` counts every bounce and death, handy for a sound on impact. Everything stays deterministic: the same
seed, steps and shapes give the same particles, bit for bit.

The settings live in presets too (`collision bounce`, `restitution 0.45`, `friction 0.25`, `collision_mask ffffffff`).

### Pitfalls

- A `spawn`ed effect is removed only when it has stopped and its particles have died. With `duration` 0 it never stops
  by itself: give one-shots a short `duration`, or `stop` them.
- `colors` always has four entries: `color_count` says how many are used. Forget it and only the first one shows.
- `size` is the size in pixels at zoom 1: a square's side, a disc's diameter, or a sprite's width.
- `max_particles` caps each emitter (256 by default); beyond it new particles are dropped, and `dropped()` counts
  them. Raise it for long-lived or fast streams: rate times the longest life is how many are alive at once.
- Particles are drawn oldest first, so new ones land on top. To draw smoke under a flame, use two sets (or emitters)
  and draw the smoke first, as each set is drawn with one style.
- Update particles in your fixed step, not once per frame, or a fast machine plays effects at a different pace and
  replays drift.
- `BlendMode::Add` brightens, so it vanishes on a white background. Use `Alpha` for dark things like smoke.

`python3 python/particles_demo.py` puts it together: a fountain of sprite-sheet droplets, a torch you carry whose
flame you can switch between local and world space, explosions on demand (sparks that glow and bounce off the hills,
smoke that drifts up), and snow drifting over a parallax backdrop, all through a following, zooming camera, with live
particle counts. Every effect is a preset file in `python/presets/`; edit one and press P to see it. Press T to replay
everything since the last reset from the same seed and see the same frame come out. The tilemap demo uses particles
too: dust when you land, debris from crumbling blocks that bounces on the tiles, and sparkles from coins.

That is as far as the Rust tutorial goes for now. The rest is written for Python: [the user
interface](tutorial.md#16-user-interface) is next. From Rust, `cargo doc --open` in the repository documents every
module with examples (`ui`, `ecs`, `data`), and the guides show Rust beside C and Python: [audio](audio.md),
[imaging](imaging.md), [the image editor](editor.md), [text](text.md) and [compression](compress.md).

# brightkiln tutorial (Rust)

This walks you from your first picture to a small game, then shows how to open windows (several of them,
fullscreen, sharp on high-DPI screens), how to draw on the GPU, how to animate, turn and scale sprites, and how to
read input through actions. The same tutorial exists for [Python](tutorial.md) and for [C](tutorial-c.md), with the
same chapters. Chapters 13 to 22 are written for Python only so far; until they are here, the guides and `cargo doc`
show each area from Rust (listed at the end of chapter 12).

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

That is as far as the Rust tutorial goes for now. The rest is written for Python: [collision](tutorial.md#13-collision)
is next. From Rust, `cargo doc --open` in the repository documents every module with examples (`collide`, `camera`,
`tiles`, `particles`, `ui`, `ecs`, `data`), and the guides show Rust beside C and Python: [audio](audio.md),
[imaging](imaging.md), [the image editor](editor.md), [text](text.md) and [compression](compress.md).

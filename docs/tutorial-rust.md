# brightkiln tutorial (Rust)

This walks you from your first picture to a small game, then shows how to open windows (several of them, fullscreen,
sharp on high-DPI screens), how to draw on the GPU, how to animate, turn and scale sprites, how to read input through
actions, how to make things collide, how to scroll a camera over a tile map, how to make particle effects, how to
build a user interface, how to keep a game's things as entities, how to read and write data files, how to play sound
and music, how to work with images and photos, and how to use the image editor. The same tutorial exists for
[Python](tutorial.md) and for [C](tutorial-c.md), with the same chapters.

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

`cargo run --release --example window_demo` shows all of this live: a panel that reflows as the window changes, with the
mode, sizes, scale, vsync and monitors, and the monitor's video modes to pick from.

On macOS 26, a debug build of your own program panics when it asks about a monitor ("invalid message send ... expected
return to have type code 'q'"): a check in the window library's bindings that release builds do not have. Turn it off for
that one crate in your `Cargo.toml`:

```toml
[profile.dev.package."objc2@0.4.1"]
debug-assertions = false
```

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
current mask. `e.modifiers()` gives the same as an `actions::Mods`, which the UI's `key` takes.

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

`cargo run --release --example input_demo` shows everything above live: every key you press (by name, code and
scancode), the modifiers, the pointer, the wheel, the typed text and a log of events. It is the quickest way to see what
a particular keyboard or mouse reports. Add `--gpu` for the GPU window.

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

`demos/windows/sprite_demo.rs` is a larger version of all this, in a software or GPU window (`--gpu`).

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

`unbind` removes one binding exactly as given. When the clash is part of a binding (one key of a pair such as `keys a
d`, or half of a stick), find the one that `overlaps` it among `bindings(id)` and remove that.
`demos/input/actions_demo.rs` is a complete controls screen: it rebinds with the keyboard, the mouse or a pad, takes an
axis as a stick or as two keys or buttons, asks what to do about a clash, saves, loads and resets to the defaults. The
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

Two things this small version leaves out, which `demos/collision/collide_demo.rs` shows. Standing on a slope, gravity
pulls the player a little into it each frame and the slide turns that into creeping down the slope; the demo keeps a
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

`cargo run --release --example collide_demo` puts all of this together: a platformer and a top-down room (Tab switches;
F1 shows the grid cells, outlines, contacts and normals). B drops crates and balls into the world, coins are sensors,
and the player is a kinematic body moved with move-and-slide that pushes the crates it walks into.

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

`cargo run --release --example tilemap_demo` puts it all together: a scrolling platformer whose level is tile text with
flipped and turned tiles, a faded background layer and covers over a secret room and a hidden attic that fade and hide.
The camera follows with a dead zone and a follow speed inside the level's bounds, zooms about the mouse and shakes on
hard landings. A tile collider keeps the level in a physics world; crumbling blocks (a bridge over a chasm, stepping
stones over spikes, and a roof that drops you into the attic) fall when stood on and grow back. Hills and distant clouds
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

The particles demo keeps all its effects this way, in `demos/particles/presets/`, and P reads the files again, so you
can tune an effect while it runs. The files are the same in Rust, C and Python.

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

`cargo run --release --example particles_demo` puts it together: a fountain of sprite-sheet droplets, a torch you carry
whose flame you can switch between local and world space, explosions on demand (sparks that glow and bounce off the
hills, smoke that drifts up), and snow drifting over a parallax backdrop, all through a following, zooming camera, with
live particle counts. Every effect is a preset file in `demos/particles/presets/`; edit one and press P to see it. Press
T to replay everything since the last reset from the same seed and see the same frame come out. The tilemap demo uses
particles too: dust when you land, debris from crumbling blocks that bounces on the tiles, and sparkles from coins.

## 16. User interface

Games need menus, settings screens and a HUD; tools need panels full of controls. `brightkiln::ui` is brightkiln's own
GUI toolkit: you build a tree of **widgets** once (a retained UI), change it when your game's state changes, and it lays
itself out and draws itself, on a `Surface`, on a GPU `Canvas`, or through your own renderer. Text comes from the
built-in font, `bk_sans`, so nothing has to be loaded first.

A `Ui` owns every widget. Widgets are named by `WidgetId`s that are never reused; the root (`ui.root()`) fills the
window. Every `add_*` call takes the parent and returns the new widget's id, or a `UiError` if the parent is gone or
cannot hold it. Input goes in with `handle_event`, which says whether the UI used the event (so the game should skip
it), and what happened comes back from `poll` as `UiEvent`s: which widget, and a `UiEventKind` such as `Clicked`,
`Changed`, `Submitted` or `Back`.

This chapter shows each part once; the [module's documentation](../src/ui/mod.rs) (`cargo doc --open`, `ui`) has every
call.

### A menu over a game

The game keeps running underneath; Escape pauses it and shows the menu on top. While the menu is up, every event goes
to it first, and only what it does not use reaches the game.

```rust,no_run
use brightkiln::keys::BK_K_ESCAPE;
use brightkiln::ui::{Anchor, Ui, UiEventKind};
use brightkiln::{Color, Display, BK_EV_KEYDOWN, BK_EV_QUIT};
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut window = Display::open(640, 400, "A menu over a game")?;
    let mut ui = Ui::new(640, 400);
    let menu = ui.add_column(ui.root())?;
    ui.set_anchor(menu, Anchor::Center, (0.0, 0.0))?; // pinned to the middle of the root
    ui.set_gap(menu, 8.0)?;
    ui.add_label(menu, "Paused")?;
    let resume = ui.add_button(menu, "Resume")?;
    let quit = ui.add_button(menu, "Quit")?;

    let (mut x, mut running, mut paused) = (0, true, true);
    while running {
        while let Some(e) = window.poll() {
            if e.kind == BK_EV_QUIT {
                running = false;
            } else if paused && ui.handle_event(&e) {
                continue; // the menu used it: the game does not see it
            } else if e.kind == BK_EV_KEYDOWN && e.a == BK_K_ESCAPE {
                paused = !paused;
            }
        }
        while let Some(e) = ui.poll() {
            match e.kind {
                UiEventKind::Clicked if e.widget == resume => paused = false,
                UiEventKind::Clicked if e.widget == quit => running = false,
                UiEventKind::Back => paused = false, // Escape while a button has the focus
                _ => {}
            }
        }
        if !paused {
            x = (x + 3) % 640;
        }
        let screen = window.surface();
        screen.fill(Color::new(20, 24, 40, 255));
        screen.circle(x, 300, 20, Color::new(240, 170, 60, 255));
        if paused {
            ui.draw(screen); // on top of the game
        }
        window.flip()?;
        std::thread::sleep(Duration::from_millis(16));
    }
    Ok(())
}
```

`draw` also ends the UI's frame: `clicked(widget)` answers "was it clicked since the last draw?", for code that would
rather ask than poll. With nothing focused, the UI takes only Tab from the keyboard, so Escape and the arrows still
reach the game; once Tab (or a click) gives a button the focus, the arrows move between the buttons and Enter or Space
presses one.

### Layout

Containers place their children:

- a **row** puts them side by side, a **column** one under another, with a gap between them and an `Align` across
  (`Start`, `Center`, `End` or `Stretch`, the default);
- a **grid** has column tracks and fills them row by row, which is what a form needs: labels in one column, controls
  in the next;
- an **anchor box** pins each child to one of nine `Anchor` points (`TopLeft`, `Top`, ... `BottomRight`) plus an
  offset, overlapping, later children on top. The root is one, which is how HUD pieces stay in the corners.

Each axis of each widget has a `Size`: `Fit` (just big enough for its content, the default), `Fixed(px)` or
`Fill(weight)` (a share of what is left in the container). Padding is space inside a widget, margin space outside it
(both are `Edges`), and `set_min_max` limits a size. Lengths are logical pixels; `rect` gives a widget's place in
physical pixels after `layout()` (drawing and input lay out by themselves).

```rust
use brightkiln::ui::{Anchor, Edges, Size, Ui, WidgetKind};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut ui = Ui::new(400, 300);
    let fill = Size::Fill(1.0);
    let panel = ui.add_column(ui.root())?;
    ui.set_size(panel, Size::Fixed(280.0), fill)?; // 280 wide, the full height
    ui.set_anchor(panel, Anchor::TopRight, (0.0, 0.0))?;
    ui.set_padding(panel, Some(Edges::all(10.0)))?;
    ui.set_gap(panel, 6.0)?;

    let form = ui.add_grid(panel, &[Size::Fit, fill])?; // labels as wide as the widest, controls take the rest
    ui.set_gap(form, 6.0)?;
    ui.add_label(form, "Name")?;
    let name = ui.add_text_input(form, "Ada")?;
    ui.set_size(name, fill, Size::Fit)?;
    ui.add_label(form, "Volume")?;
    let volume = ui.add_slider(form, 0.0, 100.0, 50.0)?;
    ui.set_size(volume, fill, Size::Fit)?;

    let buttons = ui.add_row(panel)?;
    ui.set_gap(buttons, 6.0)?;
    let ok = ui.add_button(buttons, "OK")?;
    let cancel = ui.add_button(buttons, "Cancel")?;
    ui.set_margin(cancel, Edges::xy(4.0, 0.0))?; // 4 on the left and right

    ui.layout();
    let rect = |id| ui.rect(id).expect("it is shown");
    let p = rect(panel);
    assert_eq!((p.x, p.y, p.w, p.h), (120, 0, 280, 300));
    let (n, v) = (rect(name), rect(volume));
    assert!(n.x == v.x && n.x + n.w == 400 - 10 && v.x + v.w == 400 - 10); // the Fill column ends at the padding
    assert_eq!(rect(cancel).x, rect(ok).x + rect(ok).w + 6 + 4); // the gap, then the margin
    assert_eq!(ui.children(buttons), Some(&[ok, cancel][..]));
    assert_eq!((ui.parent(ok), ui.kind(form)), (Some(buttons), Some(WidgetKind::Grid)));
    Ok(())
}
```

`set_visible(widget, false)` hides a widget and everything under it (it takes no space and no input);
`set_enabled(widget, false)` greys it out and makes it ignore input. `remove(widget)` deletes a whole subtree, and its
ids are never used again: calls with an old id give `UiError::NoSuchWidget`, or `None`.

### Controls and their events

Besides labels, buttons and images there are **checkboxes**, **sliders** (with an optional step) and one-line **text
inputs** (with an optional character limit). What the *user* changes comes back as events; what *your code* sets with
`set_checked`, `set_value` or `set_text` queues nothing, so you never react to your own changes.

This example plays the user's part with the plain input calls, `pointer_button`, `key` and `type_text`, which is also
how you would feed the UI from your own event source:

```rust
use brightkiln::actions::Mods;
use brightkiln::keys::{BK_K_RETURN, BK_K_RIGHT};
use brightkiln::ui::{Ui, UiEventKind, WidgetId};

fn click(ui: &mut Ui, widget: WidgetId) {
    let r = ui.rect(widget).expect("it is shown");
    let (x, y) = (r.x + 3, r.y + r.h / 2);
    ui.pointer_button(1, true, x, y); // a click is a press and a release inside the widget
    ui.pointer_button(1, false, x, y);
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut ui = Ui::new(320, 200);
    let column = ui.add_column(ui.root())?;
    let music = ui.add_checkbox(column, "Music", true)?;
    let speed = ui.add_slider(column, 0.0, 10.0, 5.0)?;
    ui.set_slider_step(speed, Some(1.0))?; // whole numbers only
    let name = ui.add_text_input(column, "")?;
    ui.set_max_chars(name, Some(12))?;

    ui.layout();
    click(&mut ui, music);
    assert_eq!(ui.checked(music), Some(false));
    click(&mut ui, speed); // a press on a slider jumps there (and dragging would follow)
    assert_eq!(ui.value(speed), Some(0.0));
    ui.key(BK_K_RIGHT, true, Mods::NONE); // the click gave it the focus: the arrows step it
    ui.key(BK_K_RIGHT, false, Mods::NONE);
    assert_eq!(ui.value(speed), Some(1.0));
    click(&mut ui, name);
    assert!(ui.type_text("Ada Lovelace!")); // true: a text input took the text, so the game should not
    assert_eq!(ui.text(name), Some("Ada Lovelace")); // cut at 12 characters
    ui.key(BK_K_RETURN, true, Mods::NONE);

    let events: Vec<_> = std::iter::from_fn(|| ui.poll()).map(|e| (e.widget, e.kind)).collect();
    let changed = |widget| (widget, UiEventKind::Changed);
    let submitted = (name, UiEventKind::Submitted);
    assert_eq!(events, [changed(music), changed(speed), changed(speed), changed(name), submitted]);

    ui.set_value(speed, 7.6)?; // your own change: snapped to the step, no event
    assert!(ui.value(speed) == Some(8.0) && ui.poll().is_none());
    Ok(())
}
```

A text input edits with the usual keys (Left, Right, Home, End, Backspace, Delete); `caret` is where the caret is, in
bytes of the text. `handle_event` does all of this from window events, including the typed text.

### Focus, keyboard and gamepad navigation

Buttons, checkboxes, sliders, text inputs and viewports take the **focus**, which is outlined in the theme's focus
colour. From the keyboard: Tab and Shift+Tab go through them in tree order, the arrows move to the nearest one in that
direction (or step a slider, or move a text input's caret), Enter or Space presses the focused one and Escape queues a
`Back` event. `focus(widget)` and `clear_focus()` move it from code. `set_key_nav(false)` keeps Tab, the arrows, Enter
and Space for the game.

Gamepads (and any other input) go through **actions** (chapter 12): `handle_actions` reads the actions you name in a
`UiNav` (up, down, left, right, accept and back), so the player's own bindings and pads work in menus too. Call it
once a frame, after `Actions::update`.

```rust
use brightkiln::actions::Actions;
use brightkiln::gamepad::{Gamepads, BK_PAD_BUTTON_SOUTH, BK_PAD_KIND_XBOX};
use brightkiln::gamepad::{BK_PAD_BUTTON_DPAD_DOWN, BK_PAD_BUTTON_DPAD_RIGHT};
use brightkiln::ui::{Ui, UiEvent, UiEventKind, UiNav};

struct Menu {
    ui: Ui,
    controls: Actions,
    nav: UiNav,
    pads: Gamepads,
}

impl Menu {
    fn frame(&mut self) {
        self.pads.update();
        while let Some(e) = self.pads.poll_event() {
            self.controls.handle_pad(&e);
        }
        self.controls.update();
        self.ui.handle_actions(&self.controls, &self.nav);
    }

    fn tap(&mut self, pad: u64, button: i32) -> Result<(), Box<dyn std::error::Error>> {
        for down in [true, false] {
            self.pads.virtual_button(pad, button, down)?;
            self.frame();
        }
        Ok(())
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut controls = Actions::new();
    controls.load(
        "button ui_up = key up, pad dpad_up, pad left_y-
         button ui_down = key down, pad dpad_down, pad left_y+
         button ui_left = key left, pad dpad_left, pad left_x-
         button ui_right = key right, pad dpad_right, pad left_x+
         button ui_accept = key return, pad south
         button ui_back = key escape, pad east",
    )?;
    let id = |name: &str| controls.id(name).expect("it was just loaded");
    let nav = UiNav {
        up: id("ui_up"),
        down: id("ui_down"),
        left: id("ui_left"),
        right: id("ui_right"),
        accept: id("ui_accept"),
        back: id("ui_back"),
    };
    let mut pads = Gamepads::virtual_only();
    let pad = pads.add_virtual("the player's pad", BK_PAD_KIND_XBOX);

    let mut ui = Ui::new(320, 240);
    let column = ui.add_column(ui.root())?;
    let play = ui.add_button(column, "Play")?;
    let volume = ui.add_slider(column, 0.0, 10.0, 5.0)?;
    let quit = ui.add_button(column, "Quit")?;
    ui.set_key_nav(false); // the keyboard goes through the actions too
    let mut menu = Menu { ui, controls, nav, pads };

    menu.tap(pad, BK_PAD_BUTTON_DPAD_DOWN)?;
    assert_eq!(menu.ui.focused(), Some(play)); // from nothing to the first widget
    menu.tap(pad, BK_PAD_BUTTON_DPAD_DOWN)?;
    menu.tap(pad, BK_PAD_BUTTON_DPAD_RIGHT)?; // left and right step a focused slider
    assert!(menu.ui.focused() == Some(volume) && menu.ui.value(volume) > Some(5.0));
    menu.tap(pad, BK_PAD_BUTTON_DPAD_DOWN)?;
    menu.tap(pad, BK_PAD_BUTTON_SOUTH)?;
    assert!(menu.ui.clicked(quit));
    assert_eq!(menu.ui.poll(), Some(UiEvent { widget: volume, kind: UiEventKind::Changed }));
    Ok(())
}
```

### Themes and per-widget styles

How widgets look comes from the **theme**: one `WidgetStyle` per kind (`panel` for the containers, then `label`,
`button`, `image`, `checkbox`, `slider`, `text_input`, `viewport` and more for the tool panels), the focus colour, and
the `Fit` widths of sliders and text inputs. A style has colours for each state (`normal`, `hovered`, `pressed`,
`disabled`: background, border and text), a default padding, a text size and a border width. `Theme::default()` is the
default dark theme. Themes and styles are plain values: take a copy, change it, set it back.

```rust
use brightkiln::ui::{Anchor, StateColors, Theme, Ui};
use brightkiln::{imageio, Color, Surface};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let rgb = |r, g, b| Color::new(r, g, b, 255);
    let mut ui = Ui::new(300, 160);
    let row = ui.add_row(ui.root())?;
    ui.set_anchor(row, Anchor::Center, (0.0, 0.0))?;
    ui.set_gap(row, 10.0)?;
    let save = ui.add_button(row, "Save")?;
    let delete = ui.add_button(row, "Delete")?;

    let mut light = Theme::default();
    light.button.normal =
        StateColors { background: rgb(230, 232, 240), border: rgb(150, 156, 180), text: rgb(30, 34, 48) };
    light.button.text_px = 20.0;
    light.focus = rgb(230, 120, 20);
    ui.set_theme(light)?; // every button follows
    assert_eq!(ui.style(save).unwrap().normal.background, rgb(230, 232, 240));

    let mut danger = ui.style(delete).unwrap(); // a copy of what it uses now
    danger.normal = StateColors { background: rgb(170, 40, 40), border: rgb(220, 100, 100), text: rgb(255, 255, 255) };
    danger.border_width = 2.0;
    ui.set_style(delete, Some(danger))?; // its own style, kept when the theme changes
    ui.set_theme(Theme::default())?;
    assert!(ui.style(delete).unwrap().border_width == 2.0 && ui.style(save).unwrap().text_px == 16.0);
    ui.set_style(delete, None)?; // back to the theme's

    let panel = ui.add_column(ui.root())?; // containers draw nothing until their style has colours
    let mut look = ui.style(panel).unwrap();
    look.normal.background = Color::new(20, 24, 36, 220);
    ui.set_style(panel, Some(look))?;

    let mut screen = Surface::new(300, 160);
    screen.fill(rgb(40, 40, 60));
    ui.draw(&mut screen);
    let file = std::env::temp_dir().join("brightkiln_themed.png");
    std::fs::write(&file, imageio::encode_png(&screen)?)?;
    println!("saved {}", file.display());
    Ok(())
}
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

The names are `STYLE.STATE.PART` for colours (styles as the fields of `Theme`; states `normal`, `hovered`, `pressed`,
`disabled`; parts `background`, `border`, `text`), `STYLE.padding`, `STYLE.text_px` and `STYLE.border_width`, and the
theme-wide fields such as `focus`, `slider_length` and `text_input_length`, among them `caret_blink` (seconds per phase
of a text field's blinking caret, 0.5; 0 keeps it steady) and `caret_width` (logical pixels, 1); the `ui` module's
documentation has the full list. Each may appear once. Colours are whole numbers from 0 to 255; the other values are
decimal numbers within a style's limits (`text_px` 1 to 512, `border_width` 0 to 64, lengths and padding 0 to 1e6).

`Theme::load(path)` and `Theme::from_text(text)` read one; `theme.save(path)` and `theme.to_text()` write every setting
in a fixed order, with numbers that read back exactly. Reading is all or nothing: a wrong line is a
`ThemeError::Parse`, whose `line` says where.

```rust
use brightkiln::ui::{Theme, Ui};
use brightkiln::Color;

const WARM: &str = "brightkiln theme 1
button.normal.background = 120 60 40   # the rest stays dark
button.text_px = 18
";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let warm = Theme::from_text(WARM)?;
    assert_eq!(warm.button.normal.background, Color::new(120, 60, 40, 255));
    assert_eq!(warm.slider, Theme::default().slider);
    let file = std::env::temp_dir().join("brightkiln_warm.txt");
    warm.save(&file)?;

    let mut ui = Ui::new(300, 160);
    match Theme::load(&file) {
        Ok(theme) => ui.set_theme(theme)?,
        Err(e) => println!("theme not loaded: {e}"), // keep the old look, say what is wrong
    }
    assert_eq!(ui.theme(), &warm);
    Ok(())
}
```

`demos/ui/ui_demo.rs` keeps its light theme in `demos/ui/themes/light.txt` and reloads it with F5.

### Fonts and images

The built-in font is there from the start. `register_font` adds another (the UI takes it over) and `set_font` uses it
for one widget. Images work the same way: `register_image` copies a `Surface`, an image widget shows it, `set_tint`
colours it, and `update_image` replaces its pixels later (any size).

```rust
use brightkiln::ui::{Align, Anchor, DrawCmd, Ui};
use brightkiln::{Color, Font, Surface};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut ui = Ui::new(320, 120);
    let hud = ui.add_row(ui.root())?;
    ui.set_anchor(hud, Anchor::TopLeft, (8.0, 8.0))?;
    ui.set_gap(hud, 8.0)?;
    ui.set_align(hud, Align::Center)?;

    let mut heart = Surface::new(16, 16);
    heart.circle(8, 8, 7, Color::new(230, 60, 80, 255));
    let heart = ui.register_image(&heart)?;
    for _ in 0..3 {
        ui.add_image(hud, heart)?;
    }
    let score = ui.add_label(hud, "score 120")?;
    // Any font does: Font::from_bytes(&std::fs::read("DejaVuSans.ttf")?)? for one in a file.
    let font = ui.register_font(Font::builtin())?;
    ui.set_font(score, font)?;
    let faded = ui.add_image(hud, heart)?;
    ui.set_tint(faded, Color::new(255, 255, 255, 80))?; // an empty heart
    ui.layout();
    assert_eq!(ui.rect(faded).map(|r| (r.w, r.h)), Some((16, 16))); // an image widget fits its image

    let mut screen = Surface::new(320, 120);
    ui.draw(&mut screen);
    let images = ui.draw_list().iter().filter(|c| matches!(c, DrawCmd::Image { .. })).count();
    assert_eq!(images, 4);
    Ok(())
}
```

### A viewport: the game inside the UI

Editors and tools show the scene in a panel. A **viewport** widget shows a registered image as a render target: draw the
scene into a `Surface`, hand it over with `update_image`, and the viewport shows it stretched over its rectangle. Make
the target the size of the viewport's rectangle to draw it pixel for pixel. Pointer input over a viewport passes
through: the UI does not consume a click there (it only gives the viewport the focus), and `viewport_point` turns a
window position into a position in the image.

```rust
use brightkiln::ui::{Size, Ui};
use brightkiln::{Color, Rect, Surface};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fill = Size::Fill(1.0);
    let yellow = Color::new(240, 200, 80, 255);
    let mut ui = Ui::new(480, 300);
    let main_row = ui.add_row(ui.root())?;
    ui.set_size(main_row, fill, fill)?;
    let target = ui.register_image(&Surface::new(1, 1))?;
    let view = ui.add_viewport(main_row, target)?;
    ui.set_size(view, fill, fill)?;
    let side = ui.add_column(main_row)?;
    ui.set_size(side, Size::Fixed(160.0), fill)?;
    ui.add_button(side, "Add box")?;

    ui.layout();
    let v = ui.rect(view).expect("it is shown");
    let mut scene = Surface::new(v.w as u32, v.h as u32); // the render target, as big as the viewport
    scene.fill(Color::new(30, 60, 40, 255));
    scene.rect(Rect { x: 20, y: 20, w: 40, h: 40 }, yellow);
    ui.update_image(target, &scene)?;

    let (x, y) = (v.x + 30, v.y + 25);
    assert!(!ui.pointer_button(1, true, x, y)); // not consumed: the game handles the click
    assert_eq!(ui.viewport_point(view, x, y), Some((30.0, 25.0)));
    assert_eq!(ui.focused(), Some(view));
    assert_eq!(ui.viewport_point(view, v.x + v.w + 10, v.y), None); // outside the viewport

    let mut screen = Surface::new(480, 300);
    ui.draw(&mut screen);
    assert_eq!(screen.get(v.x + 30, v.y + 30), Some(yellow));
    Ok(())
}
```

With a viewport focused, as with nothing focused, the UI takes only Tab from the keyboard: the arrows and Escape go to
the game.

### A document in a viewport

An image editor shows its canvas in a viewport too. A `View` of `imaging::doc` ([editor
guide](editor.md#the-canvas-view)) as big as the viewport's rectangle draws a document zoomed and panned into it, one
view pixel per screen pixel: `show` puts its pixels into the viewport's image, and `pixel_at` turns the position
`viewport_point` gives into the canvas pixel under the pointer. Each frame, call `update` after the document changed and
`show` again: the view draws in the background and shows what it has (`state` says when it is all there). When the
viewport is resized, `set_size` the view to its new rectangle, with the UI's scale as the view's.

```rust
use brightkiln::imaging::doc::{Document, Layer, View};
use brightkiln::imaging::{Depth, PixelFormat, Raster};
use brightkiln::ui::{Size, Ui};
use brightkiln::{Color, Surface};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut doc = Document::new(640, 400, Depth::U8)?;
    let mut sky = Raster::new(640, 400, PixelFormat::RGBA8)?;
    sky.fill([0.3, 0.5, 0.9, 1.0]);
    doc.push(Layer::pixels("sky", sky))?;

    let mut ui = Ui::new(480, 300);
    let image = ui.register_image(&Surface::new(1, 1))?;
    let port = ui.add_viewport(ui.root(), image)?;
    ui.set_size(port, Size::Fill(1.0), Size::Fill(1.0))?;
    ui.layout();
    let r = ui.rect(port).expect("it is shown");

    let mut view = View::new(r.w as u32, r.h as u32, 1.0)?; // as big as the viewport
    view.fit(&doc);
    view.update(&doc); // draws in the background
    view.wait();
    view.show(&mut ui, image)?; // the viewport shows the document

    let (x, y) = (r.x + r.w / 2, r.y + r.h / 2);
    assert!(!ui.pointer_button(1, true, x, y)); // the click goes to the editor's tools
    let (px, py) = ui.viewport_point(port, x, y).expect("inside the viewport");
    let (cx, cy) = view.pixel_at(px as i64, py as i64); // the canvas pixel under the pointer
    assert!((cx - 320).abs() <= 1 && (cy - 200).abs() <= 1);

    let mut screen = Surface::new(480, 300);
    ui.draw(&mut screen);
    let shown = screen.get(x, y).expect("on the screen");
    let blue = Color::new(77, 128, 230, 255); // 0.3, 0.5 and 0.9 of 255
    assert!(shown.r.abs_diff(blue.r) <= 1 && shown.g.abs_diff(blue.g) <= 1 && shown.b.abs_diff(blue.b) <= 1);
    Ok(())
}
```

### The cursor

A UI knows which cursor its widgets want: an I-beam over text fields, resize arrows over split bars, table column
edges and floating windows' edges, a moving cursor while a panel is dragged. `ui.cursor()` reports it; show it with
the window's `set_cursor` once a frame, after input. A widget can have its own with `set_widget_cursor` (it covers
its descendants too, apart from those with a cursor of their own or of their kind), such as `CursorShape::Crosshair` on
the game's viewport or `Hand` on a link-like button; `None` takes it away.

```rust
use brightkiln::ui::{Size, Ui};
use brightkiln::CursorShape;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut ui = Ui::new(320, 200);
    let name = ui.add_text_input(ui.root(), "Ada")?;
    ui.set_size(name, Size::Fixed(150.0), Size::Fixed(30.0))?;
    ui.layout();
    ui.pointer_moved(10, 10);
    assert_eq!(ui.cursor(), CursorShape::Text); // in a frame: window.set_cursor(ui.cursor())
    Ok(())
}
```

### High-DPI screens: scale

Layout is in logical pixels; the viewport, the draw list and pointer positions are physical. The scale is physical
pixels per logical pixel (0.25 to 16): on a Retina screen with a window twice as many pixels across, set it to 2 and
the UI keeps its size on screen while text and edges get sharper. Edges are rounded to whole pixels, so neighbours
always meet exactly.

```rust
use brightkiln::ui::{Size, Ui};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut ui = Ui::new(800, 600);
    let start = ui.add_button(ui.root(), "Start")?;
    ui.set_size(start, Size::Fixed(100.0), Size::Fixed(30.0))?;
    ui.layout();
    assert_eq!(ui.rect(start).map(|r| (r.w, r.h)), Some((100, 30)));
    ui.set_scale(2.0)?; // the root is now 400 x 300 logical pixels
    ui.layout();
    assert_eq!(ui.rect(start).map(|r| (r.w, r.h)), Some((200, 60)));
    ui.set_viewport(1600, 1200); // the window grew: tell the UI
    assert_eq!(ui.viewport(), (1600, 1200));
    Ok(())
}
```

In a window whose surface follows its size (`BK_SURFACE_FOLLOW`, see "Windows that follow their size"), give the UI the
surface's size as its viewport and the window's scale factor as its scale, once after opening and again on every
`BK_EV_RESIZED`: the event's `a` and `b` are the new surface size in screen pixels and its `fx` the window's factor. The
UI then reflows when the window is resized and is sharp on a high-DPI screen, instead of being stretched:

```rust,no_run
use brightkiln::ui::{Size, Ui};
use brightkiln::{Color, Display, RunEvent, WindowOptions, BK_EV_QUIT, BK_EV_RESIZED, BK_SURFACE_FOLLOW};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = WindowOptions { surface: BK_SURFACE_FOLLOW, ..WindowOptions::new(960, 600) };
    let mut window = Display::open_with(&options, "Tool")?;
    let mut ui = Ui::new(window.surface().width(), window.surface().height());
    ui.set_scale(window.scale_factor() as f32)?;
    let notes = ui.add_text_area(ui.root(), "Resize me")?;
    ui.set_size(notes, Size::Fill(1.0), Size::Fill(1.0))?;

    window.run(60, |window, event| match event {
        RunEvent::Input(e) => {
            if e.kind == BK_EV_RESIZED {
                ui.set_viewport(e.a as u32, e.b as u32);
                ui.set_scale(e.fx).expect("a window's scale factor is in range");
            }
            ui.handle_event(&e);
            e.kind != BK_EV_QUIT
        }
        RunEvent::Frame => {
            window.set_cursor(ui.cursor());
            let screen = window.surface();
            screen.fill(Color::new(20, 24, 36, 255));
            ui.draw(screen);
            true
        }
    })?;
    Ok(())
}
```

A setting of your own (a "bigger text" option, say) goes on top: `ui.set_scale(e.fx * factor)`.

### Drawing on the GPU

`draw_canvas` draws the same UI on a GPU `Canvas`, within 2 per channel of `draw`. A viewport's render target can stay
on the GPU too: draw the scene on an offscreen canvas of the same context, make an image of it with `to_image`, and give
it to the viewport with `set_gpu_image` (the registered image must be the same size). Nothing is read back.

```rust
use brightkiln::gpu::{Canvas, GpuContext};
use brightkiln::ui::{Anchor, Size, Ui};
use brightkiln::{Color, Surface};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let Ok(gpu) = GpuContext::new_headless() else {
        println!("no GPU here");
        return Ok(());
    };
    let orange = Color::new(240, 170, 60, 255);
    let mut screen = Canvas::new(&gpu, 320, 200)?;
    let mut ui = Ui::new(320, 200);
    let target = ui.register_image(&Surface::new(200, 120))?; // the size the GPU image will have
    let view = ui.add_viewport(ui.root(), target)?;
    ui.set_size(view, Size::Fixed(200.0), Size::Fixed(120.0))?;
    ui.set_anchor(view, Anchor::Center, (0.0, 0.0))?;

    let mut scene = Canvas::new(&gpu, 200, 120)?; // offscreen, on the same context as the screen
    for frame in 0..3 {
        scene.clear(Color::new(20, 40, 70, 255));
        scene.fill_circle(40 + frame * 40, 60, 18, orange);
        ui.set_gpu_image(target, scene.to_image()?)?;
        screen.clear(Color::new(10, 10, 20, 255));
        ui.draw_canvas(&mut screen);
    }
    let r = ui.rect(view).expect("it is shown");
    assert_eq!(screen.read_pixels()?.get(r.x + 120, r.y + 60), Some(orange));
    Ok(())
}
```

In a GPU window, draw on `window.canvas()` and make the offscreen canvas with `Canvas::new(window.context(), w, h)`.

### Your own renderer: the draw list

`draw_list()` gives the commands that draw the UI (and ends the frame, like `draw`), in physical pixels and back to
front: filled rectangles, outlines drawn inward, text (top-left corner, size, colour, font id), laid-out text (labels
that wrap or are styled), images (with a source rectangle and a tint) and clip rectangles to push and pop. Anything
that can draw those can draw the UI, so the toolkit is not tied to brightkiln's renderers.

```rust
use brightkiln::ui::{DrawCmd, Ui};
use brightkiln::Surface;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut ui = Ui::new(200, 80);
    ui.add_button(ui.root(), "Hi")?;

    // A tiny renderer: rectangles and outlines only, with brightkiln's drawing calls (a full one also honours the
    // clips).
    let mut screen = Surface::new(200, 80);
    let mut seen = Vec::new();
    for command in ui.draw_list() {
        seen.push(match command {
            DrawCmd::Rect { rect, color } => {
                screen.rect(*rect, *color);
                "rect"
            }
            DrawCmd::RectOutline { rect, thickness, color } => {
                screen.rect_outline(*rect, *thickness, *color);
                "outline"
            }
            DrawCmd::Text { text, .. } => {
                assert_eq!(text, "Hi");
                "text"
            }
            DrawCmd::PushClip(_) => "push clip", // the root clips
            DrawCmd::PopClip => "pop clip",
            _ => "something else",
        });
    }
    assert_eq!(seen, ["push clip", "rect", "outline", "text", "pop clip"]);
    Ok(())
}
```

`demos/ui/ui_demo.rs` puts all of this together: a settings panel with every kind of widget next to a small game in a
viewport with a HUD over it, theme and scale switching, keyboard, mouse and gamepad navigation, in a window that
follows its size at the screen's pixel density, with the UI's cursor. `demos/input/actions_demo.rs`
builds its controls screen from these widgets.

### Immediate style: a panel as code

Some panels mirror your game's state so closely that keeping widgets in step with it is most of the work: a debug
overlay listing live enemies, a quick tuning panel, an editor's list of objects. For those, the `imm_*` calls let you
describe the panel as code that runs every frame, in the order things appear, and keep no widget ids at all:

```rust
use brightkiln::ui::{Ui, UiError, WidgetId};
use brightkiln::Surface;

struct Game {
    gravity: f32,
    god_mode: bool,
    spawned: u32,
    enemies: Vec<String>,
}

fn debug_panel(ui: &mut Ui, panel: WidgetId, game: &mut Game) -> Result<(), UiError> {
    ui.imm_begin(panel)?;
    ui.imm_label(&format!("{} enemies", game.enemies.len()))?;
    ui.imm_checkbox("God mode", &mut game.god_mode)?;
    ui.imm_begin_row()?;
    ui.imm_label("Gravity")?;
    ui.imm_slider(0.0, 20.0, &mut game.gravity)?;
    ui.imm_end_scope()?;
    let mut killed = None;
    for (i, name) in game.enemies.iter().enumerate() {
        ui.imm_id(name)?; // one row per enemy, followed by its name
        ui.imm_begin_row()?;
        ui.imm_label(name)?;
        if ui.imm_button("Kill")? {
            killed = Some(i);
        }
        ui.imm_end_scope()?;
    }
    if let Some(i) = killed {
        game.enemies.remove(i);
    }
    if ui.imm_button("Spawn")? {
        game.spawned += 1;
        game.enemies.push(format!("enemy{}", game.spawned));
    }
    ui.imm_end()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut ui = Ui::new(320, 240);
    let panel = ui.add_column(ui.root())?;
    ui.set_gap(panel, 4.0)?;
    let mut game =
        Game { gravity: 9.8, god_mode: false, spawned: 0, enemies: vec!["bat".to_string(), "slime".to_string()] };

    debug_panel(&mut ui, panel, &mut game)?;
    let first = ui.children(panel).unwrap().to_vec();
    debug_panel(&mut ui, panel, &mut game)?;
    assert_eq!(ui.children(panel).unwrap(), first); // the same widgets, frame after frame

    // Click the first enemy's Kill button; the next frame's call answers it.
    let kill = ui.children(first[3]).unwrap()[1];
    ui.layout();
    let r = ui.rect(kill).expect("it is shown");
    ui.pointer_button(1, true, r.x + 2, r.y + 2);
    ui.pointer_button(1, false, r.x + 2, r.y + 2);
    debug_panel(&mut ui, panel, &mut game)?;
    ui.draw(&mut Surface::new(320, 240)); // ends the frame: the click has been answered
    debug_panel(&mut ui, panel, &mut game)?; // this frame's calls no longer make the "bat" row: it is removed
    assert!(game.enemies == ["slime"] && !ui.contains(first[3]));
    Ok(())
}
```

How it works: the first frame's calls make ordinary widgets; later frames reuse them, matching each call to last
frame's call of the same kind at the same place among same-kind calls in its scope (a row, column or grid opened with
`imm_begin_row` and the like, closed with `imm_end_scope`), or with the same `imm_id` just before it. Widgets whose call
did not come in a frame are removed when the frame ends, and the panel's children follow the order of the calls. Give
list items an id (above, each enemy's row), so that removing one item keeps the widgets of the others with them: their
focus and hover stay where they were.

Values go both ways. `imm_checkbox`, `imm_slider` and `imm_text_input` borrow your value: if the user changed the widget
since the last frame they write the new one into it and return `true`, otherwise the widget shows yours. A button
returns `true` in the frame after its click, until `draw` ends that frame, so call the panel between handling input and
drawing, once per frame.

The widgets are ordinary ones, so everything else in this chapter applies to them: `imm_last()` is the widget of the
last call, and `imm_created()` says whether that call just made it, which is the moment to style it once. Themes, focus,
keyboard and gamepad navigation work as before, and a retained menu and an immediate panel can share one `Ui`.

### Tool panels: splits, tabs, docking, views and text editing

The same toolkit builds editor-style tools. **Splits** (`add_split`) share their room between panes with bars the
user drags; **tabs** (`add_tabs`) show one page at a time (`set_tab_title`, `select_tab`; drag a header to reorder);
**scroll boxes** (`add_scroll`) scroll whatever is in them with the wheel (`pointer_wheel`, or `handle_event`),
scrollbars, Page Up/Down and dragging.

A **dock** (`add_dock`) arranges named panels the user can rearrange by dragging their tabs: onto another stack, to a
side of one (the drop targets show while dragging), or out into a floating window. `dock_move` does the same from
code, with a `DockTarget` (`Tab`, `Split`, `Float`). Each change queues `Docked`; save the arrangement with
`dock_layout_text` or `save_dock_layout` and put it back next run with `set_dock_layout_text` or `load_dock_layout`.

**Views** show your data without copying it: `add_list`, `add_tree` and `add_table` ask a `RowSource` for the rows
they show, so a list of a million items costs only the visible rows. Rows are named by keys you choose, which the
selection (`selection`, in a `SelectionMode`), the cursor (`view_cursor`) and expanded rows keep across changes; call
`view_invalidate` when your data changes. Typing while a view has focus finds a row by its first cell (`type_text` does
it; `Multi` views also select by a rubber band dragged from empty space), and rows marked `movable` can be dragged
among their siblings: the view queues `RowMoved` with the row's `key` and new `index`, and your data moves it. A **text
area** (`add_text_area`) edits many lines with selection, undo (`undo`, Ctrl+Z), the clipboard (`set_clipboard`
connects the system's), wrapping (`set_wrap`) and IME composition (`ime_preedit`, `ime_commit`). Call `step(dt)` on
your fixed step: it times double clicks and undo groups.

The view owns its source, a `Box<dyn RowSource>`. A source of data that never changes can own it, as here; share data
that the rest of the program changes through an `Arc<Mutex<...>>`, as the property inspector does below.

```rust
use brightkiln::actions::Mods;
use brightkiln::keys::BK_K_DOWN;
use brightkiln::ui::{DockSide, DockTarget, RowSource, Size, Ui, UiEventKind, ViewRow};

/// An outline of the game's objects: kinds at the top (keys 1, 2), objects under them (key kind * 100 + i).
struct Scene(Vec<(&'static str, Vec<&'static str>)>);

impl RowSource for Scene {
    fn count(&mut self, parent: Option<u64>) -> usize {
        match parent {
            None => self.0.len(),
            Some(kind) => self.0.get(kind as usize - 1).map_or(0, |(_, objects)| objects.len()),
        }
    }

    fn row(&mut self, parent: Option<u64>, index: usize, row: &mut ViewRow) {
        match parent {
            None => {
                row.key = index as u64 + 1;
                row.has_children = true;
                row.cell(self.0[index].0);
            }
            Some(kind) => {
                row.key = kind * 100 + index as u64;
                row.cell(self.0[kind as usize - 1].1[index]);
            }
        }
    }

    fn parent(&mut self, key: u64) -> Option<u64> {
        (key >= 100).then_some(key / 100)
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let fill = Size::Fill(1.0);
    let mut editor = Ui::new(960, 600);
    let dock = editor.add_dock(editor.root())?;
    editor.set_size(dock, fill, fill)?;
    let outline = editor.add_dock_panel(dock, "outline", "Outline")?;
    let script = editor.add_dock_panel(dock, "script", "Script")?;
    editor.dock_move(outline, DockTarget::Split { node: dock, side: DockSide::Left })?; // along the dock's left edge

    let tree = editor.add_tree(outline)?;
    editor.set_size(tree, fill, fill)?;
    let scene = Scene(vec![("Enemies", vec!["bat", "slime"]), ("Pickups", vec!["coin"])]);
    editor.set_view_source(tree, Box::new(scene))?;
    editor.set_expanded(tree, 1, true)?;
    let code = editor.add_text_area(script, "on_hit():\n    lives -= 1\n")?;
    editor.set_size(code, fill, fill)?;

    editor.focus(tree)?;
    editor.set_view_cursor(tree, 100)?;
    editor.key(BK_K_DOWN, true, Mods::NONE); // the user picks "slime"
    while let Some(e) = editor.poll() {
        if e.widget == tree && e.kind == UiEventKind::Changed {
            println!("selected {:?}", editor.selection(tree)); // Some([101])
        }
    }
    assert_eq!(editor.selection(tree), Some(vec![101]));
    let layout = editor.dock_layout_text(dock)?; // keep it with the project
    assert!(layout.starts_with("brightkiln dock 1\nsplit horizontal\n"));
    Ok(())
}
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

Panels are stored by name, so the text restores an arrangement in a later run that adds the same panels; wrong text is
a `DockLayoutError::Parse` with its line, and nothing changes.

#### Tool panels as code

The immediate calls build panels too: `imm_begin_split` makes each call inside a pane, `imm_begin_scroll` opens a scroll
box, and `imm_begin_tabs` holds pages opened with `imm_begin_tab(title)`; `imm_end_scope` closes each of them. What the
user changes stays in the widgets: bar drags (give a pane its first share with `imm_pane_weight`, which only applies in
the frame that makes the pane), scrolling, the shown page and the order of dragged tabs, since a tabs scope keeps its
pages where the user put them (a new page goes at the end). Call a hidden page's content anyway, or its widgets go;
`imm_begin_tab` returns whether the page shows, to skip expensive work. For a docked editor, keep the dock retained and
give each dock panel its own immediate frame, one after another:

```rust
use brightkiln::ui::{DockSide, DockTarget, Size, Ui, UiError, WidgetId};

fn frame(ui: &mut Ui, outliner: WidgetId, props: WidgetId, picked: &mut &'static str) -> Result<(), UiError> {
    ui.imm_begin(outliner)?;
    ui.imm_begin_scroll()?;
    for name in ["camera", "light", "cube"] {
        ui.imm_id(name)?;
        if ui.imm_button(name)? {
            *picked = name;
        }
    }
    ui.imm_end()?; // closes the scopes left open too

    ui.imm_begin(props)?;
    ui.imm_begin_tabs()?;
    ui.imm_begin_tab("Object")?;
    ui.imm_label(&format!("Selected: {picked}"))?;
    ui.imm_end_scope()?;
    ui.imm_begin_tab("World")?;
    ui.imm_label("Gravity 9.8")?;
    ui.imm_end()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut ui = Ui::new(640, 360);
    let dock = ui.add_dock(ui.root())?;
    ui.set_size(dock, Size::Fill(1.0), Size::Fill(1.0))?;
    let outliner = ui.add_dock_panel(dock, "outliner", "Outliner")?;
    let props = ui.add_dock_panel(dock, "props", "Properties")?;
    let stack = ui.parent(outliner).expect("a panel is in a stack");
    ui.dock_move(props, DockTarget::Split { node: stack, side: DockSide::Right })?; // beside its stack

    let mut picked = "cube";
    frame(&mut ui, outliner, props, &mut picked)?;
    frame(&mut ui, outliner, props, &mut picked)?;
    assert_eq!(ui.children(outliner).map(|c| c.len()), Some(1)); // the scroll box
    assert_eq!(ui.tab_title(props), Some("Properties"));
    Ok(())
}
```

### Menus, context menus and shortcuts

An editor's commands live in **menus** and **shortcuts**. A menu bar (`add_menu_bar`) holds menus (`add_menu`),
which hold items (`add_menu_item`), separators (`add_menu_separator`) and submenus (a menu added to a menu). A menu
added to any other container is a **context menu**: `set_context_menu` gives it to a widget, and a right click, the
Menu key or Shift+F10 opens it there (`open_menu` opens one from code). Open menus float over everything and stay
inside the window: they flip, move, and scroll when they are taller than it.

Every item runs a **command** (`add_command`), and the same command can run from shortcuts (`bind_shortcut`), so a
menu and its keys never disagree: disable the command (`set_command_enabled`) and its items grey out and its keys do
nothing; make it checkable (`set_command_check`, with `CommandCheck::Check` or one of a `Radio` group) and its items
show the mark. Running a command, from a menu or a key, flips a checkable one and queues a `Command` event with its id:
handle commands, not items.

A shortcut is a `Chord`, a key with modifiers, written as text: `"primary+s"`, `"ctrl+shift+z"`, `"f5"`. `primary` is
Cmd on a Mac and Ctrl elsewhere, so one table serves both (`set_platform` says which conventions the UI follows). A
shortcut works everywhere (`Scope::Global`) or inside a widget (`Scope::Widget`), where it wins over the global one (a
viewport's `b` for the brush, say). A focused text input keeps the keys typing needs, so a plain `b` types a b there
while `primary+s` still saves. Binding keys already bound in the same scope is a `UiError::Shortcut` naming the other
command.

The keyboard reaches the menus as on the desktop: F10 (or a tap of Alt) highlights the bar, Alt+F opens the menu whose
title has `&F`, the arrow keys move, Enter chooses, letters pick items by their mnemonics, and Escape closes one
level, then gives the focus back.

```rust
use brightkiln::actions::Mods;
use brightkiln::keys::{BK_K_B, BK_K_ESCAPE, BK_K_MENU, BK_K_RETURN, BK_K_V};
use brightkiln::ui::{Anchor, Chord, CommandCheck, Platform, Scope, Size, Ui, UiEventKind};
use brightkiln::Surface;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = Ui::new(640, 400);
    app.set_platform(Platform::Other); // Ctrl is primary; Alt+letter opens menus
    let bar = app.add_menu_bar(app.root())?;
    app.set_size(bar, Size::Fill(1.0), Size::Fit)?;
    let image = app.register_image(&Surface::new(64, 64))?;
    let canvas = app.add_viewport(app.root(), image)?;
    app.set_anchor(canvas, Anchor::Bottom, (0.0, 0.0))?;

    let save = app.add_command(Some("file.save"))?;
    let grid = app.add_command(Some("view.grid"))?;
    let brush = app.add_command(Some("tool.brush"))?;
    app.set_command_check(grid, CommandCheck::Check)?;
    app.bind_shortcut(save, Chord::parse("primary+s")?, Scope::Global)?;
    app.bind_shortcut(grid, Chord::parse("primary+quote")?, Scope::Global)?;
    app.bind_shortcut(brush, Chord::parse("b")?, Scope::Widget(canvas))?; // only while the canvas has focus

    let file = app.add_menu(bar, "&File")?;
    app.add_menu_item(file, "&Save", Some(save))?; // shows "Ctrl+S"
    let view = app.add_menu(bar, "&View")?;
    app.add_menu_item(view, "Show &grid", Some(grid))?;
    let context = app.add_menu(app.root(), "Canvas")?;
    app.add_menu_item(context, "&Brush", Some(brush))?;
    app.set_context_menu(canvas, Some(context))?;

    app.key(BK_K_V, true, Mods::ALT); // Alt+V opens View
    app.key(BK_K_RETURN, true, Mods::NONE); // Enter chooses Show grid
    app.focus(canvas)?;
    app.key(BK_K_B, true, Mods::NONE); // the canvas's shortcut
    app.key(BK_K_MENU, true, Mods::NONE); // the canvas's context menu
    assert_eq!(app.open_menus(), [context]);
    app.key(BK_K_ESCAPE, true, Mods::NONE);

    let mut ran = Vec::new();
    while let Some(e) = app.poll() {
        if let UiEventKind::Command { command } = e.kind {
            ran.push(command);
        }
    }
    assert_eq!(ran, [grid, brush]);
    assert!(app.command_checked(grid)?);
    Ok(())
}
```

#### Shortcuts in files

`shortcuts_text` writes the shortcuts of every named command, for a settings file the user can edit, and
`set_shortcuts_text` reads them back: each command it lists gets exactly the shortcuts given, the others keep theirs.
Scopes are named with `set_scope_name` and written in brackets. A wrong line is a `ShortcutError` with its line number,
and nothing changes.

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
a `u32` of your choosing. `set_dialog_default` picks the button Enter presses and `set_dialog_cancel` the result Escape
answers. `open_dialog` shows it centred over a dim (the theme's `dim`), on top of any dialog already open.

While it is open, presses outside it reach nothing, Tab and the arrow keys stay inside, only shortcuts scoped to it
(or to something in it) run, and the menu bar is out of reach; its context menus still work. The focus moves to its
first focusable widget and comes back where it was when it closes. A button (or Enter, or Escape) closes it and queues
`DialogClosed` with the button's `result`: handle that event, as you handle commands. Enter in a text input submits the
input first and then presses the default, so typing a name and pressing Enter does what it should.

`message_dialog` and `question_dialog` are ready-made: a few lines of text and the buttons of a `Buttons` (`Ok`,
`OkCancel`, `YesNo`, `YesNoCancel`), whose results are the codes of `Answer`; they go away once closed. To check what
the user typed before letting a dialog close, make it hold (`set_dialog_hold`): its buttons then queue `DialogResponse`
and you call `close_dialog` yourself.

```rust
use brightkiln::actions::Mods;
use brightkiln::keys::{BK_K_ESCAPE, BK_K_RETURN};
use brightkiln::ui::{Answer, Buttons, Ui, UiError, UiEventKind, WidgetId};

fn handle_events(app: &mut Ui, rename: WidgetId, name: WidgetId) -> Result<Vec<u32>, UiError> {
    let mut closed = Vec::new();
    while let Some(e) = app.poll() {
        match e.kind {
            UiEventKind::DialogResponse { result } if e.widget == rename => {
                if result == 1 && app.text(name) == Some("") {
                    app.message_dialog("Rename layer", "A layer needs a name.")?;
                } else {
                    app.close_dialog(rename, result)?;
                }
            }
            UiEventKind::DialogClosed { result } if e.widget == rename => closed.push(result),
            _ => {}
        }
    }
    Ok(closed)
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = Ui::new(640, 400);
    let rename_button = app.add_button(app.root(), "Rename...")?;

    let rename = app.add_dialog("Rename layer")?;
    let body = app.dialog_body(rename).expect("a dialog has a body");
    app.add_label(body, "New name:")?;
    let name = app.add_text_input(body, "Layer 1")?;
    let ok = app.add_dialog_button(rename, "OK", 1)?;
    app.add_dialog_button(rename, "Cancel", 0)?;
    app.set_dialog_default(rename, Some(ok))?;
    app.set_dialog_cancel(rename, Some(0))?;
    app.set_dialog_hold(rename, true)?; // we check the name before closing

    app.focus(rename_button)?;
    app.open_dialog(rename)?;
    assert_eq!(app.focused(), Some(name)); // the first focusable widget
    app.set_text(name, "")?;
    app.key(BK_K_RETURN, true, Mods::NONE); // an empty name...
    assert!(handle_events(&mut app, rename, name)?.is_empty());
    assert_eq!(app.dialogs().len(), 2); // ...opens a message over the dialog
    app.key(BK_K_RETURN, true, Mods::NONE); // OK closes the message; the focus is back in the input
    app.type_text("Sky");
    app.key(BK_K_RETURN, true, Mods::NONE);
    assert_eq!(handle_events(&mut app, rename, name)?, [1]);
    assert_eq!(app.text(name), Some("Sky"));
    assert!(app.dialogs().is_empty() && app.focused() == Some(rename_button));

    let question = app.question_dialog("Delete", "Delete the layer?\nThis cannot be undone.", Buttons::YesNo)?;
    app.key(BK_K_ESCAPE, true, Mods::NONE); // Escape answers the last button: No
    let answer = std::iter::from_fn(|| app.poll()).find_map(|e| match e.kind {
        UiEventKind::DialogClosed { result } if e.widget == question => Answer::from_code(result),
        _ => None,
    });
    assert_eq!(answer, Some(Answer::No));
    Ok(())
}
```

### Colour pickers

A **colour picker** (`add_color_picker`) is what a paint program's colour dialog holds: an HSV square (saturation
left to right, value bottom to top) beside a hue strip and an alpha strip, the old and new colours, preset swatches
(`set_color_picker_swatches`) and the recent colours, and fields for R, G, B and A, for H, S and V, and for hex. It
keeps the colour as **codes** at a depth of 8 or 16 bits, the depths documents have, so a colour set and read back is
exactly the same, and typing back what a field shows changes nothing; `color_picker_f32` gives it as floats from 0 to 1
for a document's tools. Drag on the square and strips, step them with the arrow keys once focused, or type into a field
and press Enter (or move the focus away): each change queues `Changed` on the picker.

`color_dialog` opens one in a dialog with OK and Cancel; read the colour when its `DialogClosed` comes with result 1.
OK also puts the colour first in the recent colours, which every picker of the `Ui` shows; save them with
`recent_colors_text` and load them with `set_recent_colors_text`.

```rust
use brightkiln::actions::Mods;
use brightkiln::keys::BK_K_RETURN;
use brightkiln::ui::{PickerPart, Ui, UiEventKind};
use brightkiln::Color;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = Ui::new(640, 480);
    let picker = app.add_color_picker(app.root(), [65535, 32768, 0, 65535], 16)?; // an orange, 16 bits a channel
    let swatches = [Color::new(230, 60, 50, 255), Color::new(60, 170, 90, 255), Color::new(50, 120, 220, 255)];
    app.set_color_picker_swatches(picker, &swatches)?;

    let hex = app.color_picker_part(picker, PickerPart::Hex).expect("a picker has a hex field");
    app.focus(hex)?;
    app.set_text(hex, "#2060a0")?; // 8-bit digits scale up exactly
    app.key(BK_K_RETURN, true, Mods::NONE);
    assert_eq!(app.color_picker_value(picker), Some([0x2020, 0x6060, 0xa0a0, 65535]));
    assert_eq!(app.poll().map(|e| (e.widget, e.kind)), Some((picker, UiEventKind::Changed)));
    let [red, _, _, alpha] = app.color_picker_f32(picker).unwrap(); // for a document's tools
    assert!(red < 0.13 && alpha == 1.0);

    let fill = app.color_dialog("Fill colour", [40, 120, 200, 255], 8)?;
    app.key(BK_K_RETURN, true, Mods::NONE); // OK
    let closed = std::iter::from_fn(|| app.poll()).any(|e| e.kind == UiEventKind::DialogClosed { result: 1 });
    assert!(closed);
    let chosen = app.dialog_color_picker(fill).expect("a colour dialog has a picker");
    assert_eq!(app.color_picker_value(chosen), Some([40, 120, 200, 255]));
    assert_eq!(app.recent_colors(), [[40 * 257, 120 * 257, 200 * 257, 65535]]); // kept as 16-bit codes
    app.remove(fill)?; // a colour dialog stays until removed
    Ok(())
}
```

The picker draws its square, strips and swatches into images the UI makes and owns, numbered from `0x80000000`
and freed with the picker. If you draw `draw_list` yourself, `image_pixels` reads them like your own images.

### Thumbnail grids

A **thumbnail grid** (`add_thumbnail_grid`) shows pictures as an image browser does: square thumbnails with a label
under each, in rows that wrap to the grid's width and scroll down. It is a view, so it asks the same `RowSource` as a
list for its items (the top level only: each row's first cell is the label, and its icon shows until the thumbnail
comes), only for those that show, and it has a list's selection (`Multi` at first), cursor and events. A click
selects an item, Ctrl+click toggles one and Shift+click selects a range; the arrows move the cursor by an item or a
row, Page Up and Page Down by the rows that show, Home and End to the ends, and Enter or a double click queues
`Submitted`. A right press on an item moves the cursor there (and selects it, unless it is selected already)
before the grid's context menu opens, so the menu acts on what was clicked.

The grid never loads pictures itself. When an item comes into view without a thumbnail it queues `ThumbnailWanted` with
the item's `key`; answer with `set_thumbnail(grid, key, &surface)`, at once or later when a thread has made it. The grid
keeps a copy that fits its box (`set_thumbnail_size`, 96 logical pixels at first) at the screen's pixel size, shrunk by
an area average and never enlarged, and drops copies to stay under a byte budget (`set_thumbnail_budget`, 64 MiB): the
least recently shown first, and never one that shows. Dropped items, and all of them after a change of scale or size,
are asked for again when they show; `forget_thumbnail` drops copies whose pictures changed. The copies are images the
UI owns, freed with the grid. Pictures in a colour profile other than the screen's go through a map of their own, set
with `set_thumbnail_display`.

```rust
use brightkiln::actions::Mods;
use brightkiln::keys::BK_K_END;
use brightkiln::ui::{RowSource, Size, Ui, UiEventKind, ViewRow};
use brightkiln::{Color, Surface};

/// A folder of 5 000 photos: keys are the photos' numbers (a row's index, unless you set another), labels their names.
struct Photos;

impl RowSource for Photos {
    fn count(&mut self, _parent: Option<u64>) -> usize {
        5000
    }

    fn row(&mut self, _parent: Option<u64>, index: usize, row: &mut ViewRow) {
        row.cell(&format!("IMG_{index:04}.png"));
    }
}

/// The photo with this key, at its full size (here, a flat colour).
fn load(key: u64) -> Surface {
    let mut s = Surface::new(640, 480);
    s.fill(Color::new((key * 40 % 256) as u8, 120, 200, 255));
    s
}

fn wanted(app: &mut Ui) -> Vec<u64> {
    std::iter::from_fn(|| app.poll())
        .filter_map(|e| match e.kind {
            UiEventKind::ThumbnailWanted { key } => Some(key),
            _ => None,
        })
        .collect()
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut app = Ui::new(480, 320);
    let grid = app.add_thumbnail_grid(app.root())?;
    app.set_size(grid, Size::Fill(1.0), Size::Fill(1.0))?;
    app.set_view_source(grid, Box::new(Photos))?;

    app.layout();
    let keys = wanted(&mut app);
    assert!(keys.iter().copied().eq(0..12)); // 4 across, 3 rows: only what shows
    for key in keys {
        app.set_thumbnail(grid, key, &load(key))?;
    }
    let first = app.thumbnail_image(grid, 0).and_then(|image| app.image_pixels(image)).expect("it was just set");
    assert_eq!((first.width(), first.height()), (96, 72));
    assert_eq!((app.thumbnail_count(grid), app.thumbnail_bytes(grid)), (Some(12), Some(12 * 96 * 72 * 4)));

    app.focus(grid)?;
    app.key(BK_K_END, true, Mods::NONE); // the last photo: its row is asked for now
    app.layout();
    assert!(wanted(&mut app).contains(&4999));
    assert_eq!((app.view_cursor(grid), app.selection(grid)), (Some(4999), Some(vec![4999])));
    Ok(())
}
```

### Property inspectors

An editor shows the thing you picked as rows of names and editors: a **property inspector**. You do not build its
widgets; you describe your data with a `PropertySource` and the inspector builds and updates them. `count` says how
many properties there are and `property(index, out)` fills one in: a `key` (a number naming it, unique and stable), a
name, a `PropValue` (which picks the editor: `Bool` a checkbox, `Number` a slider when both bounds are finite and a
number input otherwise, `Text` a text input, `Choice` a button cycling its options, `Color` a swatch and a `#rrggbbaa`
input, `Vector` 2 to 4 number inputs, `Group` a header that folds), a `depth` (rows deeper than a group just before
them belong to it) and `read_only`. When the user edits one, `set(key, value)` gets the new `PropValue`: change your
data and return `true` (an `Edited` event with the key follows), or return `false` to refuse it and the editor goes
back. Text commits on Enter or when it loses the focus.

The inspector owns its source, and the game needs the same data, so they share it: here through an `Arc<Mutex<...>>`.

```rust
use brightkiln::actions::Mods;
use brightkiln::keys::BK_K_RETURN;
use brightkiln::ui::{PropValue, Property, PropertySource, Size, Ui, UiEventKind};
use std::sync::{Arc, Mutex};

struct Player {
    name: String,
    speed: f32,
    team: usize,
    visible: bool,
}

struct PlayerProps(Arc<Mutex<Player>>);

impl PropertySource for PlayerProps {
    fn count(&self) -> usize {
        6
    }

    fn property(&self, index: usize, out: &mut Property) {
        let p = self.0.lock().unwrap();
        *out = match index {
            0 => Property::new(1, "Player", PropValue::Group),
            1 => Property::new(2, "Name", PropValue::Text(p.name.clone())),
            2 => Property::new(3, "Speed", PropValue::number(p.speed, 0.0, 10.0, 0.5)),
            3 => Property::new(4, "Team", PropValue::choice(p.team, &["Red", "Blue"])),
            4 => Property::new(5, "Visible", PropValue::Bool(p.visible)),
            _ => Property { read_only: true, ..Property::new(6, "Kind", PropValue::Text("hero".to_string())) },
        };
        out.depth = u8::from(index > 0); // all of them in the group
    }

    fn set(&mut self, key: u64, value: &PropValue) -> bool {
        let mut p = self.0.lock().unwrap();
        match (key, value) {
            (2, PropValue::Text(name)) if !name.trim().is_empty() => p.name = name.trim().to_string(),
            (3, PropValue::Number { value, .. }) => p.speed = *value,
            (4, PropValue::Choice { index, .. }) => p.team = *index,
            (5, PropValue::Bool(on)) => p.visible = *on,
            _ => return false, // an empty name: refused, the input goes back to the name
        }
        true
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let player = Arc::new(Mutex::new(Player { name: "Ada".to_string(), speed: 4.0, team: 0, visible: true }));
    let mut ui = Ui::new(400, 300);
    let inspector = ui.add_inspector(ui.root())?;
    ui.set_size(inspector, Size::Fill(1.0), Size::Fill(1.0))?;
    ui.set_inspector_source(inspector, Some(Box::new(PlayerProps(player.clone()))))?;

    // The user renames the player: select the text, type, press Enter.
    let name = ui.inspector_widget(inspector, 2).expect("the name's row shows");
    ui.focus(name)?;
    ui.set_text_selection(name, 0, 3)?;
    ui.type_text("Grace");
    ui.key(BK_K_RETURN, true, Mods::NONE);
    ui.key(BK_K_RETURN, false, Mods::NONE);
    // ...and clicks the team button, which picks the next team.
    ui.layout();
    let team = ui.inspector_widget(inspector, 4).and_then(|w| ui.rect(w)).expect("the team's row shows");
    ui.pointer_button(1, true, team.x + 3, team.y + 3);
    ui.pointer_button(1, false, team.x + 3, team.y + 3);
    let mut edits = Vec::new();
    while let Some(e) = ui.poll() {
        if let UiEventKind::Edited { key } = e.kind {
            edits.push(key);
        }
    }
    assert_eq!(edits, [2, 4]);

    // The game changed the data: the inspector reads it again, keeping the focus and folding.
    player.lock().unwrap().speed = 7.5;
    ui.inspector_refresh(inspector)?;
    let speed = ui.inspector_widget(inspector, 3).and_then(|w| ui.value(w));
    let p = player.lock().unwrap();
    assert_eq!((p.name.as_str(), p.team, speed), ("Grace", 1, Some(7.5)));
    Ok(())
}
```

The inspector reads its source only when it gets it and on `inspector_refresh`, so call that when your data changes
from elsewhere (the game moved the object, an undo); between those calls, `property` must give the same answers. The
rows are matched by key, so a refresh keeps what the user is doing. `inspector_widget(inspector, key)` gives a row's
editor to focus or style (`None` when it is folded away), `set_inspector_name_width` sets the name column (120 by
default), and `set_inspector_expanded` folds groups from code (the user's folding queues `Expanded` and `Collapsed`).
The source's methods run inside `Ui` calls, so do not hold the lock while calling the `Ui`: a `Mutex` that is locked
already would wait for itself.

### Animation

Menus feel alive when things slide and fade. `ui.animate(widget, anim)` moves one property of a widget from where it
is to a target over some seconds; make the `Anim` with `Anim::offset(dx, dy, seconds)` (where the widget and its
children are drawn), `opacity` (0 to 1), `tint` (a background colour), `size` (the sizes become fixed), `scroll` (a
scroll box) or `value` (a slider), and add `.ease(...)` (an `Ease`: `Linear`, `InQuad`, `OutQuad`, the default,
`InOutQuad`, `OutBack` with a little overshoot, `Step`) or `.delay(seconds)`. Animations move only with `ui.step`, the
clock you already advance on your fixed step, so they are deterministic and a test can drive them. Each one that ends
queues an `AnimDone` event with its id, which is how you chain them; a new animation of the same property replaces the
running one from where it is, and a zero duration lands on the next step.

```rust
use brightkiln::ui::{Anim, AnimProp, Ease, Ui, UiEventKind};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut ui = Ui::new(320, 200);
    let menu = ui.add_column(ui.root())?;
    let play = ui.add_button(menu, "Play")?;

    // Fade the button out over half a second, and slide the menu off to the right after a short wait.
    let fade = ui.animate(play, Anim::opacity(0.0, 0.5).ease(Ease::Linear))?;
    ui.animate(menu, Anim::offset(40.0, 0.0, 0.4).delay(0.1))?;
    ui.step(0.25)?;
    assert_eq!(ui.anim_value(play, AnimProp::Opacity).map(|v| v[0]), Some(0.5));
    assert!(ui.animating(menu));
    ui.step(0.3)?; // both are over
    let done: Vec<_> = std::iter::from_fn(|| ui.poll()).map(|e| e.kind).collect();
    assert!(done.len() == 2 && done.contains(&UiEventKind::AnimDone { anim: fade }));

    // A slide in from the left: jump there (zero duration lands on the next step), then slide back.
    ui.animate(menu, Anim::offset(-200.0, 0.0, 0.0))?;
    ui.step(1.0 / 60.0)?;
    assert_eq!(ui.anim_value(menu, AnimProp::Offset).map(|v| (v[0], v[1])), Some((-200.0, 0.0)));
    ui.animate(menu, Anim::offset(0.0, 0.0, 0.3).ease(Ease::OutBack))?;
    ui.finish_anims(menu)?; // skip to the end (a "Skip" button, a test)
    assert_eq!(ui.anim_value(menu, AnimProp::Offset).map(|v| (v[0], v[1])), Some((0.0, 0.0)));
    Ok(())
}
```

Offset and opacity change only how a widget is drawn; it is still clicked where the layout put it. `cancel_anim`
stops one where it is (no event) and `animating` says whether any is running or waiting. In immediate style,
`imm_animate(anim)` right after a call animates that call's widget and starts only when the target changes, so it can
run every frame. For whole themes, three transition times (seconds, 0 for off) make the toolkit animate itself:
`hover_fade` blends a widget's colours when it is hovered or pressed, `tab_slide` slides a newly shown tab page in,
`float_fade` fades a new floating window in:

```rust
use brightkiln::ui::{Theme, Ui};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut ui = Ui::new(320, 200);
    ui.set_theme(Theme { hover_fade: 0.12, tab_slide: 0.2, ..Theme::default() })?;
    assert_eq!(ui.theme().tab_slide, 0.2);
    Ok(())
}
```

### Pitfalls

- **The game reacts to clicks on the menu.** Skip every event `handle_event` returns `true` for.
- **Nothing happens on click.** A click is a press *and* a release inside the widget; events come from `poll` (or
  `clicked`, until the next `draw`).
- **The arrows stop moving the player.** A widget other than a viewport has the focus and takes them: `clear_focus()`
  or focus the viewport when the player goes back to the game (the `Back` event is the moment).
- **My own `set_value` did not fire `Changed`.** On purpose: only the user's changes queue events.
- **`NoSuchWidget`.** The id was removed (with its parent, perhaps); ids are never reused.
- **An immediate panel's widgets swap their focus or values when a list changes.** Give the list items an `imm_id`.
- **`imm_button` never returns `true`.** Run the panel once per frame between input and `draw`: `draw` ends the frame.
- **`imm_begin` fails after an error.** A `?` that leaves a panel half way leaves its frame open: call `imm_end` before
  the next one.
- **`set_gpu_image` fails.** The registered image and the GPU image must be the same size; the GPU image must also come
  from the context of the canvas you draw on.
- **A view shows stale rows.** Call `view_invalidate` after your data changes; until then the view keeps what it was
  told. Keys must stay the same for the same item, or the selection jumps.
- **Double clicks never happen.** They are timed on the UI's clock: call `step(dt)` on your fixed step. Animations
  and theme transitions move only with it too.
- **An inspector shows old values.** Call `inspector_refresh` after your data changes outside the inspector.
- **An inspector's text edit did nothing.** Text commits on Enter or when the input loses the focus, and `set` may
  have refused it (return `true` to accept).
- **An animated widget is clicked where it was.** Offsets and opacity change drawing only; animate the size or change
  the layout to move what is hit.

## 17. Entities and systems

For a game with many things in it, `brightkiln::ecs` keeps them as **entities** (small ids) with **components** (your
structs) and runs your game logic as **systems** over them, once per fixed step. Everything comes out in a fixed order,
so the same inputs give the same game.

### Components and queries

A component is a struct wrapped in `bk_component!`, which lets the world list its fields (that is what saving and the
inspector use); the struct must have a `Default`. The built-ins (`Name`, `Transform2D`, ...) are always there. A query
names what it wants as a tuple of references and gives each matching entity with them.

```rust
use brightkiln::bk_component;
use brightkiln::ecs::{Name, World};

bk_component! {
    #[derive(Clone, Debug, Default, PartialEq)]
    pub struct Health { pub hp: i32, pub max: i32 }
}
bk_component! {
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Team { pub blue: bool }
}

fn main() {
    let mut world = World::new();
    let hero = world.spawn();
    world.insert(hero, Name::new("hero"));
    world.insert(hero, Health { hp: 7, max: 10 });
    world.insert(hero, Team { blue: true });
    let goblin = world.spawn();
    world.insert(goblin, Health { hp: 3, max: 3 });

    assert_eq!(world.get::<Health>(hero), Some(&Health { hp: 7, max: 10 }));
    if let Some(mut health) = world.get_mut::<Health>(hero) {
        health.hp = 8;
    }
    let with_health: Vec<_> = world.query::<&Health>().into_iter().map(|(e, _)| e).collect();
    assert_eq!(with_health, [hero, goblin]);
    let no_team: Vec<_> = world.query::<&Health>().without::<Team>().into_iter().map(|(e, _)| e).collect();
    assert_eq!(no_team, [goblin]);

    let before = world.tick();
    world.advance_tick();
    for (_, (mut health, team)) in world.query_mut::<(&mut Health, &Team)>() {
        health.hp += if team.blue { 1 } else { 0 };
    }
    let changed: Vec<_> = world.query::<&Health>().changed::<Health>(before).into_iter().map(|(e, _)| e).collect();
    assert_eq!(changed, [hero]);
}
```

`changed` and `added` find components changed or added after a tick: writing through a `Mut` marks the component. The
world's tick advances before each system, so a system asks for changes since `ctx.last_run`.

### Systems, commands and events

A `Schedule` runs named systems in order. A system is a function or closure over the world and a `SystemCtx`. A query
borrows the world, so spawning, destroying and adding or removing components while you go through one is done with the
system's **commands**, which are applied when it returns. Events are components too; they are sent to everyone and kept
for two steps, and each system reads each one once.

```rust
use brightkiln::bk_component;
use brightkiln::ecs::{Destroyed, Entity, EventCursor, Schedule, SystemCtx, World};

bk_component! {
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Health { pub hp: i32 }
}
bk_component! {
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Hurt { pub who: Entity, pub amount: i32 }
}

fn poison(world: &mut World, _ctx: &mut SystemCtx) {
    let sick: Vec<Entity> = world.query::<&Health>().into_iter().map(|(e, _)| e).collect();
    for who in sick {
        world.send_event(Hurt { who, amount: 2 });
    }
}

fn apply_damage(world: &mut World, ctx: &mut SystemCtx) {
    let hits: Vec<Hurt> = ctx.read::<Hurt>(world).into_iter().copied().collect();
    for hurt in hits {
        if let Some(mut health) = world.get_mut::<Health>(hurt.who) {
            health.hp -= hurt.amount;
            if health.hp <= 0 {
                ctx.commands.destroy(hurt.who);
            }
        }
    }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut world = World::new();
    let (a, b) = (world.spawn(), world.spawn());
    world.insert(a, Health { hp: 3 });
    world.insert(b, Health { hp: 10 });

    let mut schedule = Schedule::new();
    schedule.add("damage", apply_damage)?;
    schedule.add_before("damage", "poison", poison)?;
    assert_eq!(schedule.names(), ["poison", "damage"]);
    for _ in 0..2 {
        schedule.run(&mut world, 1.0 / 60.0)?;
    }
    assert!(!world.alive(a));
    assert_eq!(world.get::<Health>(b), Some(&Health { hp: 6 }));

    let mut gone = EventCursor::new();
    let destroyed: Vec<Entity> = world.read_events::<Destroyed>(&mut gone).iter().map(|d| d.entity).collect();
    assert_eq!(destroyed, [a]);
    Ok(())
}
```

### The hierarchy and transforms

Entities form a tree. A `Transform2D` is relative to the parent; `propagate_transforms` works out every entity's
`GlobalTransform2D` in the world (angles in degrees, clockwise on screen). `destroy` takes the children with it;
`destroy_keep_children` hands them to the grandparent where they were. `set_parent`'s last argument is the place among
the siblings: `usize::MAX` puts the child last.

```rust
use brightkiln::collide::Vec2;
use brightkiln::ecs::{propagate_transforms, GlobalTransform2D, Transform2D, World};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut world = World::new();
    let (ship, turret) = (world.spawn(), world.spawn());
    world.insert(ship, Transform2D { angle: 90.0, ..Transform2D::at(Vec2::new(100.0, 50.0)) });
    world.insert(turret, Transform2D::at(Vec2::new(10.0, 0.0)));
    world.set_parent(turret, Some(ship), usize::MAX)?;
    propagate_transforms(&mut world);
    let at = world.get::<GlobalTransform2D>(turret).unwrap().pos;
    assert!((at.x - 100.0).abs() < 1e-3 && (at.y - 60.0).abs() < 1e-3); // 10 to its right, turned 90 degrees
    assert_eq!((world.children(ship), world.roots()), (vec![turret], vec![ship]));

    world.set_parent_keep_global(turret, None, usize::MAX)?; // detach, staying put
    propagate_transforms(&mut world);
    assert_eq!(world.parent(turret), None);
    assert!((world.get::<GlobalTransform2D>(turret).unwrap().pos.y - 60.0).abs() < 1e-3);
    Ok(())
}
```

### Saving worlds

A world turns into readable text and back; loading adds the entities after the ones already there, and returns the new
roots. The text names components, so register yours in the world that loads (inserting one registers it too).

```rust
use brightkiln::bk_component;
use brightkiln::ecs::{Name, World};

bk_component! {
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Coins { pub count: u32 }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join("brightkiln_level.world");
    let mut world = World::new();
    let hero = world.spawn();
    world.insert(hero, Name::new("hero"));
    world.insert(hero, Coins { count: 12 });
    world.save(&file)?;

    let mut again = World::new();
    again.register::<Coins>()?; // loading needs the same components
    let roots = again.load(&file)?;
    assert_eq!(again.get::<Coins>(roots[0]), Some(&Coins { count: 12 }));
    assert_eq!(again.get::<Name>(roots[0]), Some(&Name::new("hero")));

    let e = again.load_text("brightkiln-world 1\nentity #1\n  Nope x=1\n").unwrap_err();
    assert_eq!(e.line, 3);
    println!("{e}");
    Ok(())
}
```

A **prefab** is a template entity (with its children) that the world keeps by name: `define_prefab(name, root)`
makes one from an entity (which becomes its first instance), and `instantiate(name, parent)` makes another. Prefabs are
saved with the world, and each instance is written as its differences from its prefab. The same world, prefabs included,
can also be written as JSON, XML or the binary form (`to_json`, `save_data`, `load_json`, `load_data_file`), on its own
or inside a bigger file such as a save game (chapter 18):

```rust
use brightkiln::data::WriteOptions;
use brightkiln::ecs::{Name, World};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut world = World::new();
    let coin = world.spawn();
    world.insert(coin, Name::new("coin"));
    world.define_prefab("Coin", coin)?;
    let first = world.instantiate("Coin", None)?;
    world.insert(first, Name::new("lucky coin")); // an instance that differs from its prefab
    let text = world.to_text();
    let json = world.to_json(&WriteOptions::compact())?;

    let mut again = World::new();
    let roots = again.load_json(&json)?;
    assert_eq!(again.prefab_names(), ["Coin"]);
    assert_eq!(again.get::<Name>(roots[1]), Some(&Name::new("lucky coin")));
    assert!(text.contains("prefab \"Coin\"") && text.contains("entity \"lucky coin\" from \"Coin\""));
    Ok(())
}
```

### Built-in components, syncs and drawing

The built-in components cover the usual game objects: `Velocity`, `Sprite`, `SpriteAnim`, `Collider`, `Emitter`
and `CameraFollow`. **Syncs** connect them to the physics world, animations, particles and the camera; each is a
system, so a whole game step is one `Schedule`, in this order. A sync shares what it drives with the rest of your
program through an `Arc<Mutex<...>>`:

```rust
use brightkiln::collide::{self, BodyKind, Vec2};
use brightkiln::ecs::{self, AnimSync, CameraFollow, CameraSync, Collider, PhysicsSync, Schedule};
use brightkiln::ecs::{Sprite, SpriteAnim, SystemCtx, Transform2D, World};
use brightkiln::{Animation, Camera2D, Color, Playback, Rect, SpriteSheet, Surface};
use std::sync::{Arc, Mutex};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut world = World::new();
    let hero = world.spawn();
    world.insert(hero, Transform2D::at(Vec2::new(80.0, 20.0)));
    world.insert(hero, Collider::rect(BodyKind::Dynamic, 8.0, 8.0));
    world.insert(hero, Sprite { pivot: Vec2::new(4.0, 4.0), ..Sprite::new(1) }); // image 1: the number is yours
    world.insert(hero, SpriteAnim::new("walk"));
    world.insert(hero, CameraFollow::default());

    let mut physics = collide::World::new(64.0)?;
    physics.set_gravity(Vec2::new(0.0, 300.0));
    let camera = Arc::new(Mutex::new(Camera2D::new(Rect { x: 0, y: 0, w: 160, h: 120 })?));
    let mut anims = AnimSync::new();
    anims.add_clip("walk", Animation::new(&[0, 1], 0.1, Playback::Loop).expect("two frames"));

    let mut step = Schedule::new();
    step.add("velocity", |w: &mut World, ctx: &mut SystemCtx| ecs::integrate_velocity(w, ctx.dt))?;
    step.add("physics", PhysicsSync::new(Arc::new(Mutex::new(physics))))?;
    step.add("transforms", |w: &mut World, _: &mut SystemCtx| ecs::propagate_transforms(w))?;
    step.add("animation", anims)?;
    step.add("camera", CameraSync::new(camera.clone()))?;
    for _ in 0..30 {
        step.run(&mut world, 1.0 / 60.0)?;
    }

    let mut picture = Surface::new(16, 8);
    picture.fill(Color::new(250, 200, 60, 255));
    let sheet = SpriteSheet::grid(16, 8, 8, 8).expect("two frames of 8 x 8");
    let mut screen = Surface::new(160, 120);
    let camera = camera.lock().unwrap();
    let image = |key: u32| (key == 1).then_some((&picture, Some(&sheet)));
    ecs::draw_sprites(&mut screen, &ecs::sprite_draws(&world), Some(&camera), &image);
    assert!(world.get::<Transform2D>(hero).unwrap().pos.y > 20.0); // it fell
    assert_eq!(world.get::<Sprite>(hero).unwrap().frame, 1); // and walked
    Ok(())
}
```

`ecs::draw_sprites_gpu` draws the same list onto a GPU `Canvas` (with `GpuImage` pictures). An `EmitterSync` makes
particle emitters from named presets the same way.

### Inspecting a world

An editor shows a world with `ecs::Outliner` (the hierarchy, in a tree) and `ecs::EntityInspector` (one entity's
components, editable). Both are sources for the UI of chapter 16, so they share the world through an
`Arc<Mutex<World>>`:

```rust
use brightkiln::collide::Vec2;
use brightkiln::ecs::{Entity, EntityInspector, Name, Outliner, Transform2D, World};
use brightkiln::ui::Ui;
use std::sync::{Arc, Mutex};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut world = World::new();
    let hero = world.spawn();
    world.insert(hero, Name::new("hero"));
    world.insert(hero, Transform2D::at(Vec2::new(10.0, 20.0)));
    let world = Arc::new(Mutex::new(world));

    let mut ui = Ui::new(480, 320);
    let tree = ui.add_tree(ui.root())?;
    ui.set_view_source(tree, Box::new(Outliner::new(world.clone())))?;
    let panel = ui.add_inspector(ui.root())?;
    ui.set_inspector_source(panel, Some(Box::new(EntityInspector::new(world.clone(), hero))))?;
    ui.layout();
    assert_eq!(ui.view_row_count(tree), Some(1));

    // Another entity was picked: give the panel an inspector for it (here, for none: it shows nothing).
    ui.set_inspector_source(panel, Some(Box::new(EntityInspector::new(world, Entity::default()))))?;
    Ok(())
}
```

## 18. Data formats

Games and tools keep a lot outside their code: levels, settings, saves, tables of enemies, data from the web.
`brightkiln::data` reads and writes four formats with one set of calls: **JSON**, **XML**, **CSV**, and brightkiln's
own compact **binary** form. All four are written here, in brightkiln, and all four read into the same tree, so
what you learn for one works for the others. When a file is wrong, the error says where: line, column, and for
mapped data the field (`players[2].hp`).

### Plain values

A `Document` holds a file's tree. The quickest way in and out: `Document::parse_json` reads text, a `Value` is a plain
copy of any part of it (an enum of nulls, bools, numbers, strings, arrays and objects), and `to_json` writes text.

```rust
use brightkiln::data::{Document, Kind, Value, WriteOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let level = Document::parse_json(r#"{"name": "cave", "size": [64, 32], "gravity": 9.8, "secret": null}"#)?;
    let mut value = level.to_value(level.root()).unwrap();
    let Value::Object(entries) = &mut value else { panic!("not an object") };
    assert_eq!(entries[0], ("name".to_string(), Value::from("cave")));
    entries[1].1 = Value::from(vec![Value::from(80), Value::from(32)]);

    let out = Document::from_value(&value)?;
    let text = out.to_json(out.root(), &WriteOptions::compact())?;
    assert_eq!(text, r#"{"name":"cave","size":[80,32],"gravity":9.8,"secret":null}"#);
    println!("{}", out.to_json(out.root(), &WriteOptions::pretty())?); // indent and tabs are fields too

    let big = Document::parse_json("18446744073709551616")?; // whole numbers of any size stay exact
    assert_eq!(big.kind(big.root()), Some(Kind::BigNum));
    let tenth = Document::parse_json("0.1")?;
    assert_eq!(tenth.node(tenth.root()).unwrap().as_f64(), Some(0.1)); // floats come back to the bit
    Ok(())
}
```

Keys keep the order they were written in. A key given twice is an error unless you ask otherwise (`Duplicates::Last`
keeps the last one, `Duplicates::Keep` them all) in the `ReadOptions` that `Document::read_json` takes. More fields of
`WriteOptions`: `sort_keys`, `ascii_only` (escape everything beyond ASCII) and `non_finite` (JSON has no NaN or
infinity: by default writing one is an error).

`load_json`, `load_xml`, `load_csv` and `load_binary` read a file, and `save_json` and its siblings write one.

### XML

XML has more than objects and lists: elements with attributes, text, comments. They come in as nodes of their own kinds
(`Kind::Element`, `Comment`, `CData`, `Instruction`, `Doctype`; text is a string). The root is the list of the
document's top-level nodes, and `xml_element` finds the one element among them:

```rust
use brightkiln::data::{Document, ReadOptions, WriteOptions, XmlOptions};

const TEXT: &str = r#"<settings version="1">
  <title>Cave</title>
  <spawn x="3" y="12"/>
</settings>"#;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = ReadOptions { xml: XmlOptions { whitespace: false, ..Default::default() }, ..Default::default() };
    let mut doc = Document::read_xml(TEXT.as_bytes(), &options)?; // drops the indentation between elements
    let top = doc.xml_element().expect("a document has an element");
    let settings = doc.node(top).unwrap();
    assert_eq!((settings.name(), settings.attr("version")), (Some("settings"), Some("1")));
    let (title, spawn) = (settings.at(0).unwrap(), settings.at(1).unwrap());
    assert_eq!(title.at(0).and_then(|text| text.as_str()), Some("Cave"));
    assert_eq!(spawn.attr("x"), Some("3")); // attributes are always text

    let spawn = spawn.id();
    doc.set_attr(spawn, "x", "4")?;
    let out = doc.to_xml(top, &WriteOptions::compact())?;
    assert_eq!(out, r#"<settings version="1"><title>Cave</title><spawn x="4" y="12"/></settings>"#);
    Ok(())
}
```

By default everything is kept as written: comments, processing instructions, CDATA sections and whitespace-only
text. Turn them off with the fields of `XmlOptions`: `comments`, `instructions`, `cdata` (CDATA becomes plain text) and
`whitespace`. Only the five predefined entities (`&lt;` and friends) and character references are read; a DOCTYPE is
kept as text and never expanded, so a hostile file cannot make the reader fetch or multiply anything.

### CSV

CSV is a table: an array of rows. Without a header each row is an array of strings; `header` makes each row an object,
and `infer` turns numbers, `true`/`false` and empty fields into numbers, bools and nulls:

```rust
use brightkiln::data::{CsvOptions, Document, ReadOptions, WriteOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let table = "name,hp,boss\nbat,3,false\nogre,40,true\n";
    let plain = Document::parse_csv(table)?;
    let first = plain.node(plain.root()).unwrap().at(0).unwrap();
    assert_eq!(first.items().map(|f| f.as_str().unwrap()).collect::<Vec<_>>(), ["name", "hp", "boss"]);

    let csv = CsvOptions { header: true, infer: true, ..Default::default() };
    let doc = Document::read_csv(table.as_bytes(), &ReadOptions { csv, ..Default::default() })?;
    let ogre = doc.node(doc.root()).unwrap().at(1).unwrap();
    assert_eq!(ogre.get("name").and_then(|n| n.as_str()), Some("ogre"));
    assert_eq!(ogre.get("hp").and_then(|n| n.as_i64()), Some(40));
    assert_eq!(ogre.get("boss").and_then(|n| n.as_bool()), Some(true));

    assert_eq!(doc.to_csv(doc.root(), &WriteOptions::default())?, table); // objects: the header is their keys
    let row = Document::parse_json(r#"[["a;b", 1]]"#)?;
    let semicolons = CsvOptions { separator: ';', ..Default::default() };
    let out = row.to_csv(row.root(), &WriteOptions { csv: semicolons, ..Default::default() })?;
    assert_eq!(out, "\"a;b\";1\n");
    Ok(())
}
```

Other fields of `CsvOptions`: `quote`, `line_ending`, `ragged` (rows of different lengths), `quote_all`, `skip_blank`
and `comment` (a character that starts a comment line).

### The binary form

`to_binary` writes brightkiln's own format: no text to parse, repeated strings stored once, and exact for everything,
including `Value::Bytes`, NaN and the XML node kinds that JSON cannot hold. A checksum at the end catches damaged files.

```rust
use brightkiln::data::{Document, ReadOptions, Value, WriteOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let save = Value::Object(vec![
        ("player".to_string(), Value::from("Ann")),
        ("pos".to_string(), Value::from(vec![Value::from(1.5), Value::from(-2.0)])),
        ("thumbnail".to_string(), Value::Bytes(b"\x89PNG...".to_vec())),
        ("best".to_string(), Value::from(f64::INFINITY)),
    ]);
    let doc = Document::from_value(&save)?;
    let mut blob = doc.to_binary(doc.root(), &WriteOptions::default())?;
    assert!(blob.starts_with(b"BKDT"));
    let back = Document::read_binary(&blob, &ReadOptions::default())?;
    assert_eq!(back.to_value(back.root()), Some(save));

    *blob.last_mut().unwrap() ^= 1; // one bit flipped
    let e = Document::read_binary(&blob, &ReadOptions::default()).unwrap_err();
    assert_eq!(e.message, "the checksum does not match");
    Ok(())
}
```

In the text formats bytes are written as base64 strings, and come back as strings: only the binary form, or mapping to
a `data::Bytes` field (below), turns them back into bytes.

### Documents: positions and editing in place

A `Document` keeps every node's place in the file, so you can point at a problem, and its nodes can be changed without
rebuilding it all. `node(id)` borrows the document for reading; changes go through the document by `NodeId`, so collect
the ids first:

```rust
use brightkiln::data::{Document, Value, WriteOptions};

const TEXT: &str = r#"{
  "name": "cave",
  "enemies": [
    {"kind": "bat", "hp": 3},
    {"kind": "ogre", "hp": -40}
  ]
}"#;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut doc = Document::parse_json(TEXT)?;
    let enemies = doc.node(doc.root()).unwrap().get("enemies").expect("a level has enemies");
    let wrong: Vec<_> = enemies
        .items()
        .filter_map(|enemy| enemy.get("hp"))
        .filter(|hp| hp.as_i64() < Some(0))
        .map(|hp| (hp.id(), hp.pos()))
        .collect();
    let enemies = enemies.id();
    for (hp, pos) in wrong {
        println!("line {}, column {}: hp cannot be negative", pos.line, pos.column); // line 5, column 28
        assert_eq!((pos.line, pos.column), (5, 28));
        doc.set(hp, 40)?;
    }
    let slime = Value::Object(vec![("kind".into(), Value::from("slime")), ("hp".into(), Value::from(1))]);
    doc.push(enemies, slime)?;
    doc.insert(doc.root(), "mood", "dark")?; // a new key at the end

    let root = doc.node(doc.root()).unwrap();
    let kinds: Vec<_> =
        root.get("enemies").unwrap().items().map(|e| e.get("kind").unwrap().as_str().unwrap()).collect();
    assert_eq!(kinds, ["bat", "ogre", "slime"]);
    assert_eq!(root.entries().map(|(key, _)| key).collect::<Vec<_>>(), ["name", "enemies", "mood"]);
    println!("{}", doc.to_json(doc.root(), &WriteOptions::pretty())?);
    Ok(())
}
```

A node is found by key (`get`), by index (`at`), or by walking `items()` or `entries()`; `kind()` says what it is, the
`as_*` calls give a scalar and `to_value()` a whole subtree. A `NodeId` is never reused, so a node you removed cannot be
confused with a new one.

### Errors and limits

Every reading and mapping error is a `DataError` with `line`, `column`, `path` and `message`; for the binary form the
place is a byte `offset`. Printed, it says all of that.

```rust
use brightkiln::data::{Document, Limits, ReadOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let e = Document::parse_json("{\"hp\": 10,\n \"mp\": }").unwrap_err();
    assert_eq!((e.line, e.column), (2, 8));
    println!("{e}"); // line 2, column 8: expected a value, found '}'

    let deep = "[".repeat(1000) + &"]".repeat(1000);
    let e = Document::parse_json(&deep).unwrap_err();
    assert!(e.message.contains("deeper than the limit of 256"));
    let trusting = ReadOptions { limits: Limits::none(), ..Default::default() }; // when you trust the file
    Document::read_json(deep.as_bytes(), &trusting)?;
    Ok(())
}
```

Limits guard against hostile or broken input: `max_depth` (256 levels), `max_string` (64 MiB), `max_nodes` and
`max_input` (no limit unless given). Data from the network should keep them; your own files can lift them.

### Large files: streaming

A file too large to hold, or one that keeps arriving, is read a piece at a time: `Events` pulls events from any
`std::io::Read`, and a `DocBuilder` turns them back into one small document at a time. `JsonWriter` and its siblings
write to any `std::io::Write`. JSON Lines (one value per line) suits logs and datasets:

```rust
use brightkiln::data::{DocBuilder, Event, Events, JsonReader, JsonWriter, ReadOptions, Value, WriteOptions};
use std::fs::File;
use std::io::BufWriter;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let path = std::env::temp_dir().join("brightkiln_scores.jsonl");
    let mut lines = JsonWriter::lines(BufWriter::new(File::create(&path)?), &WriteOptions::default())?;
    for i in 0..1000 {
        lines.write_value(&Value::Object(vec![
            ("player".to_string(), Value::from(format!("p{i}"))),
            ("score".to_string(), Value::from(i * 7 % 100)),
        ]))?;
    }
    lines.finish()?; // checks that nothing is left open

    let options = ReadOptions { multiple: true, ..Default::default() }; // several values in one file
    let mut builder = DocBuilder::new(&options);
    let mut best = 0;
    for item in Events::new(File::open(&path)?, JsonReader::new(&options)) {
        let (event, pos) = item?;
        if let Some(doc) = builder.push(event, pos)? {
            // one small document per line
            let score = doc.node(doc.root()).unwrap().get("score").and_then(|s| s.as_i64());
            best = best.max(score.unwrap_or(0));
        }
    }
    assert_eq!(best, 99);

    let text = br#"{"a": [1, "x"]}"#;
    let events = Events::new(&text[..], JsonReader::new(&ReadOptions::default()));
    let events = events.map(|item| item.map(|(event, _)| event)).collect::<Result<Vec<_>, _>>()?;
    assert_eq!(events[..3], [Event::StartObject, Event::Key("a".to_string()), Event::StartArray]);
    assert_eq!(events[3..5], [Event::Int(1), Event::String("x".to_string())]);
    Ok(())
}
```

The events are the same for every format (XML adds elements, comments and the like), so one loop can read any of them:
put an `XmlReader`, a `CsvReader` or a `BinaryReader` in the `JsonReader`'s place. A writer checks what it is given as
it goes (a key outside an object, a missing value, an element left open) and writes the same text as `to_json` would.

### Mapping to your own types

Most code wants its own types, not trees. `bk_data_struct!` lists a struct's fields and `bk_data_enum!` an enum's names;
after that `data::from_json` and its siblings build them from any format, checking every field, and `data::to_json` goes
back:

```rust
use brightkiln::collide::Vec2;
use brightkiln::data::{self, MapOptions, WriteOptions};
use brightkiln::{bk_data_enum, bk_data_struct, Color};

#[derive(Debug, PartialEq)]
enum Kind {
    Bat,
    Ogre,
}
bk_data_enum!(Kind { Bat as "bat", Ogre as "ogre" });

#[derive(Debug, PartialEq)]
struct Enemy {
    kind: Kind,
    pos: Vec2, // [x, y] or {"x": .., "y": ..}
    hp: i32,
    tint: Color,
    note: Option<String>,
}
bk_data_struct!(Enemy { kind, pos, hp = 10, tint = Color::new(255, 255, 255, 255), note });

struct Level {
    name: String,
    enemies: Vec<Enemy>,
}
bk_data_struct!(Level { name, enemies });

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = MapOptions::default();
    let text = r##"{"name": "cave", "enemies": [{"kind": "ogre", "pos": [3, 4], "tint": "#40ff40"}]}"##;
    let level: Level = data::from_json(text, &options)?;
    let green = Color::new(64, 255, 64, 255);
    let ogre = Enemy { kind: Kind::Ogre, pos: Vec2::new(3.0, 4.0), hp: 10, tint: green, note: None };
    assert_eq!((level.name.as_str(), &level.enemies[0]), ("cave", &ogre));
    assert!(data::to_json(&level, &WriteOptions::compact())?.contains(r##""tint":"#40ff40ff""##));

    // The same type from XML (attributes or child elements), and from CSV with from_csv (text read as numbers).
    let ogre: Enemy = data::from_xml(r#"<enemy kind="ogre" hp="40"><pos x="1" y="2"/></enemy>"#, &options)?;
    assert_eq!((ogre.hp, ogre.pos), (40, Vec2::new(1.0, 2.0)));
    println!("{}", data::to_xml(&ogre, "enemy", &WriteOptions::compact())?);

    let wrong = "{\"name\": \"cave\",\n \"enemies\": [{\"kind\": \"dragon\", \"pos\": [0, 0]}]}";
    let e = data::from_json::<Level>(wrong, &options).err().expect("no such kind");
    assert_eq!(e.path, "enemies[0].kind");
    println!("{e}"); // line 2, column 23: enemies[0].kind: "dragon" is not one of: bat, ogre
    Ok(())
}
```

In the macro, `hp = 10` gives a missing field its value (an `Option` is `None` by itself), `pos as "position"` another
name in the data, and `skip seen = 0` leaves a field out of it. Unknown fields are ignored unless you pass
`MapOptions::strict()` (then they are errors, which catches typos); `MapOptions::lenient()` also reads numbers and bools
written as text. Most of the standard types map too: numbers, strings, `Vec`, arrays, tuples and maps with string keys.

### Components and whole worlds

ECS components and whole worlds (chapter 17) are data too. A component becomes an object of its fields; references
to other entities are written as numbers from an `EntityMap`, so a file never depends on one run's entity ids.
A world, prefabs included, is written to any format but CSV, and can sit inside a bigger document such as a save
file:

```rust
use brightkiln::bk_component;
use brightkiln::data::{Document, MapOptions, ReadOptions, Value, WriteOptions};
use brightkiln::ecs::{Entity, EntityMap, Name, World};

bk_component! {
    #[derive(Clone, Copy, Debug, Default, PartialEq)]
    pub struct Stats { pub hp: i32, pub target: Entity }
}

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join("brightkiln_slot1.bin");
    let mut world = World::new();
    let bat = world.spawn();
    world.insert(bat, Name::new("Bat"));
    world.insert(bat, Stats { hp: 3, ..Default::default() });
    world.define_prefab("Bat", bat)?; // a reusable template, kept in the saved world
    world.instantiate("Bat", None)?;
    world.instantiate("Bat", None)?;

    let mut map = EntityMap::new();
    map.insert(bat);
    let stats = world.component_id::<Stats>().expect("it was inserted");
    let value = world.component_to_data(bat, stats, &map)?;
    assert_eq!(value, Value::Object(vec![("hp".into(), Value::Int(3)), ("target".into(), Value::Null)]));

    let slot = Value::Object(vec![("slot".into(), Value::from(1)), ("time".into(), Value::from(754))]);
    let mut save = Document::from_value(&slot)?;
    let place = save.insert(save.root(), "world", Value::Null)?;
    let data = world.to_data();
    save.graft(place, &data, data.root())?; // the world's tree in the save's
    save.save_binary(&file, &WriteOptions::default())?;

    let save = Document::load_binary(&file, &ReadOptions::default())?;
    let root = save.node(save.root()).unwrap();
    assert_eq!(root.get("time").and_then(|t| t.as_i64()), Some(754));
    let mut again = World::new();
    again.register::<Stats>()?;
    let roots = again.load_data(&save, root.get("world").unwrap().id(), &MapOptions::strict())?;
    assert_eq!((again.prefab_names(), roots.len()), (vec!["Bat".to_string()], 3));
    Ok(())
}
```

`World::save_data` / `load_data_file` and `to_json` / `load_json` do the same for a world on its own. For
`load_data_file`, `World::read_options()` has no depth limit, since a deep hierarchy is a normal world, not an attack.

### The other languages

Python has the same formats in `brightkiln.data` (`loads_json` straight into dicts and lists, `Document`, and mapping to
dataclasses): see the [Python tutorial](tutorial.md#18-data-formats). C has `bk_data_parse`, `bk_data_write`, node
calls, readers and writers over handles: see [the C tutorial](tutorial-c.md#18-data-formats). The files are the same, so
a level saved from one loads in the others.

### Pitfalls

- XML text includes the indentation between elements unless you read with `whitespace: false`.
- Attributes are text: `from_xml` and `from_csv` read numbers from text for you, `read_xml` does not.
- Bytes written to JSON, XML or CSV come back as base64 strings, not bytes.
- JSON refuses NaN and infinity unless you write with `NonFinite::Null` (they then come back as nulls).
- The text of a file is not kept: writing it back may change spacing, number spelling and escapes (the values are
  the same).
- A long decimal like `0.10000000000000000001` reads as the nearest `f64`.
- `as_i64` gives `None` for a float: read a number that may be either with `as_f64`.

`cargo run --release --example data_demo` puts it all together: a level read from JSON entities, a CSV tile grid and XML
settings, shown in a tree with an inspector to edit values; F1 writes every document in every format with sizes and
a round-trip check, F2 streams a large file with a progress bar, F3 cycles through broken files showing each
error's line and column, and F4 saves the ECS world inside a save document and loads it back.

## 19. Web pages

Pages from the web are data too, but messier than any other: tags are left open, attributes have no quotes, the text is in
an encoding from 1998. Browsers read them all the same, and so does brightkiln, by the same rules. `data::Document` has HTML as one more format, and
`brightkiln::web` has the rest: selectors, style sheets, encodings and URLs. This
chapter reads a page, finds things in it, follows its links and writes it back. The [web guide](web.md) has all
of it.

### Reading a page and finding things

A page is read into the tree of the last chapter. Nothing in it is an error: what is missing is put in, as a browser does.
Then ask for what you want with CSS selectors, the way style sheets name things:

```rust
use brightkiln::data::{Document, HtmlOptions, ReadOptions};
use brightkiln::web::encoding::Encoding;

const PAGE: &[u8] = b"<title>The Kiln Cafe</title>
<h1>Today</h1>
<ul id=menu>
  <li class=new>Scone <b>2.50</b>
  <li>Bun <b>1.75</b>
  <li class=new>Tart <b>3</b>
</ul>
<p>Caf\xe9 au lait? <a href=/drinks>Drinks</a>";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let html = HtmlOptions { fallback: Encoding::Windows1252, max_errors: 100, ..Default::default() };
    let (page, report) = Document::read_html_report(PAGE, &ReadOptions { html, ..Default::default() })?;
    assert_eq!(page.query("title")?.unwrap().text_content(), "The Kiln Cafe");
    let mut prices = Vec::new();
    for li in page.query_all("#menu > li")? {
        let name = li.at(0).and_then(|text| text.as_str()).unwrap_or("");
        let price = li.query("b")?.map(|b| b.text_content()).unwrap_or_default();
        prices.push((name.trim(), price.parse::<f64>()?));
    }
    assert_eq!(prices, [("Scone", 2.5), ("Bun", 1.75), ("Tart", 3.0)]);
    assert_eq!(page.query_all("li.new")?.len(), 2);
    assert_eq!(page.query("p")?.unwrap().text_content(), "Café au lait? Drinks");
    for error in &report.errors {
        println!("{} {}", error.pos.line, error.code); // 1 missing-doctype
    }
    Ok(())
}
```

`query` gives the first match or `None`, `query_all` a list. `li.at(0)` is the item's first child, its text. The byte `\xe9` is an é
in the encoding of old western pages, which `fallback` names for pages that do not say theirs. The report is for people
who write pages: `Document::parse_html` is enough to read one.

### Links

An address in a page is often only a part of one: `scone.html`, `../`, `//cdn.example/x`. `Url` makes it whole, from the address of
the page it stands in, and takes a URL apart:

```rust
use brightkiln::web::url::{Url, UrlParams};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let base = Url::parse("https://kiln.example/menu/today.html")?;
    assert_eq!(base.join("scone.html")?.to_string(), "https://kiln.example/menu/scone.html");
    assert_eq!(base.join("../drinks?hot=1#tea")?.to_string(), "https://kiln.example/drinks?hot=1#tea");

    let mut url = base.join("/find?q=clay&page=2")?;
    assert_eq!((url.scheme(), url.query()), ("https", Some("q=clay&page=2")));
    assert_eq!(url.params().get("page"), Some("2"));
    url.set_params(&[("q", "salt & pepper")].into_iter().collect::<UrlParams>()); // written as forms write them
    assert_eq!(url.to_string(), "https://kiln.example/find?q=salt+%26+pepper");
    assert_eq!(url.origin(), base.origin()); // the same site

    let e = base.join("https://[oops").unwrap_err();
    println!("{}", e.code); // IPv6-unclosed
    Ok(())
}
```

A page can name another base with `<base href=...>`: look for it with `page.query("base")` before you join its links.

### Changing a page and writing it

`set_inner_html` reads a piece of HTML into an element, attributes are set by name, and what you push as a string is text,
never tags. As with any document, collect the ids first and then change:

```rust
use brightkiln::data::{Document, ReadOptions, WriteOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut page = Document::parse_html("<h1>Today</h1><ul><li>Scone</ul><script>track()</script>")?;
    let scripts: Vec<_> = page.query_all("script")?.iter().map(|s| s.id()).collect();
    for script in scripts {
        page.remove(script)?;
    }
    let menu = page.query("ul")?.unwrap().id();
    page.set_attr(menu, "class", "menu")?;
    page.set_inner_html(menu, "<li>Scone<li>", &ReadOptions::default())?;
    let last = page.query("li:last-child")?.unwrap().id();
    page.push(last, "Fish & chips <hot>")?;
    let title = page.query("h1")?.unwrap().id();
    page.set_inner_html(title, "Today, <i>and only today</i>", &ReadOptions::default())?;

    assert_eq!(
        page.to_html(page.root(), &WriteOptions::default())?,
        "<html><head></head><body><h1>Today, <i>and only today</i></h1>\
         <ul class=\"menu\"><li>Scone</li><li>Fish &amp; chips &lt;hot&gt;</li></ul></body></html>"
    );
    let file = std::env::temp_dir().join("brightkiln-tutorial-today.html");
    page.save_html(&file, &WriteOptions::default())?;
    let again = Document::load_html(&file, &ReadOptions::default())?;
    assert_eq!(again.query("li:last-child")?.unwrap().text_content(), "Fish & chips <hot>");
    Ok(())
}
```

Put words that come from other people in as strings, never through `set_inner_html`: they could hold tags of their own.

### Style sheets

`StyleSheet` reads a style sheet into its rules and declarations:

```rust
use brightkiln::web::css::{components_to_string, StyleSheet};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let sheet = StyleSheet::parse("h1, .new { color: #c40; margin: 0 }\n@media print { nav { display: none } }")?;
    let (rule, media) = (&sheet.rules[0], &sheet.rules[1]);
    assert_eq!(components_to_string(&rule.prelude).trim(), "h1, .new");
    let found: Vec<_> = rule.declarations().map(|d| (d.name.as_str(), components_to_string(&d.value))).collect();
    assert_eq!(found, [("color", "#c40".to_string()), ("margin", "0".to_string())]);
    assert!(media.is_at("media"));
    Ok(())
}
```

### Pitfalls

- The tree has a `<html>`, a `<head>` and a `<body>` even if the page did not, and tables get a `<tbody>`: `table > tr` finds
  nothing.
- `query` and `query_all` borrow the document. Keep the `id()`s of what you want to change.
- Taking `<script>` out does not make a stranger's page safe: there are `onclick`, `javascript:` links and more. Keep a list of
  what you allow, and leave out all the rest.

`cargo run --release --example page_lab -- OUT_FOLDER` puts it all together: it reads the page of a small café, lists its links and style rules, takes the
scripts out, gives it a table of contents and writes it as HTML, XML and binary.

## 20. Making a website

The last chapter read pages. This one makes them: texts in Markdown become pages, templates put a menu around each, what
strangers write is cleaned, and the whole is written as a folder that any web server can show. At the end the program looks at its
own pages the way a browser would. The [web guide](web.md) has all of it.

### A site from Markdown

A `web::site::Site` has an address, a name, and pages. A page's text can be anything from the last chapter; most are written in Markdown:

```rust
use brightkiln::web::markdown::Markdown;
use brightkiln::web::site::{Site, SitePage};

const HOME: &str = "# Welcome\n\nWe make pots. See [what they cost](prices.md#pots).";
const PRICES: &str = concat!(
    "# Prices\n\n## Pots\n\n",
    "| Pot | € |\n|---|--:|\n| Small | 12 |\n| Large | 30 |\n\n",
    "[Home](home.md)"
);

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let markdown = Markdown::new().heading_ids(true);
    let mut site = Site::new("https://kiln.example/", "The Kiln")?;
    site.add(SitePage::markdown("", HOME, &markdown)?.source("home.md"))?;
    site.add(SitePage::markdown("prices/", PRICES, &markdown)?.source("prices.md"))?;

    let folder = std::env::temp_dir().join(format!("brightkiln-tutorial-site-{}", std::process::id()));
    let built = site.build(&folder)?;
    assert_eq!((built.pages, built.report.links), (2, 11));
    let home = std::fs::read_to_string(folder.join("index.html"))?;
    assert!(home.contains("<a href=\"prices/#pots\">what they cost</a>"));
    std::fs::remove_dir_all(&folder)?;
    Ok(())
}
```

Links are written as you see them in your files: to `prices.md`, and to the part of it under a heading (`#pots`), which is a heading's
text in small letters with `-` for spaces. The site knows which page was made from which file. Every link is followed first,
and if one leads nowhere, `build` gives an error that names it and its page: a site with a broken link is never written.

Build again, and only files that changed are written. Beside the pages there are a `sitemap.xml` for search engines and a `search.json`
for a search of your own.

### Your own look: a template and a style sheet

A template is a page with holes. `{{...}}` is filled with a text, `bk-each` repeats an element, `bk-if` leaves it out, and `bk-html` takes
HTML that was made already, here the page's own text:

```rust
use brightkiln::web::html::el;
use brightkiln::web::site::{Site, SitePage};
use brightkiln::web::template::Templates;

const FRAME: &str = r##"<!DOCTYPE html>
<html lang="en"><head><title>{{page.title}} - {{site.name}}</title></head><body>
<nav><a bk-each="p in menu" href="{{p.link}}" class="{{p.here and 'here'}}">{{p.title}}</a></nav>
<main bk-html="body"></main></body></html>"##;
const LOOK: &str = "body { font-size: 18px; color: #33261d; background: #fffaf2 }
nav .here { font-weight: bold }
@media (prefers-color-scheme: dark) { body { color: #f0e2d0; background: #1d1612 } }";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut templates = Templates::new();
    templates.add("page", FRAME)?;

    let mut site = Site::new("https://kiln.example/", "The Kiln")?;
    site.templates(templates, "page");
    site.add_file("look.css", LOOK)?;
    site.stylesheet("look.css"); // every page gets a link to it
    site.add(SitePage::new("", "Welcome").child(el("h1").child("Welcome")))?;
    site.add(SitePage::new("prices/", "Prices & sizes").child(el("h1").child("Prices & sizes")))?;

    let page = site.page_html("prices/")?;
    assert!(page.contains("<title>Prices &amp; sizes - The Kiln</title>"));
    assert!(page.contains("<a href=\"../\">Welcome</a><a href=\"./\" class=\"here\">Prices &amp; sizes</a>"));
    assert!(page.contains("<link rel=\"stylesheet\" href=\"../look.css\">"));
    Ok(())
}
```

A value in a hole is always text: a title with `<` in it is shown, not run. `site`, `page`, `menu` and `body` are what every page of a site
has; the guide lists the rest. The same templates work without a site (`templates.render_html(name, &data)`), for a table of prices from a JSON file, say.

### What strangers write

A guest book takes text from anyone, and some of them would like your page to run their script. A sanitizer keeps what is on its list,
such as `<b>` and links, and nothing else:

```rust
use brightkiln::web::{markdown::Markdown, sanitize::Sanitizer};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let guests = Markdown::new().sanitize(Sanitizer::new());
    let said = "Lovely **pots**! <script>steal()</script> [Win](javascript:steal()) or [see](https://pots.example/)";
    assert_eq!(
        guests.to_html(said)?,
        "<p>Lovely <strong>pots</strong>!  <a>Win</a> or <a href=\"https://pots.example/\">see</a></p>\n"
    );
    Ok(())
}
```

What comes out is safe inside an element such as a `<div>` or an `<article>`. Clean it where you show it, and keep what was written: then a
better list helps old entries too.

### What it looks like

Will it be readable on a phone in the dark? A `Cascade` works out what each element's style comes to, with the rules of browsers, for
the screen you describe:

```rust
use brightkiln::data::Document;
use brightkiln::web::css::{Cascade, Media};

const LOOK: &str = "body { font-size: 18px; color: #33261d; background: #fffaf2 }
nav .here { font-weight: bold }
@media (prefers-color-scheme: dark) { body { color: #f0e2d0; background: #1d1612 } }";

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let html = format!("<style>{LOOK}</style><nav><a class=here>Home</a></nav><p>Hi, <a href=/x>you</a>");
    let page = Document::parse_html(&html)?;
    let (text, here) = (page.query("p")?.unwrap(), page.query(".here")?.unwrap());
    let mut phone = Media::screen(390.0, 844.0);
    phone.set("prefers-color-scheme", "dark")?;
    for (media, color) in [(Media::screen(1280.0, 720.0), "rgb(51, 38, 29)"), (phone, "rgb(240, 226, 208)")] {
        let mut cascade = Cascade::new(media);
        cascade.add_page(&page, "", &mut |_| None);
        let styles = cascade.styles(&page);
        let style = styles.get(text).unwrap();
        assert_eq!(style.get("color").as_deref(), Some(color));
        assert_eq!(style.px("font-size", None), Some(18.0));
        assert_eq!(styles.get(here).unwrap().number("font-weight"), Some(700.0));

        let why = &styles.declarations(page.query("body")?.unwrap(), "font-size")[0]; // which rule says so (the <p> inherits it)
        assert_eq!((why.selector.as_deref(), why.pos.line), (Some("body"), 1));
        let words = styles.rich_text(text); // for the window of your own program, links and all
        assert_eq!((words.text.text(), words.links[0].href.as_str()), ("Hi, you", "/x"));
    }
    Ok(())
}
```

A page that is a file of the site has its style sheets beside it: the function that `add_page` takes finds them.

### Pitfalls

- Ready-made HTML goes into a page only through `bk-html` or `Child::trusted_html`. Any other text is escaped, so `<b>` shows as `<b>`.
- A folder with other files in it is refused by the build, so that it cannot delete them. Give the site a folder of its own.
- The styles are those of the page as it was when you asked. Ask again after a change.
- `width: 50%` stays `50%`: how wide things are in the end is layout, which brightkiln does not do for pages yet.

`cargo run --release --example site_lab -- OUT_FOLDER` puts it all together: it builds the site of a small café, with pictures, icons
and a guest book, and finds the one text on it that is too pale to read.

## 21. Sound and music

Sound goes through a **mixer**: you load each sound into it once, and every time you play one the mixer starts a
*voice* for it. Many voices play at once, each with its own volume, pan and pitch, and the mixer adds them up. An
**output** runs a mixer against the sound card, on an audio thread of its own, so your program only says what to play
and when. Three steps, then: open the output, load your sounds, play them when things happen.

### Your first sound

```rust,no_run
use brightkiln::audio::mixer::PlayOptions;
use brightkiln::audio::output::AudioOutput;
use brightkiln::audio::synth::{tone, Waveform};
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let speakers = AudioOutput::start_default()?; // the system's sound output
    let beep = speakers.load(&tone(Waveform::Sine, 880.0, 0.2, 48000, 0.5)?)?; // 0.2 seconds, 880 Hz, from nothing
    speakers.with_mixer(|mixer| mixer.play(beep, &PlayOptions::default()))?; // returns at once
    std::thread::sleep(Duration::from_millis(500)); // it plays in the background: keep the program alive
    Ok(())
}
```

`start_default` opens the sound output the system is set to (speakers, headphones), and gives an `AudioError` if there
is none. `AudioOutput::start_silent(rate, channels)` is an output with no sound card: the mixer runs in real time and
the sound is thrown away. It is what the examples below use, so they run anywhere; put `start_default()` in its place
to hear them. A game that should still run without sound can try one, then the other:

```rust,no_run
use brightkiln::audio::output::AudioOutput;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let speakers = AudioOutput::start_default().or_else(|e| {
        println!("no sound: {e}"); // the game runs, silently
        AudioOutput::start_silent(48000, 2)
    })?;
    println!("{} Hz", speakers.sample_rate());
    Ok(())
}
```

Keep the output for as long as you want sound: when it is dropped the sound stops. `let _ = ...` drops it at once, so
give it a name.

### Playing a sound

Load each sound **once**, at the start, and play it as often as you like. `decode_file` reads WAV, AIFF, CAF, FLAC,
Ogg Vorbis and MP3 files (the contents decide the format, not the name). `load` gives back an id that stands for the
sound, and `play` the id of the voice it started. The mixer is shared with the audio thread, so you reach it through
`with_mixer`, which runs a closure with it:

```rust
use brightkiln::audio::decode::decode_file;
use brightkiln::audio::mixer::PlayOptions;
use brightkiln::audio::output::AudioOutput;
use brightkiln::audio::synth::{tone, Waveform};
use brightkiln::audio::wav::{encode_wav, WavFormat};
use brightkiln::audio::AudioError;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join("brightkiln_ping.wav"); // stands in for a sound file of your own
    std::fs::write(&file, encode_wav(&tone(Waveform::Sine, 660.0, 0.3, 48000, 0.5)?, WavFormat::Pcm16)?)?;

    let speakers = AudioOutput::start_silent(48000, 2)?; // start_default() to hear it
    let ping = speakers.load(&decode_file(&file)?)?; // once, at the start
    let quarter = speakers.sample_rate() as usize / 4;
    let usual = PlayOptions::default();
    speakers.with_mixer(|mixer| -> Result<(), AudioError> {
        let voice = mixer.play(ping, &usual)?; // as it is
        mixer.play(ping, &PlayOptions { volume: 0.5, pan: -1.0, ..usual })?; // half as loud, on the left
        mixer.play(ping, &PlayOptions { pitch: 2.0, ..usual })?; // an octave higher (and twice as fast)
        mixer.play(ping, &PlayOptions { delay_frames: quarter, ..usual })?; // a quarter of a second from now
        assert!(mixer.is_playing(voice));
        mixer.set_pan(voice, 1.0)?; // a voice can be changed while it plays: now on the right
        Ok(())
    })?;
    Ok(())
}
```

`volume` is linear (1 is as recorded, 0.5 half as loud), `pan` goes from -1 (left) to 1 (right), and `pitch` is a
speed (2 is an octave up, 0.5 an octave down). A sound plays once; `looping: Loop::Times(3)` plays it three times and
`Loop::Forever` until it is stopped. `stop(voice, fade)`, `pause(voice)` and `resume(voice)` do what they say. Times
(`delay_frames`, `start_frame`, `fade_in_frames`, and the fade when stopping) are counted in **frames**: seconds times
the output's `sample_rate`.

You can also make sounds in code, with `audio::synth`: `tone` (sine, square, triangle, saw and pulse waves), `sweep` (a
tone that slides from one pitch to another), `noise` (white, pink or brown) and an `Adsr` envelope to shape them. The
[audio guide](audio.md) has everything an `AudioBuffer` can do.

### Music: streaming a long file

A song decoded whole would take tens of megabytes. A `StreamDecoder` reads a file a piece at a time instead, while it
plays; `play_stream` plays it as a voice like any other:

```rust
use brightkiln::audio::mixer::{Loop, MixerEvent, PlayOptions};
use brightkiln::audio::output::AudioOutput;
use brightkiln::audio::stream::{StreamDecoder, StreamOptions};
use brightkiln::audio::synth::{tone, Waveform};
use brightkiln::audio::wav::{encode_wav, WavFormat};
use std::time::Duration;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let file = std::env::temp_dir().join("brightkiln_music.wav"); // stands in for your song (any format above)
    std::fs::write(&file, encode_wav(&tone(Waveform::Sine, 220.0, 2.0, 48000, 0.3)?, WavFormat::Pcm16)?)?;

    let speakers = AudioOutput::start_silent(48000, 2)?;
    let options = PlayOptions { volume: 0.6, looping: Loop::Forever, ..Default::default() };
    let (music, reading) = speakers.play_stream(StreamDecoder::open(&file)?, &options, &StreamOptions::default())?;
    speakers.with_mixer(|mixer| mixer.pause(music)); // the menu opens...
    speakers.with_mixer(|mixer| mixer.resume(music)); // ...and closes
    let half_a_second = speakers.sample_rate() as usize / 2;
    speakers.with_mixer(|mixer| mixer.stop(music, half_a_second)); // fade out
    std::thread::sleep(Duration::from_secs(1));
    assert!(!speakers.with_mixer(|mixer| mixer.is_playing(music)));
    let events = speakers.with_mixer(|mixer| mixer.take_events()); // what happened to voices since you last asked
    assert!(events.contains(&MixerEvent::Finished(music)));
    println!("the reading fell behind {} times", reading.status().underruns);
    Ok(())
}
```

A stream plays **once**: to start the music again, open the file again (`fade_in_frames` makes it come in gently). A
small thread of the library's keeps the stream read ahead, so there is nothing to call while it plays; the handle that
came with the voice says how the reading goes. Short sounds (shots, steps, coins) are better loaded whole: they start at
once and cost nothing to read.

### Buses: music, effects and voices

A **bus** is a group of voices with its own volume, like the sliders of a settings menu. Every voice plays into a bus,
and every bus into the master (`BusId::MASTER`, the default). The master has a limiter, which keeps many loud voices
from clipping:

```rust
use brightkiln::audio::mixer::{BusId, PlayOptions};
use brightkiln::audio::output::AudioOutput;
use brightkiln::audio::synth::{tone, Waveform};
use brightkiln::audio::AudioError;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let speakers = AudioOutput::start_silent(48000, 2)?;
    let ping = speakers.load(&tone(Waveform::Sine, 660.0, 0.3, 48000, 0.5)?)?;
    speakers.with_mixer(|mixer| -> Result<(), AudioError> {
        let music = mixer.add_bus("music", BusId::MASTER)?;
        let sfx = mixer.add_bus("sfx", BusId::MASTER)?;
        mixer.play(ping, &PlayOptions { bus: sfx, ..Default::default() })?; // a sound effect
        mixer.set_bus_volume(music, 0.5)?; // the player turned the music down
        mixer.set_bus_muted(sfx, true)?; // ...and the effects off
        mixer.set_master_volume(0.8)?;
        mixer.set_limiter(true, 0.95, 0.1)?; // the ceiling, and the seconds it takes to come back up
        assert_eq!((mixer.bus_muted(sfx), mixer.bus_by_name("music")), (Some(true), Some(music)));
        Ok(())
    })?;
    Ok(())
}
```

### Effects

Effects change the sound of one voice or of a whole bus: `Filter` (low-pass, high-pass and more), `Delay` (an echo),
`Reverb` (a room), `Compressor`, `Distortion` and `Chorus` (`Chorus::flanger()` too), all in `audio::effects`. A
low-pass filter on the music bus is the classic "under water" or "behind a door" sound; reverb on the effects bus makes
a cave:

```rust
use brightkiln::audio::effects::{Filter, Reverb};
use brightkiln::audio::mixer::{BusId, EffectTarget, PlayOptions};
use brightkiln::audio::output::AudioOutput;
use brightkiln::audio::synth::{tone, Waveform};
use brightkiln::audio::AudioError;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let speakers = AudioOutput::start_silent(48000, 2)?;
    let ping = speakers.load(&tone(Waveform::Sine, 660.0, 0.3, 48000, 0.5)?)?;
    speakers.with_mixer(|mixer| -> Result<(), AudioError> {
        let music = mixer.add_bus("music", BusId::MASTER)?;
        let muffle = mixer.add_effect(EffectTarget::Bus(music), Filter::low_pass(600.0))?;
        mixer.set_effect_bypassed(muffle, true); // added once, switched off until it is needed
        mixer.set_effect_bypassed(muffle, false); // the player dives in

        let voice = mixer.play(ping, &PlayOptions::default())?;
        let cave = Reverb { decay_secs: 2.0, mix: 0.3, ..Default::default() };
        mixer.add_effect(EffectTarget::Voice(voice), cave)?; // on this one voice only
        mixer.set_effect(muffle, Filter::low_pass(300.0))?; // settings can be changed as it plays
        assert_eq!(mixer.effect_bypassed(muffle), Some(false));
        Ok(())
    })?;
    Ok(())
}
```

Switching an effect, or changing a volume, glides over a few milliseconds, so it never clicks.

### Hearing it without a sound card: rendering

A plain `Mixer` is not connected to anything: `render(frames)` gives you what it would have played, as an `AudioBuffer`
you can measure or save. That is how sound is tested, and a quick way to make sound files:

```rust
use brightkiln::audio::mixer::{Mixer, PlayOptions};
use brightkiln::audio::synth::{sweep, Adsr, SweepCurve, Waveform};
use brightkiln::audio::wav::{encode_wav, WavFormat};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut mixer = Mixer::new(48000, 2)?; // sample rate and channels
    let mut thump = sweep(Waveform::Sine, 140.0, 45.0, 0.3, 48000, 0.9, SweepCurve::Exponential)?;
    Adsr { attack: 0.001, decay: 0.25, sustain: 0.0, release: 0.05 }.apply(&mut thump)?;
    let kick = mixer.load(&thump)?;
    for beat in 0..4 {
        // one every half second
        mixer.play(kick, &PlayOptions { delay_frames: beat * 24000, ..Default::default() })?;
    }
    let out = mixer.render(48000 * 2)?; // two seconds of sound
    std::fs::write(std::env::temp_dir().join("brightkiln_beat.wav"), encode_wav(&out, WavFormat::Pcm16)?)?;
    assert!(out.frames() == 96000 && out.peak() > 0.5 && out.peak() <= 1.0);
    Ok(())
}
```

### The soundboard

A `Soundboard` is a set of **pads**, each with a sound and settings, for drum kits, jingles and voice lines that should
be played by name or by key. A pad is `PadMode::OneShot` (plays through), `Loop` (until pressed again) or `Hold` (while
its key is down); pads in the same `choke_group` cut each other off (an open hi-hat silenced by a closed one). The
board does not own the mixer: each call that plays something takes it.

```rust
use brightkiln::audio::mixer::{BusId, Mixer};
use brightkiln::audio::soundboard::{PadMode, PadSpec, Soundboard};
use brightkiln::audio::synth::{tone, Waveform};
use brightkiln::keys::{BK_K_1, BK_K_2};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut mixer = Mixer::new(48000, 2)?;
    mixer.add_bus("pads", BusId::MASTER)?;
    let mut board = Soundboard::new("drums");
    let kick = PadSpec { key: Some(BK_K_1 as u32), bus: "pads".to_string(), ..PadSpec::new("kick") };
    let kick = board.add_pad(&mut mixer, kick, Some(&tone(Waveform::Sine, 60.0, 0.2, 48000, 0.8)?))?;
    let drone = PadSpec { mode: PadMode::Hold, fade_out_ms: 200.0, ..PadSpec::new("drone") };
    let drone = PadSpec { key: Some(BK_K_2 as u32), ..drone };
    let drone = board.add_pad(&mut mixer, drone, Some(&tone(Waveform::Sine, 147.0, 2.0, 48000, 0.5)?))?;

    let (pressed, problem) = board.press_key(&mut mixer, BK_K_1 as u32); // from a key event: every pad on that key
    assert!(pressed == [kick] && problem.is_none());
    board.press(&mut mixer, drone)?; // or by number
    assert!(board.is_active(&mixer, drone));
    board.release(&mut mixer, drone)?; // a hold pad fades out when let go
    mixer.render(48000)?;
    assert!(!board.is_active(&mixer, drone));

    board.update_pad(&mixer, kick, |pad| pad.volume = 0.7)?; // changes some of a pad's settings
    assert_eq!(board.pad(kick).map(|pad| pad.volume), Some(0.7));
    board.save(&mixer, std::env::temp_dir().join("brightkiln_drums.json"))?; // the layout, with the pads' files
    Ok(())
}
```

A pad given a sound in code (as here) is saved without one; give pads a `file` to make a layout that `Soundboard::load`
brings back whole, sounds and all. The [audio guide](audio.md#the-soundboard) has the details.

### In a game

Put it together like this: open the output and load everything before the loop, play sounds from the step that
decides they happen, and change voices (a pan that follows the player, a music volume from the settings) as the game
goes on. The audio thread never waits for your program: if it needs the next block of sound while `with_mixer` holds
the mixer, that block is silent. So keep the closure short (play, stop, set a volume) and do slow things outside it:
`speakers.load` converts the sound before it takes the mixer.

```rust,no_run
use brightkiln::audio::decode::decode_file;
use brightkiln::audio::mixer::{BusId, Loop, PlayOptions};
use brightkiln::audio::output::AudioOutput;
use brightkiln::audio::stream::{StreamDecoder, StreamOptions};
use brightkiln::keys::{BK_K_LEFT, BK_K_RIGHT, BK_K_SPACE};
use brightkiln::{Color, Display, RunEvent, BK_EV_KEYDOWN, BK_EV_QUIT};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let mut window = Display::open(640, 360, "sound")?;
    let speakers = AudioOutput::start_default().or_else(|_| AudioOutput::start_silent(48000, 2))?;
    let sfx = speakers.with_mixer(|mixer| mixer.add_bus("sfx", BusId::MASTER))?;
    let songs = speakers.with_mixer(|mixer| mixer.add_bus("music", BusId::MASTER))?;
    let jump = speakers.load(&decode_file("jump.wav")?)?;
    let options = PlayOptions { volume: 0.6, looping: Loop::Forever, bus: songs, ..Default::default() };
    speakers.play_stream(StreamDecoder::open("music.ogg")?, &options, &StreamOptions::default())?;

    let mut x = 320;
    window.run(60, |window, event| {
        match event {
            RunEvent::Input(e) if e.kind == BK_EV_QUIT => return false,
            RunEvent::Input(e) if e.kind == BK_EV_KEYDOWN => match e.a {
                BK_K_LEFT => x = (x - 40).max(0),
                BK_K_RIGHT => x = (x + 40).min(640),
                BK_K_SPACE => {
                    // from where the player is
                    let from = PlayOptions { pan: x as f32 / 320.0 - 1.0, bus: sfx, ..Default::default() };
                    let _ = speakers.with_mixer(|mixer| mixer.play(jump, &from));
                }
                _ => {}
            },
            RunEvent::Input(_) => {}
            RunEvent::Frame => {
                let screen = window.surface();
                screen.fill(Color::new(16, 18, 28, 255));
                screen.circle(x, 180, 20, Color::new(240, 170, 60, 255));
            }
        }
        true
    })?;
    Ok(())
}
```

`demos/audio/audio_demo.rs` is a complete example: a ball whose jumps, coins and bumps come from the side of the room
they happen on, a hum that follows it, music that fades out, pauses and goes under water, an echo, volume keys and drum
pads. `cargo run --release --example sound_demo` plays an arpeggio and a short beat from a soundboard.

### Pitfalls

- `Loop::Off` (the default) plays a sound **once**; `Loop::Forever` plays it until it is stopped.
- Times are in **frames**, not seconds: multiply by the output's `sample_rate()`, which is the sound card's own rate
  (often 48000, sometimes 44100), not by a number you assume.
- Load sounds once, not every time they play: `load` converts the whole sound to the mixer's rate.
- A stream plays once: open the file again to play it again.
- No sound at all? The output was dropped (`let _ = ...` drops it at once), the program ended before the sound did, the
  bus is muted, or it is a `start_silent` output.
- `with_mixer` inside `with_mixer` waits for itself: give the closure everything it needs.
- A pad's `pitch_semitones` is in semitones; a voice's `pitch` is a speed (2 is an octave up).
- AAC, ALAC, Opus and WMA files are not read; convert them to Ogg Vorbis, FLAC, MP3 or WAV. Sound is written as WAV.

## 22. Images and photos

`Surface` is for drawing a game. For photos and image files of every kind there is `brightkiln::imaging`: rasters
in any pixel format (8 or 16 bits or floats, grey, RGB, RGBA, a palette or CMYK), their metadata, every format
brightkiln reads and writes (PNG and APNG, JPEG, WebP, TIFF, GIF, BMP, QOI, PNM), filters, resizing, colour
adjustments and batch runs over whole folders. The [imaging guide](imaging.md) is the full guide.

### Open, change, save

`imaging::open` reads any image file, turned upright as its camera said. Every operation is a function that takes a
raster and an options struct and gives a new raster; every options struct has a `Default`, so name only what you change:

```rust
use brightkiln::imaging::adjust::{brightness_contrast, BrightnessContrast};
use brightkiln::imaging::filter::{sharpen, Sharpen};
use brightkiln::imaging::webp::{self, LossyOptions};
use brightkiln::imaging::{self, jpeg, resample, EncodeOptions, Format, ImageMeta, PixelFormat, Raster};
use brightkiln::Rect;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join("brightkiln_photos");
    std::fs::create_dir_all(&dir)?;

    // Make a "photo" to work on: sky blue with a bright square.
    let mut photo = Raster::new(400, 300, PixelFormat::RGB8)?;
    photo.fill([0.25, 0.45, 0.7, 1.0]);
    let square = [250, 240, 200].repeat(100 * 100);
    photo.write_rect(Rect { x: 150, y: 100, w: 100, h: 100 }, PixelFormat::RGB8, &square, 300)?; // 300 bytes a row
    let best = EncodeOptions::Jpeg(jpeg::EncodeOptions { quality: 92, ..Default::default() });
    imaging::save(dir.join("photo.jpg"), &photo, &ImageMeta::default(), &best)?;

    let pic = imaging::open(dir.join("photo.jpg"), &Default::default())?;
    assert_eq!((pic.format, pic.raster.width(), pic.raster.height()), (Format::Jpeg, 400, 300));
    let small = resample::resize(&pic.raster, 160, 120, &Default::default())?;
    let crisp = sharpen(&small, &Sharpen::default())?;
    let thumb = brightness_contrast(&crisp, &BrightnessContrast { contrast: 1.1, ..Default::default() })?;

    let png = dir.join("thumb.png");
    imaging::save(&png, &thumb, &pic.meta, &EncodeOptions::for_path(&png)?)?; // the format from the name
    let lossy = LossyOptions { quality: 80.0, ..Default::default() };
    let webp = EncodeOptions::WebP(webp::EncodeOptions { lossy: Some(lossy), ..Default::default() });
    imaging::save(dir.join("thumb.webp"), &thumb, &pic.meta, &webp)?;
    let header = imaging::probe(&std::fs::read(dir.join("thumb.webp"))?)?; // reads only the header
    assert_eq!((header.format, header.width, header.height), (Format::WebP, 160, 120));
    Ok(())
}
```

Every operation is also a **step**, which can be written as text: `{"resize": {"long_edge": 160}}`. That is how pipeline
files, Python and C give it; `Step::from_text` reads one, and a wrong setting says where it is: `line 1, column 26:
resize.long_edge: expected a whole number ...`.

### The same steps for many files

A `Pipeline` keeps steps in order, and a `Batch` runs one over many files, on all cores, writing the results under
names you choose. Nothing half-written is ever left behind, and the report says what happened to each file:

```rust
use brightkiln::imaging::batch::{Batch, Existing, FolderInput, Input, Output, OutputFolder, Pipeline};
use brightkiln::imaging::batch::{RunOptions, Size, Step, Template};
use brightkiln::imaging::{self, EncodeOptions, ImageMeta, PixelFormat, Raster};
use std::sync::atomic::AtomicBool;
use std::sync::Arc;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let dir = std::env::temp_dir().join("brightkiln_batch");
    let (holiday, small) = (dir.join("holiday"), dir.join("small"));
    std::fs::create_dir_all(&holiday)?;
    for i in 0..5 {
        let mut r = Raster::new(300 + 40 * i, 200, PixelFormat::RGB8)?;
        r.fill([0.2 * i as f32, 0.6, 0.9, 1.0]);
        let file = holiday.join(format!("day{i}.png"));
        imaging::save(&file, &r, &ImageMeta::default(), &EncodeOptions::for_path(&file)?)?;
    }

    let steps = Pipeline::new()
        .then(Step::Resize { size: Size::LongEdge(120), only_shrink: false, options: Default::default() })
        .then(Step::AutoLevels(Default::default()));
    steps.save(dir.join("thumbs.json"))?; // the steps as a file, to use again (from C or Python too)

    let output = OutputFolder { template: Template::parse("{stem}_{width}.{ext}")?, ..OutputFolder::new(&small) };
    let mut batch = Batch::new(steps, Output::Folder(output)).input(Input::Folder(FolderInput::new(&holiday)));
    batch.existing = Existing::Replace; // without this, a second run would refuse to write over the first one's files
    let cancel = Arc::new(AtomicBool::new(false)); // a Cancel button's thread stores true here
    let options = RunOptions {
        cancel: Some(cancel.clone()),
        on_item: Some(Arc::new(|item| println!("{} {:?}", item.name, item.status))),
        ..Default::default()
    };
    let report = batch.run(&options);
    assert_eq!(report.summary(), "5 items: 5 done");
    assert!(small.join("day0_120.png").is_file());
    Ok(())
}
```

A batch never writes over a file unless you say so: `existing` is an error by default, or skips the file, replaces it,
or replaces it only when the input is newer. Storing `true` in the cancel flag stops a run: files already written stay,
the rest are not written. `on_item` may store it too.

### Pitfalls

- Operations give **new** rasters; the one you passed is unchanged. Copies (`clone`) are cheap: they share their pixels
  until one is changed.
- Pixels are copied in and out (`to_bytes`, `write_rect`, `get_pixel`): there is no slice to keep.
- `write_rect` and `read_rect` take the bytes in one row (the stride), not in one pixel.
- `quality` and other options belong to the format: PNG's options have no `quality`.
- A `Surface` and a `Raster` are different things: `Raster::from_surface(&s)` and `raster.to_surface(&options)` move
  pictures between the game side and imaging.

## 23. An image editor

brightkiln's image editor is an app in its own window: documents in tabs, a toolbox, menus, panels for the layers
and the history, filter dialogs with previews. Opening it takes a few lines:

```rust,no_run
use brightkiln::editor::{self, AppOptions};

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let options = AppOptions { settings: Some("editor-settings".into()), ..Default::default() };
    editor::run(options, &[])?; // the window, and the files to open; returns when the app quits
    Ok(())
}
```

`settings` is a folder where the app keeps its layout, recent files and choices between runs (`None` keeps nothing).
`cargo run --release --example image_editor -- photo.png` opens the demo's window with a file. The [editor
guide](editor.md) covers the app in full, and every library call under it.

This chapter paints a small landscape in the app: a sky, a sun, hills and warmer colours. Each step says what to do
with the mouse and keyboard, then gives the same actions as lines of an **app script**, which drives the app with no
window and draws screenshots. The pictures below are those screenshots. Put the steps' lines one after another in a
string and run it:

```rust
use brightkiln::editor::{run_script, ScriptOptions};
use brightkiln::ui::Platform;

const SCRIPT: &str = r#"brightkiln editor script 1
size 960 600
command file.new
answer 1
screenshot "first.png"
quit
"#;

fn main() -> Result<(), Box<dyn std::error::Error>> {
    let out = std::env::temp_dir().join("brightkiln_editor");
    let mut options = ScriptOptions { out: out.clone(), ..Default::default() }; // screenshots and saved files go here
    options.app.platform = Platform::Other; // Ctrl shortcuts, on a Mac too
    let report = run_script(SCRIPT, &options)?;
    println!("{} lines, {} screenshots", report.lines, report.screenshots.len());
    assert!(report.lines == 5 && report.quit && out.join("first.png").is_file());
    Ok(())
}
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

Put together, these steps are the demo's own script, `demos/editor/image_editor.txt`; `cargo run --release --example
image_editor -- --script out` runs it (and so do the C and Python demos, with the same results).

### File dialogs

The app's open and save dialogs are the library's own, and any program with a `ui` can have them: `browse::FileDialog`
is a dialog that lists folders with places, details and thumbnails, asks before replacing a file, and gives back the
path and the format chosen. A **Save As...** command needs four things:

- **One dialog, made once** on the `Ui` and opened by the command, so that it stays in the folder where the user left
  it.
- **Every frame**: each event the UI gives goes to the dialog first (`dialog.handle(&mut ui, &event)`), and
  `dialog.update(&mut ui)` takes in what its worker threads have read since the last frame. `handle` gives a result
  once, when the user is done; the dialog is closed by then.
- **The result**: the path, and the format with the options set in the dialog. `SaveFormat::write` saves a document so.
  An error (a full disk, a folder that is read only) is the app's to show; here as a message.
- **The state**, kept between runs: `dialog.state(&ui).to_text()` is what to put in the app's settings: the folder, the
  view and the order.

```rust
use brightkiln::actions::Mods;
use brightkiln::imaging::browse::{BrowserState, FileDialog, FileDialogOptions, FileDialogResult};
use brightkiln::imaging::doc::{Document, SaveFormat};
use brightkiln::imaging::Depth;
use brightkiln::keys::{BK_K_A, BK_K_RETURN, BK_K_S};
use brightkiln::ui::{Chord, CommandId, Platform, Scope, Size, Ui, UiEventKind};
use std::error::Error;
use std::path::{Path, PathBuf};
use std::time::Duration;

struct App {
    doc: Document,
    saved: Option<PathBuf>,
    ui: Ui,
    save_as: CommandId,
    dialog: FileDialog,
    settings: PathBuf,
}

impl App {
    fn new(doc: Document, settings: &Path, folder: &Path) -> Result<App, Box<dyn Error>> {
        let mut ui = Ui::new(1000, 680);
        ui.set_platform(Platform::Other); // Ctrl, on the Mac too (only so that the keys below fit)
        let bar = ui.add_menu_bar(ui.root())?;
        ui.set_size(bar, Size::Fill(1.0), Size::Fit)?;
        let save_as = ui.add_command(Some("file.save_as"))?;
        ui.bind_shortcut(save_as, Chord::parse("primary+shift+s")?, Scope::Global)?;
        let file = ui.add_menu(bar, "&File")?;
        ui.add_menu_item(file, "Save &As...", Some(save_as))?;
        let mut options = FileDialogOptions::save("Untitled");
        options.browser.folder = Some(folder.to_path_buf());
        let mut dialog = FileDialog::new(&mut ui, options)?;
        if let Ok(kept) = std::fs::read_to_string(settings) {
            // the folder, the view, the sort: as they were left
            if let Err(e) = dialog.set_state(&mut ui, &BrowserState::from_text(&kept)?) {
                println!("the save dialog's folder: {e}"); // (it may be gone: the dialog starts at its own)
            }
        }
        Ok(App { doc, saved: None, ui, save_as, dialog, settings: settings.to_path_buf() })
    }

    /// Once a frame, after the window's events went to the UI (`handle_event`) and before drawing it.
    fn frame(&mut self) -> Result<bool, Box<dyn Error>> {
        self.ui.layout();
        while let Some(e) = self.ui.poll() {
            // every event goes to the dialog, before the app looks at it
            let result = self.dialog.handle(&mut self.ui, &e);
            if let Some(FileDialogResult::Saved { path, format }) = result {
                self.save(&path, &format)?;
            } else if matches!(e.kind, UiEventKind::Command { command } if command == self.save_as) {
                self.dialog.open(&mut self.ui)?;
            }
        }
        Ok(self.dialog.update(&mut self.ui)) // the listing, details and thumbnails made on other threads
    }

    fn save(&mut self, path: &Path, format: &SaveFormat) -> Result<(), Box<dyn Error>> {
        match format.write(&self.doc, path) {
            Err(e) => {
                self.ui.message_dialog("Save As", &e.to_string())?; // a full disk, a folder that is read only
            }
            Ok(lost) => {
                self.saved = Some(path.to_path_buf());
                if !lost.is_empty() {
                    // what the format cannot hold
                    let lines: Vec<String> = lost.iter().map(|w| w.to_string()).collect();
                    self.ui.message_dialog("Save As", &lines.join("\n"))?;
                }
            }
        }
        Ok(())
    }

    fn close(self) -> Result<(), Box<dyn Error>> {
        std::fs::write(&self.settings, self.dialog.state(&self.ui).to_text()?)?;
        Ok(())
    }
}

/// Runs frames until the dialog has nothing left to do; in a window they come by themselves.
fn settle(app: &mut App) -> Result<(), Box<dyn Error>> {
    let mut quiet = 0;
    while quiet < 3 {
        quiet = if app.frame()? || app.dialog.busy() { 0 } else { quiet + 1 };
        std::thread::sleep(Duration::from_millis(5));
    }
    Ok(())
}

fn main() -> Result<(), Box<dyn Error>> {
    let work = std::env::temp_dir().join(format!("file_dialogs_{}", std::process::id()));
    std::fs::create_dir_all(work.join("pictures"))?;
    let settings = work.join("save_dialog.json");

    let mut app = App::new(Document::new(64, 48, Depth::U8)?, &settings, &work)?;
    app.ui.key(BK_K_S, true, Mods::CTRL | Mods::SHIFT); // the user presses Ctrl+Shift+S...
    app.ui.key(BK_K_S, false, Mods::NONE);
    settle(&mut app)?;
    assert!(app.dialog.is_open(&app.ui));
    app.ui.key(BK_K_A, true, Mods::CTRL); // ...selects the whole name (only its stem was) and types...
    app.ui.type_text("pictures/sun.jpg"); // ...another: its extension picks the format...
    app.ui.key(BK_K_RETURN, true, Mods::NONE); // ...and presses Enter
    app.ui.key(BK_K_RETURN, false, Mods::NONE);
    settle(&mut app)?;
    assert!(!app.dialog.is_open(&app.ui));
    let saved = app.saved.clone().ok_or("nothing was saved")?;
    assert!(saved.ends_with("pictures/sun.jpg"));
    assert!(std::fs::read(&saved)?.starts_with(&[0xff, 0xd8])); // a JPEG
    app.dialog.go(&mut app.ui, "pictures")?;
    settle(&mut app)?;
    app.close()?;

    let app = App::new(Document::new(64, 48, Depth::U8)?, &settings, &work)?; // the next run
    assert!(app.dialog.folder().ends_with("pictures")); // where it was left
    std::fs::remove_dir_all(&work)?;
    Ok(())
}
```

In a window, the loop gives the UI the window's events, calls `app.frame()` and draws the UI, with `run` or by polling
(sections 7 and 16). An open dialog is the same with `FileDialogOptions::open()`: its result is a list of paths, one or
several. The [editor guide](editor.md#the-open-and-save-dialogs) has every part, key and option of both, and the browser
as a panel.

## 24. Numbers and charts

Games and tools gather numbers: scores, times, readings, prices. `brightkiln::num` works them out, with arrays, statistics and much
more, and draws charts of what it finds. It gives the same bits on every system. The [numerics guide](numerics.md) has all of it.

### A table of lap times

A racing game has kept the times of three players over six laps. An array holds them as a table, a row for each player, and
works on all of it at once. Axis 1 goes along the rows, axis 0 down the columns:

```rust
use brightkiln::num::{npy, Array, Slice};

let times = Array::new(
    &[3, 6],
    vec![
        61.2, 60.4, 59.1, 58.7, 57.9, 57.5, // Ana, in seconds
        59.8, 60.1, 59.5, 60.3, 59.7, 60.0, // Ben
        60.9, 58.8, 58.9, 57.2, 57.6, 56.1, // Cleo
    ],
)
.unwrap();
assert_eq!(times.min_axis(1).unwrap().to_vec(), [57.5, 59.5, 56.1]); // each player's best lap
assert_eq!(times.argmin_axis(0).unwrap().to_vec(), [1, 2, 2, 2, 2, 2]); // who was the quickest in each lap

let first = times.slice(&[Slice::All, Slice::At(0)]).unwrap();
let last = times.slice(&[Slice::All, Slice::At(-1)]).unwrap();
let gained = first.sub(&last).unwrap(); // the first lap less the last
let want = Array::new(&[3], vec![3.7, -0.2, 4.8]).unwrap();
assert!(gained.close(&want, 0.0, 1e-9).unwrap().all());
let quick = times.less(58.0).unwrap(); // true or false for each lap
assert_eq!(quick.count_true_axis(1).unwrap().to_vec(), [2, 0, 3]);

let bytes = npy::write(times.clone()).unwrap(); // `npy::save` writes a file, which NumPy and many other tools read
assert_eq!(npy::read(&bytes).unwrap().cast::<f64>().unwrap().to_vec(), times.to_vec());
```

There is a `Slice` for each axis, and a place below 0 counts from the end, so `At(-1)` is the last lap of every player.
Taking a part copies no numbers, but a change to the part never shows in the table.

### Is it more than chance?

Ana seems to get quicker. A regression puts the straight line through the laps that is nearest to them, and says how often chance
alone would make a line as steep (`p`). A t test asks the same of two players:

```rust
use brightkiln::num::{stats, Array};

let list = |v: [f64; 6]| Array::new(&[6], v.to_vec()).unwrap();
let laps = list([1.0, 2.0, 3.0, 4.0, 5.0, 6.0]);
let ana = list([61.2, 60.4, 59.1, 58.7, 57.9, 57.5]);
let ben = list([59.8, 60.1, 59.5, 60.3, 59.7, 60.0]);
let cleo = list([60.9, 58.8, 58.9, 57.2, 57.6, 56.1]);

let fit = stats::linear_fit(&laps, &ana).unwrap();
assert!((fit.slope + 0.75).abs() < 0.01 && fit.p < 0.001); // three quarters of a second a lap, and no accident
let under = (55.0 - fit.intercept) / fit.slope; // when the line gets to 55 seconds
assert!(8.0 < under && under < 10.0);

let test = stats::t_test_two(&ben, &cleo, false, stats::Side::Both).unwrap();
assert!(0.05 < test.p && test.p < 0.1); // Cleo's mean is lower; six laps do not prove it
let (low, high) = stats::mean_interval(&ben.sub(&cleo).unwrap(), 0.95).unwrap();
assert!(low < 0.0 && 0.0 < high); // by how much: it may still be nothing
```

A small p speaks against chance, and 0.05 is where many people draw the line. A larger one does not show that two things are the same:
here it says to drive more laps.

### A chart

A `Chart` takes one `Series` after another. `save` writes an SVG file, which stays sharp at any size, or with a name in `.png` a picture:

```rust
use brightkiln::num::chart::{Axis, Chart, Marker, Series};
use brightkiln::num::{stats, Array};

let laps = [1.0, 2.0, 3.0, 4.0, 5.0, 6.0];
let ana = [61.2, 60.4, 59.1, 58.7, 57.9, 57.5];
let cleo = [60.9, 58.8, 58.9, 57.2, 57.6, 56.1];
let list = |v: [f64; 6]| Array::new(&[6], v.to_vec()).unwrap();
let fit = stats::linear_fit(&list(laps), &list(ana)).unwrap();

let mut chart = Chart::new();
chart.set_title("Lap times").set_label(Axis::X, "lap").set_label(Axis::Y, "seconds");
chart.add(Series::line(&laps, &ana).label("Ana").marker(Marker::Circle)).unwrap();
let exact = [0.3; 6]; // how exact the times are
chart.add(Series::line(&laps, &cleo).label("Cleo").marker(Marker::Square).y_error(&exact)).unwrap();
chart.add(Series::line(&[1.0, 6.0], &[fit.at(1.0), fit.at(6.0)]).label("Ana's trend").dashed()).unwrap();
let folder = std::env::temp_dir();
chart.save(folder.join("laps.svg")).unwrap();
chart.save(folder.join("laps.png")).unwrap();
let picture = chart.to_surface(1.0).unwrap(); // or to draw with, like any image
assert_eq!((picture.width(), picture.height()), (800, 500));
```

The axes choose their own range and steps, and the legend comes by itself with two named lines. There are bars, histograms
and heat maps too; `chart.set_theme(Theme::Dark)` suits a dark screen.

### A chart in the game

In a [user interface](#16-user-interface) a chart is a widget, which can tell what is under the pointer. Here it is drawn to a
surface; in a window it works the same:

```rust
use brightkiln::num::chart::{Chart, Marker, Series, Theme};
use brightkiln::ui::{Size, Ui};
use brightkiln::Surface;

let mut chart = Chart::new();
chart.set_title("Ana").set_theme(Theme::Dark);
let (laps, ana) = ([1.0, 2.0, 3.0, 4.0, 5.0, 6.0], [61.2, 60.4, 59.1, 58.7, 57.9, 57.5]);
chart.add(Series::line(&laps, &ana).marker(Marker::Circle)).unwrap();

let mut menu = Ui::new(640, 400);
let show = menu.add_chart(menu.root(), &chart).unwrap();
menu.set_size(show, Size::Fill(1.0), Size::Fill(1.0)).unwrap();
let mut screen = Surface::new(640, 400);
menu.draw(&mut screen);

let [lap, seconds] = menu.chart_at(show, 320, 200).unwrap(); // the numbers at a pixel, as for the mouse
assert!(1.0 < lap && lap < 6.0 && 57.0 < seconds && seconds < 62.0);
assert_eq!(menu.chart_at(show, 0, 0), None); // not over the data

chart.add(Series::line(&[1.0, 6.0], &[59.0, 59.0]).dashed()).unwrap();
menu.set_chart(show, &chart).unwrap(); // the widget shows the new one from here on
```

### Pitfalls

- Whole numbers and floats differ: an `Array<i64>` holds no fractions (`cast` changes the type), and a sum that does not fit is a `NumError`, never a wrong number.
- Arrays are matched from the last axis. To take one number for each player from a table of theirs, turn it into a column first: `means.reshape(&[-1, 1])`.
- A chart that a widget shows is a copy. After a change to yours, show it again.
- `&a + &b` panics when the shapes do not match, where `a.add(&b)` gives an error. Use the second for numbers from outside.

`cargo run --example firing_lab -- OUT_FOLDER` puts it all together: twelve hours of a kiln's
thermometers, from the readings to what was wrong with one of them, when the kiln may be opened, and five charts.

## 25. Curves, motion and shapes

The last chapter described numbers. This one finds what is behind them: the curve that a player's times follow, where a ball lands, the steps in a shaky
signal, and the shape of an island. The [numerics guide](numerics.md) has the formulas and the rest.

### A curve through measured values

A new player gets quicker, a lot at first and then less: the times come down to a best one, $b + g\, e^{-k\, \text{lap}}$. `fit` finds the three numbers
for which the curve comes nearest to what was driven. One lap went into a wall, and is not to count:

```rust
use brightkiln::num::math;
use brightkiln::num::optimize::{self, Fitting, Outliers};

let laps: Vec<f64> = (1..13).map(f64::from).collect();
let times = [70.1, 66.4, 64.0, 61.9, 60.6, 75.0, 59.1, 58.2, 58.1, 57.6, 57.3, 57.4];
let model = |lap: f64, p: &[f64]| p[0] + p[1] * math::exp(-p[2] * lap);

let how = Fitting { low: vec![0.0; 3], outliers: Outliers::Ignore(0.0), ..Default::default() };
let fit = optimize::fit(model, &laps, &times, &[55.0, 20.0, 0.5], &how)?;
assert!((fit.x[0] - 56.8).abs() < 0.3 && fit.errors[0] < 0.3);     // the best time there is for this player, and how sure that is
assert_eq!(fit.weights[5], 0.0);                                   // the lap with the wall
let ready = optimize::root(|lap| model(lap, &fit.x) - fit.x[0] - 0.1, 1.0, 100.0)?.x;
assert!(12.0 < ready && ready < 18.0);                             // from then on, practice gains less than a tenth
# Ok::<(), brightkiln::num::NumError>(())
```

The start is a rough guess: about the best time, how much slower the first laps are, and how quickly that goes. `low` keeps the search to numbers that make sense.
With `0.0`, `Outliers::Ignore` works out for itself what is too far off.

### Where does it land?

A catapult throws a stone, and the air slows it down. There is no formula for where it lands, but it is known how everything changes at each moment: the place by the
speed, and the speed by weight and drag. `ode::solve` follows that, and an event says when the stone is on the ground:

```rust
use brightkiln::num::ode::{self, Event, Solution, Solving};
use brightkiln::num::{math, optimize, NumError};

/// Thrown at 45 degrees. The values are x, y and the speeds along them.
fn throw(speed: f64) -> Result<Solution, NumError> {
    let fly = |_: f64, s: &[f64], change: &mut [f64]| {
        let drag = 0.01 * math::hypot(s[2], s[3]);
        change.copy_from_slice(&[s[2], s[3], -drag * s[2], -9.81 - drag * s[3]]);
    };
    let along = speed * math::cos_pi(0.25);
    let ground = Event::new(|_, s| s[1]).falling().stops();
    ode::solve(fly, 0.0, 60.0, &[0.0, 0.0, along, along], &Solving { events: vec![ground], ..Default::default() })
}

let stone = throw(30.0)?;
assert!(55.0 < stone.end()[0] && stone.end()[0] < 60.0);           // without the air it would be 92
let lands = stone.events[0].time;
let path: Vec<Vec<f64>> = (0..30).map(|i| stone.at(lands * f64::from(i) / 29.0)).collect::<Result<_, _>>()?;   // to draw
assert!(path[15][1] > 10.0);

// how fast must it be for a castle 80 away?
let speed = optimize::root(|v| throw(v).map_or(f64::NAN, |s| s.end()[0] - 80.0), 10.0, 100.0)?.x;
assert!((throw(speed)?.end()[0] - 80.0).abs() < 1e-6);
# Ok::<(), NumError>(())
```

The same bits come out on every system, so a stone that hits for one player of an online game hits for all.

### Steps in a shaky signal

A phone counts steps by how hard it is shaken. The signal has noise, and each step is a wave in it. A filter takes out what is quicker than any
step, and `Peaks` finds the waves:

```rust
use brightkiln::num::random::Generator;
use brightkiln::num::signal::{Band, Filter, Peaks};
use brightkiln::num::stats::Distribution;
use brightkiln::num::{math, Array};

let noise = Generator::new(3).array(&[1000], &Distribution::normal(0.0, 0.6)?)?;
let steps = Array::from_fn(&[1000], |at| math::sin_pi(2.0 * 1.8 * at[0] as f64 / 50.0))?;    // 1.8 steps a second, 50 numbers a second
let shaken = steps.add(noise)?;

let clean = Filter::butterworth(4, Band::Low(4.0), 50.0)?.apply_both(&shaken)?;
let found = Peaks::new().height(0.3).distance(12).find(&clean)?;   // no two steps within a quarter of a second
assert_eq!(found.len(), 36);
assert!(Peaks::new().find(&shaken)?.len() > 200);                  // without the filter, every shake counts
# Ok::<(), brightkiln::num::NumError>(())
```

`apply_both` is for a signal that is there as a whole. Live, `Filter::run` takes one number after another.

### An island

Shapes are lists of corners, and can be joined, cut, and grown. Here is an island with a bay and a lake, a beach around it, and the question of who stands where:

```rust
use brightkiln::num::geometry::{self, Combine, Corners, Neighbours};
use brightkiln::num::random::Generator;

let land = vec![[0.0, 0.0], [100.0, 0.0], [100.0, 60.0], [60.0, 90.0], [0.0, 70.0]];
let bay = vec![[40.0, -10.0], [60.0, -10.0], [50.0, 30.0]];
let lake = vec![[20.0, 40.0], [40.0, 40.0], [40.0, 60.0], [20.0, 60.0]];
let island = geometry::combine(&[land], &[bay, lake], Combine::Subtract)?;
let on_land = |at| geometry::inside(&island, at).is_gt();
assert!(on_land([10.0, 10.0]) && !on_land([30.0, 50.0]) && !on_land([50.0, 5.0]));    // on land, in the lake, in the bay

let beach = geometry::grow(&island, 3.0, Corners::Round)?;
assert!(geometry::area(&beach) > geometry::area(&island));
let triangles = geometry::triangulate_outlines(&island)?;          // for the graphics card, or an editor
let corners = island.concat();                                     // each triangle is three places in these
assert!(triangles.iter().flatten().all(|&i| i < corners.len()));

// trees that are nowhere nearer than 6 to each other, and only on land
let mut trees = geometry::scatter(&mut Generator::new(8), [0.0, 0.0], [100.0, 90.0], 6.0)?;
trees.retain(|&at| on_land(at));
let near = Neighbours::new(&trees)?.nearest([70.0, 40.0]).unwrap();
assert!(near.distance < 8.0);
# Ok::<(), brightkiln::num::NumError>(())
```

Heights that are known at some places make a map: a surface goes through them, and contours show it.

```rust
use brightkiln::num::chart::{Chart, Series};
use brightkiln::num::interpolate::Surface;

let places = [[0.0, 0.0], [100.0, 0.0], [100.0, 90.0], [0.0, 90.0], [50.0, 45.0], [70.0, 30.0]];
let hills = Surface::smooth(&places, &[0.0, 2.0, 1.0, 0.0, 30.0, 18.0])?;
let (x, y): (Vec<f64>, Vec<f64>) = ((0..=100).map(f64::from).collect(), (0..=90).map(f64::from).collect());
let table = hills.grid(&x, &y)?;
let mut chart = Chart::new();
chart.set_title("The island").set_size(640, 560)?;
chart.add(Series::heat_map(&table).extent(-0.5, 100.5, -0.5, 90.5))?;
chart.add(Series::contours(&table, &[5.0, 10.0, 15.0, 20.0, 25.0]).extent(-0.5, 100.5, -0.5, 90.5))?;
assert!(chart.to_svg().contains("The island"));
# Ok::<(), brightkiln::num::NumError>(())
```

### Pitfalls

- A fit gives the best curve of the kind you ask for, also when the kind is wrong. Draw it over the values, and look at `errors`: a large one says that the values do not settle that number.
- A search that begins far away can end in the wrong valley. Start with numbers of the right size.
- Events are looked for between steps. If something is above 0 for a moment only, give `longest`, so that no step jumps over it.
- A filter needs the rate, in numbers for each unit of time, and can only hold back frequencies below half of it.
- Outlines go without the first corner again at the end.

`cargo run --example kiln_design -- OUT_FOLDER` puts it all together: a kiln's wall made of shapes, the heat through it, a firing with its
controller and its log, and the cheapest wall that is good enough.

## 26. When something goes wrong

| You see | Why, and what to do |
|---|---|
| `could not find gpu` or `no method named draw_canvas` when compiling | The GPU parts are behind a feature: `features = ["gpu"]` in your `Cargo.toml` ("Before you start"). |
| `could not connect to the display server` from `Display::open` | No display is available (a remote shell?). |
| A window call panics or fails away from `main` | Windows must be opened and run on the main thread (section 5). |
| `image and canvas belong to different GPU contexts` | An image was made on one context and drawn on a canvas from another. Make images from the context of the canvas you draw on (section 10). |
| `Surface::new` panics | A surface can have at most 2^28 pixels. |
| The window freezes on macOS while held | Use the callback loop, `run` (section 7). |
| Nothing is drawn | You forgot `window.flip()?` in a polling loop, or you are drawing on a different surface than the window's. |
| `cannot borrow window as mutable more than once` | `window.surface()` borrows the window: finish drawing before you call `flip` or `poll`. |
| A `TileError` with a line | The tile text is wrong at that line: check the `size`, the number of cells in each row, and that flag letters come in the order `x`, `y`, `d` (section 14). |
| Sprites drawn through the camera spill outside it | Set the clip to the camera's viewport first (section 14). |
| `UiError::NoSuchWidget` | A UI widget id that was removed (with its parent, perhaps); ids are never reused (section 16). |
| The program hangs in a UI or ECS call | A `Mutex` locked twice by the same thread: do not hold the lock on data that a source or a sync of yours also locks (sections 16 and 17). |
| `the trait Component is not implemented` | Wrap the struct in `bk_component!` and derive `Default` for it (section 17). |
| `line 3, column 14: ...` from `data` | The file is not valid at that place; for mapped data the error's `path` names the field (`players[2].hp`) (section 18). |
| `deeper than the limit of 256` | A guard against hostile input: read files you trust with a larger `max_depth`, or `Limits::none()` (section 18). |
| An XML element's first child is `"\n  "` | That is the indentation; read with `whitespace: false` (section 18). |
| `query` finds nothing in a table | The tree has a `<tbody>` that the page may not show: write `table tr`, not `table > tr` (section 19). |
| A `SelectorError` | The selector is wrong at that place; put any text into one with `quote_ident` (section 19). |
| An `AudioError` from `AudioOutput::start_default` | There is no sound output here; use `start_silent` instead, and the game runs without sound (section 21). |
| A sound is not heard, or stops early | The output was dropped, the program ended, or the bus is muted (section 21). |
| A sound plays forever, or only once | `Loop::Forever` means until stopped; the default, `Loop::Off`, plays it once (section 21). |
| `line 1, column 26: resize.long_edge: ...` | A step's or format's text is wrong at that place (section 22). |
| An `ImagingError` of kind `Format` | The image file is damaged or of a kind brightkiln does not read; `offset` is the byte (section 22). |
| `line N: ...` from `run_script` | That line of the app script is wrong: a word, a widget name or a command the app does not have, or a dialog that is not open (section 23). |

## Where next

- `cargo doc --open` in the repository documents every module, type and function, many with examples that run; the crate
  root gives an overview.
- The guides go through one area each, with Rust, C and Python side by side: [imaging](imaging.md) (rasters, every
  format, operations, pipelines and batch runs), [the image editor](editor.md) (layered documents, their history,
  selections, painting, filters, the canvas view, the tools and the app itself), [text](text.md) (fonts, styles, rich
  text, layouts), [audio](audio.md) (the formats, buffers, the mixer, effects, the soundboard, output and streaming),
  [web documents](web.md) (HTML, selectors, CSS, encodings, URLs), [numerics](numerics.md) (arrays, linear algebra, statistics,
  curves and charts) and [compression](compress.md) (DEFLATE and zip archives).
- The demos in `demos/` are whole small programs, a folder for each area, with their Rust, C and Python versions side by
  side: windows and sprites, input, collision, tile maps, particles, a UI, a docked level editor, an ECS arena, data
  files, web pages, sound, images, text, the image editor and numbers with charts. [demos/README.md](../demos/README.md) lists them all and says
  how to run them.
- The same tutorial is written for [C](tutorial-c.md) and for [Python](tutorial.md).

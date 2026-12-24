//! UI demo: a settings panel next to a small game shown in a viewport, with a HUD over it, all drawn by
//! `brightkiln::ui`.
//!
//!     cargo run --release --example ui_demo                          # software window, callback loop
//!     cargo run --release --example ui_demo -- --poll                # game-style polling loop instead
//!     cargo run --release --features gpu --example ui_demo -- --gpu  # GPU window (either loop)
//!
//! Fly the ship with the arrows, WASD, the left stick or the d-pad and boost with Space or the bottom face button; a left
//! click in the game's viewport sends the ship there (the click passes through the UI to the game). Tab and Shift+Tab
//! move the keyboard focus through the panel (and the viewport); the arrows then move it to the nearest widget, step a
//! slider or move a text input's caret, Enter or Space presses, and Esc goes back to the game. On a pad, Start (Menu)
//! jumps into the panel, the d-pad or left stick moves the focus, the bottom face button presses and the right one goes
//! back. Type a name and press Enter to be greeted. F4 (or the pad's Back/View button) shows a debug overlay over the
//! game, built in the immediate style. F2 (or the top face button) switches between the dark and light themes, F3 (or
//! the left face button) the scale between 1x and 1.25x on top of the screen's own (2x on most high-DPI screens). The
//! light theme is the text file demos/ui/themes/light.txt: edit it while the demo runs and press F5 to reload it. Esc
//! quits from the game. `--frames N` quits after N frames; `--log-stalls` prints any long pause between frames;
//! `--out FOLDER` opens no window: it plays ui_demo.txt, a script of keys, clicks and window sizes, and writes pictures
//! and a log.
//!
//! How it is built (see the tutorial's UI chapter):
//!
//! - The window's surface follows its size (`BK_SURFACE_FOLLOW`) in screen pixels, so it is sharp on a high-DPI screen
//!   and resizing the window reflows the panel instead of stretching it: `fit_window` gives the UI the surface's size as
//!   its viewport and the window's scale factor (times the F3 factor) as its scale, once after opening and again on
//!   every `BK_EV_RESIZED` (which has the new surface size and the window's scale factor).
//! - The mouse cursor is what the UI asks for (`Ui::cursor`, applied to the window every frame): a crosshair over the
//!   game's viewport (its own `set_widget_cursor`), a text bar over the name input, an arrow elsewhere.
//! - One `Ui` holds everything. The root is an anchor box; in it a row fills the window: on the left an anchor box
//!   holding the viewport and the HUD over it, on the right the settings column. The settings are a grid (labels in a
//!   `Size::Fit` column, controls in a `Size::Fill` one) with a text input, two sliders and three checkboxes (one
//!   disabled), then rows of buttons (one disabled) and a status label.
//! - The dark theme is `Theme::default()`; the light one is read from a theme file with `Theme::load` (a wrong line is
//!   reported with its number, and the old theme kept).
//! - The game is drawn every frame into a render target exactly the size of the viewport's rectangle (it follows the
//!   scale and the window): a surface handed over with `update_image` when drawing in software, a GPU canvas turned into
//!   an image with `to_image` and handed over with `set_gpu_image` when drawing on the GPU, so nothing is read back.
//! - The HUD is an image widget (the ship's icon), labels and a row with a translucent per-widget style, pinned to the
//!   viewport's corners. The title uses a second font (`register_font`) and a bigger per-widget style; Quit is red.
//! - Keys and the mouse go to the UI first (`handle_event`); what it does not consume goes on to the actions, which drive
//!   the game. Gamepads go through the actions too: while a panel widget has the focus, `handle_actions` with a `UiNav`
//!   moves it and presses widgets; otherwise the same pad drives the ship.
//! - The debug overlay (F4) is an immediate-style panel (`imm_*`): `debug_overlay` describes it as code every frame, in
//!   call order, from the game's state (a label of live numbers, a checkbox and a slider bound to plain fields, one row
//!   per gem with an `imm_id`, a button and a cheat-code text input); the helper keeps the same widgets from frame to
//!   frame and removes the ones not called. Its style is set once, when `imm_created` says a widget was just made.
//! - A right click on the game (or the Menu key, or Shift+F10, with the game focused) opens its context menu: commands
//!   (`add_command`) shown as menu items, two of them checkable and kept in step with the panel's checkboxes, and Reset
//!   also on the shortcut Ctrl+R (Cmd+R on a Mac: `primary+r`). Choosing an item or pressing the shortcut queues a
//!   `Command` event with the command's id, handled once whichever way it came.
//! - The Reset button asks first, in a modal dialog (`question_dialog`, Yes and No): while it is open it holds the
//!   keyboard and the pointer, the game's keys do nothing and the focus comes back when it closes; its answer is a
//!   `DialogClosed` event with `Answer::Yes` or `Answer::No` (Escape). The context menu's Reset and Ctrl+R reset at once.
//!   The Ship colour button opens a colour dialog (`color_dialog`): a picker in a dialog with OK and Cancel; OK's
//!   `DialogClosed` reads the picker's codes (`color_picker_value`) and recolours the ship, and the colour joins the
//!   picker's recent colours for next time.
//! - The Backdrop grid (`add_thumbnail_grid`) picks the sky behind the game from 24 backdrops: a [`RowSource`] names them,
//!   and the grid asks for the pictures of the ones that show by `ThumbnailWanted` events, which the demo answers one per
//!   frame (`set_thumbnail`), as a browser loading files would; until then each shows a placeholder. Clicking a backdrop
//!   (or moving the cursor to it with the arrows) picks it; its context menu's "Use as backdrop" acts on the backdrop
//!   under the pointer, as a right press moves the grid's cursor there first.
//! - Results come back as `UiEvent`s from `poll`, read once per frame. Everything is on a fixed 1/60 s step.

#[path = "../common/demo_common.rs"]
mod demo_common;
#[path = "../common/pads.rs"]
mod pads;

use brightkiln::actions::Actions;
use brightkiln::gamepad::{Gamepads, BK_PAD_EV_ADDED, BK_PAD_EV_REMOVED};
use brightkiln::ui::{
    Align, Anchor, Answer, Buttons, Chord, CommandCheck, CommandId, Edges, ImageId, RowSource, Scope, SelectionMode,
    Size, StateColors, Theme, Ui, UiEvent, UiEventKind, UiNav, ViewRow, WidgetId, WidgetKind,
};
use brightkiln::{Color, CursorShape, Font, InputEvent, Surface, WindowOptions, BK_SURFACE_FOLLOW};
use brightkiln::{BK_EV_KEYUP, BK_EV_MOUSEDOWN, BK_EV_MOUSEUP, BK_EV_QUIT, BK_EV_RESIZED};
use demo_common::{
    beside, cut, draw_ui, finish, length, play, quoted, rect, rgb, rgba, run_game, show_scene, Golden, Lines,
    Offscreen, Options, Result, Target,
};
use std::collections::VecDeque;
use std::f64::consts::PI;

const W: u32 = 960;
const H: u32 = 600;
/// The window's smallest size: the panel and the game still fit at the 1.25x factor.
const MIN_SIZE: (u32, u32) = (800, 500);
const STEP: f64 = 1.0 / 60.0;
// The game's world; it is drawn scaled to fit the viewport.
const WORLD_W: f64 = 400.0;
const WORLD_H: f64 = 300.0;
const BG: Color = rgb(12, 14, 22);
const LIGHT_TEXT: Color = rgb(240, 240, 250);
const BACKDROPS: u64 = 24;

const DEFAULTS: &str = "\
axis move_x (deadzone 0.2) = keys left right, keys a d, pad left_x, pads dpad_left dpad_right
axis move_y (deadzone 0.2) = keys up down, keys w s, pad left_y, pads dpad_up dpad_down
button boost = key space, pad south
button menu = key f1, pad start
button theme = key f2, pad north
button scale = key f3, pad west
button quit = key escape
button reload = key f5
button debug = key f4, pad back
# The panel's navigation for pads (the keyboard navigates through the UI's own keys).
button ui_up = pad dpad_up, pad left_y-
button ui_down = pad dpad_down, pad left_y+
button ui_left = pad dpad_left, pad left_x-
button ui_right = pad dpad_right, pad left_x+
button ui_accept = pad south
button ui_back = pad east
";

type P = (f64, f64);

/// A backdrop's sky (the first is the usual one).
fn backdrop(i: u64) -> Color {
    if i == 0 {
        return rgb(16, 20, 38);
    }
    rgb((16 + (i * 37) % 70) as u8, (20 + (i * 53) % 80) as u8, (38 + (i * 29) % 110) as u8)
}

/// The Backdrop grid's items: keys are the backdrops' numbers.
struct Backdrops;

impl RowSource for Backdrops {
    fn count(&mut self, _parent: Option<u64>) -> usize {
        BACKDROPS as usize
    }

    fn row(&mut self, _parent: Option<u64>, index: usize, row: &mut ViewRow) {
        row.cell(&if index == 0 { "Night".to_string() } else { format!("Sky {index}") });
    }
}

/// A backdrop's picture for its thumbnail: its sky with a few stars, as the game draws it.
fn backdrop_picture(i: u64) -> Surface {
    let mut s = Surface::new(80, 60);
    s.fill(backdrop(i));
    for j in 0..6 {
        s.circle(((j * 29 + i * 7) % 80) as i32, ((j * 17 + i * 11) % 60) as i32, 1, rgb(200, 200, 255));
    }
    s
}

/// The HUD's ship icon, a 24x24 image made with the drawing calls.
fn ship_icon() -> Surface {
    let mut s = Surface::new(24, 24);
    s.polygon(&[(22, 12), (3, 3), (8, 12), (3, 21)], rgb(240, 170, 60));
    s.polygon(&[(18, 12), (9, 8), (11, 12), (9, 16)], rgb(255, 230, 150));
    s
}

fn load_light_theme() -> std::result::Result<Theme, String> {
    Theme::load(beside("ui", "themes/light.txt")).map_err(|e| format!("light.txt: {e}"))
}

/// The user interface's widgets and commands.
struct Parts {
    scene: ImageId,
    view: WidgetId,
    hud: WidgetId,
    score: WidgetId,
    hello: WidgetId,
    hints: [WidgetId; 2],
    debug: WidgetId,
    side: WidgetId,
    title: WidgetId,
    name_input: WidgetId,
    speed_slider: WidgetId,
    volume_slider: WidgetId,
    trail_box: WidgetId,
    stars_box: WidgetId,
    theme_btn: WidgetId,
    scale_btn: WidgetId,
    reset_btn: WidgetId,
    color_btn: WidgetId,
    quit_btn: WidgetId,
    backdrops: WidgetId,
    status: WidgetId,
    cmd_reset: CommandId,
    cmd_trail: CommandId,
    cmd_stars: CommandId,
    cmd_quit: CommandId,
    cmd_backdrop: CommandId,
}

/// A grid row: a label and the control `add` makes.
fn field(
    u: &mut Ui,
    form: WidgetId,
    label: &str,
    add: impl FnOnce(&mut Ui) -> std::result::Result<WidgetId, brightkiln::ui::UiError>,
) -> Result<WidgetId> {
    u.add_label(form, label)?;
    Ok(add(u)?)
}

fn build(u: &mut Ui) -> Result<Parts> {
    // Fonts and images are registered once and named by ids.
    let second_font = u.register_font(Font::builtin())?;
    let scene = u.register_image(&Surface::new(1, 1))?; // resized to the viewport when first drawn
    let icon = u.register_image(&ship_icon())?;
    let fill = Size::Fill(1.0);

    let main = u.add_row(u.root())?;
    u.set_size(main, fill, fill)?;
    u.set_padding(main, Some(Edges::all(12.0)))?;
    u.set_gap(main, 12.0)?;

    // Left: the game in a viewport, the HUD pinned over it.
    let stage = u.add_anchor_box(main)?;
    u.set_size(stage, fill, fill)?;
    let view = u.add_viewport(stage, scene)?;
    u.set_widget_cursor(view, Some(CursorShape::Crosshair))?; // a click there sends the ship
    u.set_size(view, fill, fill)?;
    let hud = u.add_row(stage)?;
    u.set_anchor(hud, Anchor::TopLeft, (8.0, 8.0))?;
    u.set_padding(hud, Some(Edges::xy(8.0, 4.0)))?;
    u.set_gap(hud, 8.0)?;
    u.set_align(hud, Align::Center)?;
    u.add_image(hud, icon)?;
    let score = u.add_label(hud, "")?;
    let hello = u.add_label(stage, "")?;
    u.set_anchor(hello, Anchor::BottomLeft, (8.0, -10.0))?;
    // Two short lines rather than one long one: the stage is never narrower than what it holds.
    let hint = u.add_column(stage)?;
    u.set_anchor(hint, Anchor::BottomRight, (-8.0, -8.0))?;
    u.set_align(hint, Align::End)?;
    let hints = [
        u.add_label(hint, "Tab: panel   F2: theme   F3: scale")?,
        u.add_label(hint, "F4: debug   F5: reload   Esc: quit")?,
    ];
    // The debug overlay: an empty column the immediate-style helper fills while it is shown (F4).
    let debug = u.add_column(stage)?;
    u.set_anchor(debug, Anchor::TopRight, (-8.0, 52.0))?; // below the HUD, which it would meet in a small window
    u.set_padding(debug, Some(Edges::all(8.0)))?;
    u.set_gap(debug, 4.0)?;
    u.set_visible(debug, false)?;

    // Right: the settings.
    let side = u.add_column(main)?;
    u.set_size(side, Size::Fixed(330.0), fill)?;
    u.set_padding(side, Some(Edges::all(14.0)))?;
    u.set_gap(side, 10.0)?;
    let title = u.add_label(side, "Settings")?;
    u.set_font(title, second_font)?;
    let form = u.add_grid(side, &[Size::Fit, fill])?;
    u.set_gap(form, 8.0)?;
    u.set_align(form, Align::Center)?;
    let name_input = field(u, form, "Name", |u| u.add_text_input(form, ""))?;
    u.set_max_chars(name_input, Some(16))?;
    let speed_slider = field(u, form, "Speed", |u| u.add_slider(form, 60.0, 300.0, 140.0))?;
    u.set_slider_step(speed_slider, Some(20.0))?;
    let volume_slider = field(u, form, "Volume", |u| u.add_slider(form, 0.0, 100.0, 60.0))?;
    u.set_slider_step(volume_slider, Some(5.0))?;
    let trail_box = field(u, form, "Trail", |u| u.add_checkbox(form, "Show the trail", true))?;
    let stars_box = field(u, form, "Sky", |u| u.add_checkbox(form, "Twinkling stars", true))?;
    let hard_box = field(u, form, "Hard", |u| u.add_checkbox(form, "Hard mode (locked)", false))?;
    u.set_enabled(hard_box, false)?;

    let looks = u.add_row(side)?;
    u.set_gap(looks, 8.0)?;
    let theme_btn = u.add_button(looks, "Theme: dark")?;
    let scale_btn = u.add_button(looks, "Scale: 1x")?;
    let more = u.add_row(side)?;
    u.set_gap(more, 8.0)?;
    let reset_btn = u.add_button(more, "Reset")?;
    let color_btn = u.add_button(more, "Ship colour")?;
    let online_btn = u.add_button(more, "Online play")?;
    u.set_enabled(online_btn, false)?;
    let quit_btn = u.add_button(side, "Quit")?;
    u.set_size(quit_btn, fill, Size::Fit)?;
    u.add_label(side, "Backdrop")?;
    // The backdrops fill what is left of the panel (pushing the status to the bottom) and scroll.
    let backdrops = u.add_thumbnail_grid(side)?;
    u.set_size(backdrops, fill, fill)?;
    u.set_thumbnail_size(backdrops, 40.0)?;
    u.set_selection_mode(backdrops, SelectionMode::Single)?;
    u.set_view_source(backdrops, Box::new(Backdrops))?;
    u.set_selection(backdrops, &[0])?;
    let status = u.add_label(side, "")?;

    // The game's context menu: commands as menu items, Reset also on a shortcut.
    let cmd_reset = u.add_command(Some("game.reset"))?;
    let cmd_trail = u.add_command(Some("game.trail"))?;
    let cmd_stars = u.add_command(Some("game.stars"))?;
    let cmd_quit = u.add_command(Some("game.quit"))?;
    for c in [cmd_trail, cmd_stars] {
        u.set_command_check(c, CommandCheck::Check)?;
        u.set_command_checked(c, true)?;
    }
    u.bind_shortcut(cmd_reset, Chord::parse("primary+r")?, Scope::Global)?;
    let game_menu = u.add_menu(u.root(), "Game")?;
    u.add_menu_item(game_menu, "&Reset settings", Some(cmd_reset))?;
    u.add_menu_item(game_menu, "Show the &trail", Some(cmd_trail))?;
    u.add_menu_item(game_menu, "Twinkling &stars", Some(cmd_stars))?;
    u.add_menu_separator(game_menu)?;
    u.add_menu_item(game_menu, "&Quit", Some(cmd_quit))?;
    u.set_context_menu(view, Some(game_menu))?;
    let cmd_backdrop = u.add_command(Some("game.backdrop"))?;
    let backdrop_menu = u.add_menu(u.root(), "Backdrop")?;
    u.add_menu_item(backdrop_menu, "Use as &backdrop", Some(cmd_backdrop))?;
    u.set_context_menu(backdrops, Some(backdrop_menu))?;
    u.set_font(score, second_font)?;
    Ok(Parts {
        scene,
        view,
        hud,
        score,
        hello,
        hints,
        debug,
        side,
        title,
        name_input,
        speed_slider,
        volume_slider,
        trail_box,
        stars_box,
        theme_btn,
        scale_btn,
        reset_btn,
        color_btn,
        quit_btn,
        backdrops,
        status,
        cmd_reset,
        cmd_trail,
        cmd_stars,
        cmd_quit,
        cmd_backdrop,
    })
}

/// The little game: a ship that collects gems, with its settings.
struct World {
    ticks: u64,
    score: u32,
    x: f64,
    y: f64,
    face: f64,
    goal: Option<P>,
    trail: VecDeque<P>,
    speed: f64,
    volume: f64,
    trail_on: bool,
    stars_on: bool,
    frozen: bool,
    /// The gems' orbit speed and angle.
    orbit: f64,
    phase: f64,
    spin: f64,
    backdrop: u64,
    ship_color: Color,
}

/// What a tick reads: the stick and the boost.
#[derive(Clone, Copy, Default)]
struct Held {
    x: f64,
    y: f64,
    boost: bool,
}

/// The world's scale and offset inside a `w` x `h` render target (letterboxed).
fn fit(w: u32, h: u32) -> (f64, f64, f64) {
    let (w, h) = (f64::from(w), f64::from(h));
    let k = (w / WORLD_W).min(h / WORLD_H);
    (k, (w - WORLD_W * k) / 2.0, (h - WORLD_H * k) / 2.0)
}

impl World {
    /// One fixed step, reading only `held` and the point of the world clicked last, if any.
    fn tick(&mut self, held: Held, click: Option<P>) {
        self.ticks += 1;
        if !self.frozen {
            self.phase += STEP * self.orbit; // the overlay's slider sets the speed
        }
        let (mut mx, mut my) = (held.x, held.y);
        self.goal = click.or(self.goal);
        if mx != 0.0 || my != 0.0 {
            self.goal = None;
        } else if let Some(goal) = self.goal {
            let (dx, dy) = (goal.0 - self.x, goal.1 - self.y);
            let d = length(dx, dy);
            if d < 4.0 {
                self.goal = None;
            } else {
                (mx, my) = (dx / d, dy / d);
            }
        }
        let speed = self.speed * if held.boost { 2.2 } else { 1.0 };
        if mx != 0.0 || my != 0.0 {
            self.face = my.atan2(mx) * (180.0 / PI);
        }
        self.x = (self.x + mx * speed * STEP).clamp(10.0, WORLD_W - 10.0);
        self.y = (self.y + my * speed * STEP).clamp(10.0, WORLD_H - 10.0);
        if self.trail_on {
            self.trail.push_back((self.x, self.y));
            let extra = self.trail.len().saturating_sub(30);
            self.trail.drain(..extra);
        }
        let near = |&(gx, gy): &P| (gx - self.x) * (gx - self.x) + (gy - self.y) * (gy - self.y) < 324.0;
        if self.gems().iter().any(near) {
            self.score += 1;
            self.spin += 1.6; // moves the gems along their orbits, so this one jumps away
        }
    }

    fn gems(&self) -> [P; 5] {
        let t = self.phase + self.spin * 0.4;
        [0.0, 1.0, 2.0, 3.0, 4.0].map(|i: f64| {
            let a = t + i * 1.2566;
            (WORLD_W / 2.0 + a.cos() * (60.0 + 22.0 * i), WORLD_H / 2.0 + a.sin() * (40.0 + 16.0 * i))
        })
    }

    /// Draws the game on a render target of either kind; the calls are the same.
    fn paint(&self, target: &mut Target) {
        let (w, h) = target.size();
        let (k, ox, oy) = fit(w, h);
        let at = |(x, y): P| ((ox + x * k) as i32, (oy + y * k) as i32);
        target.rect(rect(0, 0, w as i32, h as i32), BG);
        let sky = rect(ox as i32, oy as i32, (WORLD_W * k) as i32, (WORLD_H * k) as i32);
        target.rect(sky, backdrop(self.backdrop));
        if self.stars_on {
            for i in 0..40 {
                let i = f64::from(i);
                let star = ((i * 97.0) % WORLD_W, (i * 53.0 + i * i * 7.0) % WORLD_H);
                let glow = 120 + (100.0 * (0.5 + 0.5 * (self.ticks as f64 * 0.05 + i).sin())) as u8;
                target.circle(at(star), (k as i32).max(1), rgb(glow, glow, 255));
            }
        }
        for (i, &p) in (0..).zip(&self.trail) {
            target.circle(at(p), ((3.0 * k) as i32).max(1), rgba(240, 170, 60, 20 + i * 4));
        }
        for gem in self.gems() {
            let ((x, y), r) = (at(gem), ((8.0 * k) as i32).max(2));
            target.polygon(&[(x, y - r), (x + r * 3 / 4, y), (x, y + r), (x - r * 3 / 4, y)], rgb(90, 220, 200));
        }
        if let Some(goal) = self.goal {
            target.ring(at(goal), ((6.0 * k) as i32).max(2), 1, rgba(255, 255, 255, 120));
        }
        let a = self.face * (PI / 180.0);
        let (fx, fy) = (a.cos(), a.sin());
        let points = [
            (self.x + fx * 14.0, self.y + fy * 14.0),
            (self.x - fx * 9.0 - fy * 9.0, self.y - fy * 9.0 + fx * 9.0),
            (self.x - fx * 9.0 + fy * 9.0, self.y - fy * 9.0 - fx * 9.0),
        ];
        target.polygon(&points.map(at), self.ship_color);
    }
}

/// Everything but the window: the UI, the actions and the little game.
struct Game {
    ctl: Actions,
    nav: UiNav,
    pads: Option<Gamepads>,
    ui: Ui,
    parts: Parts,
    lines: Lines,
    running: bool,
    clicks: Vec<(f32, f32)>,
    acc: f64,
    world: World,
    name: String,
    light: bool,
    light_theme: Theme,
    /// The window's scale factor, and F3's on top of it.
    base_scale: f64,
    factor: f64,
    scene_size: (u32, u32),
    /// The render target, made for the kind of window at its first frame and again for a new size.
    scene: Option<Offscreen>,
    debug_on: bool,
    cheat: String,
    /// The open dialogs, if any.
    reset_question: Option<WidgetId>,
    color_dialog: Option<WidgetId>,
    /// Thumbnails asked for, not made yet.
    thumbs_wanted: VecDeque<u64>,
}

impl Game {
    fn new(pads: Option<Gamepads>) -> Result<Game> {
        let mut ctl = Actions::new();
        ctl.load(DEFAULTS)?;
        let id = |name: &str| ctl.id(name).ok_or("an action is missing");
        let nav = UiNav {
            up: id("ui_up")?,
            down: id("ui_down")?,
            left: id("ui_left")?,
            right: id("ui_right")?,
            accept: id("ui_accept")?,
            back: id("ui_back")?,
        };
        let mut ui = Ui::new(W, H);
        let parts = build(&mut ui)?;
        let world = World {
            ticks: 0,
            score: 0,
            x: WORLD_W / 2.0,
            y: WORLD_H / 2.0,
            face: 0.0,
            goal: None,
            trail: VecDeque::new(),
            speed: 140.0,
            volume: 60.0,
            trail_on: true,
            stars_on: true,
            frozen: false,
            orbit: 0.4,
            phase: 0.0,
            spin: 0.0,
            backdrop: 0,
            ship_color: rgb(240, 170, 60),
        };
        let mut game = Game {
            ctl,
            nav,
            pads,
            ui,
            parts,
            lines: Lines::default(),
            running: true,
            clicks: Vec::new(),
            acc: 0.0,
            world,
            name: String::new(),
            light: false,
            light_theme: load_light_theme()?,
            base_scale: 1.0,
            factor: 1.0,
            scene_size: (0, 0),
            scene: None,
            debug_on: false,
            cheat: String::new(),
            reset_question: None,
            color_dialog: None,
            thumbs_wanted: VecDeque::new(),
        };
        game.apply_theme()?;
        game.show_hud()?;
        game.fit_target()?;
        Ok(game)
    }

    /// Fits the UI to a following surface on a window with scale factor `scale`: the UI's viewport is the surface and its
    /// scale the window's (times the F3 factor), so it reflows when the window is resized and stays sharp on a high-DPI
    /// screen.
    fn fit_window(&mut self, size: (u32, u32), scale: f64) -> Result<()> {
        self.ui.set_viewport(size.0, size.1);
        self.base_scale = scale;
        Ok(self.ui.set_scale((scale * self.factor) as f32)?)
    }

    /// Keeps the registered image the size of the viewport's rectangle (it follows the scale and the window), so the game
    /// is drawn pixel for pixel.
    fn fit_target(&mut self) -> Result<()> {
        self.ui.layout();
        let r = self.ui.rect(self.parts.view).ok_or("the viewport has no place")?;
        let size = (r.w.max(1) as u32, r.h.max(1) as u32);
        if size != self.scene_size {
            self.scene_size = size;
            self.scene = None;
            self.ui.update_image(self.parts.scene, &Surface::new(size.0, size.1))?;
            // the image takes the new size
        }
        Ok(())
    }

    fn say(&mut self, line: impl Into<String>) {
        let line = line.into();
        let shown = self.ui.set_text(self.parts.status, cut(&line, 38));
        shown.expect("the status label is never removed");
        self.lines.say(line, 4);
    }

    // ---- the look

    fn theme_name(&self) -> &'static str {
        if self.light {
            "light"
        } else {
            "dark"
        }
    }

    /// Sets the theme, then the per-widget styles on top of it (they are copies of the theme's, changed).
    fn apply_theme(&mut self) -> Result<()> {
        let text = format!("Theme: {}", self.theme_name());
        let (u, parts) = (&mut self.ui, &self.parts);
        u.set_theme(if self.light { self.light_theme } else { Theme::default() })?;
        let style = |u: &Ui, id: WidgetId| u.style(id).expect("the widget is there");
        let mut panel = style(u, parts.side);
        let (background, border) = match self.light {
            true => (rgb(240, 242, 248), rgb(170, 176, 196)),
            false => (rgb(30, 34, 50), rgb(70, 80, 110)),
        };
        panel.normal = StateColors { background, border, ..panel.normal };
        (panel.hovered, panel.pressed, panel.border_width) = (panel.normal, panel.normal, 1.0);
        u.set_style(parts.side, Some(panel))?;
        let mut title = style(u, parts.title);
        title.text_px = 26.0;
        title.normal.text = if self.light { rgb(190, 90, 10) } else { rgb(255, 200, 80) };
        u.set_style(parts.title, Some(title))?;
        let mut hud = style(u, parts.hud);
        hud.normal =
            StateColors { background: rgba(0, 0, 0, 110), border: rgba(255, 255, 255, 60), text: rgb(255, 255, 255) };
        hud.border_width = 1.0;
        u.set_style(parts.hud, Some(hud))?;
        u.set_style(parts.debug, Some(hud))?;
        for (label, px) in [(parts.score, 18.0), (parts.hello, 18.0), (parts.hints[0], 15.0), (parts.hints[1], 15.0)] {
            let mut s = style(u, label);
            (s.normal.text, s.text_px) = (LIGHT_TEXT, px);
            u.set_style(label, Some(s))?;
        }
        let mut quit = style(u, parts.quit_btn);
        let colors = |background, border, text| StateColors { background, border, text };
        quit.normal = colors(rgb(150, 40, 40), rgb(210, 90, 90), rgb(255, 240, 240));
        quit.hovered = colors(rgb(185, 55, 55), rgb(240, 130, 130), rgb(255, 255, 255));
        quit.pressed = colors(rgb(110, 30, 30), rgb(240, 130, 130), rgb(255, 255, 255));
        u.set_style(parts.quit_btn, Some(quit))?;
        Ok(u.set_text(parts.theme_btn, &text)?)
    }

    fn toggle_theme(&mut self) -> Result<()> {
        self.light = !self.light;
        self.apply_theme()?;
        self.say(format!("theme: {}", self.theme_name()));
        Ok(())
    }

    /// Reads the light theme's file again (F5); a wrong file is reported and the old theme kept.
    fn reload_theme(&mut self) -> Result<()> {
        match load_light_theme() {
            Err(e) => self.say(e),
            Ok(theme) => {
                self.light_theme = theme;
                self.apply_theme()?;
                self.say("light theme reloaded");
            }
        }
        Ok(())
    }

    fn toggle_scale(&mut self) -> Result<()> {
        self.factor = if self.factor == 1.0 { 1.25 } else { 1.0 };
        self.ui.set_scale((self.base_scale * self.factor) as f32)?;
        self.ui.set_text(self.parts.scale_btn, &format!("Scale: {}x", self.factor))?;
        self.say(format!("scale: {}x", self.factor));
        Ok(())
    }

    fn reset_settings(&mut self) -> Result<()> {
        let (u, parts) = (&mut self.ui, &self.parts);
        (self.world.speed, self.world.volume) = (140.0, 60.0);
        (self.world.trail_on, self.world.stars_on) = (true, true);
        u.set_value(parts.speed_slider, 140.0)?;
        u.set_value(parts.volume_slider, 60.0)?;
        u.set_checked(parts.trail_box, true)?;
        u.set_checked(parts.stars_box, true)?;
        u.set_command_checked(parts.cmd_trail, true)?;
        u.set_command_checked(parts.cmd_stars, true)?;
        self.say("settings reset"); // the set_ calls queue no events
        Ok(())
    }

    fn show_hud(&mut self) -> Result<()> {
        let w = &self.world;
        let score = format!("gems {}   speed {:.0}   volume {:.0}%", w.score, w.speed, w.volume);
        self.ui.set_text(self.parts.score, &score)?;
        let hello = if self.name.is_empty() { String::new() } else { format!("Hello, {}!", self.name) };
        Ok(self.ui.set_text(self.parts.hello, &hello)?)
    }

    // ---- input

    /// Whether a panel widget (not the game's viewport) has the focus.
    fn in_panel(&self) -> bool {
        self.ui.focused().is_some_and(|f| f != self.parts.view)
    }

    fn back_to_game(&mut self) -> Result<()> {
        Ok(self.ui.focus(self.parts.view)?)
    }

    fn event(&mut self, e: &InputEvent) -> Result<()> {
        if e.kind == BK_EV_QUIT {
            self.say("close requested (the window's close button)");
            self.running = false;
            return Ok(());
        }
        if e.kind == BK_EV_RESIZED {
            // the new surface size, in screen pixels
            let scale = if e.fx > 0.0 { f64::from(e.fx) } else { self.base_scale };
            self.fit_window((e.a as u32, e.b as u32), scale)?;
        }
        let used = self.ui.handle_event(e);
        if !used || matches!(e.kind, BK_EV_KEYUP | BK_EV_MOUSEUP) {
            self.ctl.handle_event(e); // releases always reach the actions
        }
        if e.kind == BK_EV_MOUSEDOWN && e.a == 1 && !used {
            // where in the render target, in its pixels
            self.clicks.extend(self.ui.viewport_point(self.parts.view, e.b, e.c));
        }
        Ok(())
    }

    fn read_pads(&mut self) {
        let Some(mut all) = self.pads.take() else { return };
        all.update();
        while let Some(e) = all.poll_event() {
            self.ctl.handle_pad(&e);
            if matches!(e.kind, BK_PAD_EV_ADDED | BK_PAD_EV_REMOVED) {
                let info = all.info(e.pad).map_or(String::new(), |i| pads::info_text(&i));
                self.say(format!("{}  {info}", pads::event_text(&e)));
            }
        }
        self.pads = Some(all);
    }

    /// Reads this frame's input, then advances by `dt` seconds of real time in whole 1/60 s ticks.
    fn advance(&mut self, dt: f64) -> Result<()> {
        self.read_pads();
        self.ctl.update();
        let id = |name: &str| self.ctl.id(name).expect("an action of DEFAULTS");
        let pressed = |name: &str| self.ctl.pressed(id(name));
        let live = Held {
            x: f64::from(self.ctl.value(id("move_x"))),
            y: f64::from(self.ctl.value(id("move_y"))),
            boost: self.ctl.down(id("boost")),
        };
        let (menu, quit) = (pressed("menu"), pressed("quit"));
        let (theme, scale, reload, debug) = (pressed("theme"), pressed("scale"), pressed("reload"), pressed("debug"));
        let panel = self.in_panel();
        if panel {
            self.ui.handle_actions(&self.ctl, &self.nav); // pad navigation; the keyboard's came through handle_event
        }
        if menu && self.ui.dialogs().is_empty() {
            // (a dialog keeps the focus inside it)
            self.ui.focus(if panel { self.parts.view } else { self.parts.speed_slider })?;
            self.say(if panel { "back to the game" } else { "panel" });
        }
        if theme {
            self.toggle_theme()?;
        }
        if scale {
            self.toggle_scale()?;
        }
        if reload {
            self.reload_theme()?;
        }
        if debug {
            self.toggle_debug()?;
        }
        if quit && !panel {
            self.say("quit pressed");
            self.running = false;
        }
        while let Some(e) = self.ui.poll() {
            self.on_ui(e)?;
        }
        if let Some(key) = self.thumbs_wanted.pop_front() {
            // one thumbnail a frame, as a browser loading files would
            self.ui.set_thumbnail(self.parts.backdrops, key, &backdrop_picture(key))?;
        }
        let held = if self.in_panel() { Held::default() } else { live };
        let clicks = std::mem::take(&mut self.clicks);
        let mut click = clicks.last().map(|&(px, py)| {
            let (k, ox, oy) = fit(self.scene_size.0, self.scene_size.1);
            ((f64::from(px) - ox) / k, (f64::from(py) - oy) / k)
        });
        self.acc = (self.acc + dt).min(0.25);
        while self.acc >= STEP - 1e-9 {
            self.acc -= STEP;
            self.world.tick(held, click.take());
        }
        if self.debug_on {
            self.debug_overlay()?; // after input and the ticks, before drawing: it shows this frame's state
        }
        self.show_hud()
    }

    fn on_ui(&mut self, e: UiEvent) -> Result<()> {
        let w = e.widget;
        match e.kind {
            UiEventKind::Clicked => self.clicked(w)?,
            UiEventKind::ThumbnailWanted { key } => self.thumbs_wanted.push_back(key),
            UiEventKind::Changed if w == self.parts.backdrops => {
                let key = self.ui.view_cursor(w);
                self.pick_backdrop(key)?;
            }
            UiEventKind::Changed => self.changed(w)?,
            UiEventKind::Submitted if w == self.parts.name_input => {
                self.name = self.ui.text(w).unwrap_or_default().trim().to_string();
                self.say(format!("name: {}", quoted(&self.name)));
                self.back_to_game()?;
            }
            UiEventKind::Command { command } => self.on_command(command)?,
            UiEventKind::DialogClosed { result } if Some(w) == self.color_dialog => {
                let picker = self.ui.dialog_color_picker(w);
                let picked = picker.filter(|_| result == 1).and_then(|p| self.ui.color_picker_value(p));
                if let Some([r, g, b, _]) = picked {
                    self.world.ship_color = rgb(r as u8, g as u8, b as u8);
                    self.say(format!("ship colour #{r:02x}{g:02x}{b:02x}"));
                }
                self.ui.remove(w)?; // a colour dialog stays until removed
                self.color_dialog = None;
            }
            UiEventKind::DialogClosed { result } if Some(w) == self.reset_question => {
                self.reset_question = None;
                if result == Answer::Yes.code() {
                    self.reset_settings()?;
                } else {
                    self.say("reset cancelled");
                }
            }
            UiEventKind::Back if w != self.parts.view => {
                self.back_to_game()?; // Esc or the pad's back button: from the panel back to the game
                self.say("back to the game");
            }
            _ => {}
        }
        Ok(())
    }

    fn clicked(&mut self, w: WidgetId) -> Result<()> {
        if w == self.parts.theme_btn {
            self.toggle_theme()?;
        } else if w == self.parts.scale_btn {
            self.toggle_scale()?;
        } else if w == self.parts.color_btn {
            let c = self.world.ship_color;
            let rgba = [c.r, c.g, c.b, 255].map(u16::from);
            self.color_dialog = Some(self.ui.color_dialog("Ship colour", rgba, 8)?);
        } else if w == self.parts.reset_btn {
            let text = "Put every setting back as it was?";
            self.reset_question = Some(self.ui.question_dialog("Reset", text, Buttons::YesNo)?);
        } else if w == self.parts.quit_btn {
            self.say("quit clicked");
            self.running = false;
        }
        Ok(())
    }

    fn changed(&mut self, w: WidgetId) -> Result<()> {
        let (value, checked) = (self.ui.value(w).map(f64::from), self.ui.checked(w));
        if let Some(value) = value.filter(|_| w == self.parts.speed_slider) {
            self.world.speed = value;
        } else if let Some(value) = value.filter(|_| w == self.parts.volume_slider) {
            self.world.volume = value;
        } else if let Some(on) = checked.filter(|_| w == self.parts.trail_box) {
            self.world.trail_on = on;
            self.ui.set_command_checked(self.parts.cmd_trail, on)?;
            self.world.trail.clear();
        } else if let Some(on) = checked.filter(|_| w == self.parts.stars_box) {
            self.world.stars_on = on;
            self.ui.set_command_checked(self.parts.cmd_stars, on)?;
        } else {
            return Ok(()); // text typed: nothing to do until Enter
        }
        self.say(if value.is_some() { "slider changed" } else { "checkbox changed" });
        Ok(())
    }

    /// Puts a backdrop behind the game (and selects it in the grid).
    fn pick_backdrop(&mut self, key: Option<u64>) -> Result<()> {
        if let Some(key) = key.filter(|&k| k != self.world.backdrop) {
            self.world.backdrop = key;
            self.ui.set_selection(self.parts.backdrops, &[key])?;
            self.say(format!("backdrop {key}"));
        }
        Ok(())
    }

    /// A command from the game's context menu or a shortcut (a checkable one has already flipped).
    fn on_command(&mut self, cmd: CommandId) -> Result<()> {
        if cmd == self.parts.cmd_backdrop {
            let key = self.ui.view_cursor(self.parts.backdrops);
            self.pick_backdrop(key)?;
        } else if cmd == self.parts.cmd_reset {
            self.reset_settings()?;
        } else if cmd == self.parts.cmd_trail {
            self.world.trail_on = self.ui.command_checked(cmd)?;
            self.ui.set_checked(self.parts.trail_box, self.world.trail_on)?;
            self.world.trail.clear();
        } else if cmd == self.parts.cmd_stars {
            self.world.stars_on = self.ui.command_checked(cmd)?;
            self.ui.set_checked(self.parts.stars_box, self.world.stars_on)?;
        } else if cmd == self.parts.cmd_quit {
            self.running = false;
        }
        let name = self.ui.command_name(cmd).unwrap_or_default().to_string();
        self.say(format!("command {name}"));
        Ok(())
    }

    // ---- the debug overlay, in the immediate style

    fn toggle_debug(&mut self) -> Result<()> {
        self.debug_on = !self.debug_on;
        self.ui.set_visible(self.parts.debug, self.debug_on)?;
        let mut f = self.ui.focused();
        while f.is_some_and(|f| f != self.parts.debug) {
            f = f.and_then(|f| self.ui.parent(f));
        }
        if f.is_some() {
            self.back_to_game()?; // the focus was in the overlay
        }
        self.say(format!("debug overlay {}", if self.debug_on { "on" } else { "off" }));
        Ok(())
    }

    /// Describes the overlay from the game's state; runs every frame while it is shown (after input, before drawing).
    /// Each call answers what the user did since the last frame.
    fn debug_overlay(&mut self) -> Result<()> {
        self.ui.imm_begin(self.parts.debug)?;
        let w = &self.world;
        self.ui.imm_label(&format!("tick {}   ship {:.0}, {:.0}", w.ticks, w.x, w.y))?;
        self.debug_style()?;
        self.ui.imm_checkbox("Freeze the gems", &mut self.world.frozen)?;
        self.debug_style()?;
        self.ui.imm_begin_row()?;
        self.ui.imm_label("Orbit")?;
        self.debug_style()?;
        let mut orbit = self.world.orbit as f32;
        self.ui.imm_slider(0.0, 2.0, &mut orbit)?;
        self.world.orbit = f64::from(orbit);
        if let Some(slider) = self.ui.imm_last().filter(|_| self.ui.imm_created()) {
            self.ui.set_slider_step(slider, Some(0.1))?;
        }
        self.ui.imm_end_scope()?;
        for (i, (gx, gy)) in (1..).zip(self.world.gems()) {
            self.ui.imm_id(&format!("gem{i}"))?; // one row per gem, kept with its gem
            self.ui.imm_begin_row()?;
            let far = length(gx - self.world.x, gy - self.world.y);
            self.ui.imm_label(&format!("gem {i}: {far:3.0} px"))?;
            self.debug_style()?;
            if self.ui.imm_button("Go")? {
                self.world.goal = Some((gx, gy));
                self.say(format!("going to gem {i}"));
            }
            self.ui.imm_end_scope()?;
        }
        self.ui.imm_begin_row()?;
        self.ui.imm_text_input(&mut self.cheat)?;
        let input = self.ui.imm_last().ok_or("no text input")?;
        if self.ui.imm_created() {
            self.ui.set_max_chars(input, Some(12))?;
        }
        if self.ui.submitted(input) {
            if self.cheat.trim().to_lowercase() == "gems" {
                self.world.score += 10;
                self.say("cheat: +10 gems");
            }
            self.cheat.clear(); // the input follows: it empties on the next frame's call
        }
        if self.ui.imm_button("Teleport home")? {
            (self.world.x, self.world.y, self.world.goal) = (WORLD_W / 2.0, WORLD_H / 2.0, None);
            self.say("teleported home");
        }
        self.ui.imm_end_scope()?;
        Ok(self.ui.imm_end()?)
    }

    /// Light text whatever the theme, as the overlay is dark: for the label or the checkbox that the last call made, if it
    /// did make one.
    fn debug_style(&mut self) -> Result<()> {
        let Some(id) = self.ui.imm_last().filter(|_| self.ui.imm_created()) else { return Ok(()) };
        let mut s = self.ui.style(id).ok_or("no style")?;
        for state in [&mut s.normal, &mut s.hovered, &mut s.pressed] {
            state.text = LIGHT_TEXT;
            if self.ui.kind(id) == Some(WidgetKind::Checkbox) {
                state.background = rgb(40, 44, 60); // its mark has the text's colour
            }
        }
        s.text_px = 15.0;
        Ok(self.ui.set_style(id, Some(s))?)
    }

    /// Draws a frame: the game into its render target, then the UI.
    fn draw_on(&mut self, target: &mut Target) -> Result<()> {
        self.fit_target()?;
        let (w, h) = target.size();
        target.rect(rect(0, 0, w as i32, h as i32), BG);
        let scene = match &mut self.scene {
            Some(scene) => scene,
            none => none.insert(target.offscreen(self.scene_size.0, self.scene_size.1)?),
        };
        self.world.paint(&mut scene.target());
        show_scene(&mut self.ui, self.parts.scene, scene)?;
        draw_ui(&mut self.ui, target);
        Ok(())
    }

    /// Reports what went wrong and stops.
    fn stop_on(&mut self, r: Result<()>) {
        if let Err(e) = r {
            self.say(format!("the demo stopped: {e}"));
            self.running = false;
        }
    }
}

impl demo_common::Game for Game {
    fn opened(&mut self, target: &mut Target, scale: f64) -> Result<()> {
        self.fit_window(target.size(), scale)
    }

    fn handle(&mut self, e: &InputEvent) -> bool {
        let done = self.event(e);
        self.stop_on(done);
        self.running
    }

    fn step(&mut self, dt: f64) {
        let done = self.advance(dt);
        self.stop_on(done);
    }

    fn running(&self) -> bool {
        self.running
    }

    /// The one the UI asks for.
    fn cursor(&self) -> Option<CursorShape> {
        Some(self.ui.cursor())
    }

    /// (A click on the debug overlay is answered until the next draw.)
    fn draw_every_frame(&self) -> bool {
        true
    }

    fn said(&mut self) -> Vec<String> {
        std::mem::take(&mut self.lines.said)
    }

    /// Where everything is, for a script's log.
    fn state(&mut self) -> String {
        let w = &self.world;
        let goal = w.goal.map_or("none".to_string(), |(x, y)| format!("{x:.3},{y:.3}"));
        let flags = [("trail", w.trail_on), ("stars", w.stars_on), ("debug", self.debug_on), ("frozen", w.frozen)];
        let on: Vec<&str> = flags.iter().filter(|(_, yes)| *yes).map(|(name, _)| *name).collect();
        let c = w.ship_color;
        format!(
            "tick {}: ship {:.3},{:.3} facing {:.2} to {goal}, gems {} at {:.4}, speed {:.1}, volume {:.1}, orbit \
             {:.2}, on [{}], theme {}, scale {} of {}, name {}, backdrop {}, colour #{:02x}{:02x}{:02x}, focus {}, \
             dialogs {}, scene {}x{}, running: {}",
            w.ticks,
            w.x,
            w.y,
            w.face,
            w.score,
            w.phase,
            w.speed,
            w.volume,
            w.orbit,
            on.join(" "),
            self.theme_name(),
            self.factor,
            self.base_scale,
            quoted(&self.name),
            w.backdrop,
            c.r,
            c.g,
            c.b,
            self.ui.focused().map_or(0, |f| f.0),
            self.ui.dialogs().len(),
            self.scene_size.0,
            self.scene_size.1,
            if self.running { "yes" } else { "no" }
        )
    }

    fn draw(&mut self, target: &mut Target) {
        let done = self.draw_on(target);
        self.stop_on(done);
    }
}

fn start() -> Result<()> {
    let o = Options::read();
    if let Some(folder) = &o.out {
        let mut golden = Golden::new(folder)?;
        let mut game = Game::new(None)?;
        play(&mut golden, &std::fs::read_to_string(beside("ui", "ui_demo.txt"))?, &mut game, (W, H))?;
        return golden.close();
    }
    let mut game = Game::new(Some(Gamepads::new()))?;
    let names: Vec<&str> = game.ctl.ids().filter_map(|id| game.ctl.name(id)).collect();
    println!("actions: {}", names.join(", "));
    let widgets = game.ui.children(game.parts.side).map_or(0, <[WidgetId]>::len);
    println!("widgets: {widgets} in the panel, focus starts on nothing");
    let mut options = WindowOptions::new(W, H);
    options.surface = BK_SURFACE_FOLLOW;
    (options.min_width, options.min_height) = MIN_SIZE;
    let stats = run_game(&o, "brightkiln ui", &options, &mut game)?;
    let (ticks, gems) = (game.world.ticks, game.world.score);
    println!("ticks: {ticks}, gems: {gems}, theme: {}, scale: {}", game.theme_name(), game.factor);
    println!("{}", stats.summary());
    Ok(())
}

fn main() {
    finish(start());
}

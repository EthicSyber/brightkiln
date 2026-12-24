//! Input actions demo: a little game read only through named actions, and a controls screen to rebind them.
//!
//!     cargo run --release --example actions_demo                          # software window, callback loop
//!     cargo run --release --example actions_demo -- --poll                # game-style polling loop instead
//!     cargo run --release --features gpu --example actions_demo -- --gpu  # GPU window (either loop)
//!     cargo run --release --example actions_demo -- --virtual             # also a virtual pad that plays by itself
//!     cargo run --release --example actions_demo -- --bindings FILE       # where the controls screen saves and loads
//!
//! Fly the ship to the gems with the arrows, WASD, the left stick or the d-pad; dash with Space, the left mouse button or
//! the bottom face button; hold Left Shift or the left trigger to go slowly. Tab or the pad's Menu/Start button opens the
//! controls screen: pick a row and press what you want to bind (an axis takes a stick, a trigger or two keys/buttons, one
//! for each way); Backspace or the left face button clears a row. A clash with another action asks whether to move the
//! input, keep both or cancel. The screen also saves the bindings to a file (in your home unless --bindings names one),
//! loads them back and resets the defaults; Ctrl+S and Ctrl+O (Cmd on a Mac) save and load too, chords that do not also
//! move the ship down with S. Keyboard, mouse (click a row) and pads all work. Esc quits from the game. `--frames N`
//! quits after N frames; `--log-stalls` prints any long pause between frames; `--out FOLDER` opens no window: it plays
//! actions_demo.txt, a script of keys, clicks and pad buttons, and writes pictures and a log.
//!
//! The game never looks at a key code or a pad button: everything goes through `brightkiln::actions`, so a rebinding is
//! seen everywhere at once. The controls screen is built from `brightkiln::ui` widgets: its focus is the selection, moved
//! by the menu actions through `Ui::handle_actions` (so keys and pads work alike), and only its mouse clicks use the
//! pointer position. This is a one-player game, so its actions read every pad; for two players, give each their own
//! `Actions` limited to their pad (`Actions::set_pad`), as tutorial section 12 shows.

#[path = "../common/demo_common.rs"]
mod demo_common;
#[path = "../common/pads.rs"]
mod pads;

use brightkiln::actions::{ActionId, ActionKind, Actions, Binding};
use brightkiln::gamepad::*;
use brightkiln::rng::Rng;
use brightkiln::ui::{Align, Anchor, Size, StateColors, Ui, UiEventKind, UiNav, WidgetId, WidgetStyle};
use brightkiln::{Color, Font, InputEvent, WindowOptions};
use brightkiln::{BK_EV_FOCUSLOST, BK_EV_MOUSEDOWN, BK_EV_MOUSELEAVE, BK_EV_MOUSEMOTION, BK_EV_MOUSEUP, BK_EV_QUIT};
use demo_common::{beside, cut, draw_ui, finish, length, play, rgb, rgba, run_game};
use demo_common::{Golden, Lines, Options, Result, Target};
use pads::{event_text, info_text, kind_name, BUTTON_NAMES};
use std::path::PathBuf;

const W: i32 = 900;
const H: i32 = 600;
const PANEL: Color = rgb(28, 32, 48);
const EDGE: Color = rgb(70, 80, 110);
const TEXT: Color = rgb(235, 235, 245);
const DIM: Color = rgb(140, 150, 180);
const HOT: Color = rgb(250, 190, 70);
const GOLD: Color = rgb(255, 220, 90);

const DEFAULTS: &str = "\
# The game: these are what the controls screen rebinds.
axis move_x (deadzone 0.15) = keys left right, keys a d, pad left_x, pads dpad_left dpad_right
axis move_y (deadzone 0.15) = keys up down, keys w s, pad left_y, pads dpad_up dpad_down
button dash = key space, mouse left, pad south
button slow = key lshift, pad trigger_left
# Fixed: quitting and the controls screen. These may share inputs with the game, as menus usually do.
button quit = key escape
button controls = key tab, pad start
button ui_up = key up, key w, pad dpad_up, pad left_y-
button ui_down = key down, key s, pad dpad_down, pad left_y+
button ui_left = key left, pad dpad_left, pad left_x-
button ui_right = key right, pad dpad_right, pad left_x+
button ui_select = key return, key space, pad south
button ui_back = key escape, pad east
button ui_clear = key backspace, key delete, pad west
button ui_save = key ctrl+s, key super+s
button ui_load = key ctrl+o, key super+o
";
const REBINDABLE: [&str; 4] = ["move_x", "move_y", "dash", "slow"];
const MENU: [&str; 8] = ["move_x", "move_y", "dash", "slow", "save", "load", "reset", "back"];
const ITEM_TEXT: [&str; 4] = ["Save to file", "Load from file", "Reset to defaults", "Back to the game"];
const LISTEN_SECONDS: f64 = 6.0;
const ROW0: i32 = 120;
const ROWH: i32 = 34;
const PX: i32 = 60;

/// The actions with the names this program gives them.
struct Controls {
    all: Actions,
    /// The kind of the first pad (`BK_PAD_KIND_*`), whose names the labels use.
    pad_kind: u32,
}

impl Controls {
    fn id(&self, name: &str) -> ActionId {
        self.all.id(name).expect("an action of DEFAULTS")
    }

    fn pressed(&self, name: &str) -> bool {
        self.all.pressed(self.id(name))
    }

    fn name(&self, id: ActionId) -> String {
        self.all.name(id).unwrap_or_default().to_string()
    }

    fn is_axis(&self, name: &str) -> bool {
        self.all.kind(self.id(name)) == Some(ActionKind::Axis)
    }

    /// An action's bindings as the player sees them.
    fn labels(&self, name: &str) -> Vec<String> {
        self.all.bindings(self.id(name)).iter().map(|b| b.label_for(self.pad_kind)).collect()
    }

    /// An action's bindings as bindings text.
    fn texts(&self, name: &str) -> String {
        let texts: Vec<String> = self.all.bindings(self.id(name)).iter().map(ToString::to_string).collect();
        if texts.is_empty() {
            "none".to_string()
        } else {
            texts.join(", ")
        }
    }

    /// The action's first binding, and its first pad binding too, as the player sees them ("Return / A").
    fn label_of(&self, name: &str) -> String {
        let all = self.all.bindings(self.id(name));
        let pad = all.iter().skip(1).find(|b| b.to_string().starts_with("pad"));
        let shown: Vec<String> = all.iter().take(1).chain(pad).map(|b| b.label_for(self.pad_kind)).collect();
        if shown.is_empty() {
            name.to_string()
        } else {
            shown.join(" / ")
        }
    }
}

/// What the controls screen is doing.
enum Mode {
    Browse,
    /// Waiting for the input to bind, this many seconds more.
    Listen(f64),
    /// Asking about a clash: the binding heard and the actions that use it.
    Confirm(Binding, Vec<ActionId>),
}

/// The controls screen, built from `brightkiln::ui` widgets: a button per rebindable action with a label showing its
/// bindings, then save, load, reset and back. The focus is the selection: the menu actions move it through
/// `Ui::handle_actions` (keys and pads alike), and a click on a button picks it too.
struct Screen {
    ui: Ui,
    nav: UiNav,
    title: WidgetId,
    help: WidgetId,
    prompt_label: WidgetId,
    buttons: Vec<WidgetId>,
    shown: Vec<Option<WidgetId>>,
    normal_button: WidgetStyle,
    hot_button: WidgetStyle,
    mode: Mode,
    prompt: String,
    /// The first of an axis's two keys or buttons, once heard.
    first: Option<Binding>,
    sel: usize,
    modal: Option<usize>,
}

/// Adds a label with its own text size and colour, pinned at `pos` in an anchor box (None inside a row).
fn label(ui: &mut Ui, parent: WidgetId, pos: Option<(i32, i32)>, px: f32, colour: Color) -> Result<WidgetId> {
    let id = ui.add_label(parent, "")?;
    if let Some((x, y)) = pos {
        ui.set_anchor(id, Anchor::TopLeft, (x as f32, y as f32))?;
    }
    let mut look = ui.style(id).ok_or("the label's style")?;
    (look.text_px, look.normal.text) = (px, colour);
    ui.set_style(id, Some(look))?;
    Ok(id)
}

impl Screen {
    fn new(ctl: &Controls) -> Result<Screen> {
        let mut u = Ui::new(W as u32, H as u32);
        let root = u.root();
        let panel = u.add_anchor_box(root)?;
        u.set_size(panel, Size::Fixed((W - 2 * PX + 40) as f32), Size::Fixed((H - 100) as f32))?;
        u.set_anchor(panel, Anchor::TopLeft, ((PX - 20) as f32, 50.0))?;
        let mut look = u.style(panel).ok_or("the panel's style")?;
        look.normal = StateColors { background: PANEL, border: EDGE, text: rgb(255, 255, 255) };
        look.border_width = 1.0;
        u.set_style(panel, Some(look))?;
        let title = label(&mut u, root, Some((PX, 60)), 22.0, GOLD)?;
        let help = label(&mut u, root, Some((PX, 92)), 14.0, DIM)?;
        let rows = u.add_column(root)?;
        u.set_anchor(rows, Anchor::TopLeft, ((PX - 8) as f32, ROW0 as f32))?;
        u.set_gap(rows, 4.0)?;
        let (mut buttons, mut shown) = (Vec::new(), Vec::new());
        for (i, item) in MENU.iter().enumerate() {
            let row = u.add_row(rows)?;
            u.set_size(row, Size::Fit, Size::Fixed((ROWH - 4) as f32))?; // a row every ROWH pixels
            u.set_gap(row, 16.0)?;
            u.set_align(row, Align::Center)?;
            let rebindable = i < REBINDABLE.len();
            let kind = if rebindable && ctl.is_axis(item) { "axis" } else { "button" };
            let name = if rebindable { format!("{item} ({kind})") } else { ITEM_TEXT[i - 4].to_string() };
            let b = u.add_button(row, &name)?;
            u.set_size(b, Size::Fixed(200.0), Size::Fill(1.0))?;
            buttons.push(b);
            shown.push(if rebindable { Some(label(&mut u, row, None, 15.0, DIM)?) } else { None });
        }
        let below = ROW0 + MENU.len() as i32 * ROWH + 10;
        let prompt_label = label(&mut u, root, Some((PX, below)), 14.0, GOLD)?;
        let normal_button = u.style(buttons[0]).ok_or("the button's style")?;
        let mut hot_button = normal_button;
        hot_button.normal = StateColors { background: rgb(90, 60, 20), border: HOT, text: TEXT };
        u.focus(buttons[0])?;
        let nav = UiNav {
            up: ctl.id("ui_up"),
            down: ctl.id("ui_down"),
            left: ctl.id("ui_left"),
            right: ctl.id("ui_right"),
            accept: ctl.id("ui_select"),
            back: ctl.id("ui_back"),
        };
        let mut screen = Screen {
            ui: u,
            nav,
            title,
            help,
            prompt_label,
            buttons,
            shown,
            normal_button,
            hot_button,
            mode: Mode::Browse,
            prompt: String::new(),
            first: None,
            sel: 0,
            modal: None,
        };
        screen.refresh(ctl)?;
        Ok(screen)
    }

    /// A mouse event from the window. Picking needs the screen in its browse mode; releases always go through, so a
    /// press is never left held.
    fn pointer(&mut self, e: &InputEvent) {
        let browsing = matches!(self.mode, Mode::Browse);
        let always = matches!(e.kind, BK_EV_MOUSEUP | BK_EV_MOUSELEAVE | BK_EV_FOCUSLOST);
        if always || (browsing && matches!(e.kind, BK_EV_MOUSEMOTION | BK_EV_MOUSEDOWN)) {
            self.ui.handle_event(e);
        }
    }

    fn browse_again(&mut self) {
        (self.mode, self.prompt) = (Mode::Browse, String::new());
    }

    /// Moves on by a frame. Gives true when the screen closes.
    fn step(&mut self, dt: f64, core: &mut Core) -> Result<bool> {
        let mut close = false;
        match std::mem::replace(&mut self.mode, Mode::Browse) {
            Mode::Listen(wait) => {
                let wait = wait - dt;
                let heard = core.ctl.all.take_listened();
                let escaped = heard.is_some_and(|b| b.to_string() == "key escape");
                if escaped || (heard.is_none() && wait <= 0.0) {
                    core.ctl.all.cancel_listen();
                    self.browse_again();
                    core.say(if escaped { "not rebound" } else { "not rebound: nothing was pressed" });
                } else if let Some(b) = heard {
                    self.heard(b, core)?;
                } else {
                    self.mode = Mode::Listen(wait);
                }
            }
            Mode::Confirm(binding, clashes) => {
                if core.ctl.pressed("ui_select") {
                    self.resolve(true, binding, &clashes, core);
                } else if core.ctl.pressed("ui_clear") {
                    self.resolve(false, binding, &clashes, core);
                } else if core.ctl.pressed("ui_back") {
                    self.browse_again();
                    core.say("not rebound");
                } else {
                    self.mode = Mode::Confirm(binding, clashes);
                }
            }
            Mode::Browse => close = self.browse(core)?,
        }
        if !close {
            self.refresh(&core.ctl)?;
        }
        Ok(close)
    }

    fn browse(&mut self, core: &mut Core) -> Result<bool> {
        let before = self.ui.focused();
        // up and down move the focus, ui_select clicks, ui_back queues `Back`
        self.ui.handle_actions(&core.ctl.all, &self.nav);
        let (first, last) = (self.buttons[0], self.buttons[MENU.len() - 1]);
        if core.ctl.pressed("ui_up") && before == Some(first) && self.ui.focused() == before {
            self.ui.focus(last)?; // wrap around
        } else if core.ctl.pressed("ui_down") && before == Some(last) && self.ui.focused() == before {
            self.ui.focus(first)?;
        }
        let place = |w: WidgetId| self.buttons.iter().position(|&b| b == w);
        if let Some(i) = self.ui.focused().and_then(place) {
            self.sel = i;
        }
        while let Some(e) = self.ui.poll() {
            match e.kind {
                UiEventKind::Clicked => {
                    if let Some(i) = self.buttons.iter().position(|&b| b == e.widget) {
                        self.sel = i;
                        return self.activate(MENU[i], core);
                    }
                }
                UiEventKind::Back => return Ok(true),
                _ => {}
            }
        }
        if core.ctl.pressed("controls") {
            return Ok(true);
        }
        let item = MENU[self.sel];
        if core.ctl.pressed("ui_clear") && self.sel < REBINDABLE.len() {
            let id = core.ctl.id(item);
            core.ctl.all.clear_bindings(id);
            core.say(format!("{item}: cleared"));
        } else if core.ctl.pressed("ui_save") {
            return self.activate("save", core);
        } else if core.ctl.pressed("ui_load") {
            return self.activate("load", core);
        }
        Ok(false)
    }

    fn set_text(&mut self, label: WidgetId, text: &str) -> Result<()> {
        if self.ui.text(label) != Some(text) {
            self.ui.set_text(label, text)?;
        }
        Ok(())
    }

    /// Brings the widgets up to date: binding labels, the prompt, and while listening or asking, the picked row shown
    /// hot and the others disabled.
    fn refresh(&mut self, ctl: &Controls) -> Result<()> {
        if self.ui.focused().is_none() {
            self.ui.focus(self.buttons[self.sel])?; // a click on empty space keeps the selection
        }
        self.set_text(self.title, &format!("controls   (pad labels: {})", kind_name(ctl.pad_kind)))?;
        let (select, clear, back) = (ctl.label_of("ui_select"), ctl.label_of("ui_clear"), ctl.label_of("ui_back"));
        self.set_text(self.help, &format!("{select} choose   {clear} clear   {back} back"))?;
        for (i, item) in REBINDABLE.iter().enumerate() {
            let Some(shown) = self.shown[i] else { continue };
            let labels = ctl.labels(item).join(",  ");
            self.set_text(shown, cut(if labels.is_empty() { "(nothing)" } else { &labels }, 70))?;
            let mut look = self.ui.style(shown).ok_or("the label's style")?;
            let colour = if i == self.sel { HOT } else { DIM };
            if look.normal.text != colour {
                look.normal.text = colour;
                self.ui.set_style(shown, Some(look))?;
            }
        }
        let modal = if matches!(self.mode, Mode::Browse) { None } else { Some(self.sel) };
        if modal != self.modal {
            for (i, &b) in self.buttons.iter().enumerate() {
                self.ui.set_enabled(b, modal.is_none() || Some(i) == modal)?;
                let look = if Some(i) == modal { self.hot_button } else { self.normal_button };
                self.ui.set_style(b, Some(look))?;
            }
            self.modal = modal;
        }
        let mut prompt = self.prompt.clone();
        if let Mode::Listen(wait) = self.mode {
            prompt += &format!("   ({:.0} s, Esc cancels)", wait.ceil());
        }
        self.set_text(self.prompt_label, cut(&prompt, 120))
    }

    /// Does what an item of the menu says. Gives true when the screen closes.
    fn activate(&mut self, item: &str, core: &mut Core) -> Result<bool> {
        match item {
            "save" => match std::fs::write(&core.path, core.ctl.all.save()) {
                Ok(()) => core.say(format!("saved to {}", core.shown_path)),
                Err(e) => core.say(format!("could not save: {e}")),
            },
            "load" => {
                // all or nothing: a bad file changes nothing
                let read = std::fs::read_to_string(&core.path).map_err(|e| e.to_string());
                match read.and_then(|t| core.ctl.all.load(&t).map_err(|e| e.to_string())) {
                    Ok(()) => core.say(format!("loaded {}", core.shown_path)),
                    Err(e) => core.say(format!("could not load: {e}")),
                }
            }
            "reset" => {
                core.ctl.all.load(DEFAULTS)?;
                core.say("bindings reset to the defaults");
            }
            "back" => return Ok(true),
            action => {
                self.first = None;
                self.listen(action, core)?;
            }
        }
        Ok(false)
    }

    fn listen(&mut self, action: &str, core: &mut Core) -> Result<()> {
        // suits the action: an axis action hears a stick as the whole axis
        core.ctl.all.listen_for(core.ctl.id(action))?;
        self.mode = Mode::Listen(LISTEN_SECONDS);
        let what = if !core.ctl.is_axis(action) {
            "press a key, mouse button or pad button, or push a stick or trigger"
        } else if self.first.is_none() {
            "move a stick or trigger, or press the key or button for the minus way (left/up)"
        } else {
            "now the key or button for the plus way (right/down)"
        };
        self.prompt = format!("{action}: {what}");
        Ok(())
    }

    fn heard(&mut self, binding: Binding, core: &mut Core) -> Result<()> {
        let action = MENU[self.sel];
        let mut binding = binding;
        self.browse_again();
        if core.ctl.is_axis(action) && !matches!(binding, Binding::PadAxis(..)) {
            match binding {
                Binding::Mouse(_) | Binding::MouseChord(..) => {
                    core.say(format!(
                        "{action}: a mouse button cannot steer; use keys, pad buttons, a stick or a trigger"
                    ));
                    return Ok(());
                }
                Binding::KeyChord(..) => {
                    core.say(format!("{action}: a chord ({}) cannot be one way of an axis", binding.label()));
                    return Ok(());
                }
                _ => {}
            }
            let Some(first) = self.first.take() else {
                self.first = Some(binding);
                return self.listen(action, core);
            };
            binding = match (first, binding) {
                (Binding::Key(a), Binding::Key(b)) => Binding::Keys(a, b),
                (Binding::PadButton(a), Binding::PadButton(b)) => Binding::PadButtons(a, b),
                _ => {
                    core.say(format!("{action}: the two ways must be two keys or two pad buttons"));
                    return Ok(());
                }
            };
        }
        let ctl = &core.ctl;
        let mut clashes = ctl.all.conflicts(binding);
        clashes.retain(|&id| {
            let name = ctl.name(id);
            name != action && REBINDABLE.contains(&name.as_str())
        });
        if clashes.is_empty() {
            core.bind(action, binding);
            return Ok(());
        }
        let names: Vec<String> = clashes.iter().map(|&id| ctl.name(id)).collect();
        let names = names.join(", ");
        self.prompt = format!(
            "{} is already used by {names}.   {}: move it to {action}   {}: keep both   {}: cancel",
            binding.label_for(ctl.pad_kind),
            ctl.label_of("ui_select"),
            ctl.label_of("ui_clear"),
            ctl.label_of("ui_back")
        );
        self.mode = Mode::Confirm(binding, clashes);
        core.say(format!("clash: {binding} is used by {names}"));
        Ok(())
    }

    fn resolve(&mut self, move_it: bool, binding: Binding, clashes: &[ActionId], core: &mut Core) {
        self.browse_again();
        if move_it {
            for &other in clashes {
                for b in core.ctl.all.bindings(other).to_vec() {
                    if b.overlaps(&binding) {
                        core.ctl.all.unbind(other, b);
                        core.say(format!("{}: removed {b}", core.ctl.name(other)));
                    }
                }
            }
        }
        core.bind(MENU[self.sel], binding);
    }
}

/// What the game and its controls screen share: the actions, the pads, the bindings file and what was said.
struct Core {
    ctl: Controls,
    pads: Gamepads,
    path: PathBuf,
    shown_path: String,
    lines: Lines,
}

impl Core {
    fn say(&mut self, line: impl Into<String>) {
        self.lines.say(line, 4);
    }

    fn bind(&mut self, action: &str, binding: Binding) {
        match self.ctl.all.bind(self.ctl.id(action), binding) {
            Ok(()) => self.say(format!("{action}: added {binding}")),
            Err(e) => self.say(format!("{action}: {e}")),
        }
    }
}

/// A virtual pad that plays by itself: the left stick in slow circles and a dash now and then.
struct Bot {
    pad: u64,
    t: f64,
}

impl Bot {
    fn step(&mut self, pads: &mut Gamepads, dt: f64) -> Result<()> {
        self.t += dt;
        pads.virtual_axis(self.pad, BK_PAD_AXIS_LEFTX, (self.t * 0.9).cos() as f32)?;
        pads.virtual_axis(self.pad, BK_PAD_AXIS_LEFTY, (self.t * 1.3).sin() as f32)?;
        pads.virtual_button(self.pad, BK_PAD_BUTTON_SOUTH, (self.t * 2.0) as i32 % 5 == 0)?;
        Ok(())
    }
}

/// Everything but the window: actions, pads, the game and the controls screen.
struct Game {
    core: Core,
    menu: Option<Screen>,
    font: Font,
    bot: Option<Bot>,
    /// The script's pad.
    vpad: u64,
    running: bool,
    rng: Rng,
    x: f64,
    y: f64,
    face: (f64, f64),
    dash: f64,
    cool: f64,
    score: u32,
    gems: Vec<(i32, i32)>,
}

impl Game {
    fn new(pads: Gamepads, path: PathBuf, shown_path: String) -> Result<Game> {
        let mut all = Actions::new();
        all.load(DEFAULTS)?;
        let ctl = Controls { all, pad_kind: BK_PAD_KIND_UNKNOWN };
        let mut game = Game {
            core: Core { ctl, pads, path, shown_path, lines: Lines::default() },
            menu: None,
            font: Font::builtin(),
            bot: None,
            vpad: 0,
            running: true,
            rng: Rng::new(1),
            x: f64::from(W) / 2.0,
            y: f64::from(H) / 2.0,
            face: (1.0, 0.0),
            dash: 0.0,
            cool: 0.0,
            score: 0,
            gems: Vec::new(),
        };
        for _ in 0..5 {
            let gem = game.new_gem();
            game.gems.push(gem);
        }
        Ok(game)
    }

    fn new_gem(&mut self) -> (i32, i32) {
        let x = 40 + self.rng.below(W as u32 - 80) as i32;
        (x, 80 + self.rng.below(H as u32 - 120) as i32)
    }

    /// Moves on by `dt`; fails only where the library refuses what the program made itself.
    fn advance(&mut self, dt: f64) -> Result<()> {
        let core = &mut self.core;
        if let Some(bot) = &mut self.bot {
            bot.step(&mut core.pads, dt)?;
        }
        core.pads.update();
        while let Some(e) = core.pads.poll_event() {
            core.ctl.all.handle_pad(&e);
            if e.kind == BK_PAD_EV_ADDED || e.kind == BK_PAD_EV_REMOVED {
                let info = core.pads.info(e.pad).map_or(String::new(), |i| info_text(&i));
                core.say(format!("{}  {info}", event_text(&e)));
            }
        }
        let first = core.pads.pads().first().and_then(|&p| core.pads.info(p));
        core.ctl.pad_kind = first.map_or(BK_PAD_KIND_UNKNOWN, |i| i.kind);
        core.ctl.all.update(); // once a frame, after the frame's events
        if let Some(menu) = &mut self.menu {
            if menu.step(dt, core)? {
                core.ctl.all.cancel_listen();
                core.say("controls screen closed");
                self.menu = None;
            }
            return Ok(());
        }
        let ctl = &core.ctl;
        let (opening, quitting) = (ctl.pressed("controls"), ctl.pressed("quit"));
        if quitting {
            core.say("quit pressed");
            self.running = false;
        }
        if opening {
            self.menu = Some(Screen::new(&core.ctl)?);
            core.say("controls screen opened");
            return Ok(());
        }
        let ctl = &core.ctl;
        let (vx, vy) = ctl.all.vector(ctl.id("move_x"), ctl.id("move_y"));
        let (mut vx, mut vy) = (f64::from(vx), f64::from(vy));
        if vx != 0.0 || vy != 0.0 {
            self.face = (vx, vy);
        }
        self.cool = (self.cool - dt).max(0.0);
        if ctl.pressed("dash") && self.cool == 0.0 {
            (self.dash, self.cool) = (0.15, 0.5);
        }
        self.dash = (self.dash - dt).max(0.0);
        let mut speed = 280.0 * if ctl.all.down(ctl.id("slow")) { 0.35 } else { 1.0 };
        if self.dash > 0.0 {
            let n = length(self.face.0, self.face.1);
            (vx, vy, speed) = (self.face.0 / n, self.face.1 / n, 1100.0);
        }
        self.x = (self.x + vx * speed * dt).clamp(16.0, f64::from(W) - 16.0);
        self.y = (self.y + vy * speed * dt).clamp(60.0, f64::from(H) - 16.0);
        for i in 0..self.gems.len() {
            let (gx, gy) = self.gems[i];
            if length(f64::from(gx) - self.x, f64::from(gy) - self.y) < 26.0 {
                self.gems[i] = self.new_gem();
                self.score += 1;
            }
        }
        Ok(())
    }

    /// The first three labels of an action, for the line at the top.
    fn some_labels(&self, action: &str) -> String {
        let labels = self.core.ctl.labels(action);
        if labels.is_empty() {
            "(unbound)".to_string()
        } else {
            labels[..labels.len().min(3)].join(" / ")
        }
    }
}

impl demo_common::Game for Game {
    /// A window event: to the actions (they ignore what they do not use). Gives false to stop.
    fn handle(&mut self, e: &InputEvent) -> bool {
        if e.kind == BK_EV_QUIT {
            self.core.say("close requested (the window's close button)");
            self.running = false;
        }
        self.core.ctl.all.handle_event(e);
        if let Some(menu) = &mut self.menu {
            menu.pointer(e); // its buttons click on release, after the actions saw the press: not heard
        }
        self.running
    }

    fn step(&mut self, dt: f64) {
        if let Err(e) = self.advance(dt) {
            self.core.say(format!("the demo stopped: {e}"));
            self.running = false;
        }
    }

    fn running(&self) -> bool {
        self.running
    }

    fn said(&mut self) -> Vec<String> {
        std::mem::take(&mut self.core.lines.said)
    }

    fn state(&mut self) -> String {
        let ctl = &self.core.ctl;
        let rows: Vec<String> = REBINDABLE.iter().map(|n| format!("{n}: {}", ctl.texts(n))).collect();
        let (x, y, gems, kind) = (self.x, self.y, self.score, kind_name(ctl.pad_kind));
        format!("at {x:.3}, {y:.3}, gems {gems}, pad {kind}; {}", rows.join("; "))
    }

    /// The script's own word, `pad`: `pad add KIND NAME`, `pad stick X Y` (the left one) and `pad tap BUTTON`.
    fn word(&mut self, word: &str, rest: &str) -> Result<()> {
        let (what, rest) = rest.split_once(' ').ok_or("a pad word is not whole")?;
        let (a, b) = rest.split_once(' ').unwrap_or((rest, ""));
        let pads = &mut self.core.pads;
        match (word, what) {
            ("pad", "add") => {
                let kind = (0..4).find(|&k| kind_name(k) == a).ok_or("no such kind of pad")?;
                self.vpad = pads.add_virtual(b, kind);
            }
            ("pad", "stick") => {
                pads.virtual_axis(self.vpad, BK_PAD_AXIS_LEFTX, a.parse()?)?;
                pads.virtual_axis(self.vpad, BK_PAD_AXIS_LEFTY, b.parse()?)?;
            }
            ("pad", "tap") => {
                let button = BUTTON_NAMES.iter().position(|n| *n == rest).ok_or("no such button")? as i32;
                for down in [true, false] {
                    self.core.pads.virtual_button(self.vpad, button, down)?;
                    self.step(1.0 / 60.0);
                }
            }
            _ => return Err(format!("the script has a word this demo does not know: {word} {what}").into()),
        }
        Ok(())
    }

    fn draw(&mut self, target: &mut Target) {
        target.fill(rgb(14, 16, 26));
        for &(gx, gy) in &self.gems {
            target.polygon(&[(gx, gy - 10), (gx + 8, gy), (gx, gy + 10), (gx - 8, gy)], rgb(90, 220, 200));
        }
        let n = length(self.face.0, self.face.1);
        let (fx, fy) = (self.face.0 / n, self.face.1 / n);
        let (x, y) = (f64::from(self.x as i32), f64::from(self.y as i32));
        let ship = [
            ((x + fx * 18.0) as i32, (y + fy * 18.0) as i32),
            ((x - fx * 12.0 - fy * 11.0) as i32, (y - fy * 12.0 + fx * 11.0) as i32),
            ((x - fx * 12.0 + fy * 11.0) as i32, (y - fy * 12.0 - fx * 11.0) as i32),
        ];
        target.polygon(&ship, if self.dash > 0.0 { rgb(255, 255, 255) } else { rgb(240, 170, 60) });
        let (dash, slow, controls) = (self.some_labels("dash"), self.some_labels("slow"), self.some_labels("controls"));
        let top = format!("gems {}   dash: {dash}   slow: {slow}   controls: {controls}", self.score);
        let moves = format!("move: {}  and  {}", self.some_labels("move_x"), self.some_labels("move_y"));
        target.text(&mut self.font, &top, (14, 12), 16.0, GOLD);
        target.text(&mut self.font, cut(&moves, 110), (14, 34), 13.0, DIM);
        if let Some(menu) = &mut self.menu {
            draw_ui(&mut menu.ui, target);
        }
        for (i, line) in (0..).zip(&self.core.lines.last) {
            target.text(&mut self.font, cut(line, 120), (14, H - 76 + i * 17), 13.0, rgba(190, 200, 230, 255));
        }
    }
}

fn start() -> Result<()> {
    let o = Options::read();
    let size = (W as u32, H as u32);
    if let Some(folder) = &o.out {
        let mut golden = Golden::new(folder)?;
        let mut game = Game::new(Gamepads::virtual_only(), golden.path("controls.txt"), "controls.txt".to_string())?;
        play(&mut golden, &std::fs::read_to_string(beside("input", "actions_demo.txt"))?, &mut game, size)?;
        return golden.close();
    }
    let path = match o.value("--bindings") {
        Some(p) => PathBuf::from(p),
        None => std::env::home_dir().unwrap_or_default().join(".brightkiln_actions_demo.txt"),
    };
    let shown = path.display().to_string();
    let mut game = Game::new(Gamepads::new(), path, shown)?;
    if o.has("--virtual") {
        let pad = game.core.pads.add_virtual("virtual demo pad", BK_PAD_KIND_XBOX);
        game.bot = Some(Bot { pad, t: 0.0 });
    }
    let all = &game.core.ctl.all;
    let names: Vec<&str> = all.ids().filter_map(|id| all.name(id)).collect();
    println!("actions: {}", names.join(", "));
    println!("bindings file: {}", game.core.shown_path);
    let stats = run_game(&o, "brightkiln actions", &WindowOptions::new(size.0, size.1), &mut game)?;
    println!("gems collected: {}", game.score);
    println!("{}", stats.summary());
    Ok(())
}

fn main() {
    finish(start());
}

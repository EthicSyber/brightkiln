//! Input tester: shows what the library reports as you use the keyboard, mouse and window.
//!
//!     cargo run --release --example input_demo                          # software window
//!     cargo run --release --features gpu --example input_demo -- --gpu  # GPU window
//!     cargo run --release --example input_demo -- --hide-cursor         # also hide the mouse cursor over the window
//!     cargo run --release --example input_demo -- --grab confined       # grab the cursor (or: locked)
//!     cargo run --release --example input_demo -- --repeat              # report key auto-repeat as repeated presses
//!
//! Press keys, move and click the mouse, scroll, type, drag a file onto the window, click away and back. Every key
//! (Esc included) is for testing: close the window to quit. If a key is shown as "unknown key (0)", it is one the
//! library does not recognise; its scancode is shown so it can be added. On a Mac, F1 to F12 reach the window only while
//! you hold Fn (and F11 not at all: the system keeps it), and the media and volume keys never do. `--frames N` quits
//! after N frames; `--out FOLDER` opens no window and writes pictures and a log of made-up events.

#[path = "../common/demo_common.rs"]
mod demo_common;

use brightkiln::keys::{BK_K_A, BK_K_LSHIFT, BK_K_QUOTE, BK_K_RETURN};
use brightkiln::*;
use demo_common::{
    drop_path, event, finish, key_name, on_win, quoted, rgb, run, with_text, Demo, Golden, Options, Result, Stats,
    Target, Win,
};
use std::collections::BTreeSet;

const W: u32 = 820;
const H: u32 = 620;
const YELLOW: Color = rgb(255, 220, 120);
const WHITE: Color = rgb(255, 255, 255);
const GREEN: Color = rgb(140, 220, 160);
const PALE: Color = rgb(190, 200, 230);

/// The names of the events, as Python's constants spell them.
fn event_name(kind: u32) -> String {
    let name = match kind {
        BK_EV_QUIT => "QUIT",
        BK_EV_KEYDOWN => "KEYDOWN",
        BK_EV_KEYUP => "KEYUP",
        BK_EV_MOUSEMOTION => "MOUSEMOTION",
        BK_EV_MOUSEDOWN => "MOUSEBUTTONDOWN",
        BK_EV_MOUSEUP => "MOUSEBUTTONUP",
        BK_EV_RESIZED => "VIDEORESIZE",
        BK_EV_MOUSEWHEEL => "MOUSEWHEEL",
        BK_EV_MOUSEENTER => "MOUSEENTER",
        BK_EV_MOUSELEAVE => "MOUSELEAVE",
        BK_EV_FOCUSGAINED => "FOCUSGAINED",
        BK_EV_FOCUSLOST => "FOCUSLOST",
        BK_EV_TEXTINPUT => "TEXTINPUT",
        BK_EV_DROPFILE => "DROPFILE",
        BK_EV_DROPHOVER => "DROPHOVER",
        BK_EV_DROPCANCEL => "DROPCANCEL",
        _ => return kind.to_string(),
    };
    name.to_string()
}

fn mods_text(m: u32) -> String {
    let all = [(BK_MOD_SHIFT, "SHIFT"), (BK_MOD_CTRL, "CTRL"), (BK_MOD_ALT, "ALT"), (BK_MOD_SUPER, "SUPER")];
    let held: Vec<&str> = all.iter().filter(|(bit, _)| m & bit != 0).map(|(_, n)| *n).collect();
    if held.is_empty() {
        "-".to_string()
    } else {
        held.join(" ")
    }
}

/// One line describing an event.
fn describe(e: &InputEvent, win: Option<&Win>) -> String {
    let t = event_name(e.kind);
    let (a, b, c, d) = (e.a, e.b, e.c, e.d);
    match e.kind {
        BK_EV_KEYDOWN | BK_EV_KEYUP => {
            let scancode = if b < 0 { "none".to_string() } else { b.to_string() };
            let (name, text, mods) = (key_name(a), quoted(e.text_str()), mods_text(e.mods));
            let repeat = if c != 0 { " repeat" } else { "" };
            format!("{t:<16} {name} (code {a}, scancode {scancode}) text={text} mods={mods}{repeat}")
        }
        BK_EV_TEXTINPUT => format!("{t:<16} {}", quoted(e.text_str())),
        BK_EV_MOUSEMOTION => format!("{t:<16} pos=({a}, {b}) rel=({c}, {d})"),
        BK_EV_MOUSEDOWN | BK_EV_MOUSEUP => {
            format!("{t:<16} button={a} pos=({b}, {c}) mods={}", mods_text(e.mods))
        }
        BK_EV_MOUSEWHEEL => {
            let device = if c != 0 { "(touchpad) " } else { "" };
            format!("{t:<16} wheel=({:.2}, {:.2}) {device}pos=({a}, {b})", e.fx, e.fy)
        }
        BK_EV_MOUSEENTER | BK_EV_MOUSELEAVE => format!("{t:<16} pos=({a}, {b})"),
        BK_EV_RESIZED => format!("{t:<16} size=({a}, {b})"),
        BK_EV_DROPFILE | BK_EV_DROPHOVER => format!("{t:<16} #{a} {}", drop_path(e, win)),
        _ => t,
    }
}

/// What is held down and where the pointer is: read from the window every frame, or followed from the events when there
/// is none.
#[derive(Default)]
struct State {
    held: BTreeSet<i32>,
    mods: u32,
    pos: (i32, i32),
    /// A bit per button, the left one's first.
    buttons: u32,
    inside: bool,
    focus: bool,
}

impl State {
    fn read(&mut self, win: &Win) {
        self.held = on_win!(win, w => w.pressed_keys()).into_iter().collect();
        let p = on_win!(win, w => w.pointer_state());
        (self.mods, self.pos, self.buttons) = (p.mods, (p.x, p.y), p.buttons);
        (self.inside, self.focus) = (p.inside, p.focused);
    }

    fn follow(&mut self, e: &InputEvent) {
        self.mods = e.mods;
        match e.kind {
            BK_EV_KEYDOWN => {
                self.held.insert(e.a);
            }
            BK_EV_KEYUP => {
                self.held.remove(&e.a);
            }
            BK_EV_MOUSEDOWN => (self.buttons, self.pos) = (self.buttons | 1 << (e.a - 1), (e.b, e.c)),
            BK_EV_MOUSEUP => (self.buttons, self.pos) = (self.buttons & !(1 << (e.a - 1)), (e.b, e.c)),
            BK_EV_MOUSEMOTION | BK_EV_MOUSEWHEEL => self.pos = (e.a, e.b),
            BK_EV_MOUSEENTER | BK_EV_MOUSELEAVE => {
                (self.inside, self.pos) = (e.kind == BK_EV_MOUSEENTER, (e.a, e.b));
            }
            BK_EV_FOCUSGAINED | BK_EV_FOCUSLOST => {
                self.focus = e.kind == BK_EV_FOCUSGAINED;
                self.held.clear();
            }
            _ => {}
        }
    }
}

/// The page: what is held, what was typed and the last events.
struct Tester {
    font: Font,
    log: Vec<(u32, String)>,
    typed: String,
    wheel: (f64, f64),
}

impl Tester {
    fn new() -> Tester {
        Tester { font: Font::builtin(), log: Vec::new(), typed: String::new(), wheel: (0.0, 0.0) }
    }

    /// Notes an event. Gives false when the window is to close.
    fn handle(&mut self, e: &InputEvent, win: Option<&Win>) -> bool {
        match e.kind {
            BK_EV_QUIT => {
                println!("close requested (the window's close button)");
                return false;
            }
            BK_EV_TEXTINPUT => {
                self.typed.push_str(e.text_str());
                let extra = self.typed.chars().count().saturating_sub(48);
                self.typed = self.typed.chars().skip(extra).collect();
            }
            BK_EV_MOUSEWHEEL => {
                self.wheel.0 += f64::from(e.fx);
                self.wheel.1 += f64::from(e.fy);
            }
            BK_EV_MOUSEMOTION if self.log.last().is_some_and(|l| l.0 == BK_EV_MOUSEMOTION) => {
                self.log.pop(); // collapse a run of motion events into the latest one
            }
            _ => {}
        }
        self.log.push((e.kind, describe(e, win)));
        if self.log.len() > 16 {
            self.log.remove(0);
        }
        true
    }

    fn draw(&mut self, target: &mut Target, state: &State) {
        target.fill(rgb(16, 18, 28));
        let names = [(1, "LEFT"), (2, "MIDDLE"), (4, "RIGHT")];
        let or_none = |v: Vec<String>, between: &str| if v.is_empty() { "-".to_string() } else { v.join(between) };
        let down = names.iter().filter(|(bit, _)| state.buttons & bit != 0).map(|(_, n)| (*n).to_string()).collect();
        let keys = state.held.iter().map(|&k| key_name(k)).collect();
        let over = if state.inside { "over the window" } else { "outside" };
        let focus = if state.focus { "yes" } else { "no" };
        let lines = [
            ("input tester  (close the window to quit)".to_string(), YELLOW),
            (format!("keys held : {}", or_none(keys, ", ")), WHITE),
            (format!("modifiers : {}", mods_text(state.mods)), WHITE),
            (format!("mouse     : {:?}  buttons {}  {over}", state.pos, or_none(down, " ")), WHITE),
            (format!("focus     : {focus}      wheel total: ({:.1}, {:.1})", self.wheel.0, self.wheel.1), WHITE),
            (format!("typed     : {}", self.typed), GREEN),
            (String::new(), WHITE),
            ("recent events:".to_string(), YELLOW),
        ];
        let mut y = 12;
        for (text, colour) in &lines {
            target.text(&mut self.font, text, (14, y), 18.0, *colour);
            y += 26;
        }
        for (_, text) in &self.log {
            target.text(&mut self.font, text, (14, y), 16.0, PALE);
            y += 22;
        }
    }
}

/// The run without a window: one of every kind of event, logged and drawn.
fn play(golden: &mut Golden) -> Result<()> {
    let (mut tester, mut state) = (Tester::new(), State { focus: true, ..State::default() });
    let mut surface = Surface::new(W, H);
    let mods = |mods, e: InputEvent| InputEvent { mods, ..e };
    let key = |kind, code, scancode, text: &str| with_text(event(kind, code, scancode, 0, 0), text);
    let wheel = |fx, fy, touchpad| InputEvent { fx, fy, ..event(BK_EV_MOUSEWHEEL, 412, 46, touchpad, 0) };
    let typed = |text: &str| with_text(event(BK_EV_TEXTINPUT, 0, 0, 0, 0), text);
    let plain = |kind| event(kind, 0, 0, 0, 0);
    let (down, up) = (BK_EV_KEYDOWN, BK_EV_KEYUP);
    let pages = [
        (
            "keys",
            vec![
                plain(BK_EV_FOCUSGAINED),
                event(BK_EV_MOUSEENTER, 400, 0, 0, 0),
                event(BK_EV_MOUSEMOTION, 400, 20, 0, 20),
                event(BK_EV_MOUSEMOTION, 410, 45, 10, 25),
                key(down, BK_K_A, 38, "a"),
                typed("a"),
                with_text(event(down, BK_K_A, 38, 1, 0), "a"),
                typed("a"),
                mods(BK_MOD_SHIFT, key(down, BK_K_LSHIFT, 50, "")),
                mods(BK_MOD_SHIFT, event(BK_EV_MOUSEDOWN, 1, 410, 45, 0)),
            ],
        ),
        (
            "wheel",
            vec![
                key(up, BK_K_LSHIFT, 50, ""),
                key(up, BK_K_A, 38, ""),
                event(BK_EV_MOUSEUP, 1, 412, 46, 0),
                key(down, BK_K_RETURN, 36, "\r"),
                key(up, BK_K_RETURN, 36, ""),
                key(down, BK_K_QUOTE, -1, "'"),
                key(up, BK_K_QUOTE, -1, ""),
                typed("\u{e9} \"\\"),
                key(down, 0, 247, ""),
                key(up, 0, 247, ""),
                wheel(0.0, -1.0, 0),
                mods(BK_MOD_CTRL, wheel(0.25, 1.75, 1)),
            ],
        ),
        (
            "away",
            vec![
                event(BK_EV_RESIZED, 1000, 700, 0, 0),
                with_text(plain(BK_EV_DROPHOVER), "/tmp/a file.png"),
                plain(BK_EV_DROPCANCEL),
                with_text(plain(BK_EV_DROPFILE), "/tmp/a file.png"),
                event(BK_EV_MOUSEDOWN, 3, 5, 5, 0),
                event(BK_EV_MOUSELEAVE, 5, 5, 0, 0),
                plain(BK_EV_FOCUSLOST),
            ],
        ),
    ];
    for (name, events) in &pages {
        for e in events {
            tester.handle(e, None);
            state.follow(e);
            golden.log(tester.log.last().map_or("", |l| &l.1));
        }
        tester.draw(&mut Target::Surface(&mut surface), &state);
        golden.shot(name, &surface)?;
    }
    Ok(())
}

struct App {
    tester: Tester,
    state: State,
    stats: Stats,
    frames: Option<u64>,
    hide_cursor: bool,
    grab: Option<CursorGrab>,
    repeat: bool,
}

impl Demo for App {
    fn opened(&mut self, win: &mut Win) -> Result<()> {
        on_win!(win, w => w.set_key_repeat(self.repeat));
        on_win!(win, w => w.set_cursor_visible(!self.hide_cursor));
        if let Some(mode) = self.grab {
            let name = if mode == CursorGrab::Locked { "locked" } else { "confined" };
            match on_win!(win, w => w.set_cursor_grab(mode)) {
                Ok(()) => println!("cursor grab {name}: ok"),
                Err(e) => println!("cursor grab {name}: not supported here ({e})"),
            }
        }
        Ok(())
    }

    fn event(&mut self, e: &InputEvent, win: &mut Win) -> bool {
        self.tester.handle(e, Some(win))
    }

    fn frame(&mut self, win: &mut Win) -> bool {
        self.stats.tick();
        self.state.read(win);
        self.tester.draw(&mut win.target(), &self.state);
        self.frames.is_none_or(|n| self.stats.frames < n)
    }
}

fn start() -> Result<()> {
    let o = Options { poll: false, ..Options::read() };
    if let Some(folder) = &o.out {
        let mut golden = Golden::new(folder)?;
        play(&mut golden)?;
        return golden.close();
    }
    let grab = o.value("--grab").map(|m| if m == "locked" { CursorGrab::Locked } else { CursorGrab::Confined });
    let mut app = App {
        tester: Tester::new(),
        state: State::default(),
        stats: Stats::new(o.log_stalls, (W, H)),
        frames: o.frames,
        hide_cursor: o.has("--hide-cursor"),
        grab,
        repeat: o.has("--repeat"),
    };
    run(&o, "brightkiln input tester", &WindowOptions::new(W, H), &mut app)?;
    println!("{}", app.stats.summary());
    Ok(())
}

fn main() {
    finish(start());
}

//! Gamepad tester: shows the connected pads and their live state, with a game-style polling loop.
//!
//!     cargo run --release --example gamepad_demo                 # the system's pads (plug one in, or over Bluetooth)
//!     cargo run --release --example gamepad_demo -- --virtual    # also a virtual pad that plays by itself
//!
//! Each pad gets a panel (up to four; more are listed) with its name, ids and kind, both sticks, the triggers and every
//! standard button, drawn in the standard layout: the bottom face button is "south" whatever its label. R rumbles every
//! pad for half a second (where the platform can yet), D toggles the stick deadzones between the defaults and none, Esc
//! or closing the window quits. `--frames N` quits after N frames; `--log-stalls` prints any long pause between frames;
//! `--out FOLDER` opens no window and writes pictures and a log of virtual pads.

#[path = "../common/demo_common.rs"]
mod demo_common;
#[path = "../common/pads.rs"]
mod pads;

use brightkiln::gamepad::*;
use brightkiln::keys::{BK_K_D, BK_K_ESCAPE, BK_K_R};
use brightkiln::{Color, Font, InputEvent, Surface, WindowOptions, BK_EV_KEYDOWN, BK_EV_QUIT};
use demo_common::{cut, event, finish, rect, rgb, run, Demo, Golden, Options, Result, Stats, Target, Win};
use pads::{event_text, info_text, kind_name, BUTTON_NAMES};

const W: i32 = 900;
const H: i32 = 760;
const BG: Color = rgb(16, 18, 28);
const PANEL: Color = rgb(28, 32, 48);
const EDGE: Color = rgb(70, 80, 110);
const TEXT: Color = rgb(235, 235, 245);
const DIM: Color = rgb(130, 140, 170);
const ON: Color = rgb(250, 190, 70);
const OFF: Color = rgb(55, 62, 88);
/// The face buttons and the d-pad, and where each is from the middle.
const FACE: [(i32, (i32, i32)); 4] = [
    (BK_PAD_BUTTON_NORTH, (0, -1)),
    (BK_PAD_BUTTON_SOUTH, (0, 1)),
    (BK_PAD_BUTTON_WEST, (-1, 0)),
    (BK_PAD_BUTTON_EAST, (1, 0)),
];
const DPAD: [(i32, (i32, i32)); 4] = [
    (BK_PAD_BUTTON_DPAD_UP, (0, -1)),
    (BK_PAD_BUTTON_DPAD_DOWN, (0, 1)),
    (BK_PAD_BUTTON_DPAD_LEFT, (-1, 0)),
    (BK_PAD_BUTTON_DPAD_RIGHT, (1, 0)),
];
const EXTRA: [i32; 6] = [
    BK_PAD_BUTTON_MISC1,
    BK_PAD_BUTTON_PADDLE1,
    BK_PAD_BUTTON_PADDLE2,
    BK_PAD_BUTTON_PADDLE3,
    BK_PAD_BUTTON_PADDLE4,
    BK_PAD_BUTTON_TOUCHPAD,
];

fn colour(down: bool) -> Color {
    if down {
        ON
    } else {
        OFF
    }
}

/// A stick: its circle at `centre`, where it is pushed and its numbers.
fn draw_stick(
    s: &mut Target,
    font: &mut Font,
    centre: (i32, i32),
    (x, y): (f32, f32),
    pressed: bool,
    (label, label_at): (&str, (i32, i32)),
) {
    let (cx, cy) = centre;
    s.ring(centre, 34, 2, colour(pressed));
    s.line((cx - 34, cy), (cx + 34, cy), 1.0, EDGE);
    s.line((cx, cy - 34), (cx, cy + 34), 1.0, EDGE);
    let at = |c: i32, v: f32| (f64::from(c) + f64::from(v) * 30.0) as i32;
    s.circle((at(cx, x), at(cy, y)), 7, if x != 0.0 || y != 0.0 { ON } else { TEXT });
    s.text(font, &format!("{label} {x:+.2} {y:+.2}"), label_at, 13.0, DIM);
}

/// One pad's panel at (x0, y0), w by h.
fn draw_pad(s: &mut Target, font: &mut Font, pads: &Gamepads, pad: u32, (x0, y0): (i32, i32), (w, h): (i32, i32)) {
    let Some(info) = pads.info(pad) else { return };
    s.rect(rect(x0, y0, w, h), PANEL);
    s.rect_outline(rect(x0, y0, w, h), 1, EDGE);
    let name = if info.name.is_empty() { "(no name)" } else { &info.name };
    s.text(font, cut(&format!("player {}: {name}", info.slot + 1), 46), (x0 + 12, y0 + 10), 17.0, TEXT);
    let known = if info.known { "known layout" } else { "layout guessed" };
    let (vendor, product, kind) = (info.vendor, info.product, kind_name(info.kind));
    let ids = format!("id {}   {vendor:04x}:{product:04x}   {kind}, {known}", info.id);
    s.text(font, &ids, (x0 + 12, y0 + 34), 13.0, DIM);
    let mask = pads.buttons(pad);
    let down = |button: i32| mask >> button & 1 != 0;
    // shoulders and triggers
    let sides = [
        (BK_PAD_BUTTON_LEFTSHOULDER, BK_PAD_AXIS_TRIGGERLEFT, x0 + 24, "LT", "LB"),
        (BK_PAD_BUTTON_RIGHTSHOULDER, BK_PAD_AXIS_TRIGGERRIGHT, x0 + w - 124, "RT", "RB"),
    ];
    for (button, axis, bx, trigger, shoulder) in sides {
        let t = pads.axis(pad, axis);
        s.rect(rect(bx, y0 + 60, 100, 10), OFF);
        s.rect(rect(bx, y0 + 60, (100.0 * f64::from(t)) as i32, 10), ON);
        s.rect(rect(bx, y0 + 76, 100, 14), colour(down(button)));
        s.text(font, &format!("{trigger} {t:.2}   {shoulder}"), (bx, y0 + 94), 12.0, DIM);
    }
    // sticks
    let left = (pads.axis(pad, BK_PAD_AXIS_LEFTX), pads.axis(pad, BK_PAD_AXIS_LEFTY));
    let right = (pads.axis(pad, BK_PAD_AXIS_RIGHTX), pads.axis(pad, BK_PAD_AXIS_RIGHTY));
    let label = ("L", (x0 + 22, y0 + 204));
    draw_stick(s, font, (x0 + 70, y0 + 165), left, down(BK_PAD_BUTTON_LEFTSTICK), label);
    let label = ("R", (x0 + w - 108, y0 + 226));
    draw_stick(s, font, (x0 + w - 150, y0 + 232), right, down(BK_PAD_BUTTON_RIGHTSTICK), label);
    // d-pad and face buttons
    let (dx, dy) = (x0 + 160, y0 + 232);
    for (b, (ox, oy)) in DPAD {
        s.rect(rect(dx + ox * 18 - 8, dy + oy * 18 - 8, 16, 16), colour(down(b)));
    }
    let (fx, fy) = (x0 + w - 60, y0 + 165);
    for (b, (ox, oy)) in FACE {
        s.circle((fx + ox * 22, fy + oy * 22), 10, colour(down(b)));
    }
    s.text(font, "N", (fx - 4, fy - 30), 11.0, BG);
    // back, guide, start
    for (i, b) in (0..).zip([BK_PAD_BUTTON_BACK, BK_PAD_BUTTON_GUIDE, BK_PAD_BUTTON_START]) {
        let r = if b == BK_PAD_BUTTON_GUIDE { 9 } else { 6 };
        s.circle((x0 + w / 2 - 30 + i * 30, y0 + 165), r, colour(down(b)));
    }
    // the rest, by name
    for (i, b) in (0..).zip(EXTRA) {
        let bx = x0 + 12 + i * ((w - 24) / EXTRA.len() as i32);
        s.rect(rect(bx, y0 + h - 26, 10, 10), colour(down(b)));
        s.text(font, BUTTON_NAMES[b as usize], (bx + 14, y0 + h - 28), 11.0, DIM);
    }
    let held: Vec<&str> = (0..).zip(BUTTON_NAMES).filter(|(b, _)| down(*b)).map(|(_, n)| n).collect();
    let held = format!("held: {}", if held.is_empty() { "-".to_string() } else { held.join(", ") });
    s.text(font, cut(&held, 70), (x0 + 12, y0 + 112), 12.0, TEXT);
}

/// A virtual pad that plays by itself: sticks in circles, triggers pulsing, buttons tapped in turn.
struct Bot {
    pad: u64,
    t: f64,
}

impl Bot {
    fn new(pads: &mut Gamepads) -> Bot {
        Bot { pad: pads.add_virtual("virtual demo pad", BK_PAD_KIND_XBOX), t: 0.0 }
    }

    fn step(&mut self, pads: &mut Gamepads, dt: f64) -> Result<()> {
        self.t += dt;
        let t = self.t;
        let axes = [
            (BK_PAD_AXIS_LEFTX, (t * 1.7).cos()),
            (BK_PAD_AXIS_LEFTY, (t * 1.7).sin()),
            (BK_PAD_AXIS_RIGHTX, 0.6 * (-t).cos()),
            (BK_PAD_AXIS_RIGHTY, 0.6 * (-t).sin()),
            (BK_PAD_AXIS_TRIGGERLEFT, 0.5 + 0.5 * (t * 2.3).sin()),
            (BK_PAD_AXIS_TRIGGERRIGHT, 0.5 + 0.5 * (t * 1.1).cos()),
        ];
        for (axis, value) in axes {
            pads.virtual_axis(self.pad, axis, value as f32)?;
        }
        let tap = (t * 4.0) as i32 % BK_PAD_BUTTON_COUNT;
        for b in 0..BK_PAD_BUTTON_COUNT {
            pads.virtual_button(self.pad, b, b == tap)?;
        }
        Ok(())
    }
}

/// The pads, the lines of what happened and the page that shows both.
struct Tester {
    pads: Gamepads,
    font: Font,
    log: Vec<String>,
    deadzones: bool,
}

impl Tester {
    fn new(pads: Gamepads) -> Tester {
        Tester { pads, font: Font::builtin(), log: Vec::new(), deadzones: true }
    }

    fn say(&mut self, line: String) {
        println!("{line}");
        self.log.push(line);
    }

    /// A window event. Gives false to stop.
    fn handle(&mut self, e: &InputEvent) -> bool {
        if e.kind == BK_EV_QUIT {
            println!("close requested (the window's close button)");
            return false;
        }
        if e.kind != BK_EV_KEYDOWN {
            return true;
        }
        match e.a {
            BK_K_ESCAPE => {
                println!("Esc pressed");
                return false;
            }
            BK_K_R => {
                for pad in self.pads.pads() {
                    let ok = self.pads.rumble(pad, 0.6, 0.6, 500).is_ok();
                    let how = if ok { "ok" } else { "this pad cannot rumble here yet" };
                    self.log.push(format!("rumble pad {pad}: {how}"));
                }
            }
            BK_K_D => {
                self.deadzones = !self.deadzones;
                for pad in self.pads.pads() {
                    self.set_deadzones(pad);
                }
                self.log.push(format!("deadzones {}", if self.deadzones { "on (the defaults)" } else { "off" }));
            }
            _ => {}
        }
        true
    }

    fn set_deadzones(&mut self, pad: u32) {
        let (stick, trigger) =
            if self.deadzones { (BK_PAD_DEFAULT_STICK_DEADZONE, BK_PAD_DEFAULT_TRIGGER_DEADZONE) } else { (0.0, 0.0) };
        let _ = self.pads.set_deadzone(pad, stick, trigger); // (a pad just unplugged has none to set)
    }

    /// Reads the pads: what they did since the last frame.
    fn step(&mut self) {
        self.pads.update();
        while let Some(e) = self.pads.poll_event() {
            match e.kind {
                BK_PAD_EV_ADDED | BK_PAD_EV_REMOVED => {
                    let info = self.pads.info(e.pad).map_or(String::new(), |i| info_text(&i));
                    self.say(format!("{}  {info}", event_text(&e)));
                    if e.kind == BK_PAD_EV_ADDED && !self.deadzones {
                        self.set_deadzones(e.pad);
                    }
                }
                BK_PAD_EV_AXIS => {}
                _ => self.log.push(event_text(&e)),
            }
        }
        let extra = self.log.len().saturating_sub(5);
        self.log.drain(..extra);
    }

    fn draw(&mut self, screen: &mut Target) {
        let font = &mut self.font;
        let connected = self.pads.pads();
        screen.fill(BG);
        let on = if self.deadzones { "on" } else { "off" };
        let title = format!("gamepad tester   {} pad(s)   R rumble   D deadzones {on}   Esc quit", connected.len());
        screen.text(font, &title, (14, 10), 16.0, rgb(255, 220, 120));
        if connected.is_empty() {
            let none = "no gamepad connected: plug one in or connect it over Bluetooth (or run with --virtual)";
            screen.text(font, none, (14, 60), 15.0, DIM);
        }
        let (pw, ph) = ((W - 36) / 2, 300);
        for (i, &pad) in (0..).zip(connected.iter().take(4)) {
            let at = (12 + (i % 2) * (pw + 12), 38 + (i / 2) * (ph + 10));
            draw_pad(screen, font, &self.pads, pad, at, (pw, ph));
        }
        if connected.len() > 4 {
            let more = format!("and {} more: ids {:?}", connected.len() - 4, &connected[4..]);
            screen.text(font, &more, (14, H - 111), 13.0, DIM);
        }
        for (i, line) in (0..).zip(&self.log) {
            screen.text(font, cut(line, 110), (14, H - 98 + i * 18), 13.0, rgb(190, 200, 230));
        }
    }
}

/// The run without a window: the pad that plays by itself, and four more that come and one that goes.
fn play(golden: &mut Golden) -> Result<()> {
    let mut tester = Tester::new(Gamepads::virtual_only()); // (not the system's: those would change what is drawn)
    let mut bot = Bot::new(&mut tester.pads);
    let mut surface = Surface::new(W as u32, H as u32);
    let mut others = Vec::new();
    tester.draw(&mut Target::Surface(&mut surface));
    golden.shot("no-pads", &surface)?;
    for i in 1..=240u32 {
        for (at, key) in [(90, BK_K_D), (100, BK_K_R), (200, BK_K_D)] {
            if i == at {
                tester.handle(&event(BK_EV_KEYDOWN, key, 0, 0, 0));
            }
        }
        if i == 60 {
            let pads = &mut tester.pads;
            for (name, kind) in [
                ("second pad", BK_PAD_KIND_PLAYSTATION),
                ("third pad", BK_PAD_KIND_NINTENDO),
                ("", BK_PAD_KIND_UNKNOWN),
                ("fifth pad", BK_PAD_KIND_XBOX),
            ] {
                others.push(pads.add_virtual(name, kind));
            }
            pads.virtual_axis(others[0], BK_PAD_AXIS_LEFTX, 0.1)?; // inside the deadzone, until D takes it away
            pads.virtual_axis(others[0], BK_PAD_AXIS_LEFTY, -0.1)?;
            pads.virtual_button(others[1], BK_PAD_BUTTON_NORTH, true)?;
        }
        if i == 180 {
            tester.pads.remove_virtual(others[0])?;
        }
        bot.step(&mut tester.pads, 1.0 / 60.0)?;
        tester.step();
        let last = tester.log.len().saturating_sub(2);
        golden.log(format!("frame {i}: {}", tester.log[last..].join(" | ")));
        if i.is_multiple_of(40) {
            tester.draw(&mut Target::Surface(&mut surface));
            golden.shot(&format!("frame-{i:03}"), &surface)?;
        }
    }
    Ok(())
}

struct App {
    tester: Tester,
    bot: Option<Bot>,
    stats: Stats,
    frames: Option<u64>,
}

impl Demo for App {
    fn event(&mut self, e: &InputEvent, _: &mut Win) -> bool {
        self.tester.handle(e)
    }

    fn frame(&mut self, win: &mut Win) -> bool {
        let dt = self.stats.tick();
        if let Some(bot) = &mut self.bot {
            if let Err(e) = bot.step(&mut self.tester.pads, dt) {
                eprintln!("the virtual pad: {e}");
                return false;
            }
        }
        self.tester.step();
        self.tester.draw(&mut win.target());
        self.frames.is_none_or(|n| self.stats.frames < n)
    }
}

fn start() -> Result<()> {
    let o = Options { poll: true, gpu: false, ..Options::read() }; // events, update, draw, flip
    if let Some(folder) = &o.out {
        let mut golden = Golden::new(folder)?;
        play(&mut golden)?;
        return golden.close();
    }
    let mut tester = Tester::new(Gamepads::new());
    let bot = o.has("--virtual").then(|| Bot::new(&mut tester.pads));
    let size = (W as u32, H as u32);
    let mut app = App { tester, bot, stats: Stats::new(o.log_stalls, size), frames: o.frames };
    run(&o, "brightkiln gamepad tester", &WindowOptions::new(size.0, size.1), &mut app)?;
    println!("{}", app.stats.summary());
    Ok(())
}

fn main() {
    finish(start());
}

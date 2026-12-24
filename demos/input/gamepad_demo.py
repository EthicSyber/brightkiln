"""Gamepad tester: shows the connected pads and their live state, with a game-style polling loop.

    python3 demos/input/gamepad_demo.py              # the system's pads (plug one in, or connect it over Bluetooth)
    python3 demos/input/gamepad_demo.py --virtual    # also a virtual pad that plays by itself (no hardware needed)

Each pad gets a panel (up to four; more are listed) with its name, ids and kind, both sticks, the triggers and every
standard button, drawn in the standard layout: the bottom face button is "south" whatever its label. R rumbles every
pad for half a second (where the platform can yet), D toggles the stick deadzones between the defaults and none, Esc
or closing the window quits. `--frames N` quits after N frames; `--log-stalls` prints any long pause between frames;
`--out FOLDER` opens no window and writes pictures and a log of virtual pads.
"""
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [os.path.join(HERE, "..", "..", "python"), os.path.join(HERE, "..", "common")]
import brightkiln as bk
import demo_common as demo
from brightkiln import gamepad as gp

W, H = 900, 760
BG, PANEL, EDGE, TEXT, DIM, ON, OFF = (16, 18, 28), (28, 32, 48), (70, 80, 110), (235, 235, 245), (130, 140, 170), (250, 190, 70), (55, 62, 88)
FACE = {gp.BUTTON_NORTH: (0, -1), gp.BUTTON_SOUTH: (0, 1), gp.BUTTON_WEST: (-1, 0), gp.BUTTON_EAST: (1, 0)}
DPAD = {gp.BUTTON_DPAD_UP: (0, -1), gp.BUTTON_DPAD_DOWN: (0, 1), gp.BUTTON_DPAD_LEFT: (-1, 0), gp.BUTTON_DPAD_RIGHT: (1, 0)}
EXTRA = (gp.BUTTON_MISC1, gp.BUTTON_PADDLE1, gp.BUTTON_PADDLE2, gp.BUTTON_PADDLE3, gp.BUTTON_PADDLE4, gp.BUTTON_TOUCHPAD)


def colour(down):
    return ON if down else OFF


def draw_stick(s, font, centre, x, y, pressed, label, label_at):
    cx, cy = centre
    bk.draw.circle(s, colour(pressed), centre, 34, 2)
    bk.draw.line(s, EDGE, (cx - 34, cy), (cx + 34, cy))
    bk.draw.line(s, EDGE, (cx, cy - 34), (cx, cy + 34))
    bk.draw.circle(s, ON if (x or y) else TEXT, (int(cx + x * 30), int(cy + y * 30)), 7)
    font.draw(s, f"{label} {x:+.2f} {y:+.2f}", label_at, 13, DIM)


def draw_pad(s, font, pads, pad, x0, y0, w, h):
    """One pad's panel at (x0, y0), w by h."""
    info = pads.info(pad)
    bk.draw.rect(s, PANEL, (x0, y0, w, h))
    bk.draw.rect(s, EDGE, (x0, y0, w, h), 1)
    font.draw(s, f"player {info.slot + 1}: {info.name or '(no name)'}"[:46], (x0 + 12, y0 + 10), 17, TEXT)
    known = "known layout" if info.known else "layout guessed"
    font.draw(s, f"id {info.id}   {info.vendor:04x}:{info.product:04x}   {info.kind}, {known}", (x0 + 12, y0 + 34), 13, DIM)
    down = set(pads.buttons(pad))
    # shoulders and triggers
    for i, (button, axis, bx) in enumerate(((gp.BUTTON_LEFTSHOULDER, "trigger_left", x0 + 24),
                                             (gp.BUTTON_RIGHTSHOULDER, "trigger_right", x0 + w - 124))):
        t = pads.axis(pad, axis)
        bk.draw.rect(s, OFF, (bx, y0 + 60, 100, 10))
        bk.draw.rect(s, ON, (bx, y0 + 60, int(100 * t), 10))
        bk.draw.rect(s, colour(button in down), (bx, y0 + 76, 100, 14))
        font.draw(s, f"{'LT' if i == 0 else 'RT'} {t:.2f}   {'LB' if i == 0 else 'RB'}", (bx, y0 + 94), 12, DIM)
    # sticks
    lx, ly = pads.stick(pad, "left")
    rx, ry = pads.stick(pad, "right")
    draw_stick(s, font, (x0 + 70, y0 + 165), lx, ly, gp.BUTTON_LEFTSTICK in down, "L", (x0 + 22, y0 + 204))
    draw_stick(s, font, (x0 + w - 150, y0 + 232), rx, ry, gp.BUTTON_RIGHTSTICK in down, "R", (x0 + w - 108, y0 + 226))
    # d-pad and face buttons
    dx, dy = x0 + 160, y0 + 232
    for b, (ox, oy) in DPAD.items():
        bk.draw.rect(s, colour(b in down), (dx + ox * 18 - 8, dy + oy * 18 - 8, 16, 16))
    fx, fy = x0 + w - 60, y0 + 165
    for b, (ox, oy) in FACE.items():
        bk.draw.circle(s, colour(b in down), (fx + ox * 22, fy + oy * 22), 10)
    font.draw(s, "N", (fx - 4, fy - 30), 11, BG)
    # back, guide, start
    for i, b in enumerate((gp.BUTTON_BACK, gp.BUTTON_GUIDE, gp.BUTTON_START)):
        bk.draw.circle(s, colour(b in down), (x0 + w // 2 - 30 + i * 30, y0 + 165), 9 if b == gp.BUTTON_GUIDE else 6)
    # the rest, by name
    for i, b in enumerate(EXTRA):
        bx = x0 + 12 + i * ((w - 24) // len(EXTRA))
        bk.draw.rect(s, colour(b in down), (bx, y0 + h - 26, 10, 10))
        font.draw(s, gp.button_name(b), (bx + 14, y0 + h - 28), 11, DIM)
    held = ", ".join(gp.button_name(b) for b in sorted(down)) or "-"
    font.draw(s, f"held: {held}"[:70], (x0 + 12, y0 + 112), 12, TEXT)


class Bot:
    """A virtual pad that plays by itself: sticks in circles, triggers pulsing, buttons tapped in turn."""

    def __init__(self, pads):
        self.pad = pads.add_virtual("virtual demo pad", "xbox")
        self.t = 0.0

    def step(self, dt):
        self.t += dt
        t = self.t
        self.pad.set_stick("left", math.cos(t * 1.7), math.sin(t * 1.7))
        self.pad.set_stick("right", 0.6 * math.cos(-t), 0.6 * math.sin(-t))
        self.pad.set_axis("trigger_left", 0.5 + 0.5 * math.sin(t * 2.3))
        self.pad.set_axis("trigger_right", 0.5 + 0.5 * math.cos(t * 1.1))
        tap = int(t * 4) % gp.BUTTON_COUNT
        for b in range(gp.BUTTON_COUNT):
            self.pad.set_button(b, b == tap)


class Tester:
    """The pads, the lines of what happened and the page that shows both."""

    def __init__(self, pads):
        self.pads, self.font, self.log, self.deadzones = pads, bk.Font.builtin(), [], True

    def say(self, line):
        print(line, flush=True)
        self.log.append(line)

    def handle(self, e):
        """A window event. Returns False to stop."""
        if e.type == bk.QUIT:
            print("close requested (the window's close button)", flush=True)
            return False
        if e.type == bk.KEYDOWN and e.key == bk.K_ESCAPE:
            print("Esc pressed", flush=True)
            return False
        if e.type == bk.KEYDOWN and e.key == bk.K_r:
            for pad in self.pads.pads():
                ok = self.pads.rumble(pad, 0.6, 0.6, 500)
                self.log.append(f"rumble pad {pad}: {'ok' if ok else 'this pad cannot rumble here yet'}")
        elif e.type == bk.KEYDOWN and e.key == bk.K_d:
            self.deadzones = not self.deadzones
            for pad in self.pads.pads():
                self.set_deadzones(pad)
            self.log.append(f"deadzones {'on (the defaults)' if self.deadzones else 'off'}")
        return True

    def set_deadzones(self, pad):
        self.pads.set_deadzone(pad, *((gp.DEFAULT_STICK_DEADZONE, gp.DEFAULT_TRIGGER_DEADZONE) if self.deadzones else (0, 0)))

    def step(self):
        """Reads the pads: what they did since the last frame."""
        for e in self.pads.update():
            if e.type in (gp.ADDED, gp.REMOVED):
                self.say(f"{e!r}  {self.pads.info(e.pad) or ''}")
                if e.type == gp.ADDED and not self.deadzones:
                    self.set_deadzones(e.pad)
            elif e.type != gp.AXIS:
                self.log.append(repr(e))
        del self.log[:-5]

    def draw(self, screen):
        font, connected = self.font, self.pads.pads()
        screen.fill(BG)
        font.draw(screen, f"gamepad tester   {len(connected)} pad(s)   R rumble   D deadzones {'on' if self.deadzones else 'off'}   Esc quit",
                  (14, 10), 16, (255, 220, 120))
        if not connected:
            font.draw(screen, "no gamepad connected: plug one in or connect it over Bluetooth (or run with --virtual)",
                      (14, 60), 15, DIM)
        pw, ph = (W - 36) // 2, 300
        for i, pad in enumerate(connected[:4]):
            draw_pad(screen, font, self.pads, pad, 12 + (i % 2) * (pw + 12), 38 + (i // 2) * (ph + 10), pw, ph)
        if len(connected) > 4:
            font.draw(screen, f"and {len(connected) - 4} more: ids {connected[4:]}", (14, H - 111), 13, DIM)
        for i, line in enumerate(self.log):
            font.draw(screen, line[:110], (14, H - 98 + i * 18), 13, (190, 200, 230))


def play(golden):
    """The run without a window: the pad that plays by itself, and four more that come and one that goes."""
    pads = gp.Gamepads(virtual_only=True)  # (not the system's: those would change what is drawn)
    tester, bot, screen, others = Tester(pads), Bot(pads), bk.Surface((W, H)), []
    keys = {90: bk.K_d, 100: bk.K_r, 200: bk.K_d}
    tester.draw(screen)
    golden.shot("no-pads", screen)
    for i in range(1, 241):
        if i in keys:
            tester.handle(bk.Event(bk.KEYDOWN, key=keys[i]))
        if i == 60:
            others = [pads.add_virtual("second pad", "playstation"), pads.add_virtual("third pad", "nintendo"),
                      pads.add_virtual("", "unknown"), pads.add_virtual("fifth pad", "xbox")]
            others[0].set_stick("left", 0.1, -0.1)  # inside the deadzone, until D takes it away
            others[1].set_button(gp.BUTTON_NORTH, True)
        if i == 180:
            others[0].remove()
        bot.step(1 / 60)
        tester.step()
        golden.log(f"frame {i}: {' | '.join(tester.log[-2:])}")
        if i % 40 == 0:
            tester.draw(screen)
            golden.shot(f"frame-{i:03}", screen)
    pads.close()


def main():
    argv = sys.argv[1:]
    opts = demo.Options(argv)
    if opts.out:
        golden = demo.Golden(opts.out)
        play(golden)
        golden.close()
        return
    stats, pads = demo.Stats(opts.log_stalls), gp.Gamepads()
    tester, bot = Tester(pads), Bot(pads) if "--virtual" in argv else None
    bk.display.set_mode((W, H), "brightkiln gamepad tester")
    screen, clock = bk.display.get_surface(), bk.Clock()
    print("loop: game-style polling (events, update, draw, flip)", flush=True)
    running = True
    while running:
        for e in bk.event.get():
            running = tester.handle(e) and running
        dt = stats.tick()
        if bot:
            bot.step(dt)
        tester.step()
        tester.draw(screen)
        bk.display.flip()
        clock.tick(60)
        if opts.frames is not None and stats.frames >= opts.frames:
            running = False
    print("main loop finished", flush=True)
    pads.close()
    bk.display.quit()
    print("window closed", flush=True)
    print(stats.summary())


if __name__ == "__main__":
    main()

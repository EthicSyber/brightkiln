"""UI demo: a settings panel next to a small game shown in a viewport, with a HUD over it, all drawn by brightkiln.ui.

    python3 python/ui_demo.py              # software window, callback loop
    python3 python/ui_demo.py --poll       # game-style polling loop instead
    python3 python/ui_demo.py --gpu        # GPU window (either loop)

Fly the ship with the arrows, WASD, the left stick or the d-pad and boost with Space or the bottom face button; a left
click in the game's viewport sends the ship there (the click passes through the UI to the game). Tab and Shift+Tab move
the keyboard focus through the panel (and the viewport); the arrows then move it to the nearest widget, step a slider
or move a text input's caret, Enter or Space presses, and Esc goes back to the game. On a pad, Start (Menu) jumps into
the panel, the d-pad or left stick moves the focus, the bottom face button presses and the right one goes back. Type a
name and press Enter to be greeted. F2 (or the top face button) switches between the dark and light themes, F3 (or the
left face button) the scale between 1x and 1.25x, as for a high-DPI screen. Esc quits from the game. `--frames N` quits
after N frames; `--log-stalls` prints any long pause between frames.

How it is built (see the tutorial's UI chapter):

- One `ui.Ui` holds everything. The root is an anchor box; in it a row fills the window: on the left an anchor box
  holding the viewport and the HUD over it, on the right the settings column. The settings are a grid (labels in a
  `Fit` column, controls in a `Fill` column) with a text input, two sliders and three checkboxes (one disabled), then
  rows of buttons (one disabled) and a status label.
- The game is drawn every frame into a render target exactly the size of the viewport's rectangle (it follows the
  scale and the window): a `Surface` handed over with `update_image` when drawing in software, a GPU `Canvas` turned
  into an image with `to_image` and handed over with `set_gpu_image` when drawing on the GPU, so nothing is read back.
- The HUD is an image widget (the ship's icon), labels and a row with a translucent per-widget style, pinned to the
  viewport's corners. The title uses a second font (`register_font`) and a bigger per-widget style; Quit is red.
- Keys and the mouse go to the UI first (`handle_event`); what it does not consume goes on to the actions, which drive
  the game. Gamepads go through the actions too: while a panel widget has the focus, `handle_actions` with a `UiNav`
  moves it and presses widgets; otherwise the same pad drives the ship.
- Results come back as `UiEvent`s from `poll`, read once per frame. Everything is on a fixed 1/60 s step, so the demo
  can be driven without a window (the tests do).
"""
import math
import os
import sys

sys.path.insert(0, os.path.dirname(os.path.abspath(__file__)))
import brightkiln as bk
import demo_common as demo
from brightkiln import actions
from brightkiln import gamepad as gp
from brightkiln import gpu
from brightkiln import ui

W, H = 960, 600
STEP = 1 / 60
WORLD_W, WORLD_H = 400.0, 300.0  # the game's world; it is drawn scaled to fit the viewport
BG, SKY = (12, 14, 22), (16, 20, 38)
SCALES = (1.0, 1.25)

DEFAULTS = """\
axis move_x (deadzone 0.2) = keys left right, keys a d, pad left_x, pads dpad_left dpad_right
axis move_y (deadzone 0.2) = keys up down, keys w s, pad left_y, pads dpad_up dpad_down
button boost = key space, pad south
button menu = key f1, pad start
button theme = key f2, pad north
button scale = key f3, pad west
button quit = key escape
# The panel's navigation for pads (the keyboard navigates through the UI's own keys).
button ui_up = pad dpad_up, pad left_y-
button ui_down = pad dpad_down, pad left_y+
button ui_left = pad dpad_left, pad left_x-
button ui_right = pad dpad_right, pad left_x+
button ui_accept = pad south
button ui_back = pad east
"""
NAV = ui.UiNav("ui_up", "ui_down", "ui_left", "ui_right", "ui_accept", "ui_back")


def ship_icon():
    """The HUD's ship icon, a 24x24 image made with the drawing calls."""
    s = bk.Surface((24, 24))
    bk.draw.polygon(s, (240, 170, 60), [(22, 12), (3, 3), (8, 12), (3, 21)])
    bk.draw.polygon(s, (255, 230, 150), [(18, 12), (9, 8), (11, 12), (9, 16)])
    return s


def light_theme():
    """The default theme recoloured: dark text on pale widgets. Every style is a copy to change and set back."""
    t = ui.Theme()
    ink = (30, 34, 48, 255)
    for name in ("panel", "label", "image", "viewport"):
        st = getattr(t, name)
        for state in (st.normal, st.hovered, st.pressed):
            state.text = ink
        st.disabled.text = (30, 34, 48, 128)
    for name, back in (("button", (226, 230, 240)), ("checkbox", (250, 250, 252)), ("text_input", (255, 255, 255))):
        st = getattr(t, name)
        st.normal = ui.StateColors(back, (150, 160, 190), ink)
        st.hovered = ui.StateColors((236, 240, 250), (90, 110, 170), ink)
        st.pressed = ui.StateColors((200, 206, 222), (90, 110, 170), ink)
        st.disabled = ui.StateColors((236, 236, 240), (210, 212, 220), (150, 154, 168))
    t.slider.normal = ui.StateColors((200, 206, 222), (60, 70, 110), (40, 100, 220))
    t.slider.hovered = ui.StateColors((190, 198, 218), (30, 40, 80), (30, 80, 200))
    t.slider.pressed = t.slider.hovered
    t.focus = (230, 120, 20, 255)
    return t


THEMES = {"dark": ui.Theme(), "light": light_theme()}
PANEL_LOOK = {"dark": ((30, 34, 50), (70, 80, 110)), "light": ((240, 242, 248), (170, 176, 196))}


class Game:
    """Everything but the window: the UI, the actions and the little game. Tests drive it with made-up events, virtual
    pads and `step`."""

    def __init__(self, font_path=demo.FONT_PATH):
        self.ctl = actions.Actions(DEFAULTS)
        self.ui = u = ui.Ui(W, H)
        self.running, self.log, self.clicks = True, [], []
        self.acc, self.ticks, self.score = 0.0, 0, 0
        self.x, self.y, self.face, self.goal, self.boost = WORLD_W / 2, WORLD_H / 2, 0.0, None, 0.0
        self.speed, self.volume, self.trail_on, self.stars_on, self.name = 140.0, 60.0, True, True, ""
        self.trail, self.theme_name, self.spin = [], "dark", 0.0
        self.scene = self.gpu_scene = self.scene_size = None

        # Fonts and images are registered once and named by ids.
        self.second_font = u.register_font(bk.Font(font_path))
        self.scene_img = u.register_image(bk.Surface((1, 1)))  # resized to the viewport when first drawn
        icon = u.register_image(ship_icon())

        main = u.add_row(u.root)
        u.set_size(main, ui.Size.fill(), ui.Size.fill())
        u.set_padding(main, 12)
        u.set_gap(main, 12)

        # Left: the game in a viewport, the HUD pinned over it.
        stage = u.add_anchor_box(main)
        u.set_size(stage, ui.Size.fill(), ui.Size.fill())
        self.view = u.add_viewport(stage, self.scene_img)
        u.set_size(self.view, ui.Size.fill(), ui.Size.fill())
        self.hud = u.add_row(stage)
        u.set_anchor(self.hud, "top_left", (8, 8))
        u.set_padding(self.hud, (8, 4))
        u.set_gap(self.hud, 8)
        u.set_align(self.hud, "center")
        u.add_image(self.hud, icon)
        self.score_label = u.add_label(self.hud, "")
        self.hello = u.add_label(stage, "")
        u.set_anchor(self.hello, "bottom", (0, -10))
        self.hint = u.add_label(stage, "Tab: panel   F2: theme   F3: scale   Esc: quit")
        u.set_anchor(self.hint, "bottom_right", (-8, -8))

        # Right: the settings.
        self.side = side = u.add_column(main)
        u.set_size(side, 330, ui.Size.fill())
        u.set_padding(side, 14)
        u.set_gap(side, 10)
        self.title = u.add_label(side, "Settings")
        u.set_font(self.title, self.second_font)
        form = u.add_grid(side, [ui.FIT, ui.Size.fill()])
        u.set_gap(form, 8)
        u.set_align(form, "center")

        def field(label):
            u.add_label(form, label)

        field("Name")
        self.name_input = u.add_text_input(form, "")
        u.set_max_chars(self.name_input, 16)
        field("Speed")
        self.speed_slider = u.add_slider(form, 60, 300, self.speed)
        u.set_slider_step(self.speed_slider, 20)
        field("Volume")
        self.volume_slider = u.add_slider(form, 0, 100, self.volume)
        u.set_slider_step(self.volume_slider, 5)
        field("Trail")
        self.trail_box = u.add_checkbox(form, "Show the trail", True)
        field("Sky")
        self.stars_box = u.add_checkbox(form, "Twinkling stars", True)
        field("Hard")
        self.hard_box = u.add_checkbox(form, "Hard mode (locked)")
        u.set_enabled(self.hard_box, False)

        looks = u.add_row(side)
        u.set_gap(looks, 8)
        self.theme_btn = u.add_button(looks, "Theme: dark")
        self.scale_btn = u.add_button(looks, "Scale: 1x")
        more = u.add_row(side)
        u.set_gap(more, 8)
        self.reset_btn = u.add_button(more, "Reset")
        self.online_btn = u.add_button(more, "Online play")
        u.set_enabled(self.online_btn, False)
        self.quit_btn = u.add_button(side, "Quit")
        u.set_size(self.quit_btn, ui.Size.fill(), ui.FIT)
        spacer = u.add_column(side)
        u.set_size(spacer, ui.FIT, ui.Size.fill())  # pushes the status to the bottom
        self.status = u.add_label(side, "")
        self.apply_theme()
        self.show_hud()
        self.fit_target()

    def fit_target(self):
        """Keep the registered render target the size of the viewport's rectangle (it follows the scale and the
        window), so the game is drawn pixel for pixel. Returns that size."""
        self.ui.layout()
        _, _, w, h = self.ui.rect(self.view)
        size = (max(w, 1), max(h, 1))
        if size != self.scene_size:
            self.scene_size = size
            self.scene = bk.Surface(size)
            self.gpu_scene = None
            self.ui.update_image(self.scene_img, self.scene)  # the registered image takes the new size
        return size

    def close(self):
        self.ctl.close()
        self.ui.close()

    def say(self, line):
        print(line, flush=True)
        self.log.append(line)
        del self.log[:-4]
        self.ui.set_text(self.status, line[:38])

    # ---- the look

    def apply_theme(self):
        """Set the theme, then the per-widget styles on top of it (they are copies of the theme's, changed)."""
        u, name = self.ui, self.theme_name
        u.theme = THEMES[name]
        back, edge = PANEL_LOOK[name]
        panel = u.style(self.side)
        panel.normal = panel.hovered = panel.pressed = ui.StateColors(back, edge, panel.normal.text)
        panel.border_width = 1
        u.set_style(self.side, panel)
        title = u.style(self.title)
        title.text_px = 26
        title.normal.text = (255, 200, 80, 255) if name == "dark" else (190, 90, 10, 255)
        u.set_style(self.title, title)
        hud = u.style(self.hud)
        hud.normal = ui.StateColors((0, 0, 0, 110), (255, 255, 255, 60), (255, 255, 255, 255))
        hud.border_width = 1
        u.set_style(self.hud, hud)
        for label in (self.score_label, self.hello, self.hint):
            s = u.style(label)
            s.normal.text = (240, 240, 250, 255)
            s.text_px = 15 if label == self.hint else 18
            u.set_style(label, s)
        u.set_font(self.score_label, self.second_font)
        quit_look = u.style(self.quit_btn)
        quit_look.normal = ui.StateColors((150, 40, 40), (210, 90, 90), (255, 240, 240))
        quit_look.hovered = ui.StateColors((185, 55, 55), (240, 130, 130), (255, 255, 255))
        quit_look.pressed = ui.StateColors((110, 30, 30), (240, 130, 130), (255, 255, 255))
        u.set_style(self.quit_btn, quit_look)
        u.set_text(self.theme_btn, f"Theme: {name}")

    def toggle_theme(self):
        self.theme_name = "light" if self.theme_name == "dark" else "dark"
        self.apply_theme()
        self.say(f"theme: {self.theme_name}")

    def toggle_scale(self):
        s = SCALES[(SCALES.index(self.ui.scale) + 1) % len(SCALES)] if self.ui.scale in SCALES else SCALES[0]
        self.ui.scale = s
        self.ui.set_text(self.scale_btn, f"Scale: {s:g}x")
        self.say(f"scale: {s:g}x")

    def reset_settings(self):
        u = self.ui
        self.speed, self.volume, self.trail_on, self.stars_on = 140.0, 60.0, True, True
        u.set_value(self.speed_slider, self.speed)
        u.set_value(self.volume_slider, self.volume)
        u.set_checked(self.trail_box, True)
        u.set_checked(self.stars_box, True)
        self.say("settings reset")  # set_* calls queue no events

    def show_hud(self):
        self.ui.set_text(self.score_label, f"gems {self.score}   speed {self.speed:.0f}   volume {self.volume:.0f}%")
        self.ui.set_text(self.hello, f"Hello, {self.name}!" if self.name else "")

    # ---- input

    def in_panel(self):
        """Whether a panel widget (not the game's viewport) has the focus."""
        f = self.ui.focused
        return f is not None and f != self.view

    def handle(self, e):
        """A window event: to the UI first, then (if the UI did not consume it) to the actions. Returns False to stop."""
        if e.type == bk.QUIT:
            self.say("close requested (the window's close button)")
            self.running = False
            return False
        if e.type == bk.VIDEORESIZE:
            self.ui.viewport = e.size
        used = self.ui.handle_event(e)
        if not used or e.type in (bk.KEYUP, bk.MOUSEBUTTONUP):  # releases always reach the actions
            self.ctl.handle(e)
        if e.type == bk.MOUSEBUTTONDOWN and e.button == 1 and not used:
            p = self.ui.viewport_point(self.view, e.pos)  # where in the render target, in its pixels
            if p is not None:
                self.clicks.append(p)
        return self.running

    def step(self, dt, pads=None):
        """Read this frame's input, then advance by `dt` seconds of real time in whole 1/60 s ticks."""
        for e in pads.update() if pads else ():
            self.ctl.handle(e)
            if e.type in (gp.ADDED, gp.REMOVED):
                self.say(f"{e!r}  {pads.info(e.pad) or ''}")
        self.ctl.update()
        c, u = self.ctl, self.ui
        panel = self.in_panel()
        if panel:
            u.handle_actions(c, NAV)  # pad navigation; the keyboard's came through handle_event
        if c.pressed("menu"):
            if panel:
                u.focus(self.view)
            else:
                u.focus(self.speed_slider)
            self.say("panel" if not panel else "back to the game")
        if c.pressed("theme"):
            self.toggle_theme()
        if c.pressed("scale"):
            self.toggle_scale()
        if c.pressed("quit") and not panel:
            self.say("quit pressed")
            self.running = False
        while (ev := u.poll()) is not None:
            self.on_ui(ev)
        held = (0.0, 0.0, False) if self.in_panel() else (c.value("move_x"), c.value("move_y"), c.down("boost"))
        clicks, self.clicks = self.clicks, []
        self.acc = min(self.acc + dt, 0.25)
        while self.acc >= STEP - 1e-9:
            self.acc -= STEP
            self.tick(held, clicks)
            clicks = []
        self.show_hud()

    def on_ui(self, ev):
        u, w, kind = self.ui, ev.widget, ev.kind
        if kind == "clicked":
            if w == self.theme_btn:
                self.toggle_theme()
            elif w == self.scale_btn:
                self.toggle_scale()
            elif w == self.reset_btn:
                self.reset_settings()
            elif w == self.quit_btn:
                self.say("quit clicked")
                self.running = False
        elif kind == "changed":
            if w == self.speed_slider:
                self.speed = u.value(w)
            elif w == self.volume_slider:
                self.volume = u.value(w)
            elif w == self.trail_box:
                self.trail_on = u.checked(w)
                self.trail.clear()
            elif w == self.stars_box:
                self.stars_on = u.checked(w)
            else:
                return  # text typed: nothing to do until Enter
            self.say(f"{u.kind(w)} changed")
        elif kind == "submitted" and w == self.name_input:
            self.name = u.text(w).strip()
            self.say(f"name: {self.name!r}")
            u.focus(self.view)
        elif kind == "back" and w != self.view:
            u.focus(self.view)  # Esc or the pad's back button: from the panel back to the game
            self.say("back to the game")

    # ---- the game

    def tick(self, held, clicks):
        """One fixed step, reading only `held` (move x, move y, boost) and `clicks` (render target pixels)."""
        self.ticks += 1
        mx, my, boost = held
        if clicks:
            k, ox, oy = self.fit(*self.scene_size)
            px, py = clicks[-1]
            self.goal = ((px - ox) / k, (py - oy) / k)
        if mx or my:
            self.goal = None
        elif self.goal is not None:
            dx, dy = self.goal[0] - self.x, self.goal[1] - self.y
            d = math.sqrt(dx * dx + dy * dy)
            if d < 4:
                self.goal = None
            else:
                mx, my = dx / d, dy / d
        speed = self.speed * (2.2 if boost else 1.0)
        if mx or my:
            self.face = math.degrees(math.atan2(my, mx))
        self.x = min(max(self.x + mx * speed * STEP, 10.0), WORLD_W - 10)
        self.y = min(max(self.y + my * speed * STEP, 10.0), WORLD_H - 10)
        if self.trail_on:
            self.trail.append((self.x, self.y))
            del self.trail[:-30]
        for gx, gy in self.gems():
            if (gx - self.x) ** 2 + (gy - self.y) ** 2 < 18 ** 2:
                self.score += 1
                self.spin += 1.6  # moves the gems along their orbits, so this one jumps away
                break

    def gems(self):
        t = self.ticks * STEP + self.spin
        return [(WORLD_W / 2 + math.cos(t * 0.4 + i * 1.2566) * (60 + 22 * i),
                 WORLD_H / 2 + math.sin(t * 0.4 + i * 1.2566) * (40 + 16 * i)) for i in range(5)]

    @staticmethod
    def fit(w, h):
        """The world's scale and offset inside a w x h render target (letterboxed)."""
        k = min(w / WORLD_W, h / WORLD_H)
        return k, (w - WORLD_W * k) / 2, (h - WORLD_H * k) / 2

    def paint_scene(self, target, w, h):
        """Draw the game on a Surface or a gpu.Canvas of w x h pixels; the calls are the same."""
        k, ox, oy = self.fit(w, h)

        def at(x, y):
            return (int(ox + x * k), int(oy + y * k))

        bk.draw.rect(target, BG, (0, 0, w, h))
        bk.draw.rect(target, SKY, (int(ox), int(oy), int(WORLD_W * k), int(WORLD_H * k)))
        if self.stars_on:
            for i in range(40):
                sx, sy = (i * 97.0) % WORLD_W, (i * 53.0 + i * i * 7.0) % WORLD_H
                glow = 120 + int(100 * (0.5 + 0.5 * math.sin(self.ticks * 0.05 + i)))
                bk.draw.circle(target, (glow, glow, 255), at(sx, sy), max(1, int(k)))
        for i, (tx, ty) in enumerate(self.trail):
            bk.draw.circle(target, (240, 170, 60, 20 + i * 4), at(tx, ty), max(1, int(3 * k)))
        for gx, gy in self.gems():
            cx, cy = at(gx, gy)
            r = max(2, int(8 * k))
            bk.draw.polygon(target, (90, 220, 200), [(cx, cy - r), (cx + r * 3 // 4, cy), (cx, cy + r), (cx - r * 3 // 4, cy)])
        if self.goal is not None:
            bk.draw.circle(target, (255, 255, 255, 120), at(*self.goal), max(2, int(6 * k)), 1)
        a = math.radians(self.face)
        fx, fy = math.cos(a), math.sin(a)
        pts = [(self.x + fx * 14, self.y + fy * 14), (self.x - fx * 9 - fy * 9, self.y - fy * 9 + fx * 9),
               (self.x - fx * 9 + fy * 9, self.y - fy * 9 - fx * 9)]
        bk.draw.polygon(target, (240, 170, 60), [at(px, py) for px, py in pts])

    def draw(self, target):
        """Draw a frame on a Surface (software) or a gpu.Canvas (GPU): the game into its render target, then the UI."""
        u = self.ui
        w, h = self.fit_target()
        bk.draw.rect(target, BG, (0, 0, *target.get_size()))
        if isinstance(target, bk.Surface):
            self.paint_scene(self.scene, w, h)
            u.update_image(self.scene_img, self.scene)  # a copy of the pixels; the viewport shows it
            u.draw(target)
        else:
            ctx = target.context
            if self.gpu_scene is None or self.gpu_scene.context is not ctx:
                self.gpu_scene = gpu.Canvas((w, h), ctx)
            self.paint_scene(self.gpu_scene, w, h)
            u.set_gpu_image(self.scene_img, self.gpu_scene.to_image())  # stays on the GPU
            u.draw_canvas(target)


def main():
    argv = sys.argv[1:]
    opts, use_gpu = demo.Options(argv), "--gpu" in argv
    stats = demo.Stats(opts.log_stalls)
    pads = gp.Gamepads()
    game = Game()
    print(f"actions: {', '.join(game.ctl.names())}", flush=True)
    print(f"widgets: {len(game.ui.children(game.side))} in the panel, focus starts on nothing", flush=True)

    def frame(target):
        game.step(stats.tick(), pads)
        game.draw(target)
        return game.running and (opts.frames is None or stats.frames < opts.frames)

    def loop(events, flip, target, run, fps):
        print("loop:", "polling" if opts.poll else "callbacks (run)", flush=True)
        if opts.poll:
            running, pace = True, (None if use_gpu else bk.Clock())
            while running:
                for e in events():
                    running = game.handle(e) and running
                running = frame(target()) and running
                flip()
                if pace:
                    pace.tick(60)
        else:
            run(frame, game.handle, fps=fps)
        print("main loop finished", flush=True)

    if use_gpu:
        with bk.gpu.Window((W, H), "brightkiln ui (GPU)") as win:
            loop(win.events, win.flip, lambda: win.canvas, win.run, 0 if opts.fps is None else opts.fps)
    else:
        bk.display.set_mode((W, H), "brightkiln ui")
        loop(bk.event.get, bk.display.flip, bk.display.get_surface, bk.display.run, 60 if opts.fps is None else opts.fps)
        bk.display.quit()
    print("window closed", flush=True)
    print(f"ticks: {game.ticks}, gems: {game.score}, theme: {game.theme_name}, scale: {game.ui.scale:g}", flush=True)
    game.close()
    pads.close()
    print(stats.summary())


if __name__ == "__main__":
    main()

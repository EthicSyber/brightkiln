"""UI demo: a settings panel next to a small game shown in a viewport, with a HUD over it, all drawn by brightkiln.ui.

    python3 demos/ui/ui_demo.py              # software window, callback loop
    python3 demos/ui/ui_demo.py --poll       # game-style polling loop instead
    python3 demos/ui/ui_demo.py --gpu        # GPU window (either loop)

Fly the ship with the arrows, WASD, the left stick or the d-pad and boost with Space or the bottom face button; a left
click in the game's viewport sends the ship there (the click passes through the UI to the game). Tab and Shift+Tab move
the keyboard focus through the panel (and the viewport); the arrows then move it to the nearest widget, step a slider
or move a text input's caret, Enter or Space presses, and Esc goes back to the game. On a pad, Start (Menu) jumps into
the panel, the d-pad or left stick moves the focus, the bottom face button presses and the right one goes back. Type a
name and press Enter to be greeted. F4 (or the pad's Back/View button) shows a debug overlay over the game, built in
the immediate style. F2 (or the top face button) switches between the dark and light themes, F3 (or the
left face button) the scale between 1x and 1.25x on top of the screen's own (2x on most high-DPI screens). The light
theme is the text file demos/ui/themes/light.txt: edit it while the demo runs and press F5 to reload it. Esc quits
from the game. `--frames N` quits after N frames; `--log-stalls` prints any long pause between frames; `--out FOLDER`
opens no window: it plays ui_demo.txt, a script of keys, clicks and window sizes, and writes pictures and a log.

How it is built (see the tutorial's UI chapter):

- The window's surface follows its size (`follow=True`) in screen pixels, so it is sharp on a high-DPI screen and
  resizing the window reflows the panel instead of stretching it: `fit_window` gives the UI the surface's size as its
  viewport and the window's scale factor (times the F3 factor) as its scale, once after opening and again on every
  `VIDEORESIZE` (whose `size` is the new surface size and `scale` the window's scale factor).
- The mouse cursor is what the UI asks for (`Ui.cursor`, applied with the window's `set_cursor` every frame): a
  crosshair over the game's viewport (its own `set_widget_cursor`), a text bar over the name input, an arrow elsewhere.
- One `ui.Ui` holds everything. The root is an anchor box; in it a row fills the window: on the left an anchor box
  holding the viewport and the HUD over it, on the right the settings column. The settings are a grid (labels in a
  `Fit` column, controls in a `Fill` column) with a text input, two sliders and three checkboxes (one disabled), then
  rows of buttons (one disabled) and a status label.
- The dark theme is `ui.Theme()`; the light one is read from a theme file with `ui.Theme.load` (a wrong line is
  reported as a `ui.ThemeParseError` with its number, and the old theme kept).
- The game is drawn every frame into a render target exactly the size of the viewport's rectangle (it follows the
  scale and the window): a `Surface` handed over with `update_image` when drawing in software, a GPU `Canvas` turned
  into an image with `to_image` and handed over with `set_gpu_image` when drawing on the GPU, so nothing is read back.
- The HUD is an image widget (the ship's icon), labels and a row with a translucent per-widget style, pinned to the
  viewport's corners. The title uses a second font (`register_font`) and a bigger per-widget style; Quit is red.
- Keys and the mouse go to the UI first (`handle_event`); what it does not consume goes on to the actions, which drive
  the game. Gamepads go through the actions too: while a panel widget has the focus, `handle_actions` with a `UiNav`
  moves it and presses widgets; otherwise the same pad drives the ship.
- The debug overlay (F4) is an immediate-style panel (`ui.imm`): `debug_overlay` describes it as code every frame,
  in call order, from the game's state (a label of live numbers, a checkbox and a slider bound to plain attributes,
  one row per gem with an ``id=``, a button and a cheat-code text input); the helper keeps the same widgets from frame
  to frame and removes the ones not called. Its style is set once, when `im.created` says a widget was just made.
- A right click on the game (or the Menu key, or Shift+F10, with the game focused) opens its context menu: commands
  (`add_command`) shown as menu items, two of them checkable and kept in step with the panel's checkboxes, and Reset
  also on the shortcut Ctrl+R (Cmd+R on a Mac: ``primary+r``). Choosing an item or pressing the shortcut queues a
  ``"command"`` event with the command's id, handled once whichever way it came.
- The Reset button asks first, in a modal dialog (`question_dialog`, Yes and No): while it is open it holds the
  keyboard and the pointer, the game's keys do nothing and the focus comes back when it closes; its answer is a
  ``"dialog_closed"`` event with `ui.ANSWER_YES` or `ui.ANSWER_NO` (Escape). The context menu's Reset and Ctrl+R
  reset at once. The Ship colour button opens a colour dialog (`color_dialog`): a picker in a dialog with OK and
  Cancel; OK's ``"dialog_closed"`` reads the picker's codes (`color_picker_value`) and recolours the ship, and the
  colour joins the picker's recent colours for next time.
- The Backdrop grid (`add_thumbnail_grid`) picks the sky behind the game from 24 backdrops: a `RowSource` names them,
  and the grid asks for the pictures of the ones that show by ``"thumbnail_wanted"`` events, which the demo answers
  one per frame (`set_thumbnail`), as a browser loading files would; until then each shows a placeholder. Clicking a
  backdrop (or moving the cursor to it with the arrows) picks it; its context menu's "Use as backdrop" acts on the
  backdrop under the pointer, as a right press moves the grid's cursor there first.
- Results come back as `UiEvent`s from `poll`, read once per frame. Everything is on a fixed 1/60 s step, so the demo
  can be driven without a window (the tests do).
"""
import math
import os
import sys

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [os.path.join(HERE, "..", "..", "python"), os.path.join(HERE, "..", "common")]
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
# The backdrops: the sky behind the game (the first is the usual one).
BACKDROPS = [SKY] + [(16 + (i * 37) % 70, 20 + (i * 53) % 80, 38 + (i * 29) % 110) for i in range(1, 24)]
SCALES = (1.0, 1.25)
MIN_SIZE = (800, 500)  # the window's smallest size: the panel and the game still fit at the 1.25x factor

DEFAULTS = """\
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
"""
NAV = ui.UiNav("ui_up", "ui_down", "ui_left", "ui_right", "ui_accept", "ui_back")


def ship_icon():
    """The HUD's ship icon, a 24x24 image made with the drawing calls."""
    s = bk.Surface((24, 24))
    bk.draw.polygon(s, (240, 170, 60), [(22, 12), (3, 3), (8, 12), (3, 21)])
    bk.draw.polygon(s, (255, 230, 150), [(18, 12), (9, 8), (11, 12), (9, 16)])
    return s


LIGHT_THEME_PATH = os.path.join(HERE, "themes", "light.txt")
# The dark theme is the default; the light one is a theme file (F5 reloads it, so it can be edited while the demo runs).
THEMES = {"dark": ui.Theme(), "light": ui.Theme.load(LIGHT_THEME_PATH)}
PANEL_LOOK = {"dark": ((30, 34, 50), (70, 80, 110)), "light": ((240, 242, 248), (170, 176, 196))}


class Backdrops(ui.RowSource):
    """The Backdrop grid's items: keys are the backdrops' numbers."""

    def count(self, parent):
        return len(BACKDROPS)

    def row(self, parent, index, row):
        row.cell("Night" if index == 0 else f"Sky {index}")


def backdrop_picture(i):
    """A backdrop's picture for its thumbnail: its sky with a few stars, as the game draws it."""
    s = bk.Surface((80, 60))
    s.fill(BACKDROPS[i])
    for j in range(6):
        bk.draw.circle(s, (200, 200, 255), ((j * 29 + i * 7) % 80, (j * 17 + i * 11) % 60), 1)
    return s


class Game:
    """Everything but the window: the UI, the actions and the little game. Tests drive it with made-up events, virtual
    pads and `step`."""

    draw_every_frame = True  # for a script: a click on the debug overlay is answered until the next draw

    def __init__(self, second_font=None):
        self.ctl = actions.Actions(DEFAULTS)
        self.ui = u = ui.Ui(W, H)
        self.running, self.log, self.said, self.clicks = True, [], [], []
        self.acc, self.ticks, self.score = 0.0, 0, 0
        self.x, self.y, self.face, self.goal, self.boost = WORLD_W / 2, WORLD_H / 2, 0.0, None, 0.0
        self.speed, self.volume, self.trail_on, self.stars_on, self.name = 140.0, 60.0, True, True, ""
        self.trail, self.theme_name, self.spin = [], "dark", 0.0
        self.ship_color, self.color_dialog = (240, 170, 60), None
        self.scene = self.gpu_scene = self.scene_size = None
        self.base_scale, self.factor = 1.0, 1.0  # the window's scale factor, and F3's on top of it
        self.debug_on, self.frozen, self.orbit, self.phase, self.cheat, self.cheats = False, False, 0.4, 0.0, "", 0

        # Fonts and images are registered once and named by ids.
        self.second_font = u.register_font(second_font or bk.Font.builtin())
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
        u.set_widget_cursor(self.view, bk.CURSOR_CROSSHAIR)  # a click there sends the ship
        u.set_size(self.view, ui.Size.fill(), ui.Size.fill())
        self.hud = u.add_row(stage)
        u.set_anchor(self.hud, "top_left", (8, 8))
        u.set_padding(self.hud, (8, 4))
        u.set_gap(self.hud, 8)
        u.set_align(self.hud, "center")
        u.add_image(self.hud, icon)
        self.score_label = u.add_label(self.hud, "")
        self.hello = u.add_label(stage, "")
        u.set_anchor(self.hello, "bottom_left", (8, -10))
        # Two short lines rather than one long one: the stage is never narrower than what it holds.
        self.hint = u.add_column(stage)
        u.set_anchor(self.hint, "bottom_right", (-8, -8))
        u.set_align(self.hint, "end")
        self.hint_lines = [u.add_label(self.hint, "Tab: panel   F2: theme   F3: scale"),
                           u.add_label(self.hint, "F4: debug   F5: reload   Esc: quit")]
        # The debug overlay: an empty column the immediate-style helper fills while it is shown (F4).
        self.debug = u.add_column(stage)
        u.set_anchor(self.debug, "top_right", (-8, 52))  # below the HUD, which it would meet in a small window
        u.set_padding(self.debug, 8)
        u.set_gap(self.debug, 4)
        u.set_visible(self.debug, False)
        self.imm = u.imm(self.debug)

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
        self.color_btn = u.add_button(more, "Ship colour")
        self.online_btn = u.add_button(more, "Online play")
        u.set_enabled(self.online_btn, False)
        self.reset_question = None  # the open "Reset?" dialog, if any
        self.quit_btn = u.add_button(side, "Quit")
        u.set_size(self.quit_btn, ui.Size.fill(), ui.FIT)
        u.add_label(side, "Backdrop")
        # The backdrops fill what is left of the panel (pushing the status to the bottom) and scroll.
        self.backdrops = u.add_thumbnail_grid(side)
        u.set_size(self.backdrops, ui.Size.fill(), ui.Size.fill())
        u.set_thumbnail_size(self.backdrops, 40)
        u.set_selection_mode(self.backdrops, "single")
        u.set_view_source(self.backdrops, Backdrops())
        u.set_selection(self.backdrops, [0])
        self.backdrop, self.thumbs_wanted = 0, []  # the sky's backdrop; thumbnails asked for, not made yet
        self.status = u.add_label(side, "")

        # The game's context menu: commands as menu items, Reset also on a shortcut.
        self.cmd_reset = u.add_command("game.reset")
        self.cmd_trail = u.add_command("game.trail")
        self.cmd_stars = u.add_command("game.stars")
        self.cmd_quit = u.add_command("game.quit")
        for c in (self.cmd_trail, self.cmd_stars):
            u.set_command_check(c, "check")
            u.set_command_checked(c, True)
        u.bind_shortcut(self.cmd_reset, "primary+r")
        self.game_menu = u.add_menu(u.root, "Game")
        u.add_menu_item(self.game_menu, "&Reset settings", self.cmd_reset)
        u.add_menu_item(self.game_menu, "Show the &trail", self.cmd_trail)
        u.add_menu_item(self.game_menu, "Twinkling &stars", self.cmd_stars)
        u.add_menu_separator(self.game_menu)
        u.add_menu_item(self.game_menu, "&Quit", self.cmd_quit)
        u.set_context_menu(self.view, self.game_menu)
        self.cmd_backdrop = u.add_command("game.backdrop")
        self.backdrop_menu = u.add_menu(u.root, "Backdrop")
        u.add_menu_item(self.backdrop_menu, "Use as &backdrop", self.cmd_backdrop)
        u.set_context_menu(self.backdrops, self.backdrop_menu)
        self.apply_theme()
        self.show_hud()
        self.fit_target()

    def fit_window(self, size, scale):
        """Fit the UI to a following surface of `size` pixels on a window with scale factor `scale`: the UI's
        viewport is the surface and its scale the window's (times the F3 factor), so it reflows when the window is
        resized and stays sharp on a high-DPI screen."""
        self.ui.viewport = size
        self.base_scale = scale
        self.ui.scale = scale * self.factor

    def cursor(self):
        """The mouse cursor shape to show now: the one the UI asks for."""
        return self.ui.cursor()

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
        self.said.append(line)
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
        u.set_style(self.debug, hud)
        for label in (self.score_label, self.hello, *self.hint_lines):
            s = u.style(label)
            s.normal.text = (240, 240, 250, 255)
            s.text_px = 15 if label in self.hint_lines else 18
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

    def reload_theme(self, path=None):
        """Read the light theme's file again (F5); a wrong file is reported and the old theme kept."""
        try:
            THEMES["light"] = ui.Theme.load(path or LIGHT_THEME_PATH)
        except (ui.ThemeParseError, OSError) as e:
            self.say(f"light.txt: {e}")
            return False
        self.apply_theme()
        self.say("light theme reloaded")
        return True

    def toggle_scale(self):
        s = SCALES[(SCALES.index(self.factor) + 1) % len(SCALES)] if self.factor in SCALES else SCALES[0]
        self.factor = s
        self.ui.scale = self.base_scale * s
        self.ui.set_text(self.scale_btn, f"Scale: {s:g}x")
        self.say(f"scale: {s:g}x")

    def reset_settings(self):
        u = self.ui
        self.speed, self.volume, self.trail_on, self.stars_on = 140.0, 60.0, True, True
        u.set_value(self.speed_slider, self.speed)
        u.set_value(self.volume_slider, self.volume)
        u.set_checked(self.trail_box, True)
        u.set_checked(self.stars_box, True)
        u.set_command_checked(self.cmd_trail, True)
        u.set_command_checked(self.cmd_stars, True)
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
            self.fit_window(e.size, e.scale or self.base_scale)  # the new surface size, in screen pixels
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
        if c.pressed("menu") and not u.dialogs():  # a dialog keeps the focus inside it
            if panel:
                u.focus(self.view)
            else:
                u.focus(self.speed_slider)
            self.say("panel" if not panel else "back to the game")
        if c.pressed("theme"):
            self.toggle_theme()
        if c.pressed("scale"):
            self.toggle_scale()
        if c.pressed("reload"):
            self.reload_theme()
        if c.pressed("debug"):
            self.toggle_debug()
        if c.pressed("quit") and not panel:
            self.say("quit pressed")
            self.running = False
        while (ev := u.poll()) is not None:
            self.on_ui(ev)
        if self.thumbs_wanted:  # one thumbnail a frame, as a browser loading files would
            key = self.thumbs_wanted.pop(0)
            u.set_thumbnail(self.backdrops, key, backdrop_picture(key))
        held = (0.0, 0.0, False) if self.in_panel() else (c.value("move_x"), c.value("move_y"), c.down("boost"))
        clicks, self.clicks = self.clicks, []
        self.acc = min(self.acc + dt, 0.25)
        while self.acc >= STEP - 1e-9:
            self.acc -= STEP
            self.tick(held, clicks)
            clicks = []
        if self.debug_on:
            self.debug_overlay()  # after input and the ticks, before drawing: it shows this frame's state
        self.show_hud()

    def on_ui(self, ev):
        u, w, kind = self.ui, ev.widget, ev.kind
        if kind == "clicked":
            if w == self.theme_btn:
                self.toggle_theme()
            elif w == self.scale_btn:
                self.toggle_scale()
            elif w == self.color_btn:
                self.color_dialog = u.color_dialog("Ship colour", (*self.ship_color, 255), 8)
            elif w == self.reset_btn:
                self.reset_question = u.question_dialog("Reset", "Put every setting back as it was?", "yes_no")
            elif w == self.quit_btn:
                self.say("quit clicked")
                self.running = False
        elif kind == "thumbnail_wanted":
            self.thumbs_wanted.append(ev.key)
        elif kind == "changed" and w == self.backdrops:
            self.pick_backdrop(u.view_cursor(w))
        elif kind == "changed":
            if w == self.speed_slider:
                self.speed = u.value(w)
            elif w == self.volume_slider:
                self.volume = u.value(w)
            elif w == self.trail_box:
                self.trail_on = u.checked(w)
                u.set_command_checked(self.cmd_trail, self.trail_on)
                self.trail.clear()
            elif w == self.stars_box:
                self.stars_on = u.checked(w)
                u.set_command_checked(self.cmd_stars, self.stars_on)
            else:
                return  # text typed: nothing to do until Enter
            self.say(f"{u.kind(w)} changed")
        elif kind == "submitted" and w == self.name_input:
            self.name = u.text(w).strip()
            self.say(f"name: {demo.quoted(self.name)}")
            u.focus(self.view)
        elif kind == "command":
            self.on_command(ev.command)
        elif kind == "dialog_closed" and w == self.color_dialog:
            if ev.result == 1:
                r, g, b, _ = u.color_picker_value(u.dialog_color_picker(w))
                self.ship_color = (r, g, b)
                self.say(f"ship colour #{r:02x}{g:02x}{b:02x}")
            u.remove(w)  # a colour dialog stays until removed
            self.color_dialog = None
        elif kind == "dialog_closed" and w == self.reset_question:
            self.reset_question = None
            if ev.result == ui.ANSWER_YES:
                self.reset_settings()
            else:
                self.say("reset cancelled")
        elif kind == "back" and w != self.view:
            u.focus(self.view)  # Esc or the pad's back button: from the panel back to the game
            self.say("back to the game")

    def pick_backdrop(self, key):
        """Put backdrop `key` behind the game (and select it in the grid)."""
        if key is not None and key != self.backdrop:
            self.backdrop = key
            self.ui.set_selection(self.backdrops, [key])
            self.say(f"backdrop {key}")

    def on_command(self, cmd):
        """A command from the game's context menu or a shortcut (a checkable one has already flipped)."""
        u = self.ui
        if cmd == self.cmd_backdrop:
            self.pick_backdrop(u.view_cursor(self.backdrops))
        elif cmd == self.cmd_reset:
            self.reset_settings()
        elif cmd == self.cmd_trail:
            self.trail_on = u.command_checked(cmd)
            u.set_checked(self.trail_box, self.trail_on)
            self.trail.clear()
        elif cmd == self.cmd_stars:
            self.stars_on = u.command_checked(cmd)
            u.set_checked(self.stars_box, self.stars_on)
        elif cmd == self.cmd_quit:
            self.running = False
        self.say(f"command {u.command_name(cmd)}")

    # ---- the debug overlay, in the immediate style

    def toggle_debug(self):
        u = self.ui
        self.debug_on = not self.debug_on
        u.set_visible(self.debug, self.debug_on)
        f = u.focused
        while f is not None and f != self.debug:
            f = u.parent(f)
        if f is not None:
            u.focus(self.view)  # the focus was in the overlay
        self.say(f"debug overlay {'on' if self.debug_on else 'off'}")

    def debug_overlay(self):
        """Describe the overlay from the game's state; runs every frame while it is shown (after input, before drawing).
        Each call answers what the user did since the last frame."""
        im, u = self.imm, self.ui
        with im:
            im.label(f"tick {self.ticks}   ship {self.x:.0f}, {self.y:.0f}")
            if im.created:
                self.debug_style(im.last)
            self.frozen = im.checkbox("Freeze the gems", self.frozen)
            if im.created:
                self.debug_style(im.last)
            with im.row():
                im.label("Orbit")
                if im.created:
                    self.debug_style(im.last)
                self.orbit = im.slider(0, 2, self.orbit)
                if im.created:
                    u.set_slider_step(im.last, 0.1)
            for i, (gx, gy) in enumerate(self.gems()):
                with im.row(id=f"gem{i}"):  # one row per gem, kept with its gem
                    im.label(f"gem {i + 1}: {demo.length(gx - self.x, gy - self.y):3.0f} px")
                    if im.created:
                        self.debug_style(im.last)
                    if im.button("Go"):
                        self.goal = (gx, gy)
                        self.say(f"going to gem {i + 1}")
            with im.row():
                self.cheat = im.text_input(self.cheat)
                if im.created:
                    u.set_max_chars(im.last, 12)
                if im.submitted:
                    if self.cheat.strip().lower() == "gems":
                        self.score += 10
                        self.cheats += 1
                        self.say("cheat: +10 gems")
                    self.cheat = ""  # the input follows: it empties on the next frame's call
                if im.button("Teleport home"):
                    self.x, self.y, self.goal = WORLD_W / 2, WORLD_H / 2, None
                    self.say("teleported home")

    def debug_style(self, widget):
        """Light text whatever the theme, as the overlay is dark: a label's, or the checkbox's in every state."""
        s = self.ui.style(widget)
        for state in (s.normal, s.hovered, s.pressed):
            state.text = (240, 240, 250, 255)
            if self.ui.kind(widget) == "checkbox":
                state.background = (40, 44, 60, 255)  # its mark has the text's colour
        s.text_px = 15
        self.ui.set_style(widget, s)

    # ---- the game

    def tick(self, held, clicks):
        """One fixed step, reading only `held` (move x, move y, boost) and `clicks` (render target pixels)."""
        self.ticks += 1
        if not self.frozen:
            self.phase += STEP * self.orbit  # the gems' orbit angle (the overlay's slider sets the speed)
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
        t = self.phase + self.spin * 0.4
        return [(WORLD_W / 2 + math.cos(t + i * 1.2566) * (60 + 22 * i),
                 WORLD_H / 2 + math.sin(t + i * 1.2566) * (40 + 16 * i)) for i in range(5)]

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
        bk.draw.rect(target, BACKDROPS[self.backdrop], (int(ox), int(oy), int(WORLD_W * k), int(WORLD_H * k)))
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
        bk.draw.polygon(target, self.ship_color, [at(px, py) for px, py in pts])

    def state(self):
        """Where everything is, for a script's log."""
        u = self.ui
        goal = "none" if self.goal is None else f"{self.goal[0]:.3f},{self.goal[1]:.3f}"
        on = " ".join(name for name, yes in (("trail", self.trail_on), ("stars", self.stars_on), ("debug", self.debug_on),
                                             ("frozen", self.frozen)) if yes)
        r, g, b = self.ship_color
        return (f"tick {self.ticks}: ship {self.x:.3f},{self.y:.3f} facing {self.face:.2f} to {goal}, gems {self.score} at "
                f"{self.phase:.4f}, speed {self.speed:.1f}, volume {self.volume:.1f}, orbit {self.orbit:.2f}, on [{on}], "
                f"theme {self.theme_name}, scale {self.factor:g} of {self.base_scale:g}, name {demo.quoted(self.name)}, "
                f"backdrop {self.backdrop}, colour #{r:02x}{g:02x}{b:02x}, focus {u.focused or 0}, "
                f"dialogs {len(u.dialogs())}, scene {self.scene_size[0]}x{self.scene_size[1]}, "
                f"running: {'yes' if self.running else 'no'}")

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
    if opts.out:
        golden, game = demo.Golden(opts.out), Game()
        demo.play(golden, demo.read_text(demo.beside(__file__, "ui_demo.txt")), game, (W, H))
        game.close()
        golden.close()
        return
    stats = demo.Stats(opts.log_stalls)
    pads = gp.Gamepads()
    game = Game()
    print(f"actions: {', '.join(game.ctl.names())}", flush=True)
    print(f"widgets: {len(game.ui.children(game.side))} in the panel, focus starts on nothing", flush=True)

    win = None  # the open window (display or a gpu.Window)

    def frame(target):
        game.step(stats.tick(), pads)
        game.said.clear()
        win.set_cursor(game.cursor())  # after input, so it is the cursor for where the pointer is now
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
        with bk.gpu.Window((W, H), "brightkiln ui (GPU)", follow=True, min_size=MIN_SIZE) as win:
            game.fit_window(win.canvas.get_size(), win.get_scale())
            loop(win.events, win.flip, lambda: win.canvas, win.run, 0 if opts.fps is None else opts.fps)
    else:
        bk.display.set_mode((W, H), "brightkiln ui", follow=True, min_size=MIN_SIZE)
        win = bk.display
        game.fit_window(bk.display.get_surface().get_size(), bk.display.get_scale())
        loop(bk.event.get, bk.display.flip, bk.display.get_surface, bk.display.run, 60 if opts.fps is None else opts.fps)
        bk.display.quit()
    print("window closed", flush=True)
    print(f"ticks: {game.ticks}, gems: {game.score}, theme: {game.theme_name}, scale: {game.factor:g}", flush=True)
    game.close()
    pads.close()
    print(stats.summary())


if __name__ == "__main__":
    main()

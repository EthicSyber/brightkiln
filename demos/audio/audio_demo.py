"""Audio demo: a small room full of sound. Move a ball around, jump, pick up coins and bump into the walls; play
drum pads from the keyboard; music streams in the background.

    python3 demos/audio/audio_demo.py                 # software window, callback loop
    python3 demos/audio/audio_demo.py --poll          # game-style polling loop instead
    python3 demos/audio/audio_demo.py --gpu           # GPU window (either loop)
    python3 demos/audio/audio_demo.py --silent        # no sound card: everything runs, nothing is heard

Move the ball with the arrows, WASD, the left stick or the d-pad. Space (or the bottom face button) jumps. Coins ring
when you touch them and walls thud when you hit them, from the side of the room they are on. H turns on a hum that
follows the ball (left and right in the speakers, higher when the ball is higher, louder when it is fast). M fades the
music out, or starts it again; P pauses and resumes it. U puts the music under water (a low-pass filter on the music
bus) and E adds an echo to the sound effects (a delay on the effects bus). = and - (or the shoulder buttons) change the
master volume. 1 to 4 play the soundboard's pads: a kick, a snare, a hi-hat and a drone that sounds while its key is
held. Esc quits. `--frames N` quits after N frames; `--log-stalls` prints any long pause between frames; `--dir D`
writes the music file to D (a temporary folder by default); `--out FOLDER` opens no window and no sound card: it plays
audio_demo.txt, a script of keys, and writes pictures, a log, the music and everything that would have been heard
(heard.wav).

How it is built:
- `audio.AudioOutput.default()` opens the sound card; with `--silent`, or when there is no sound card, the demo uses
  `AudioOutput.silent()` instead, which runs the same mixer in real time and throws the sound away. Everything the
  game does goes through the output's `mixer`.
- Every sound is made at the start with `audio.tone`, `audio.sweep` and `audio.noise`, shaped with `envelope`, and
  loaded once with `mixer.load`. Playing a sound is then one `mixer.play` call with a volume and a pan.
- The music is made the same way, written to a WAV file and played with `mixer.play_stream(audio.AudioStream(path),
  loops=0)`: it is read a piece at a time while it plays and loops until stopped. M stops it with a one-second fade
  (`mixer.stop(voice, fade=...)`, in frames); the mixer then reports the voice ``"finished"`` (`mixer.events()`). A
  stream plays once, so starting the music again opens the file again (with a `fade_in`). The demo reads the stream
  with ``reading="manual"`` and calls `pump()` every tick, so tests that render the mixer by hand hear exactly the
  same thing every time; the default, a reader thread, needs no pumping.
- Three buses play into the master: ``music``, ``sfx`` and ``pads``. The under-water filter and the echo are effects
  on a bus, added once and switched with `mixer.set_bypassed`.
- The hum is one looping voice whose pan, pitch and volume change every tick (`set_pan`, `set_pitch`,
  `set_volume`): a playing voice can be changed at any time.
- The pads are an `audio.Soundboard` on the same mixer: each `audio.Pad` has a key, a mode (``"one-shot"`` or
  ``"hold"``), a volume and a bus. The demo hands it the key codes it read (`press_key`, `release_key`); the hi-hat
  and the kick share a choke group, so a kick cuts a ringing hi-hat short.

The game runs on a fixed 1/60 s step, driven by input actions. It never renders sound itself, so tests can give it a
plain `audio.Mixer`, step it, and render the mixer by hand to hear what it did; `--out` does just that.
"""
import os
import shutil
import sys
import tempfile

HERE = os.path.dirname(os.path.abspath(__file__))
sys.path[:0] = [os.path.join(HERE, "..", "..", "python"), os.path.join(HERE, "..", "common")]

import brightkiln as bk
import demo_common as demo
from brightkiln import actions
from brightkiln import audio
from brightkiln import gamepad as gp

W, H, HUD = 800, 520, 40
FIELD = (20, HUD + 20, 520, H - HUD - 80)  # x, y, w, h of the room the ball moves in
PANEL_X = 560
STEP = 1 / 60
RATE = 48000
TICK_FRAMES = RATE // 60  # the sound of one tick
BALL_R, SPEED, JUMP_TICKS = 16, 240.0, 30
COIN_R = 10
COINS = [(120, 140), (430, 120), (300, 300), (90, 340), (470, 360), (250, 200), (60, 160), (400, 250)]
MUSIC_FADE = 1.0  # seconds
BG, ROOM, WALL, TEXT, DIM, GOLD, BALL = (12, 12, 20), (26, 28, 44), (90, 90, 130), (235, 235, 245), (150, 160, 190), \
    (255, 220, 90), (240, 170, 60)
DEFAULTS = """\
axis move_x (deadzone 0.2) = keys left right, keys a d, pad left_x, pads dpad_left dpad_right
axis move_y (deadzone 0.2) = keys up down, keys w s, pad left_y, pads dpad_up dpad_down
button jump = key space, pad south
button music = key m, pad north
button pause = key p, pad start
button underwater = key u, pad west
button echo = key e, pad east
button hum = key h
button louder = key equals, key kp_plus, pad right_shoulder
button quieter = key minus, key kp_minus, pad left_shoulder
button quit = key escape
"""
PAD_KEYS = (bk.K_1, bk.K_2, bk.K_3, bk.K_4)


def make_sounds():
    """The sound effects, made from nothing: name -> AudioBuffer (48 kHz, mono)."""
    jump = audio.sweep(220, 880, 0.18, wave="square", amplitude=0.25).envelope(0.005, 0.05, 0.6, 0.08)
    coin = audio.tone(audio.note_frequency("B5"), 0.07, wave="square", amplitude=0.2)
    coin.append(audio.tone(audio.note_frequency("E6"), 0.25, wave="square", amplitude=0.2).envelope(0.0, 0.05, 0.5, 0.2))
    bump = audio.noise(0.12, "brown", amplitude=0.9, seed=7).envelope(0.002, 0.04, 0.3, 0.06)
    hum = audio.tone(110, 1.0, wave="saw", amplitude=0.25)  # loops seamlessly: 110 whole cycles
    return {"jump": jump, "coin": coin, "bump": bump, "hum": hum}


def make_pads():
    """The soundboard's sounds: (Pad, AudioBuffer) pairs."""
    kick = audio.sweep(140, 45, 0.3, amplitude=0.9).envelope(0.001, 0.25, 0.0, 0.05)
    snare = audio.noise(0.2, "white", amplitude=0.5, seed=3).envelope(0.001, 0.12, 0.0, 0.08)
    snare.mix_in(audio.tone(190, 0.12, amplitude=0.4).envelope(0.001, 0.1, 0.0, 0.02))
    hat = audio.noise(0.4, "white", amplitude=0.3, seed=5).envelope(0.001, 0.35, 0.0, 0.05)
    drone = audio.tone(audio.note_frequency("D3"), 2.0, wave="triangle", amplitude=0.3)
    drone.mix_in(audio.tone(audio.note_frequency("A3"), 2.0, wave="triangle", amplitude=0.2))
    return [
        (audio.Pad("kick", key=bk.K_1, bus="pads", choke_group=1), kick),
        (audio.Pad("snare", key=bk.K_2, bus="pads", volume=0.8), snare),
        (audio.Pad("hat", key=bk.K_3, bus="pads", volume=0.7, choke_group=1), hat),
        (audio.Pad("drone", key=bk.K_4, bus="pads", mode="hold", fade_out_ms=300), drone),
    ]


def make_music(path, seconds=4.0):
    """Writes a four-second loop (a bass line and an arpeggio, 120 beats a minute) to `path` as a stereo WAV."""
    song = audio.AudioBuffer(RATE, 1, int(seconds * RATE))
    bars = [("A2", "A3 C4 E4"), ("F2", "F3 A3 C4"), ("C3", "G3 C4 E4"), ("G2", "G3 B3 D4")]
    for i, (bass, chord) in enumerate(bars):
        at = i * RATE  # one chord a second
        song.mix_in(audio.tone(audio.note_frequency(bass), 0.9, wave="triangle", amplitude=0.5)
                    .envelope(0.01, 0.2, 0.6, 0.2), at)
        notes = chord.split()
        for k in range(8):  # eighth notes up and down the chord
            note = notes[[0, 1, 2, 1, 0, 1, 2, 1][k]]
            song.mix_in(audio.tone(audio.note_frequency(note), 0.12, wave="square", amplitude=0.12)
                        .envelope(0.002, 0.05, 0.4, 0.05), at + k * RATE // 8)
    song = song.slice(0, int(seconds * RATE))  # the last notes' tails would make it longer than a loop
    song.normalize(0.7)
    song.to_channels(2).save_wav(path)


class Game:
    """Everything but the window and the sound card: the room, the ball and what it sounds like. `mixer` is the
    output's mixer, or (in tests) a plain `audio.Mixer` that the test renders by hand."""

    def __init__(self, mixer, folder):
        self.mixer = mixer
        self.heard = None  # in a run without a sound card: what was heard so far, rendered tick by tick
        self.font = bk.Font.builtin()
        self.rate = mixer.sample_rate
        self.music_path = os.path.join(folder, "music.wav")
        if not os.path.exists(self.music_path):
            make_music(self.music_path)
        self.ctl = actions.Actions(DEFAULTS)
        self.sfx_bus = mixer.add_bus("sfx")
        self.music_bus = mixer.add_bus("music")
        self.pads_bus = mixer.add_bus("pads")
        mixer.set_bus_volume(self.music_bus, 0.6)
        mixer.set_limiter(True, ceiling=0.95)
        self.underwater = mixer.add_effect(audio.Filter("low_pass", 500), bus=self.music_bus)
        self.echo = mixer.add_effect(audio.Delay(time_secs=0.25, feedback=0.4, mix=0.35), bus=self.sfx_bus)
        mixer.set_bypassed(self.underwater)
        mixer.set_bypassed(self.echo)
        self.sounds = {name: mixer.load(buf) for name, buf in make_sounds().items()}
        self.board = audio.Soundboard(mixer, "drums")
        for pad, sound in make_pads():
            self.board.add_pad(pad, sound)
        self.running, self.log, self.said, self.keys = True, [], [], []
        self.acc, self.ticks = 0.0, 0
        self.x, self.y = FIELD[0] + FIELD[2] / 2, FIELD[1] + FIELD[3] / 2
        self.vx = self.vy = 0.0
        self.jump_left, self.against = 0, set()
        self.coin, self.coins, self.jumps, self.bumps = 0, 0, 0, 0
        self.master = 1.0
        self.hum = None
        self.stream = self.music = None
        self.paused = False
        self.start_music(fade=0)

    def close(self):
        self.mixer.stop_all()
        for o in (self.board, self.ctl):
            o.close()
        if self.stream is not None:
            self.stream.close()

    def say(self, line):
        print(line, flush=True)
        self.log.append(line)
        del self.log[:-3]
        self.said.append(line)

    # -- sound
    def pan(self):
        """Where the ball is, from -1 (left speaker) to 1 (right speaker)."""
        return max(-0.9, min(0.9, (self.x - FIELD[0]) / FIELD[2] * 2 - 1))

    def play(self, name, volume=1.0, pan=None):
        return self.mixer.play(self.sounds[name], volume=volume, pan=self.pan() if pan is None else pan,
                               bus=self.sfx_bus)

    def start_music(self, fade):
        self.stream = audio.AudioStream(self.music_path)  # a stream plays once: open it again each time
        self.music = self.mixer.play_stream(self.stream, loops=0, bus=self.music_bus, fade_in=int(fade * self.rate),
                                            reading="manual")
        self.paused = False

    def music_state(self):
        if self.music is None:
            return "stopped"
        return "paused" if self.paused else "playing"

    # -- input and time
    def handle(self, e):
        if e.type == bk.QUIT:
            self.running = False
        elif e.type in (bk.KEYDOWN, bk.KEYUP) and e.key in PAD_KEYS and not getattr(e, "repeat", False):
            self.keys.append((e.type == bk.KEYDOWN, e.key))  # for the soundboard, in the next tick
        self.ctl.handle(e)
        return self.running

    def step(self, dt, pads=None):
        """Advances by `dt` seconds of real time in whole 1/60 s ticks."""
        for e in pads.update() if pads else ():
            self.ctl.handle(e)
        self.ctl.update()
        c = self.ctl
        if c.pressed("quit"):
            self.running = False
        edges = {n for n in ("jump", "music", "pause", "underwater", "echo", "hum", "louder", "quieter")
                 if c.pressed(n)}
        self.acc = min(self.acc + dt, 0.25)
        while self.acc >= STEP - 1e-9:
            self.acc -= STEP
            self.tick(c.value("move_x"), c.value("move_y"), edges)
            edges = set()  # a press counts once, in the first tick

    def tick(self, mx, my, edges):
        self.ticks += 1
        m = self.mixer
        for down, key in self.keys:
            if down:
                self.board.press_key(key)
            else:
                self.board.release_key(key)
        self.keys = []
        for kind, voice in m.events():
            if kind == "finished" and voice == self.music:
                self.music = None
                self.stream.close()
                self.stream = None
                self.say("the music has faded out")
        if "music" in edges:
            if self.music is None:
                self.start_music(fade=0.5)
                self.say("music: playing")
            else:
                m.stop(self.music, fade=int(MUSIC_FADE * self.rate))
                self.say("music: fading out")
        if "pause" in edges and self.music is not None:
            self.paused = not self.paused
            (m.pause if self.paused else m.resume)(self.music)
            self.say(f"music: {self.music_state()}")
        if "underwater" in edges:
            m.set_bypassed(self.underwater, not m.is_bypassed(self.underwater))
            self.say(f"under water: {'on' if not m.is_bypassed(self.underwater) else 'off'}")
        if "echo" in edges:
            m.set_bypassed(self.echo, not m.is_bypassed(self.echo))
            self.say(f"echo: {'on' if not m.is_bypassed(self.echo) else 'off'}")
        if edges & {"louder", "quieter"}:
            self.master = max(0, min(15, demo.half_up(self.master * 10) + (1 if "louder" in edges else -1))) / 10
            m.set_master_volume(self.master)
            self.say(f"master volume: {self.master:.1f}")
        if "hum" in edges:
            if self.hum is None:
                self.hum = m.play(self.sounds["hum"], volume=0.0, loops=0, bus=self.sfx_bus, pan=self.pan())
                self.say("hum: on")
            else:
                m.stop(self.hum, fade=self.rate // 10)
                self.hum = None
                self.say("hum: off")
        self.move(mx, my, "jump" in edges)
        if self.hum is not None:  # a playing voice can be changed at any time
            speed = demo.length(self.vx, self.vy)
            m.set_pan(self.hum, self.pan())
            m.set_pitch(self.hum, 0.75 + 0.75 * (1 - (self.y - FIELD[1]) / FIELD[3]))
            m.set_volume(self.hum, 0.15 + 0.6 * min(speed / SPEED, 1.0))
        if self.stream is not None:
            self.stream.pump()  # with reading="thread" (the default) a reader thread does this
        if self.heard is not None:
            self.heard.append(m.render(TICK_FRAMES))

    def move(self, mx, my, jump):
        self.vx, self.vy = mx * SPEED, my * SPEED
        self.x += self.vx * STEP
        self.y += self.vy * STEP
        x0, y0, w, h = FIELD
        hit = set()
        for side, inside in (("left", self.x >= x0 + BALL_R), ("right", self.x <= x0 + w - BALL_R),
                             ("top", self.y >= y0 + BALL_R), ("bottom", self.y <= y0 + h - BALL_R)):
            if not inside:
                hit.add(side)
        self.x = max(x0 + BALL_R, min(x0 + w - BALL_R, self.x))
        self.y = max(y0 + BALL_R, min(y0 + h - BALL_R, self.y))
        for _ in sorted(hit - self.against):  # a thud when a wall is first touched, not while pushing on it
            self.bumps += 1
            self.play("bump", volume=0.8)
        self.against = hit
        if jump and self.jump_left == 0:
            self.jump_left = JUMP_TICKS
            self.jumps += 1
            self.play("jump", volume=0.7)
        self.jump_left = max(0, self.jump_left - 1)
        cx, cy = COINS[self.coin % len(COINS)]
        cx, cy = cx + x0, cy + y0
        if (self.x - cx) ** 2 + (self.y - cy) ** 2 <= (BALL_R + COIN_R) ** 2:
            self.coins += 1
            self.coin += 1
            self.play("coin", volume=0.6, pan=max(-0.9, min(0.9, (cx - x0) / w * 2 - 1)))

    def lift(self):
        """How high the ball is drawn while it jumps, in pixels."""
        t = self.jump_left / JUMP_TICKS
        return int(40 * 4 * t * (1 - t))

    def state(self):
        """Where everything is, for a script's log."""
        m = self.mixer
        at = f" at {m.position(self.music):.3f}" if self.music is not None else ""
        lit = [self.board.pad(i).name for i in range(len(self.board)) if self.board.is_active(i)]

        def on(yes):
            return "on" if yes else "off"

        return (f"tick {self.ticks}: ball {self.x:.3f}, {self.y:.3f}, pan {self.pan():.3f}, lift {self.lift()}, coins "
                f"{self.coins}, jumps {self.jumps}, bumps {self.bumps}, music {self.music_state()}{at}, under water "
                f"{on(not m.is_bypassed(self.underwater))}, echo {on(not m.is_bypassed(self.echo))}, hum "
                f"{on(self.hum is not None)}, volume {self.master:.1f}, voices {m.voice_count}, pads "
                f"{' '.join(lit) or 'none'}, running: {'yes' if self.running else 'no'}")

    # -- drawing
    def draw(self, target, font=None):
        font = font or self.font
        target.fill(BG)
        x0, y0, w, h = FIELD
        bk.draw.rect(target, ROOM, FIELD)
        for side in ("left", "right", "top", "bottom"):
            wall = {"left": (x0 - 4, y0, 4, h), "right": (x0 + w, y0, 4, h), "top": (x0, y0 - 4, w, 4),
                    "bottom": (x0, y0 + h, w, 4)}[side]
            bk.draw.rect(target, GOLD if side in self.against else WALL, wall)
        cx, cy = COINS[self.coin % len(COINS)]
        bk.draw.circle(target, GOLD, (cx + x0, cy + y0), COIN_R)
        bk.draw.circle(target, (120, 90, 20), (cx + x0, cy + y0), COIN_R, 2)
        lift = self.lift()
        bk.draw.circle(target, (8, 8, 12), (int(self.x), int(self.y) + 4), BALL_R - 4)  # the shadow
        bk.draw.circle(target, BALL, (int(self.x), int(self.y) - lift), BALL_R)
        if self.hum is not None:
            bk.draw.circle(target, (255, 255, 255), (int(self.x), int(self.y) - lift), BALL_R + 5, 1)
        font.draw(target, "move: arrows  jump: space  M music  P pause  U water  E echo  H hum  -/= volume  1-4 pads",
                  (10, 12), 14, DIM)
        self.draw_panel(target, font)
        for i, line in enumerate(self.log):
            font.draw(target, line, (x0, H - 20 - 18 * (len(self.log) - 1 - i)), 14, TEXT)

    def draw_panel(self, target, font):
        m, x, y = self.mixer, PANEL_X, HUD + 20
        font.draw(target, "buses", (x, y), 16, TEXT)
        y += 24
        for bus in (audio.MASTER, self.music_bus, self.sfx_bus, self.pads_bus):
            info = m.bus_info(bus)
            vol = self.master if bus == audio.MASTER else info["volume"]
            font.draw(target, info["name"], (x, y), 14, DIM)
            bk.draw.rect(target, (40, 44, 66), (x + 64, y + 2, 150, 12))
            bk.draw.rect(target, (90, 200, 140), (x + 64, y + 2, int(100 * min(vol, 1.5)), 12))
            y += 20
        y += 8
        music = self.music_state()
        if self.music is not None:
            music += f" at {m.position(self.music) / self.rate:.1f} s"
        rows = [
            f"music: {music}",
            f"under water: {'off' if m.is_bypassed(self.underwater) else 'on'}",
            f"echo: {'off' if m.is_bypassed(self.echo) else 'on'}",
            f"hum: {'on' if self.hum is not None else 'off'}",
            f"voices: {m.voice_count}",
            f"coins: {self.coins}  jumps: {self.jumps}",
        ]
        for row in rows:
            font.draw(target, row, (x, y), 14, TEXT)
            y += 20
        y += 8
        font.draw(target, "pads", (x, y), 16, TEXT)
        y += 24
        for i in range(len(self.board)):
            lit = self.board.is_active(i)
            box = (x + i * 54, y, 48, 48)
            bk.draw.rect(target, GOLD if lit else (40, 44, 66), box)
            bk.draw.rect(target, WALL, box, 1)
            font.draw(target, str(i + 1), (box[0] + 4, box[1] + 2), 14, BG if lit else DIM)
            font.draw(target, self.board.pad(i).name, (box[0] + 4, box[1] + 28), 12, BG if lit else TEXT)


def open_output(silent):
    """The sound card, or a silent output where there is none (or with --silent)."""
    if not silent:
        try:
            return audio.AudioOutput.default(), "default"
        except bk.BrightkilnError as e:
            print(f"no sound card ({e}); playing silently", flush=True)
    return audio.AudioOutput.silent(RATE, 2), "silent"


def main():
    argv = sys.argv[1:]
    opts, use_gpu = demo.Options(argv), "--gpu" in argv
    if opts.out:
        golden = demo.Golden(opts.out)
        with audio.Mixer(RATE, 2) as mixer:
            game = Game(mixer, opts.out)
            game.heard = audio.AudioBuffer(RATE, 2, 0)
            demo.play(golden, demo.read_text(demo.beside(__file__, "audio_demo.txt")), game, (W, H))
            game.heard.save_wav(golden.path("heard.wav"))
            game.close()
        golden.close()
        return
    folder = argv[argv.index("--dir") + 1] if "--dir" in argv else tempfile.mkdtemp(prefix="bk_audio_demo_")
    own_folder = "--dir" not in argv
    os.makedirs(folder, exist_ok=True)
    font = bk.Font.builtin()
    stats = demo.Stats(opts.log_stalls)
    pads = gp.Gamepads()
    speakers, kind = open_output("--silent" in argv)
    print(f"audio: {kind} output at {speakers.sample_rate} Hz, {speakers.channels} channels", flush=True)
    game = Game(speakers.mixer, folder)
    print(f"actions: {', '.join(game.ctl.names())}", flush=True)
    print("pads: " + ", ".join(f"{game.board.pad(i).name} ({i + 1})" for i in range(len(game.board))), flush=True)

    def frame(target):
        game.step(stats.tick(), pads)
        game.said.clear()
        game.draw(target, font)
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
        with bk.gpu.Window((W, H), "brightkiln audio (GPU)") as win:
            loop(win.events, win.flip, lambda: win.canvas, win.run, 0 if opts.fps is None else opts.fps)
    else:
        bk.display.set_mode((W, H), "brightkiln audio")
        loop(bk.event.get, bk.display.flip, bk.display.get_surface, bk.display.run, 60 if opts.fps is None else opts.fps)
        bk.display.quit()
    print("window closed", flush=True)
    print(f"music: {game.music_state()}, coins: {game.coins}, jumps: {game.jumps}, ticks: {game.ticks}", flush=True)
    game.close()
    speakers.close()
    pads.close()
    if own_folder:
        shutil.rmtree(folder, ignore_errors=True)
    print(stats.summary())


if __name__ == "__main__":
    main()

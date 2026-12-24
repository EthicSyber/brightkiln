//! Audio demo: a small room full of sound. Move a ball around, jump, pick up coins and bump into the walls; play drum pads
//! from the keyboard; music streams in the background.
//!
//!     cargo run --release --example audio_demo                          # software window, callback loop
//!     cargo run --release --example audio_demo -- --poll                # game-style polling loop instead
//!     cargo run --release --features gpu --example audio_demo -- --gpu  # GPU window (either loop)
//!     cargo run --release --example audio_demo -- --silent              # no sound card: everything runs, nothing is heard
//!
//! Move the ball with the arrows, WASD, the left stick or the d-pad. Space (or the bottom face button) jumps. Coins ring
//! when you touch them and walls thud when you hit them, from the side of the room they are on. H turns on a hum that
//! follows the ball (left and right in the speakers, higher when the ball is higher, louder when it is fast). M fades the
//! music out, or starts it again; P pauses and resumes it. U puts the music under water (a low-pass filter on the music
//! bus) and E adds an echo to the sound effects (a delay on the effects bus). = and - (or the shoulder buttons) change the
//! master volume. 1 to 4 play the soundboard's pads: a kick, a snare, a hi-hat and a drone that sounds while its key is
//! held. Esc quits. `--frames N` quits after N frames; `--log-stalls` prints any long pause between frames; `--dir D`
//! writes the music file to D (a temporary folder by default); `--out FOLDER` opens no window and no sound card: it plays
//! audio_demo.txt, a script of keys, and writes pictures, a log, the music and everything that would have been heard
//! (heard.wav).
//!
//! How it is built:
//!
//! - [`AudioOutput::start_default`] opens the sound card; with `--silent`, or when there is no sound card, the demo uses
//!   [`AudioOutput::start_silent`] instead, which runs the same mixer in real time and throws the sound away. Everything
//!   the game does goes through the output's mixer (`with_mixer` locks it for a moment).
//! - Every sound is made at the start with `tone`, `sweep` and `noise`, shaped with an [`Adsr`], and loaded once with
//!   `Mixer::load`. Playing a sound is then one `Mixer::play` call with a volume and a pan.
//! - The music is made the same way, written to a WAV file and played with `play_stream`: it is read a piece at a time
//!   while it plays and loops until stopped. M stops it with a one-second fade (`Mixer::stop`, in frames); the mixer then
//!   reports the voice finished (`Mixer::take_events`). A stream plays once, so starting the music again opens the file
//!   again (with a fade in). The demo reads the stream with [`StreamReading::Manual`] and calls `pump` every tick, so runs
//!   that render the mixer by hand hear exactly the same thing every time; the default, a reader thread, needs no pumping.
//! - Three buses play into the master: "music", "sfx" and "pads". The under-water filter and the echo are effects on a
//!   bus, added once and switched with `Mixer::set_effect_bypassed`.
//! - The hum is one looping voice whose pan, pitch and volume change every tick (`set_pan`, `set_pitch`, `set_volume`): a
//!   playing voice can be changed at any time.
//! - The pads are a [`Soundboard`] on the same mixer: each [`PadSpec`] has a key, a mode (one-shot or hold), a volume and a
//!   bus. The demo hands it the key codes it read (`press_key`, `release_key`); the hi-hat and the kick share a choke
//!   group, so a kick cuts a ringing hi-hat short.
//!
//! The game runs on a fixed 1/60 s step, driven by input actions. It never renders sound itself, so a program can give it a
//! plain [`Mixer`], step it, and render the mixer by hand to hear what it did; `--out` does just that.

#[path = "../common/demo_common.rs"]
mod demo_common;

use brightkiln::actions::Actions;
use brightkiln::audio::effects::{Delay, EffectId, Filter};
use brightkiln::audio::mixer::{BusId, EffectTarget, Loop, Mixer, MixerEvent, PlayOptions, SoundId, VoiceId};
use brightkiln::audio::output::AudioOutput;
use brightkiln::audio::soundboard::{PadMode, PadSpec, Soundboard};
use brightkiln::audio::stream::{StreamDecoder, StreamHandle, StreamOptions, StreamReading};
use brightkiln::audio::synth::{noise, note_frequency, sweep, tone, Adsr, NoiseKind, SweepCurve, Waveform};
use brightkiln::audio::wav::{encode_wav, WavFormat};
use brightkiln::audio::AudioBuffer;
use brightkiln::gamepad::Gamepads;
use brightkiln::{Color, Font, InputEvent, WindowOptions, BK_EV_KEYDOWN, BK_EV_KEYUP, BK_EV_QUIT};
use demo_common::{beside, finish, half_up, length, play, rect, rgb, run_game, Golden, Lines, Options, Result, Target};
use std::path::{Path, PathBuf};

const W: i32 = 800;
const H: i32 = 520;
const HUD: i32 = 40;
/// The room the ball moves in: x, y, width and height.
const FIELD: (i32, i32, i32, i32) = (20, HUD + 20, 520, H - HUD - 80);
const PANEL_X: i32 = 560;
const STEP: f64 = 1.0 / 60.0;
const RATE: u32 = 48000;
/// The sound of one tick.
const TICK_FRAMES: usize = RATE as usize / 60;
const BALL_R: i32 = 16;
const SPEED: f64 = 240.0;
const JUMP_TICKS: i32 = 30;
const COIN_R: i32 = 10;
const COINS: [(i32, i32); 8] =
    [(120, 140), (430, 120), (300, 300), (90, 340), (470, 360), (250, 200), (60, 160), (400, 250)];
/// Seconds.
const MUSIC_FADE: f64 = 1.0;
const BG: Color = rgb(12, 12, 20);
const ROOM: Color = rgb(26, 28, 44);
const WALL: Color = rgb(90, 90, 130);
const TEXT: Color = rgb(235, 235, 245);
const DIM: Color = rgb(150, 160, 190);
const GOLD: Color = rgb(255, 220, 90);
const BALL: Color = rgb(240, 170, 60);
const DARK: Color = rgb(40, 44, 66);
/// The walls, in the order `Game::against` holds them.
const LEFT: usize = 0;
const RIGHT: usize = 1;
const TOP: usize = 2;
const BOTTOM: usize = 3;

const DEFAULTS: &str = "\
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
";
/// The keys 1 to 4 (a printing key's code is its character).
const PAD_KEYS: [u32; 4] = [b'1' as u32, b'2' as u32, b'3' as u32, b'4' as u32];

// ---- the sounds, made from nothing

fn shape(mut sound: AudioBuffer, attack: f64, decay: f64, sustain: f32, release: f64) -> Result<AudioBuffer> {
    Adsr { attack, decay, sustain, release }.apply(&mut sound)?;
    Ok(sound)
}

/// A note by its name, for so many seconds.
fn note(name: &str, secs: f64, wave: Waveform, amplitude: f32) -> Result<AudioBuffer> {
    Ok(tone(wave, note_frequency(name)?, secs, RATE, amplitude)?)
}

/// The sound effects, loaded.
struct Sounds {
    jump: SoundId,
    coin: SoundId,
    bump: SoundId,
    hum: SoundId,
}

fn make_sounds(mixer: &mut Mixer) -> Result<Sounds> {
    let jump = sweep(Waveform::Square, 220.0, 880.0, 0.18, RATE, 0.25, SweepCurve::Exponential)?;
    let mut coin = note("B5", 0.07, Waveform::Square, 0.2)?;
    coin.append(&shape(note("E6", 0.25, Waveform::Square, 0.2)?, 0.0, 0.05, 0.5, 0.2)?)?;
    let bump = noise(NoiseKind::Brown, 0.12, RATE, 0.9, 7)?;
    let hum = tone(Waveform::Saw, 110.0, 1.0, RATE, 0.25)?; // loops seamlessly: 110 whole cycles
    Ok(Sounds {
        jump: mixer.load(&shape(jump, 0.005, 0.05, 0.6, 0.08)?)?,
        coin: mixer.load(&coin)?,
        bump: mixer.load(&shape(bump, 0.002, 0.04, 0.3, 0.06)?)?,
        hum: mixer.load(&hum)?,
    })
}

/// The soundboard's pads and their sounds.
fn make_pads() -> Result<Vec<(PadSpec, AudioBuffer)>> {
    let kick = sweep(Waveform::Sine, 140.0, 45.0, 0.3, RATE, 0.9, SweepCurve::Exponential)?;
    let mut snare = shape(noise(NoiseKind::White, 0.2, RATE, 0.5, 3)?, 0.001, 0.12, 0.0, 0.08)?;
    snare.mix_in(&shape(tone(Waveform::Sine, 190.0, 0.12, RATE, 0.4)?, 0.001, 0.1, 0.0, 0.02)?, 0, 1.0)?;
    let hat = noise(NoiseKind::White, 0.4, RATE, 0.3, 5)?;
    let mut drone = note("D3", 2.0, Waveform::Triangle, 0.3)?;
    drone.mix_in(&note("A3", 2.0, Waveform::Triangle, 0.2)?, 0, 1.0)?;
    let pad = |name: &str, i: usize| PadSpec { key: Some(PAD_KEYS[i]), bus: "pads".to_string(), ..PadSpec::new(name) };
    Ok(vec![
        (PadSpec { choke_group: Some(1), ..pad("kick", 0) }, shape(kick, 0.001, 0.25, 0.0, 0.05)?),
        (PadSpec { volume: 0.8, ..pad("snare", 1) }, snare),
        (PadSpec { volume: 0.7, choke_group: Some(1), ..pad("hat", 2) }, shape(hat, 0.001, 0.35, 0.0, 0.05)?),
        (PadSpec { mode: PadMode::Hold, fade_out_ms: 300.0, ..pad("drone", 3) }, drone),
    ])
}

/// Writes a four-second loop (a bass line and an arpeggio, 120 beats a minute) to `path` as a stereo WAV.
fn make_music(path: &Path) -> Result<()> {
    let second = RATE as usize; // one chord a second
    let bars = [
        ("A2", ["A3", "C4", "E4"]),
        ("F2", ["F3", "A3", "C4"]),
        ("C3", ["G3", "C4", "E4"]),
        ("G2", ["G3", "B3", "D4"]),
    ];
    let mut song = AudioBuffer::silence(RATE, 1, 4 * second)?;
    for (i, (bass, chord)) in bars.iter().enumerate() {
        let at = i * second;
        song.mix_in(&shape(note(bass, 0.9, Waveform::Triangle, 0.5)?, 0.01, 0.2, 0.6, 0.2)?, at, 1.0)?;
        for (k, which) in [0, 1, 2, 1, 0, 1, 2, 1].into_iter().enumerate() {
            // eighth notes up and down the chord
            let sound = shape(note(chord[which], 0.12, Waveform::Square, 0.12)?, 0.002, 0.05, 0.4, 0.05)?;
            song.mix_in(&sound, at + k * second / 8, 1.0)?;
        }
    }
    let mut song = song.slice(0, 4 * second); // the last notes' tails would make it longer than a loop
    song.normalize(0.7)?;
    std::fs::write(path, encode_wav(&song.to_channels(2)?, WavFormat::Pcm16)?)?;
    Ok(())
}

// ---- where the sound goes

/// The sound card (or a silent output), whose own thread renders the mixer; or, for `--out`, a mixer rendered tick by tick
/// and what was heard of it so far.
enum Speakers {
    Output(AudioOutput),
    Heard(Box<Mixer>, AudioBuffer),
}

impl Speakers {
    /// Does something with the mixer.
    fn with<R>(&mut self, f: impl FnOnce(&mut Mixer) -> R) -> R {
        match self {
            Speakers::Output(o) => o.with_mixer(f),
            Speakers::Heard(m, _) => f(m),
        }
    }

    /// Plays a stream that the program pumps.
    fn play_stream(&mut self, stream: StreamDecoder, options: &PlayOptions) -> Result<(VoiceId, StreamHandle)> {
        let how = StreamOptions { reading: StreamReading::Manual, ..StreamOptions::default() };
        Ok(match self {
            Speakers::Output(o) => o.play_stream(stream, options, &how)?,
            Speakers::Heard(m, _) => m.play_stream(stream, options, &how)?,
        })
    }
}

/// The sound card, or a silent output where there is none (or with --silent), and which it is.
fn open_output(silent: bool) -> Result<(AudioOutput, &'static str)> {
    if !silent {
        match AudioOutput::start_default() {
            Ok(o) => return Ok((o, "default")),
            Err(e) => println!("no sound card ({e}); playing silently"),
        }
    }
    Ok((AudioOutput::start_silent(RATE, 2)?, "silent"))
}

/// The presses of a frame that count once, in its first tick.
#[derive(Clone, Copy, Default)]
struct Presses {
    jump: bool,
    music: bool,
    pause: bool,
    underwater: bool,
    echo: bool,
    hum: bool,
    louder: bool,
    quieter: bool,
}

/// Everything but the window: the room, the ball and what it sounds like.
struct Game {
    ctl: Actions,
    pads: Option<Gamepads>,
    font: Font,
    lines: Lines,
    running: bool,
    acc: f64,
    ticks: u64,
    speakers: Speakers,
    rate: f64,
    music_path: PathBuf,
    sfx_bus: BusId,
    music_bus: BusId,
    pads_bus: BusId,
    underwater: EffectId,
    echo: EffectId,
    sounds: Sounds,
    board: Soundboard,
    /// Pad keys that went down (true) or up, for the soundboard, in the next tick.
    keys: Vec<(bool, u32)>,
    x: f64,
    y: f64,
    vx: f64,
    vy: f64,
    jump_left: i32,
    /// The walls the ball is pushed against: left, right, top, bottom.
    against: [bool; 4],
    coin: usize,
    coins: u32,
    jumps: u32,
    bumps: u32,
    master: f64,
    hum: Option<VoiceId>,
    music: Option<(VoiceId, StreamHandle)>,
    paused: bool,
}

fn on(yes: bool) -> &'static str {
    if yes {
        "on"
    } else {
        "off"
    }
}

impl Game {
    fn new(mut speakers: Speakers, folder: &Path, pads: Option<Gamepads>) -> Result<Game> {
        let mut ctl = Actions::new();
        ctl.load(DEFAULTS)?;
        let music_path = folder.join("music.wav");
        if !music_path.exists() {
            make_music(&music_path)?;
        }
        let mut board = Soundboard::new("drums");
        let (sfx_bus, music_bus, pads_bus, underwater, echo, sounds, rate) = speakers.with(|m| -> Result<_> {
            let sfx_bus = m.add_bus("sfx", BusId::MASTER)?;
            let music_bus = m.add_bus("music", BusId::MASTER)?;
            let pads_bus = m.add_bus("pads", BusId::MASTER)?;
            m.set_bus_volume(music_bus, 0.6)?;
            m.set_limiter(true, 0.95, 0.1)?;
            let underwater = m.add_effect(EffectTarget::Bus(music_bus), Filter::low_pass(500.0))?;
            let delay = Delay { time_secs: 0.25, feedback: 0.4, mix: 0.35, ..Delay::default() };
            let echo = m.add_effect(EffectTarget::Bus(sfx_bus), delay)?;
            m.set_effect_bypassed(underwater, true);
            m.set_effect_bypassed(echo, true);
            let sounds = make_sounds(m)?;
            for (pad, sound) in make_pads()? {
                board.add_pad(m, pad, Some(&sound))?;
            }
            Ok((sfx_bus, music_bus, pads_bus, underwater, echo, sounds, f64::from(m.sample_rate())))
        })?;
        let mut game = Game {
            ctl,
            pads,
            font: Font::builtin(),
            lines: Lines::default(),
            running: true,
            acc: 0.0,
            ticks: 0,
            speakers,
            rate,
            music_path,
            sfx_bus,
            music_bus,
            pads_bus,
            underwater,
            echo,
            sounds,
            board,
            keys: Vec::new(),
            x: f64::from(FIELD.0) + f64::from(FIELD.2) / 2.0,
            y: f64::from(FIELD.1) + f64::from(FIELD.3) / 2.0,
            vx: 0.0,
            vy: 0.0,
            jump_left: 0,
            against: [false; 4],
            coin: 0,
            coins: 0,
            jumps: 0,
            bumps: 0,
            master: 1.0,
            hum: None,
            music: None,
            paused: false,
        };
        game.start_music(0.0)?;
        Ok(game)
    }

    fn say(&mut self, line: impl Into<String>) {
        self.lines.say(line, 3);
    }

    // ---- sound

    /// Where the ball is, from -1 (left speaker) to 1 (right speaker).
    fn pan(&self) -> f64 {
        ((self.x - f64::from(FIELD.0)) / f64::from(FIELD.2) * 2.0 - 1.0).clamp(-0.9, 0.9)
    }

    /// Plays a sound effect once.
    fn play(&mut self, sound: SoundId, volume: f32, pan: f64) -> Result<()> {
        let options = PlayOptions { volume, pan: pan as f32, bus: self.sfx_bus, ..PlayOptions::default() };
        self.speakers.with(|m| m.play(sound, &options))?;
        Ok(())
    }

    /// Starts the music from the beginning; a stream plays once, so it is opened again each time.
    fn start_music(&mut self, fade: f64) -> Result<()> {
        let stream = StreamDecoder::open(&self.music_path)?;
        let fade_in_frames = (fade * self.rate) as usize;
        let options =
            PlayOptions { looping: Loop::Forever, bus: self.music_bus, fade_in_frames, ..PlayOptions::default() };
        self.music = Some(self.speakers.play_stream(stream, &options)?);
        self.paused = false;
        Ok(())
    }

    fn music_state(&self) -> &'static str {
        match (&self.music, self.paused) {
            (None, _) => "stopped",
            (Some(_), true) => "paused",
            (Some(_), false) => "playing",
        }
    }

    /// Where the music is, in frames of the mixer's rate.
    fn music_at(&mut self) -> Option<f64> {
        let voice = self.music.as_ref()?.0;
        self.speakers.with(|m| m.position(voice))
    }

    /// Whether an effect is switched on.
    fn is_on(&mut self, effect: EffectId) -> bool {
        self.speakers.with(|m| m.effect_bypassed(effect)) == Some(false)
    }

    /// Switches an effect on or off; gives what it is now.
    fn switch(&mut self, effect: EffectId) -> bool {
        let was = self.is_on(effect);
        self.speakers.with(|m| m.set_effect_bypassed(effect, was));
        !was
    }

    // ---- input and time

    /// Reads this frame's input, then advances by `dt` seconds of real time in whole 1/60 s ticks.
    fn advance(&mut self, dt: f64) -> Result<()> {
        if let Some(pads) = &mut self.pads {
            pads.update();
            while let Some(e) = pads.poll_event() {
                self.ctl.handle_pad(&e);
            }
        }
        self.ctl.update();
        let id = |name: &str| self.ctl.id(name).expect("an action of DEFAULTS");
        let pressed = |name: &str| self.ctl.pressed(id(name));
        let mut presses = Presses {
            jump: pressed("jump"),
            music: pressed("music"),
            pause: pressed("pause"),
            underwater: pressed("underwater"),
            echo: pressed("echo"),
            hum: pressed("hum"),
            louder: pressed("louder"),
            quieter: pressed("quieter"),
        };
        let (mx, my) = (f64::from(self.ctl.value(id("move_x"))), f64::from(self.ctl.value(id("move_y"))));
        self.running &= !pressed("quit");
        self.acc = (self.acc + dt).min(0.25);
        while self.acc >= STEP - 1e-9 {
            self.acc -= STEP;
            self.tick(mx, my, std::mem::take(&mut presses))?;
        }
        Ok(())
    }

    fn tick(&mut self, mx: f64, my: f64, pressed: Presses) -> Result<()> {
        self.ticks += 1;
        let (board, keys) = (&mut self.board, std::mem::take(&mut self.keys));
        let events = self.speakers.with(|m| {
            for (down, key) in keys {
                if down {
                    board.press_key(m, key);
                } else {
                    board.release_key(m, key);
                }
            }
            m.take_events()
        });
        if self.music.as_ref().is_some_and(|(voice, _)| events.contains(&MixerEvent::Finished(*voice))) {
            self.music = None;
            self.say("the music has faded out");
        }
        if pressed.music {
            if let Some((voice, _)) = &self.music {
                let (voice, fade) = (*voice, (MUSIC_FADE * self.rate) as usize);
                self.speakers.with(|m| m.stop(voice, fade));
                self.say("music: fading out");
            } else {
                self.start_music(0.5)?;
                self.say("music: playing");
            }
        }
        if let Some((voice, _)) = self.music.as_ref().filter(|_| pressed.pause) {
            self.paused = !self.paused;
            let (voice, paused) = (*voice, self.paused);
            self.speakers.with(|m| if paused { m.pause(voice) } else { m.resume(voice) });
            self.say(format!("music: {}", self.music_state()));
        }
        if pressed.underwater {
            let now = self.switch(self.underwater);
            self.say(format!("under water: {}", on(now)));
        }
        if pressed.echo {
            let now = self.switch(self.echo);
            self.say(format!("echo: {}", on(now)));
        }
        if pressed.louder || pressed.quieter {
            let tenths = half_up(self.master * 10.0) + if pressed.louder { 1 } else { -1 };
            self.master = f64::from(tenths.clamp(0, 15)) / 10.0;
            let volume = self.master as f32;
            self.speakers.with(|m| m.set_master_volume(volume))?;
            self.say(format!("master volume: {:.1}", self.master));
        }
        if pressed.hum {
            self.switch_hum()?;
        }
        self.move_ball(mx, my, pressed.jump)?;
        if let Some(hum) = self.hum {
            // a playing voice can be changed at any time
            let speed = length(self.vx, self.vy);
            let pitch = 0.75 + 0.75 * (1.0 - (self.y - f64::from(FIELD.1)) / f64::from(FIELD.3));
            let (pan, volume) = (self.pan() as f32, (0.15 + 0.6 * (speed / SPEED).min(1.0)) as f32);
            self.speakers.with(|m| -> Result<()> {
                m.set_pan(hum, pan)?;
                m.set_pitch(hum, pitch)?;
                m.set_volume(hum, volume)?;
                Ok(())
            })?;
        }
        if let Some((_, stream)) = &self.music {
            stream.pump(); // with StreamReading::Thread (the default) a reader thread does this
        }
        if let Speakers::Heard(mixer, heard) = &mut self.speakers {
            heard.append(&mixer.render(TICK_FRAMES)?)?;
        }
        Ok(())
    }

    fn switch_hum(&mut self) -> Result<()> {
        if let Some(hum) = self.hum.take() {
            let fade = (self.rate / 10.0) as usize;
            self.speakers.with(|m| m.stop(hum, fade));
            self.say("hum: off");
            return Ok(());
        }
        let (pan, sound) = (self.pan() as f32, self.sounds.hum);
        let options =
            PlayOptions { volume: 0.0, pan, looping: Loop::Forever, bus: self.sfx_bus, ..PlayOptions::default() };
        self.hum = Some(self.speakers.with(|m| m.play(sound, &options))?);
        self.say("hum: on");
        Ok(())
    }

    fn move_ball(&mut self, mx: f64, my: f64, jump: bool) -> Result<()> {
        let (x0, y0) = (f64::from(FIELD.0), f64::from(FIELD.1));
        let (w, h, r) = (f64::from(FIELD.2), f64::from(FIELD.3), f64::from(BALL_R));
        (self.vx, self.vy) = (mx * SPEED, my * SPEED);
        self.x += self.vx * STEP;
        self.y += self.vy * STEP;
        let mut hit = [false; 4];
        (hit[LEFT], hit[RIGHT]) = (self.x < x0 + r, self.x > x0 + w - r);
        (hit[TOP], hit[BOTTOM]) = (self.y < y0 + r, self.y > y0 + h - r);
        (self.x, self.y) = (self.x.clamp(x0 + r, x0 + w - r), self.y.clamp(y0 + r, y0 + h - r));
        for (now, before) in hit.into_iter().zip(self.against) {
            if now && !before {
                // a thud when a wall is first touched, not while pushing on it
                self.bumps += 1;
                self.play(self.sounds.bump, 0.8, self.pan())?;
            }
        }
        self.against = hit;
        if jump && self.jump_left == 0 {
            self.jump_left = JUMP_TICKS;
            self.jumps += 1;
            self.play(self.sounds.jump, 0.7, self.pan())?;
        }
        self.jump_left = (self.jump_left - 1).max(0);
        let (cx, cy) = self.coin_at();
        let (dx, dy, near) = (self.x - f64::from(cx), self.y - f64::from(cy), f64::from(BALL_R + COIN_R));
        if dx * dx + dy * dy <= near * near {
            self.coins += 1;
            self.coin += 1;
            self.play(self.sounds.coin, 0.6, (f64::from(cx - FIELD.0) / w * 2.0 - 1.0).clamp(-0.9, 0.9))?;
        }
        Ok(())
    }

    /// Where the coin is in the window.
    fn coin_at(&self) -> (i32, i32) {
        let (x, y) = COINS[self.coin % COINS.len()];
        (x + FIELD.0, y + FIELD.1)
    }

    /// How high the ball is drawn while it jumps, in pixels.
    fn lift(&self) -> i32 {
        let t = f64::from(self.jump_left) / f64::from(JUMP_TICKS);
        (40.0 * 4.0 * t * (1.0 - t)) as i32
    }

    /// Reports what went wrong and stops.
    fn stop_on(&mut self, r: Result<()>) {
        if let Err(e) = r {
            self.say(format!("the demo stopped: {e}"));
            self.running = false;
        }
    }

    // ---- drawing

    fn draw_panel(&mut self, target: &mut Target) {
        let (x, mut y) = (PANEL_X, HUD + 20);
        target.text(&mut self.font, "buses", (x, y), 16.0, TEXT);
        y += 24;
        for bus in [BusId::MASTER, self.music_bus, self.sfx_bus, self.pads_bus] {
            let (name, volume) = self.speakers.with(|m| {
                (m.bus_name(bus).unwrap_or_default().to_string(), f64::from(m.bus_volume(bus).unwrap_or_default()))
            });
            let volume = if bus == BusId::MASTER { self.master } else { volume };
            target.text(&mut self.font, &name, (x, y), 14.0, DIM);
            target.rect(rect(x + 64, y + 2, 150, 12), DARK);
            target.rect(rect(x + 64, y + 2, (100.0 * volume.min(1.5)) as i32, 12), rgb(90, 200, 140));
            y += 20;
        }
        y += 8;
        let mut music = self.music_state().to_string();
        if let Some(at) = self.music_at() {
            music += &format!(" at {:.1} s", at / self.rate);
        }
        let voices = self.speakers.with(|m| m.voice_count());
        let rows = [
            format!("music: {music}"),
            format!("under water: {}", on(self.is_on(self.underwater))),
            format!("echo: {}", on(self.is_on(self.echo))),
            format!("hum: {}", on(self.hum.is_some())),
            format!("voices: {voices}"),
            format!("coins: {}  jumps: {}", self.coins, self.jumps),
        ];
        for row in rows {
            target.text(&mut self.font, &row, (x, y), 14.0, TEXT);
            y += 20;
        }
        y += 8;
        target.text(&mut self.font, "pads", (x, y), 16.0, TEXT);
        y += 24;
        for i in 0..self.board.pad_count() {
            let board = &self.board;
            let lit = self.speakers.with(|m| board.is_active(m, i));
            let left = x + i as i32 * 54;
            target.rect(rect(left, y, 48, 48), if lit { GOLD } else { DARK });
            target.rect_outline(rect(left, y, 48, 48), 1, WALL);
            target.text(&mut self.font, &(i + 1).to_string(), (left + 4, y + 2), 14.0, if lit { BG } else { DIM });
            let name = self.board.pad(i).map_or("", |p| &p.name);
            target.text(&mut self.font, name, (left + 4, y + 28), 12.0, if lit { BG } else { TEXT });
        }
    }
}

impl demo_common::Game for Game {
    fn handle(&mut self, e: &InputEvent) -> bool {
        self.running &= e.kind != BK_EV_QUIT;
        let key = e.a as u32;
        if (e.kind == BK_EV_KEYDOWN || e.kind == BK_EV_KEYUP) && PAD_KEYS.contains(&key) && e.b == 0 {
            self.keys.push((e.kind == BK_EV_KEYDOWN, key));
        }
        self.ctl.handle_event(e);
        self.running
    }

    fn step(&mut self, dt: f64) {
        let done = self.advance(dt);
        self.stop_on(done);
    }

    fn running(&self) -> bool {
        self.running
    }

    fn said(&mut self) -> Vec<String> {
        std::mem::take(&mut self.lines.said)
    }

    /// Where everything is, for a script's log.
    fn state(&mut self) -> String {
        let at = self.music_at().map_or(String::new(), |at| format!(" at {at:.3}"));
        let (under, echo) = (self.is_on(self.underwater), self.is_on(self.echo));
        let board = &self.board;
        let (voices, lit) = self.speakers.with(|m| {
            let lit = (0..board.pad_count()).filter(|&i| board.is_active(m, i));
            (m.voice_count(), lit.filter_map(|i| Some(board.pad(i)?.name.as_str())).collect::<Vec<_>>())
        });
        format!(
            "tick {}: ball {:.3}, {:.3}, pan {:.3}, lift {}, coins {}, jumps {}, bumps {}, music {}{at}, under water {}, \
             echo {}, hum {}, volume {:.1}, voices {voices}, pads {}, running: {}",
            self.ticks,
            self.x,
            self.y,
            self.pan(),
            self.lift(),
            self.coins,
            self.jumps,
            self.bumps,
            self.music_state(),
            on(under),
            on(echo),
            on(self.hum.is_some()),
            self.master,
            if lit.is_empty() { "none".to_string() } else { lit.join(" ") },
            if self.running { "yes" } else { "no" }
        )
    }

    fn draw(&mut self, target: &mut Target) {
        let (x0, y0, w, h) = FIELD;
        target.fill(BG);
        target.rect(rect(x0, y0, w, h), ROOM);
        let walls = [rect(x0 - 4, y0, 4, h), rect(x0 + w, y0, 4, h), rect(x0, y0 - 4, w, 4), rect(x0, y0 + h, w, 4)];
        for (wall, against) in walls.into_iter().zip(self.against) {
            target.rect(wall, if against { GOLD } else { WALL });
        }
        let coin = self.coin_at();
        target.circle(coin, COIN_R, GOLD);
        target.ring(coin, COIN_R, 2, rgb(120, 90, 20));
        let (x, y, lift) = (self.x as i32, self.y as i32, self.lift());
        target.circle((x, y + 4), BALL_R - 4, rgb(8, 8, 12)); // the shadow
        target.circle((x, y - lift), BALL_R, BALL);
        if self.hum.is_some() {
            target.ring((x, y - lift), BALL_R + 5, 1, rgb(255, 255, 255));
        }
        let keys = "move: arrows  jump: space  M music  P pause  U water  E echo  H hum  -/= volume  1-4 pads";
        target.text(&mut self.font, keys, (10, 12), 14.0, DIM);
        self.draw_panel(target);
        for (i, line) in self.lines.last.iter().rev().enumerate() {
            target.text(&mut self.font, line, (x0, H - 20 - 18 * i as i32), 14.0, TEXT);
        }
    }
}

fn start() -> Result<()> {
    let o = Options::read();
    let size = (W as u32, H as u32);
    if let Some(folder) = &o.out {
        let mut golden = Golden::new(folder)?;
        let speakers = Speakers::Heard(Box::new(Mixer::new(RATE, 2)?), AudioBuffer::new(RATE, 2)?);
        let mut game = Game::new(speakers, folder, None)?;
        play(&mut golden, &std::fs::read_to_string(beside("audio", "audio_demo.txt"))?, &mut game, size)?;
        if let Speakers::Heard(_, heard) = &game.speakers {
            std::fs::write(golden.path("heard.wav"), encode_wav(heard, WavFormat::Pcm16)?)?;
        }
        return golden.close();
    }
    let own = std::env::temp_dir().join(format!("bk_audio_demo_{}", std::process::id()));
    let folder = o.value("--dir").map_or(own.clone(), PathBuf::from);
    std::fs::create_dir_all(&folder)?;
    let (output, kind) = open_output(o.has("--silent"))?;
    println!("audio: {kind} output at {} Hz, {} channels", output.sample_rate(), output.channels());
    let mut game = Game::new(Speakers::Output(output), &folder, Some(Gamepads::new()))?;
    let names: Vec<&str> = game.ctl.ids().filter_map(|id| game.ctl.name(id)).collect();
    println!("actions: {}", names.join(", "));
    let pads = (0..game.board.pad_count()).filter_map(|i| Some(format!("{} ({})", game.board.pad(i)?.name, i + 1)));
    println!("pads: {}", pads.collect::<Vec<_>>().join(", "));
    let stats = run_game(&o, "brightkiln audio", &WindowOptions::new(size.0, size.1), &mut game)?;
    println!("music: {}, coins: {}, jumps: {}, ticks: {}", game.music_state(), game.coins, game.jumps, game.ticks);
    drop(game); // closes the output and the music file before its folder goes
    if folder == own {
        std::fs::remove_dir_all(&own)?;
    }
    println!("{}", stats.summary());
    Ok(())
}

fn main() {
    finish(start());
}

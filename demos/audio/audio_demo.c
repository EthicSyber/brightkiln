/* Audio demo: a small room full of sound. Move a ball around, jump, pick up coins and bump into the walls; play drum
 * pads from the keyboard; music streams in the background.
 *
 *     cc -O2 -ffp-contract=off -Iinclude demos/audio/audio_demo.c -Ltarget/release -lbrightkiln -lm -o audio_demo
 *     ./audio_demo           # software window, callback loop
 *     ./audio_demo --poll    # game-style polling loop instead
 *     ./audio_demo --gpu     # GPU window (built with -DBK_GPU and a library with --features gpu)
 *     ./audio_demo --silent  # no sound card: everything runs, nothing is heard
 *
 * Move the ball with the arrows, WASD, the left stick or the d-pad. Space (or the bottom face button) jumps. Coins ring
 * when you touch them and walls thud when you hit them, from the side of the room they are on. H turns on a hum that
 * follows the ball (left and right in the speakers, higher when the ball is higher, louder when it is fast). M fades
 * the music out, or starts it again; P pauses and resumes it. U puts the music under water (a low-pass filter on the
 * music bus) and E adds an echo to the sound effects (a delay on the effects bus). = and - (or the shoulder buttons)
 * change the master volume. 1 to 4 play the soundboard's pads: a kick, a snare, a hi-hat and a drone that sounds while
 * its key is held. Esc quits. --frames N quits after N frames; --log-stalls prints any long pause between frames; --dir
 * D writes the music file to D (a temporary folder by default); --out FOLDER opens no window and no sound card: it
 * plays audio_demo.txt, a script of keys, and writes pictures, a log, the music and everything that would have been
 * heard (heard.wav).
 *
 * How it is built:
 *
 * - bk_audio_output_start_default opens the sound card; with --silent, or when there is no sound card, the demo uses
 *   bk_audio_output_start_silent instead, which runs the same mixer in real time and throws the sound away. Everything
 *   the game does goes through the output's mixer (every call locks it for a moment).
 * - Every sound is made at the start with bk_audio_tone, bk_audio_sweep and bk_audio_noise, shaped with
 *   bk_audio_buffer_envelope, and loaded once with bk_mixer_load. Playing a sound is then one bk_mixer_play call with a
 *   volume and a pan.
 * - The music is made the same way, written to a WAV file and played with bk_mixer_play_stream: it is read a piece at a
 *   time while it plays and loops until stopped. M stops it with a one-second fade (bk_mixer_stop, in frames); the
 *   mixer then reports the voice finished (bk_mixer_take_events). A stream plays once, so starting the music again
 *   opens the file again (with a fade in). The demo reads the stream with BK_STREAM_READ_MANUAL and calls
 *   bk_audio_stream_pump every tick, so runs that render the mixer by hand hear exactly the same thing every time; the
 *   default, a reader thread, needs no pumping.
 * - Three buses play into the master: "music", "sfx" and "pads". The under-water filter and the echo are effects on a
 *   bus, added once and switched with bk_mixer_set_effect_bypassed.
 * - The hum is one looping voice whose pan, pitch and volume change every tick (bk_mixer_set_pan, bk_mixer_set_pitch,
 *   bk_mixer_set_volume): a playing voice can be changed at any time.
 * - The pads are a BkSoundboard on the same mixer: each BkPad has a key, a mode (one-shot or hold), a volume and a bus.
 *   The demo hands it the key codes it read (bk_sound_board_press_key, bk_sound_board_release_key); the hi-hat and the
 *   kick share a choke group, so a kick cuts a ringing hi-hat short.
 *
 * The game runs on a fixed 1/60 s step, driven by input actions. It never renders sound itself, so a program can give
 * it a plain BkMixer, step it, and render the mixer by hand to hear what it did; --out does just that. */
#define BK_AUDIO 1
#include <unistd.h>
#include "../common/demo_common.h"

enum { W = 800, H = 520, HUD = 40, PANEL_X = 560, RATE = 48000, BALL_R = 16, JUMP_TICKS = 30, COIN_R = 10 };
enum { FIELD_X = 20, FIELD_Y = HUD + 20, FIELD_W = 520, FIELD_H = H - HUD - 80 }; /* the room the ball moves in */
enum { TICK_FRAMES = RATE / 60 };                                                 /* the sound of one tick */
enum { WALLS = 4 };                                                               /* left, right, top, bottom */
#define STEP (1.0 / 60.0)
#define SPEED 240.0
#define MUSIC_FADE 1.0 /* seconds */

static const int COINS[8][2] = {{120, 140}, {430, 120}, {300, 300}, {90, 340},
                                {470, 360}, {250, 200}, {60, 160},  {400, 250}};
static const uint32_t PAD_KEYS[4] = {'1', '2', '3', '4'}; /* (a printing key's code is its character) */

static const char DEFAULTS[] =
    "axis move_x (deadzone 0.2) = keys left right, keys a d, pad left_x, pads dpad_left dpad_right\n"
    "axis move_y (deadzone 0.2) = keys up down, keys w s, pad left_y, pads dpad_up dpad_down\n"
    "button jump = key space, pad south\n"
    "button music = key m, pad north\n"
    "button pause = key p, pad start\n"
    "button underwater = key u, pad west\n"
    "button echo = key e, pad east\n"
    "button hum = key h\n"
    "button louder = key equals, key kp_plus, pad right_shoulder\n"
    "button quieter = key minus, key kp_minus, pad left_shoulder\n"
    "button quit = key escape\n";

/* The presses of a frame that count once, in its first tick. */
typedef struct {
  int jump, music, pause, underwater, echo, hum, louder, quieter;
} Presses;

/* A pad key that went down or up. */
typedef struct {
  int down;
  uint32_t key;
} PadKey;

/* Everything but the window and the sound card: the room, the ball and what it sounds like. */
typedef struct {
  BkActions *ctl;
  BkGamepads *pads; /* NULL for a script */
  BkFont *font;
  BkMixer *mixer;       /* the output's mixer, or for a script one rendered tick by tick */
  BkAudioBuffer *heard; /* for a script: what was heard so far; else NULL */
  double rate;
  char music_path[1024];
  uint32_t sfx_bus, music_bus, pads_bus;
  uint64_t underwater, echo; /* the effects */
  uint64_t jump_sound, coin_sound, bump_sound, hum_sound;
  BkSoundboard *board;
  PadKey keys[32]; /* for the soundboard, in the next tick */
  size_t key_count;
  Lines lines;
  int running;
  double acc;
  unsigned long ticks;
  double x, y, vx, vy;
  int jump_left, against[WALLS];
  int coin, coins, jumps, bumps;
  double master;
  int hum_on, music_on, paused;
  uint64_t hum, music;   /* their voices */
  BkAudioStream *stream; /* the music's, while it plays */
} Play;

static const char *on(int yes) {
  return yes ? "on" : "off";
}

/* ---- the sounds, made from nothing */

static BkAudioBuffer *shaped(BkAudioBuffer *sound, double attack, double decay, double sustain, double release) {
  check(bk_audio_buffer_envelope(sound, attack, decay, (float)sustain, release), "an envelope");
  return sound;
}

static BkAudioBuffer *new_tone(int32_t wave, double hz, double secs, double amplitude) {
  BkAudioBuffer *b = NULL;
  check(bk_audio_tone(wave, 0.5f, hz, secs, RATE, (float)amplitude, &b), "a tone");
  return b;
}

/* A note by its name, for so many seconds. */
static BkAudioBuffer *new_note(const char *name, double secs, int32_t wave, double amplitude) {
  double hz = 0;
  check(bk_audio_note_frequency(S(name), &hz), name);
  return new_tone(wave, hz, secs, amplitude);
}

static BkAudioBuffer *new_sweep(int32_t wave, double from, double to, double secs, double amplitude) {
  BkAudioBuffer *b = NULL;
  check(bk_audio_sweep(wave, 0.5f, from, to, secs, RATE, (float)amplitude, BK_SWEEP_EXPONENTIAL, &b), "a sweep");
  return b;
}

static BkAudioBuffer *new_noise(int32_t kind, double secs, double amplitude, uint64_t seed) {
  BkAudioBuffer *b = NULL;
  check(bk_audio_noise(kind, secs, RATE, (float)amplitude, seed, &b), "noise");
  return b;
}

/* Mixes `other` into `b` from frame `at` on, and frees it. */
static void mix(BkAudioBuffer *b, BkAudioBuffer *other, size_t at) {
  check(bk_audio_buffer_mix_in(b, other, at, 1), "mixing");
  bk_audio_buffer_free(other);
}

/* Puts a sound into the mixer, which keeps a copy, and frees it. */
static uint64_t load(BkMixer *m, BkAudioBuffer *sound) {
  uint64_t id = 0;
  check(bk_mixer_load(m, sound, &id), "loading a sound");
  bk_audio_buffer_free(sound);
  return id;
}

static void make_sounds(Play *g) {
  BkAudioBuffer *coin = new_note("B5", 0.07, BK_WAVE_SQUARE, 0.2);
  BkAudioBuffer *rest = shaped(new_note("E6", 0.25, BK_WAVE_SQUARE, 0.2), 0, 0.05, 0.5, 0.2);
  check(bk_audio_buffer_append(coin, rest), "the coin's sound");
  bk_audio_buffer_free(rest);
  g->jump_sound = load(g->mixer, shaped(new_sweep(BK_WAVE_SQUARE, 220, 880, 0.18, 0.25), 0.005, 0.05, 0.6, 0.08));
  g->coin_sound = load(g->mixer, coin);
  g->bump_sound = load(g->mixer, shaped(new_noise(BK_NOISE_BROWN, 0.12, 0.9, 7), 0.002, 0.04, 0.3, 0.06));
  g->hum_sound = load(g->mixer, new_tone(BK_WAVE_SAW, 110, 1, 0.25)); /* loops seamlessly: 110 whole cycles */
}

/* Adds a pad to the soundboard, on the pads' bus and with the next of PAD_KEYS, and frees its sound. */
static void add_pad(Play *g, const char *name, int32_t mode, double volume, int choke_group, double fade_out_ms,
                    BkAudioBuffer *sound) {
  BkPad pad;
  size_t count = 0;
  bk_sound_board_pad_count(g->board, &count);
  check(bk_pad_default(S(name), &pad), "a pad");
  put((char *)pad.bus, sizeof pad.bus, "pads");
  pad.has_key = 1, pad.key = PAD_KEYS[count], pad.mode = mode, pad.volume = (float)volume;
  if (choke_group) pad.choke_group = choke_group;
  if (fade_out_ms > 0) pad.fade_out_ms = (float)fade_out_ms;
  check(bk_sound_board_add_pad(g->board, &pad, sound, &count), name);
  bk_audio_buffer_free(sound);
}

static void make_pads(Play *g) {
  BkAudioBuffer *kick = shaped(new_sweep(BK_WAVE_SINE, 140, 45, 0.3, 0.9), 0.001, 0.25, 0, 0.05);
  BkAudioBuffer *snare = shaped(new_noise(BK_NOISE_WHITE, 0.2, 0.5, 3), 0.001, 0.12, 0, 0.08);
  BkAudioBuffer *hat = shaped(new_noise(BK_NOISE_WHITE, 0.4, 0.3, 5), 0.001, 0.35, 0, 0.05);
  BkAudioBuffer *drone = new_note("D3", 2, BK_WAVE_TRIANGLE, 0.3);
  mix(snare, shaped(new_tone(BK_WAVE_SINE, 190, 0.12, 0.4), 0.001, 0.1, 0, 0.02), 0);
  mix(drone, new_note("A3", 2, BK_WAVE_TRIANGLE, 0.2), 0);
  add_pad(g, "kick", BK_PAD_ONE_SHOT, 1, 1, 0, kick);
  add_pad(g, "snare", BK_PAD_ONE_SHOT, 0.8, 0, 0, snare);
  add_pad(g, "hat", BK_PAD_ONE_SHOT, 0.7, 1, 0, hat);
  add_pad(g, "drone", BK_PAD_HOLD, 1, 0, 300, drone);
}

/* Writes a four-second loop (a bass line and an arpeggio, 120 beats a minute) to `path` as a stereo WAV. */
static void make_music(const char *path) {
  static const char *const BASS[4] = {"A2", "F2", "C3", "G2"};
  static const char *const CHORDS[4][3] = {
      {"A3", "C4", "E4"}, {"F3", "A3", "C4"}, {"G3", "C4", "E4"}, {"G3", "B3", "D4"}};
  static const int UP_AND_DOWN[8] = {0, 1, 2, 1, 0, 1, 2, 1};
  BkAudioBuffer *song = NULL, *loop = NULL, *stereo = NULL;
  check(bk_audio_buffer_new(RATE, 1, 4 * RATE, &song), "the music");
  for (size_t i = 0; i < 4; i++) { /* one chord a second */
    mix(song, shaped(new_note(BASS[i], 0.9, BK_WAVE_TRIANGLE, 0.5), 0.01, 0.2, 0.6, 0.2), i * RATE);
    for (size_t k = 0; k < 8; k++) { /* eighth notes up and down the chord */
      BkAudioBuffer *note = new_note(CHORDS[i][UP_AND_DOWN[k]], 0.12, BK_WAVE_SQUARE, 0.12);
      mix(song, shaped(note, 0.002, 0.05, 0.4, 0.05), i * RATE + k * RATE / 8);
    }
  }
  /* The last notes' tails would make it longer than a loop. */
  check(bk_audio_buffer_slice(song, 0, 4 * RATE, &loop), "the music's loop");
  check(bk_audio_buffer_normalize(loop, 0.7f, NULL), "the music's level");
  check(bk_audio_buffer_to_channels(loop, 2, &stereo), "the music in stereo");
  check(bk_audio_save_wav(stereo, S(path), BK_WAV_PCM16), "writing the music");
  bk_audio_buffer_free(song);
  bk_audio_buffer_free(loop);
  bk_audio_buffer_free(stereo);
}

/* ---- sound */

/* Where the ball is, from -1 (left speaker) to 1 (right speaker). */
static double pan_of(const Play *g) {
  return clampd((g->x - FIELD_X) / FIELD_W * 2 - 1, -0.9, 0.9);
}

static BkPlayOptions play_options(double volume, double pan, uint32_t bus) {
  BkPlayOptions o;
  check(bk_play_options_default(&o), "the options");
  o.volume = (float)volume, o.pan = (float)pan, o.bus = bus;
  return o;
}

/* Plays a sound effect once. */
static void play_sound(const Play *g, uint64_t sound, double volume, double pan) {
  BkPlayOptions o = play_options(volume, pan, g->sfx_bus);
  uint64_t voice = 0;
  check(bk_mixer_play(g->mixer, sound, &o, &voice), "playing a sound");
}

/* Starts the music from the beginning; a stream plays once, so it is opened again each time. */
static void start_music(Play *g, double fade) {
  BkPlayOptions o = play_options(1, 0, g->music_bus);
  BkStreamOptions how;
  bk_stream_options_default(&how);
  how.reading = BK_STREAM_READ_MANUAL;
  o.loops = 0; /* for ever */
  o.fade_in_frames = (size_t)(fade * g->rate);
  check(bk_audio_stream_open(S(g->music_path), &g->stream), "opening the music");
  check(bk_mixer_play_stream(g->mixer, g->stream, &o, &how, &g->music), "playing the music");
  g->music_on = 1, g->paused = 0;
}

static const char *music_state(const Play *g) {
  return !g->music_on ? "stopped" : g->paused ? "paused" : "playing";
}

/* Whether an effect is switched on. */
static int is_on(const Play *g, uint64_t effect) {
  int32_t bypassed = 1;
  check(bk_mixer_effect_bypassed(g->mixer, effect, &bypassed), "an effect");
  return !bypassed;
}

/* Switches an effect on or off; gives what it is now. */
static int switch_effect(const Play *g, uint64_t effect) {
  int was = is_on(g, effect);
  check(bk_mixer_set_effect_bypassed(g->mixer, effect, was), "switching an effect");
  return !was;
}

static size_t voice_count(const Play *g) {
  size_t playing = 0;
  bk_mixer_voices(g->mixer, &playing, NULL);
  return playing;
}

/* A pad's name. */
static const char *pad_name(const Play *g, size_t i, BkPad *pad) {
  check(bk_sound_board_get_pad(g->board, i, pad), "a pad");
  return (const char *)pad->name;
}

/* ---- setting up */

static uint32_t add_bus(BkMixer *m, const char *name) {
  uint32_t bus = 0;
  check(bk_mixer_add_bus(m, S(name), BK_BUS_MASTER, &bus), name);
  return bus;
}

/* An effect on a bus, switched off. */
static uint64_t add_effect(BkMixer *m, uint32_t bus, const BkEffect *effect) {
  uint64_t id = 0;
  check(bk_mixer_add_effect(m, BK_TARGET_BUS, bus, SIZE_MAX, effect, &id), "an effect");
  bk_mixer_set_effect_bypassed(m, id, 1);
  return id;
}

/* Sets the game up on a mixer (which stays the caller's), with its music file in `folder`. */
static void play_init(Play *g, BkMixer *mixer, const char *folder) {
  BkEffect water, echo;
  uint32_t rate = 0;
  g->mixer = mixer, g->running = 1, g->lines.keep = 3, g->master = 1;
  check(bk_mixer_info(mixer, &rate, NULL, NULL), "the mixer");
  g->rate = rate;
  put(g->music_path, sizeof g->music_path, "%s/music.wav", folder);
  FILE *f = fopen(g->music_path, "rb");
  if (f)
    fclose(f);
  else
    make_music(g->music_path);
  check(bk_font_builtin(&g->font), "the built-in font");
  check(bk_actions_new(&g->ctl), "the actions");
  check(bk_actions_load(g->ctl, S(DEFAULTS)), "the default bindings");
  g->sfx_bus = add_bus(mixer, "sfx"), g->music_bus = add_bus(mixer, "music"), g->pads_bus = add_bus(mixer, "pads");
  check(bk_mixer_set_bus_volume(mixer, g->music_bus, 0.6f), "the music's volume");
  check(bk_mixer_set_limiter(mixer, 1, 0.95f, 0.1), "the limiter");
  check(bk_effect_default(BK_EFFECT_FILTER, &water), "the under-water filter");
  water.filter_kind = BK_FILTER_LOW_PASS, water.freq_hz = 500;
  check(bk_effect_default(BK_EFFECT_DELAY, &echo), "the echo");
  echo.time_secs = 0.25f, echo.feedback = 0.4f, echo.mix = 0.35f;
  g->underwater = add_effect(mixer, g->music_bus, &water), g->echo = add_effect(mixer, g->sfx_bus, &echo);
  make_sounds(g);
  check(bk_sound_board_new(mixer, S("drums"), &g->board), "the soundboard");
  make_pads(g);
  g->x = FIELD_X + FIELD_W / 2.0, g->y = FIELD_Y + FIELD_H / 2.0;
  start_music(g, 0);
}

static void play_free(Play *g) {
  bk_mixer_stop_all(g->mixer, 0);
  bk_sound_board_free(g->board);
  bk_audio_stream_free(g->stream);
  bk_audio_buffer_free(g->heard);
  bk_actions_free(g->ctl);
  bk_gamepads_free(g->pads);
  bk_font_free(g->font);
}

/* ---- input and time */

static uint32_t action(const BkActions *a, const char *name) {
  uint32_t id = 0;
  check(bk_actions_id(a, S(name), &id), name);
  return id;
}

static int pressed(const Play *g, const char *name) {
  return bk_actions_pressed(g->ctl, action(g->ctl, name)) == 1;
}

static int play_handle(void *user, const BkInputEvent *e) {
  Play *g = user;
  if (e->kind == BK_EV_QUIT) g->running = 0;
  for (int i = 0; i < 4; i++)
    if ((e->kind == BK_EV_KEYDOWN || e->kind == BK_EV_KEYUP) && (uint32_t)e->a == PAD_KEYS[i] && !e->b &&
        g->key_count < COUNT(g->keys))
      g->keys[g->key_count++] = (PadKey){e->kind == BK_EV_KEYDOWN, PAD_KEYS[i]};
  bk_actions_handle_event(g->ctl, e);
  return g->running;
}

static void switch_hum(Play *g) {
  g->hum_on = !g->hum_on;
  if (g->hum_on) {
    BkPlayOptions o = play_options(0, pan_of(g), g->sfx_bus);
    o.loops = 0;
    check(bk_mixer_play(g->mixer, g->hum_sound, &o, &g->hum), "the hum");
  } else {
    bk_mixer_stop(g->mixer, g->hum, (size_t)(g->rate / 10));
  }
  say(&g->lines, "hum: %s", on(g->hum_on));
}

static void coin_at(const Play *g, int *x, int *y) {
  const int *c = COINS[(size_t)g->coin % COUNT(COINS)];
  *x = c[0] + FIELD_X, *y = c[1] + FIELD_Y;
}

static void move_ball(Play *g, double mx, double my, int jump) {
  const double left = FIELD_X + BALL_R, right = FIELD_X + FIELD_W - BALL_R;
  const double top = FIELD_Y + BALL_R, bottom = FIELD_Y + FIELD_H - BALL_R;
  int cx, cy;
  g->vx = mx * SPEED, g->vy = my * SPEED;
  g->x += g->vx * STEP, g->y += g->vy * STEP;
  const int hit[WALLS] = {g->x<left, g->x> right, g->y<top, g->y> bottom};
  g->x = clampd(g->x, left, right), g->y = clampd(g->y, top, bottom);
  for (int i = 0; i < WALLS; i++) {
    if (hit[i] && !g->against[i]) { /* a thud when a wall is first touched, not while pushing on it */
      g->bumps++;
      play_sound(g, g->bump_sound, 0.8, pan_of(g));
    }
    g->against[i] = hit[i];
  }
  if (jump && g->jump_left == 0) {
    g->jump_left = JUMP_TICKS;
    g->jumps++;
    play_sound(g, g->jump_sound, 0.7, pan_of(g));
  }
  if (g->jump_left) g->jump_left--;
  coin_at(g, &cx, &cy);
  double dx = g->x - cx, dy = g->y - cy, near = BALL_R + COIN_R;
  if (dx * dx + dy * dy <= near * near) {
    g->coins++, g->coin++;
    play_sound(g, g->coin_sound, 0.6, clampd((double)(cx - FIELD_X) / FIELD_W * 2 - 1, -0.9, 0.9));
  }
}

/* The mixer reports a voice that ended: the music's means that it has faded out. */
static void read_mixer_events(Play *g) {
  BkMixerEvent events[64];
  size_t n = 0;
  do {
    check(bk_mixer_take_events(g->mixer, events, COUNT(events), &n), "the mixer's events");
    for (size_t i = 0; i < n; i++) {
      if (events[i].kind != BK_MIXER_EVENT_FINISHED || !g->music_on || events[i].voice != g->music) continue;
      g->music_on = 0;
      bk_audio_stream_free(g->stream);
      g->stream = NULL;
      say(&g->lines, "the music has faded out");
    }
  } while (n == COUNT(events));
}

static void play_tick(Play *g, double mx, double my, Presses p) {
  g->ticks++;
  for (size_t i = 0; i < g->key_count; i++) {
    size_t started = 0;
    if (g->keys[i].down)
      bk_sound_board_press_key(g->board, g->keys[i].key, NULL, 0, &started);
    else
      bk_sound_board_release_key(g->board, g->keys[i].key);
  }
  g->key_count = 0;
  read_mixer_events(g);
  if (p.music && !g->music_on) {
    start_music(g, 0.5);
    say(&g->lines, "music: playing");
  } else if (p.music) {
    bk_mixer_stop(g->mixer, g->music, (size_t)(MUSIC_FADE * g->rate));
    say(&g->lines, "music: fading out");
  }
  if (p.pause && g->music_on) {
    g->paused = !g->paused;
    if (g->paused)
      bk_mixer_pause(g->mixer, g->music);
    else
      bk_mixer_resume(g->mixer, g->music);
    say(&g->lines, "music: %s", music_state(g));
  }
  if (p.underwater) say(&g->lines, "under water: %s", on(switch_effect(g, g->underwater)));
  if (p.echo) say(&g->lines, "echo: %s", on(switch_effect(g, g->echo)));
  if (p.louder || p.quieter) {
    g->master = clampd(half_up(g->master * 10) + (p.louder ? 1 : -1), 0, 15) / 10;
    check(bk_mixer_set_master_volume(g->mixer, (float)g->master), "the volume");
    say(&g->lines, "master volume: %.1f", g->master);
  }
  if (p.hum) switch_hum(g);
  move_ball(g, mx, my, p.jump);
  if (g->hum_on) { /* a playing voice can be changed at any time */
    double speed = length(g->vx, g->vy);
    check(bk_mixer_set_pan(g->mixer, g->hum, (float)pan_of(g)), "the hum's pan");
    check(bk_mixer_set_pitch(g->mixer, g->hum, 0.75 + 0.75 * (1 - (g->y - FIELD_Y) / FIELD_H)), "the hum's pitch");
    check(bk_mixer_set_volume(g->mixer, g->hum, (float)(0.15 + 0.6 * fmin(speed / SPEED, 1))), "the hum's volume");
  }
  if (g->stream)
    bk_audio_stream_pump(g->stream); /* with BK_STREAM_READ_THREAD (the default) a reader thread does this */
  if (g->heard) {
    BkAudioBuffer *sound = NULL;
    check(bk_mixer_render(g->mixer, TICK_FRAMES, &sound), "rendering the sound");
    check(bk_audio_buffer_append(g->heard, sound), "keeping the sound");
    bk_audio_buffer_free(sound);
  }
}

/* Reads this frame's input, then advances by `dt` seconds of real time in whole 1/60 s ticks. */
static void play_step(void *user, double dt) {
  Play *g = user;
  BkGamepadEvent pad;
  float mx = 0, my = 0;
  if (g->pads) {
    bk_gamepads_update(g->pads);
    while (bk_gamepads_poll_event(g->pads, &pad) == 1) bk_actions_handle_pad(g->ctl, &pad);
  }
  bk_actions_update(g->ctl);
  Presses p = {pressed(g, "jump"), pressed(g, "music"), pressed(g, "pause"),  pressed(g, "underwater"),
               pressed(g, "echo"), pressed(g, "hum"),   pressed(g, "louder"), pressed(g, "quieter")};
  if (pressed(g, "quit")) g->running = 0;
  bk_actions_value(g->ctl, action(g->ctl, "move_x"), &mx);
  bk_actions_value(g->ctl, action(g->ctl, "move_y"), &my);
  g->acc = fmin(g->acc + dt, 0.25);
  while (g->acc >= STEP - 1e-9) {
    g->acc -= STEP;
    play_tick(g, mx, my, p);
    p = (Presses){0};
  }
}

/* How high the ball is drawn while it jumps, in pixels. */
static int lift_of(const Play *g) {
  double t = (double)g->jump_left / JUMP_TICKS;
  return (int)(40 * 4 * t * (1 - t));
}

/* ---- drawing */

static uint32_t text_color(void) {
  return rgba(235, 235, 245, 255);
}

static uint32_t dim_color(void) {
  return rgba(150, 160, 190, 255);
}

static uint32_t gold_color(void) {
  return rgba(255, 220, 90, 255);
}

static void draw_buses(const Play *g, const Target *t, int x, int y) {
  const uint32_t buses[4] = {BK_BUS_MASTER, g->music_bus, g->sfx_bus, g->pads_bus};
  for (int i = 0; i < 4; i++, y += 20) {
    char name[65];
    size_t n = 0;
    float volume = 0;
    check(bk_mixer_bus_info(g->mixer, buses[i], (uint8_t *)name, sizeof name - 1, &n, NULL, &volume, NULL), "a bus");
    name[n < sizeof name ? n : sizeof name - 1] = 0;
    text(t, g->font, name, x, y, 14, dim_color());
    fill_rect(t, x + 64, y + 2, 150, 12, rgba(40, 44, 66, 255));
    fill_rect(t, x + 64, y + 2, (int)(100 * fmin(i ? volume : g->master, 1.5)), 12, rgba(90, 200, 140, 255));
  }
}

static void draw_panel(const Play *g, const Target *t) {
  const uint32_t background = rgba(12, 12, 20, 255);
  int x = PANEL_X, y = HUD + 20;
  char rows[6][64];
  double at = 0;
  text(t, g->font, "buses", x, y, 16, text_color());
  draw_buses(g, t, x, y + 24);
  y += 24 + 4 * 20 + 8;
  if (g->music_on && bk_mixer_position(g->mixer, g->music, &at) == 1)
    put(rows[0], sizeof rows[0], "music: %s at %.1f s", music_state(g), at / g->rate);
  else
    put(rows[0], sizeof rows[0], "music: %s", music_state(g));
  put(rows[1], sizeof rows[1], "under water: %s", on(is_on(g, g->underwater)));
  put(rows[2], sizeof rows[2], "echo: %s", on(is_on(g, g->echo)));
  put(rows[3], sizeof rows[3], "hum: %s", on(g->hum_on));
  put(rows[4], sizeof rows[4], "voices: %zu", voice_count(g));
  put(rows[5], sizeof rows[5], "coins: %d  jumps: %d", g->coins, g->jumps);
  for (int i = 0; i < 6; i++, y += 20) text(t, g->font, rows[i], x, y, 14, text_color());
  y += 8;
  text(t, g->font, "pads", x, y, 16, text_color());
  y += 24;
  for (int i = 0; i < 4; i++) {
    int lit = bk_sound_board_is_active(g->board, (size_t)i) == 1, left = x + i * 54;
    char number[8];
    BkPad pad;
    put(number, sizeof number, "%d", i + 1);
    fill_rect(t, left, y, 48, 48, lit ? gold_color() : rgba(40, 44, 66, 255));
    outline_rect(t, left, y, 48, 48, 1, rgba(90, 90, 130, 255));
    text(t, g->font, number, left + 4, y + 2, 14, lit ? background : dim_color());
    text(t, g->font, pad_name(g, (size_t)i, &pad), left + 4, y + 28, 12, lit ? background : text_color());
  }
}

static void play_draw(void *user, const Target *t, BkGpuContext *context) {
  const Play *g = user;
  const int walls[WALLS][4] = {{FIELD_X - 4, FIELD_Y, 4, FIELD_H},
                               {FIELD_X + FIELD_W, FIELD_Y, 4, FIELD_H},
                               {FIELD_X, FIELD_Y - 4, FIELD_W, 4},
                               {FIELD_X, FIELD_Y + FIELD_H, FIELD_W, 4}};
  int x = (int)g->x, y = (int)g->y, lift = lift_of(g), cx, cy;
  (void)context;
  fill(t, rgba(12, 12, 20, 255));
  fill_rect(t, FIELD_X, FIELD_Y, FIELD_W, FIELD_H, rgba(26, 28, 44, 255));
  for (int i = 0; i < WALLS; i++)
    fill_rect(t, walls[i][0], walls[i][1], walls[i][2], walls[i][3],
              g->against[i] ? gold_color() : rgba(90, 90, 130, 255));
  coin_at(g, &cx, &cy);
  circle(t, cx, cy, COIN_R, gold_color());
  ring(t, cx, cy, COIN_R, 2, rgba(120, 90, 20, 255));
  circle(t, x, y + 4, BALL_R - 4, rgba(8, 8, 12, 255)); /* the shadow */
  circle(t, x, y - lift, BALL_R, rgba(240, 170, 60, 255));
  if (g->hum_on) ring(t, x, y - lift, BALL_R + 5, 1, rgba(255, 255, 255, 255));
  text(t, g->font, "move: arrows  jump: space  M music  P pause  U water  E echo  H hum  -/= volume  1-4 pads", 10, 12,
       14, dim_color());
  draw_panel(g, t);
  for (int i = 0; i < (int)g->lines.count; i++)
    text(t, g->font, g->lines.last[i], FIELD_X, H - 20 - 18 * ((int)g->lines.count - 1 - i), 14, text_color());
}

/* ---- the game, for a window or a script */

static int play_running(const void *user) {
  return ((const Play *)user)->running;
}

/* Where everything is, for a script's log. */
static void play_state(void *user, char *line, size_t cap) {
  const Play *g = user;
  double at = 0;
  int lit = 0;
  size_t n = put(line, cap, "tick %lu: ball %.3f, %.3f, pan %.3f, lift %d, coins %d, jumps %d, bumps %d, music %s",
                 g->ticks, g->x, g->y, pan_of(g), lift_of(g), g->coins, g->jumps, g->bumps, music_state(g));
  if (g->music_on && bk_mixer_position(g->mixer, g->music, &at) == 1) n += put(line + n, cap - n, " at %.3f", at);
  n += put(line + n, cap - n, ", under water %s, echo %s, hum %s, volume %.1f, voices %zu, pads",
           on(is_on(g, g->underwater)), on(is_on(g, g->echo)), on(g->hum_on), g->master, voice_count(g));
  for (size_t i = 0; i < 4; i++) {
    BkPad pad;
    if (bk_sound_board_is_active(g->board, i) != 1) continue;
    n += put(line + n, cap - n, " %s", pad_name(g, i, &pad));
    lit = 1;
  }
  put(line + n, cap - n, "%s, running: %s", lit ? "" : " none", g->running ? "yes" : "no");
}

/* The sound card, or a silent output where there is none (or with --silent). */
static BkAudioOutput *open_output(int silent) {
  BkAudioOutput *output = NULL;
  uint32_t rate = 0;
  uint16_t channels = 0;
  if (!silent && bk_audio_output_start_default(&output) < 0) {
    char message[512];
    size_t n = bk_last_error_message((uint8_t *)message, sizeof message);
    printf("no sound card (%.*s); playing silently\n", (int)(n < sizeof message ? n : sizeof message), message);
    output = NULL, silent = 1;
  }
  if (!output) check(bk_audio_output_start_silent(RATE, 2, &output), "the silent output");
  bk_audio_output_info(output, &rate, &channels);
  printf("audio: %s output at %u Hz, %u channels\n", silent ? "silent" : "default", rate, channels);
  return output;
}

static void print_names(const Play *g) {
  uint32_t count = 0;
  bk_actions_count(g->ctl, &count);
  printf("actions: ");
  for (uint32_t i = 0; i < count; i++) {
    char name[64];
    size_t n = 0;
    bk_actions_name(g->ctl, i, (uint8_t *)name, sizeof name, &n);
    printf("%s%.*s", i ? ", " : "", (int)n, name);
  }
  printf("\npads: ");
  for (size_t i = 0; i < 4; i++) {
    BkPad pad;
    printf("%s%s (%zu)", i ? ", " : "", pad_name(g, i, &pad), i + 1);
  }
  printf("\n");
}

int main(int argc, char **argv) {
  static Play g;
  Options o = read_options(argc, argv);
  BkMixer *mixer = NULL;
  Game game = {.user = &g,
               .handle = play_handle,
               .step = play_step,
               .draw = play_draw,
               .running = play_running,
               .state = play_state};
  if (o.out) {
    char path[1024];
    Golden golden = golden_new(o.out);
    g.lines.golden = &golden;
    check(bk_mixer_new(RATE, 2, &mixer), "the mixer");
    check(bk_audio_buffer_new(RATE, 2, 0, &g.heard), "the sound heard");
    play_init(&g, mixer, o.out);
    play_script(&golden, beside(__FILE__, "audio_demo.txt", path, sizeof path), &game, W, H);
    golden_path(&golden, "heard.wav", path, sizeof path);
    check(bk_audio_save_wav(g.heard, S(path), BK_WAV_PCM16), "writing the sound");
    play_free(&g);
    bk_mixer_free(mixer);
    golden_close(&golden);
    return 0;
  }
  char own[512] = "";
  const char *folder = option_value(&o, "--dir"), *temporary = getenv("TMPDIR");
  if (folder) {
    if (mkdir(folder, 0777) != 0 && errno != EEXIST) die(folder);
  } else {
    put(own, sizeof own, "%s/bk_audio_demo_XXXXXX", temporary ? temporary : "/tmp");
    folder = mkdtemp(own);
    if (!folder) die("a temporary folder");
  }
  BkAudioOutput *output = open_output(has_option(&o, "--silent"));
  check(bk_audio_output_mixer(output, &mixer), "the output's mixer");
  play_init(&g, mixer, folder);
  check(bk_gamepads_new(&g.pads), "the gamepads");
  print_names(&g);
  BkWindowOptions options = bk_window_options(W, H);
  Stats stats = run_game(&o, "brightkiln audio", &options, &game);
  printf("music: %s, coins: %d, jumps: %d, ticks: %lu\n", music_state(&g), g.coins, g.jumps, g.ticks);
  play_free(&g);
  bk_mixer_free(mixer);
  bk_audio_output_free(output);
  if (own[0]) {
    remove(g.music_path);
    rmdir(own);
  }
  print_summary(&stats);
  return 0;
}

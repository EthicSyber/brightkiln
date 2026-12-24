/* Plays a few sounds through the default sound output, to hear that sound output works.
 *
 *     cc -O2 -ffp-contract=off -Iinclude demos/audio/sound_demo.c -Ltarget/release -lbrightkiln -lm -o sound_demo
 *     ./sound_demo
 *
 * It plays an arpeggio that moves from the left speaker to the right, then a short beat from a soundboard (a kick, and
 * a hi-hat that is cut off by the next one), and prints how the audio thread did. Nothing is read from disk. --silent
 * needs no sound card: it does everything and nothing is heard. --out FOLDER plays nothing either: it writes what would
 * have been heard to sound.wav, with a log. */
#define BK_AUDIO 1
#include "../common/demo_common.h"

enum { RATE = 48000 };

/* Where the sound goes: a sound card, which plays the mixer by itself, or for --out a mixer rendered by hand. */
typedef struct {
  BkMixer *mixer;
  BkAudioBuffer *heard; /* for --out: what was heard so far; else NULL */
  const Golden *golden;
} Speakers;

/* Lets the sound go on for so many milliseconds. */
static void wait_ms(const Speakers *s, int ms) {
  if (!s->heard) {
    struct timespec t = {ms / 1000, ms % 1000 * 1000000L};
    nanosleep(&t, NULL);
    return;
  }
  BkAudioBuffer *sound = NULL;
  size_t frames = (size_t)ms * RATE / 1000, voices = 0;
  float peak = 0;
  check(bk_mixer_render(s->mixer, frames, &sound), "rendering the sound");
  check(bk_audio_buffer_append(s->heard, sound), "keeping the sound");
  check(bk_audio_buffer_level(sound, &peak, NULL), "the peak");
  check(bk_mixer_voices(s->mixer, &voices, NULL), "the voices");
  golden_log(s->golden, "%zu frames, %zu voices left, peak %.6f", frames, voices, peak);
  bk_audio_buffer_free(sound);
}

/* 1. an A major arpeggio, panned from left to right */
static void play_arpeggio(const Speakers *s, uint32_t rate) {
  static const char *const NOTES[4] = {"A4", "C#5", "E5", "A5"};
  for (int i = 0; i < 4; i++) {
    BkAudioBuffer *note = NULL;
    BkPlayOptions options;
    double hz = 0;
    uint64_t sound = 0, voice = 0;
    check(bk_audio_note_frequency(S(NOTES[i]), &hz), NOTES[i]);
    check(bk_audio_tone(BK_WAVE_TRIANGLE, 0.5f, hz, 0.7, rate, 0.4f, &note), "a note");
    check(bk_audio_buffer_envelope(note, 0.01, 0.12, 0.4f, 0.35), "its envelope");
    check(bk_mixer_load(s->mixer, note, &sound), "loading a note");
    bk_audio_buffer_free(note);
    check(bk_play_options_default(&options), "the options");
    options.pan = (float)(-0.8 + 0.5333 * i);
    check(bk_mixer_play(s->mixer, sound, &options, &voice), "playing a note");
    wait_ms(s, 280);
  }
  wait_ms(s, 800);
}

/* 2. a beat from a soundboard: a kick, and a hi-hat whose pads choke each other */
static void play_beat(const Speakers *s, uint32_t rate) {
  BkAudioBuffer *kick_sound = NULL, *hat_sound = NULL;
  BkSoundboard *board = NULL;
  BkPad kick, hat;
  size_t kick_pad = 0, hat_pad = 0;
  uint64_t voice = 0;
  check(bk_audio_sweep(BK_WAVE_SINE, 0.5f, 150, 40, 0.3, rate, 0.9f, BK_SWEEP_EXPONENTIAL, &kick_sound), "the kick");
  check(bk_audio_buffer_envelope(kick_sound, 0.001, 0.25, 0, 0.04), "the kick's envelope");
  check(bk_audio_noise(BK_NOISE_WHITE, 0.25, rate, 0.25f, 7, &hat_sound), "the hi-hat");
  check(bk_audio_buffer_envelope(hat_sound, 0, 0.2, 0, 0.04), "the hi-hat's envelope");
  check(bk_sound_board_new(s->mixer, S("demo beat"), &board), "the soundboard");
  check(bk_pad_default(S("kick"), &kick), "the kick's pad");
  kick.polyphony = 1;
  check(bk_pad_default(S("hat"), &hat), "the hi-hat's pad");
  hat.choke_group = 1, hat.volume = 0.6f, hat.pan = 0.3f;
  check(bk_sound_board_add_pad(board, &kick, kick_sound, &kick_pad), "adding the kick");
  check(bk_sound_board_add_pad(board, &hat, hat_sound, &hat_pad), "adding the hi-hat");
  bk_audio_buffer_free(kick_sound);
  bk_audio_buffer_free(hat_sound);
  for (int step = 0; step < 16; step++) {
    if (step % 4 == 0) check(bk_sound_board_press(board, kick_pad, &voice), "the kick");
    check(bk_sound_board_press(board, hat_pad, &voice), "the hi-hat");
    wait_ms(s, 125); /* 8 steps a second: 120 beats a minute in eighth notes */
  }
  wait_ms(s, 600);
  bk_sound_board_free(board);
}

int main(int argc, char **argv) {
  Options o = read_options(argc, argv);
  BkAudioOutput *output = NULL;
  Speakers s = {0};
  uint32_t rate = RATE;
  if (o.out) {
    char path[1024];
    Golden golden = golden_new(o.out);
    s.golden = &golden;
    check(bk_mixer_new(RATE, 2, &s.mixer), "the mixer");
    check(bk_audio_buffer_new(RATE, 2, 0, &s.heard), "the sound heard");
    play_arpeggio(&s, rate);
    play_beat(&s, rate);
    check(bk_audio_save_wav(s.heard, S(golden_path(&golden, "sound.wav", path, sizeof path)), BK_WAV_PCM16), path);
    bk_audio_buffer_free(s.heard);
    bk_mixer_free(s.mixer);
    golden_close(&golden);
    return 0;
  }
  uint16_t channels = 0;
  BkOutputStatus status;
  check(has_option(&o, "--silent") ? bk_audio_output_start_silent(RATE, 2, &output)
                                   : bk_audio_output_start_default(&output),
        "could not open the sound output");
  check(bk_audio_output_info(output, &rate, &channels), "the sound output");
  check(bk_audio_output_mixer(output, &s.mixer), "the output's mixer");
  printf("sound output open: %u Hz, %u channel(s)\n", rate, channels);
  play_arpeggio(&s, rate);
  play_beat(&s, rate);
  check(bk_audio_output_status(output, &status), "the output's status");
  printf("%llu blocks, %llu frames; %llu blocks lost to contention, %llu to panics\n",
         (unsigned long long)status.callbacks, (unsigned long long)status.frames, (unsigned long long)status.contended,
         (unsigned long long)status.panics);
  bk_mixer_free(s.mixer);
  bk_audio_output_free(output);
  return 0;
}

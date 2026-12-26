/* The audio C API from C: synthesis checked against libm, WAV bytes checked by hand, a mixer, a soundboard, effects,
 * a silent output, and misuse (null, freed and wrong-kind handles; one handle used from several threads).
 * Build: cc -Wall -Wextra -Werror -DBK_AUDIO -Iinclude tests/c/audio_smoke.c -Ltarget/release -lbrightkiln -lpthread -lm */
#include <math.h>
#include <pthread.h>
#include <stdint.h>
#include <stdio.h>
#include <string.h>
#include <time.h>
#include "brightkiln.h"

#define CHECK(cond, code)                                                     \
  do {                                                                        \
    if (!(cond)) {                                                            \
      char msg[256];                                                          \
      size_t n = bk_last_error_message((uint8_t *)msg, sizeof msg - 1);       \
      msg[n < sizeof msg - 1 ? n : sizeof msg - 1] = 0;                       \
      fprintf(stderr, "check %d failed at line %d (%s)\n", code, __LINE__, msg); \
      return code;                                                            \
    }                                                                         \
  } while (0)

static int last_error_contains(const char *needle) {
  char msg[256];
  size_t n = bk_last_error_message((uint8_t *)msg, sizeof msg - 1);
  msg[n < sizeof msg - 1 ? n : sizeof msg - 1] = 0;
  return strstr(msg, needle) != NULL;
}

static uint32_t le32(const uint8_t *p) { return p[0] | p[1] << 8 | p[2] << 16 | (uint32_t)p[3] << 24; }
static uint16_t le16(const uint8_t *p) { return (uint16_t)(p[0] | p[1] << 8); }

struct shared { BkMixer *mixer; uint64_t sound; int failures; };

static void *hammer(void *arg) {
  struct shared *s = arg;
  float block[256];
  for (int i = 0; i < 300; i++) {
    uint64_t v = 0;
    int32_t r = bk_mixer_play(s->mixer, s->sound, NULL, &v);
    if (r != BK_OK && r != BK_ERR_INVALID) s->failures++;
    if (bk_mixer_render_into(s->mixer, block, 256) != BK_OK) s->failures++;
    if (bk_mixer_stop(s->mixer, v, 16) < 0) s->failures++;
  }
  return NULL;
}

int main(void) {
  /* synthesis against libm: a 440 Hz sine at 48 kHz, amplitude 0.5 */
  BkAudioBuffer *tone = NULL;
  CHECK(bk_audio_tone(BK_WAVE_SINE, 0.5f, 440.0, 0.1, 48000, 0.5f, &tone) == BK_OK, 1);
  uint32_t rate = 0; uint16_t ch = 0; size_t frames = 0;
  CHECK(bk_audio_buffer_info(tone, &rate, &ch, &frames) == BK_OK && rate == 48000 && ch == 1 && frames == 4800, 2);
  static float s[4800];
  size_t got = 0;
  CHECK(bk_audio_buffer_read(tone, 0, s, 4800, &got) == BK_OK && got == 4800, 3);
  double worst = 0;
  for (size_t i = 0; i < 4800; i++) {
    double want = 0.5 * sin(2.0 * M_PI * 440.0 * (double)i / 48000.0);
    double d = fabs(want - s[i]);
    if (d > worst) worst = d;
  }
  CHECK(worst < 1e-5, 4);
  double hz = 0;
  CHECK(bk_audio_note_frequency("A4", 2, &hz) == BK_OK && fabs(hz - 440.0) < 1e-9, 5);
  CHECK(fabs(bk_audio_midi_frequency(60) - 261.6255653005986) < 1e-9, 6);

  /* measuring: the tone is a sine of 440 Hz at half amplitude */
  {
    static float mags[2049];
    float strength = 0, found = 0;
    size_t n = 0;
    CHECK(bk_audio_spectrum(s, 4800, 4096, NULL, 0, &n) == BK_OK && n == 2049, 230);
    CHECK(bk_audio_spectrum(s, 4800, 4096, mags, 2049, &n) == BK_OK && n == 2049, 231);
    size_t top = 0;
    for (size_t i = 1; i < n; i++)
      if (mags[i] > mags[top]) top = i;
    CHECK(top == 38, 232); /* 440 / (48000 / 4096) = 37.5 */
    float few[4] = {-1, -1, -1, -1};
    CHECK(bk_audio_spectrum(s, 4800, 4096, few, 3, &n) == BK_OK && n == 2049 && few[2] == mags[2] && few[3] == -1, 233);
    CHECK(bk_audio_spectrum(s, 4800, 1000, mags, 2049, &n) == BK_ERR_INVALID && n == 2049, 234);
    CHECK(bk_audio_spectrum(NULL, 0, 8, mags, 2049, &n) == BK_OK && n == 5 && mags[4] == 0, 235);
    CHECK(bk_audio_spectrum(NULL, 9, 8, mags, 2049, &n) == BK_ERR_NULL, 236);
    CHECK(bk_audio_spectrum(s, 4800, 8, NULL, 5, &n) == BK_ERR_NULL, 237);
    CHECK(bk_audio_spectrum(s, 4800, 8, mags, 5, NULL) == BK_ERR_NULL, 238);
    CHECK(bk_audio_goertzel(s, 4800, 48000, 440.0, &strength) == BK_OK && fabs(strength - 0.5) < 0.01, 239);
    CHECK(bk_audio_goertzel(s, 4800, 48000, 3000.0, &strength) == BK_OK && strength < 0.01, 240);
    CHECK(bk_audio_goertzel(s, 1, 48000, 440.0, &strength) == BK_OK && strength == 0, 241);
    CHECK(bk_audio_goertzel(s, 4800, 48000, 440.0, NULL) == BK_ERR_NULL, 242);
    CHECK(bk_audio_buffer_dominant_frequency(tone, &found) == 1 && fabs(found - 440.0) < 0.5, 243);
    BkAudioBuffer *silent = NULL;
    CHECK(bk_audio_buffer_new(48000, 2, 5000, &silent) == BK_OK, 244);
    CHECK(bk_audio_buffer_dominant_frequency(silent, &found) == 0 && found == 0, 245);
    CHECK(bk_audio_buffer_dominant_frequency(tone, NULL) == BK_ERR_NULL, 246);
    CHECK(bk_audio_buffer_free(silent) == BK_OK, 247);
    CHECK(bk_audio_buffer_dominant_frequency(silent, &found) == BK_ERR_HANDLE, 248);
  }

  /* WAV bytes by hand: RIFF/WAVE, PCM 16-bit mono at 48 kHz, 4800 frames */
  uint8_t *wav = NULL; size_t wav_len = 0;
  CHECK(bk_audio_encode_wav(tone, BK_WAV_PCM16, &wav, &wav_len) == BK_OK, 10);
  CHECK(wav_len >= 44 + 9600 && memcmp(wav, "RIFF", 4) == 0 && memcmp(wav + 8, "WAVE", 4) == 0, 11);
  const uint8_t *fmt = NULL, *data = NULL; uint32_t data_len = 0;
  for (size_t at = 12; at + 8 <= wav_len;) {
    uint32_t len = le32(wav + at + 4);
    if (!memcmp(wav + at, "fmt ", 4)) fmt = wav + at + 8;
    if (!memcmp(wav + at, "data", 4)) { data = wav + at + 8; data_len = len; }
    at += 8 + len + (len & 1);
  }
  CHECK(fmt && data, 12);
  CHECK(le16(fmt) == 1 && le16(fmt + 2) == 1 && le32(fmt + 4) == 48000 && le16(fmt + 14) == 16 && data_len == 9600, 13);
  int16_t third = (int16_t)le16(data + 2 * 30); /* sample 30 */
  CHECK(fabs(third / 32767.0 - 0.5 * sin(2.0 * M_PI * 440.0 * 30 / 48000.0)) < 2.0 / 32767.0, 14);
  BkAudioBuffer *back = NULL;
  CHECK(bk_audio_decode(wav, wav_len, &back) == BK_OK, 15);
  uint8_t name[8];
  CHECK(bk_audio_detect_format(wav, wav_len, name, sizeof name) == 3 && !memcmp(name, "wav", 3), 16);
  printf("synthesis and WAV ok\n");

  /* 0.36: a control's cancel flag stops a decode, a stream open and a seek; statuses come from what went wrong */
  {
    BkControl *c = NULL;
    CHECK(bk_control_new(&c) == BK_OK, 220);
    BkAudioBuffer *again = NULL;
    CHECK(bk_audio_decode_ctl(wav, wav_len, c, &again) == BK_OK && bk_audio_buffer_free(again) == BK_OK, 221);
    BkAudioStream *st = NULL;
    CHECK(bk_audio_stream_open_memory_ctl(wav, wav_len, NULL, &st) == BK_OK, 222);
    CHECK(bk_control_cancel(c) == BK_OK, 223);
    again = NULL;
    CHECK(bk_audio_decode_ctl(wav, wav_len, c, &again) == BK_ERR_CANCELLED && again == NULL, 224);
    CHECK(bk_audio_stream_seek_ctl(st, 100, c) == BK_ERR_CANCELLED, 225);
    CHECK(bk_audio_stream_free(st) == BK_OK && bk_control_free(c) == BK_OK, 226);
    static const uint8_t mp4[16] = { 0, 0, 0, 16, 'f', 't', 'y', 'p', 'M', '4', 'A', ' ', 0, 0, 0, 0 };
    CHECK(bk_audio_decode(mp4, sizeof mp4, &again) == BK_ERR_UNSUPPORTED, 227);
    CHECK(bk_audio_decode((const uint8_t *)"not audio at all", 16, &again) == BK_ERR_DECODE, 228);
  }

  /* streaming the same WAV bytes: every sample checked against the 16-bit values read by hand above */
  {
    BkAudioStream *st = NULL;
    CHECK(bk_audio_stream_open_memory(wav, wav_len, &st) == BK_OK, 200);
    uint32_t sr = 0; uint16_t sc = 0; int64_t sf = 0;
    CHECK(bk_audio_stream_info(st, &sr, &sc, &sf) == BK_OK && sr == 48000 && sc == 1 && sf == 4800, 201);
    uint8_t fname[8]; size_t flen = 0;
    CHECK(bk_audio_stream_format(st, fname, sizeof fname, &flen) == BK_OK && flen == 3 && !memcmp(fname, "wav", 3), 202);
    static float piece[333];
    size_t total = 0, n = 0;
    int bad = 0;
    do {
      CHECK(bk_audio_stream_read(st, piece, 333, &n) == BK_OK, 203);
      for (size_t i = 0; i < n; i++)
        if (piece[i] != (int16_t)le16(data + 2 * (total + i)) / 32768.0f) bad++;
      total += n;
    } while (n > 0);
    CHECK(total == 4800 && bad == 0, 204);
    BkStreamStatus ss;
    CHECK(bk_audio_stream_status(st, &ss) == BK_OK && ss.state == BK_STREAM_DECODER && ss.finished == 1 &&
          ss.position == 4800 && ss.has_error == 0, 205);
    CHECK(bk_audio_stream_seek(st, 1234) == BK_OK, 206);
    CHECK(bk_audio_stream_read(st, piece, 1, &n) == BK_OK && n == 1 &&
          piece[0] == (int16_t)le16(data + 2 * 1234) / 32768.0f, 207);
    CHECK(bk_audio_stream_seek(st, 0) == BK_OK, 208);
    CHECK(bk_audio_stream_pump(st) == BK_ERR_INVALID, 209);
    size_t elen = 99;
    CHECK(bk_audio_stream_error(st, NULL, 0, &elen) == BK_OK && elen == 0, 210);

    /* played by hand-pumping, it sounds exactly like the whole file loaded and played */
    BkMixer *ms = NULL, *ml = NULL;
    CHECK(bk_mixer_new(44100, 2, &ms) == BK_OK && bk_mixer_new(44100, 2, &ml) == BK_OK, 211);
    BkStreamOptions so;
    CHECK(bk_stream_options_default(&so) == BK_OK && so.reading == BK_STREAM_READ_THREAD && so.buffer_seconds == 0.5,
          212);
    so.reading = BK_STREAM_READ_MANUAL;
    so.buffer_seconds = 0.05;
    BkPlayOptions po;
    bk_play_options_default(&po);
    po.pan = 0.25f;
    uint64_t sv = 0, lv = 0, lsnd = 0;
    CHECK(bk_mixer_play_stream(ms, st, &po, &so, &sv) == BK_OK && sv != 0, 213);
    CHECK(bk_mixer_load(ml, back, &lsnd) == BK_OK && bk_mixer_play(ml, lsnd, &po, &lv) == BK_OK, 214);
    CHECK(bk_audio_stream_status(st, &ss) == BK_OK && ss.state == BK_STREAM_PLAYING && ss.capacity_frames > 0, 215);
    CHECK(bk_audio_stream_read(st, piece, 1, &n) == BK_ERR_INVALID, 216);
    uint64_t again = 0;
    CHECK(bk_mixer_play_stream(ms, st, NULL, NULL, &again) == BK_ERR_INVALID, 217);
    static float a[2 * 256], b[2 * 256];
    int differ = 0;
    for (int k = 0; k < 16; k++) { /* the voice is still playing after these 16 blocks */
      if (k == 8) {
        CHECK(bk_mixer_seek(ms, sv, 1u << 30) == BK_ERR_INVALID, 222);
        CHECK(bk_mixer_seek(ms, sv, 777) == 1 && bk_mixer_seek(ml, lv, 777) == 1, 218);
      }
      CHECK(bk_audio_stream_pump(st) >= 0, 219);
      CHECK(bk_mixer_render_into(ms, a, 512) == BK_OK && bk_mixer_render_into(ml, b, 512) == BK_OK, 220);
      if (memcmp(a, b, sizeof a)) differ++;
    }
    CHECK(differ == 0, 221);
    CHECK(bk_mixer_stop(ms, sv, 0) == 1 && bk_mixer_render_into(ms, a, 512) == BK_OK, 223);
    CHECK(bk_audio_stream_status(st, &ss) == BK_OK && ss.state == BK_STREAM_CLOSED, 224);
    CHECK(bk_audio_stream_free(st) == BK_OK && bk_audio_stream_free(st) == BK_ERR_HANDLE, 225);
    CHECK(bk_audio_stream_status((BkAudioStream *)ms, &ss) == BK_ERR_HANDLE, 226);
    CHECK(bk_audio_stream_open("/no/such/file.flac", 18, &st) == BK_ERR_IO, 227);
    CHECK(bk_mixer_free(ms) == BK_OK && bk_mixer_free(ml) == BK_OK, 228);
  }
  bk_buffer_free(wav, wav_len);
  CHECK(bk_audio_buffer_free(back) == BK_OK, 17);
  printf("streaming ok\n");

  /* a mixer: a voice panned hard left plays only on the left */
  BkMixer *m = NULL;
  CHECK(bk_mixer_new(48000, 2, &m) == BK_OK, 20);
  uint64_t snd = 0, voice = 0;
  CHECK(bk_mixer_load(m, tone, &snd) == BK_OK && snd != 0, 21);
  BkPlayOptions opt;
  CHECK(bk_play_options_default(&opt) == BK_OK && opt.loops == 1 && opt.priority == 128, 22);
  opt.pan = -1.0f;
  CHECK(bk_mixer_play(m, snd, &opt, &voice) == BK_OK && bk_mixer_is_playing(m, voice) == 1, 23);
  static float out[2 * 1024];
  CHECK(bk_mixer_render_into(m, out, 2 * 1024) == BK_OK, 24);
  float left = 0, right = 0;
  for (int i = 0; i < 1024; i++) {
    if (fabsf(out[2 * i]) > left) left = fabsf(out[2 * i]);
    if (fabsf(out[2 * i + 1]) > right) right = fabsf(out[2 * i + 1]);
  }
  CHECK(left > 0.3f && right == 0.0f, 25);
  CHECK(bk_mixer_render_into(m, out, 3) == BK_ERR_INVALID, 26); /* not whole stereo frames */

  /* a bus with an effect */
  uint32_t bus = 0;
  CHECK(bk_mixer_add_bus(m, "music", 5, BK_BUS_MASTER, &bus) == BK_OK && bus == 1, 30);
  BkEffect fx;
  CHECK(bk_effect_default(BK_EFFECT_DELAY, &fx) == BK_OK && fx.kind == BK_EFFECT_DELAY, 31);
  fx.time_secs = 0.05f;
  uint64_t effect = 0;
  CHECK(bk_mixer_add_effect(m, BK_TARGET_BUS, bus, SIZE_MAX, &fx, &effect) == BK_OK && effect != 0, 32);
  int32_t bypassed = -1;
  CHECK(bk_mixer_set_effect_bypassed(m, effect, 1) == 1 && bk_mixer_effect_bypassed(m, effect, &bypassed) == 1 && bypassed == 1, 33);
  fx.kind = 99;
  CHECK(bk_mixer_add_effect(m, BK_TARGET_BUS, bus, 0, &fx, &effect) == BK_ERR_INVALID && last_error_contains("effect kind"), 34);
  char bus_name[16]; size_t bus_name_len = 0; float vol = 0;
  CHECK(bk_mixer_bus_info(m, bus, (uint8_t *)bus_name, sizeof bus_name, &bus_name_len, NULL, &vol, NULL) == BK_OK, 35);
  CHECK(bus_name_len == 5 && !memcmp(bus_name, "music", 5) && vol == 1.0f, 36);
  printf("mixer ok\n");

  /* a soundboard over the same mixer */
  BkSoundboard *board = NULL;
  CHECK(bk_sound_board_new(m, "board", 5, &board) == BK_OK, 40);
  BkPad pad;
  CHECK(bk_pad_default("beep", 4, &pad) == BK_OK && pad.polyphony == 4 && pad.choke_group == -1, 41);
  pad.mode = BK_PAD_HOLD;
  size_t index = 9;
  CHECK(bk_sound_board_add_pad(board, &pad, tone, &index) == BK_OK && index == 0, 42);
  uint64_t pv = 0;
  CHECK(bk_sound_board_press(board, 0, &pv) == 1 && bk_sound_board_is_active(board, 0) == 1, 43);
  CHECK(bk_sound_board_release(board, 0) == BK_OK && bk_sound_board_is_active(board, 0) == 0, 44);
  uint8_t *json = NULL; size_t json_len = 0;
  CHECK(bk_sound_board_to_json(board, &json, &json_len) == BK_OK && json_len > 20, 45);
  bk_buffer_free(json, json_len);
  CHECK(bk_sound_board_free(board) == BK_OK, 46);
  printf("soundboard ok\n");

  /* misuse */
  uint64_t dummy = 0;
  CHECK(bk_mixer_play(NULL, snd, NULL, &dummy) == BK_ERR_NULL, 50);
  CHECK(bk_audio_buffer_free(NULL) == BK_OK, 51);
  BkAudioBuffer *gone = NULL;
  CHECK(bk_audio_buffer_new(8000, 1, 10, &gone) == BK_OK, 52);
  CHECK(bk_audio_buffer_free(gone) == BK_OK, 53);
  CHECK(bk_audio_buffer_free(gone) == BK_ERR_HANDLE && last_error_contains("freed"), 54); /* double free */
  CHECK(bk_audio_buffer_gain(gone, 1.0f) == BK_ERR_HANDLE, 55);
  CHECK(bk_audio_buffer_gain((BkAudioBuffer *)m, 1.0f) == BK_ERR_HANDLE && last_error_contains("a mixer"), 56);
  CHECK(bk_mixer_stop(m, 0, 0) == 0 && bk_mixer_stop(m, UINT64_MAX, 0) == 0, 57); /* made-up voice ids */
  CHECK(bk_mixer_play(m, 12345, NULL, &dummy) == BK_ERR_INVALID && last_error_contains("not loaded"), 58);

  /* one mixer from four threads at once: every call is serialised, nothing crashes */
  struct shared sh = { m, snd, 0 };
  pthread_t th[4];
  for (int i = 0; i < 4; i++) pthread_create(&th[i], NULL, hammer, &sh);
  for (int i = 0; i < 4; i++) pthread_join(th[i], NULL);
  CHECK(sh.failures == 0, 59);
  printf("misuse ok\n");

  /* a silent output: the audio thread plays the voice to its end */
  BkAudioOutput *o = NULL;
  CHECK(bk_audio_output_start_silent(44100, 2, &o) == BK_OK, 60);
  BkMixer *om = NULL;
  CHECK(bk_audio_output_mixer(o, &om) == BK_OK, 61);
  uint64_t os = 0, ov = 0;
  CHECK(bk_mixer_load(om, tone, &os) == BK_OK && bk_mixer_play(om, os, NULL, &ov) == BK_OK, 62);
  for (int i = 0; i < 300 && bk_mixer_is_playing(om, ov) == 1; i++) {
    struct timespec ts = { 0, 10 * 1000 * 1000 };
    nanosleep(&ts, NULL);
  }
  CHECK(bk_mixer_is_playing(om, ov) == 0, 63);
  BkOutputStatus st;
  CHECK(bk_audio_output_status(o, &st) == BK_OK && st.callbacks > 0 && st.panics == 0, 64);
  CHECK(bk_audio_output_free(o) == BK_OK && bk_audio_output_free(o) == BK_ERR_HANDLE, 65);
  CHECK(bk_mixer_free(om) == BK_OK, 66);
  printf("output ok\n");

  CHECK(bk_mixer_free(m) == BK_OK && bk_audio_buffer_free(tone) == BK_OK, 70);
  CHECK(bk_audio_live_handles() == 0, 71);
  printf("audio C ABI ok\n");
  return 0;
}

# Audio

brightkiln reads audio files, holds sound in memory, makes sound from nothing, measures it, converts it, and writes
WAV files. Everything here is written in this crate: there are no audio libraries underneath.

Audio is behind the `audio` feature, which is on by default, and is the same from **Rust**, **C** and **Python**: each
section shows all three ([From C](#from-c) lists every C call, [the reference](reference.md#audio) every Python one). Sound output is
written for **macOS**, **Linux** and **Windows** (see [How it is checked](#how-it-is-checked) for what has been run
where). The **mixer**, with its **effects** (filters, delay, reverb, a
compressor, distortion, chorus and flanger), and the **soundboard** render to buffers you can write to a file, which is also
how they are tested. Long files can be [streamed](#streaming): played while they are read.

New to this? Start with [Playing a sound or a song](#playing-a-sound-or-a-song): it is most of what a game needs.

Every example on this page is compiled and run by the tests: the Rust ones by `cargo test`, from the root of the
repository, the C and Python ones by `python/tests/test_docs.py`.

- [Playing a sound or a song](#playing-a-sound-or-a-song)
- [A first example](#a-first-example)
- [Reading files](#reading-files)
- [The formats](#the-formats)
- [AudioBuffer](#audiobuffer)
- [Writing WAV files](#writing-wav-files)
- [Making sound](#making-sound)
- [Measuring sound](#measuring-sound)
- [Changing the sample rate](#changing-the-sample-rate)
- [The mixer](#the-mixer)
- [The soundboard](#the-soundboard)
- [Sound output](#sound-output)
- [From Python](#from-python)
- [From C](#from-c)
- [MP3 notes](#mp3-notes)
- [Limits and errors](#limits-and-errors)
- [How it is checked](#how-it-is-checked)
- [Where the numbers come from](#where-the-numbers-come-from)

## Playing a sound or a song

Playing a sound takes three steps: **open** the speakers, **load** the sound, **play** it. `jump.wav` stands for a file
of your own: WAV, AIFF, CAF, FLAC, Ogg Vorbis or MP3.

```python sound
import time
from brightkiln import audio

speakers = audio.AudioOutput.default()          # 1. open the speakers (once, when your program starts)
mixer = speakers.mixer
jump = mixer.load(audio.load("jump.wav"))       # 2. load the sound (once)

voice = mixer.play(jump)                        # 3. play it, as often as you like
while mixer.is_playing(voice):                  # playing goes on by itself: wait, or the program ends first
    time.sleep(0.05)
```

```rust,no_run
use brightkiln::audio::{decode::decode_file, mixer::PlayOptions, output::AudioOutput};
use std::{thread::sleep, time::Duration};

let speakers = AudioOutput::start_default().unwrap();                 // 1. open the speakers (once)
let jump = speakers.load(&decode_file("jump.wav").unwrap()).unwrap(); // 2. load the sound (once)

// 3. play it, as often as you like
let voice = speakers.with_mixer(|m| m.play(jump, &PlayOptions::default())).unwrap();
while speakers.with_mixer(|m| m.is_playing(voice)) {                  // playing goes on by itself: wait for it
    sleep(Duration::from_millis(50));
}
```

```c sound
#define BK_AUDIO 1
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkAudioOutput *speakers = NULL;
  BkMixer *mixer = NULL;
  BkAudioBuffer *file = NULL;
  uint64_t jump = 0, voice = 0;

  /* 1. open the speakers (once, when your program starts) */
  if (bk_audio_output_start_default(&speakers) || bk_audio_output_mixer(speakers, &mixer)) return 1;
  /* 2. load the sound (once); 8 is the length of its name */
  if (bk_audio_decode_file("jump.wav", 8, &file) || bk_mixer_load(mixer, file, &jump)) return 2;
  /* 3. play it, as often as you like (NULL: the usual volume and pitch) */
  if (bk_mixer_play(mixer, jump, NULL, &voice)) return 3;

  printf("Playing. Press Enter to end.\n");      /* playing goes on by itself: the program must not end first */
  getchar();
  bk_audio_buffer_free(file);
  bk_mixer_free(mixer);
  bk_audio_output_free(speakers);
  return 0;
}
```

In a game you wait for nothing: the game's own loop keeps the program going, and you play a sound when something happens.

**A song** is long, so it is read while it plays instead of being loaded whole. That is one call instead of two:

```python sound
import time
from brightkiln import audio

speakers = audio.AudioOutput.default()
mixer = speakers.mixer
song = mixer.play_stream(audio.AudioStream("song.ogg"))
while mixer.is_playing(song):
    time.sleep(0.05)
```

```rust,no_run
use brightkiln::audio::stream::{StreamDecoder, StreamOptions};
use brightkiln::audio::{mixer::PlayOptions, output::AudioOutput};
use std::{thread::sleep, time::Duration};

let speakers = AudioOutput::start_default().unwrap();
let file = StreamDecoder::open("song.ogg").unwrap();
let (song, _) = speakers.play_stream(file, &PlayOptions::default(), &StreamOptions::default()).unwrap();
while speakers.with_mixer(|m| m.is_playing(song)) {
    sleep(Duration::from_millis(50));
}
```

```c sound
#define BK_AUDIO 1
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkAudioOutput *speakers = NULL;
  BkMixer *mixer = NULL;
  BkAudioStream *file = NULL;
  uint64_t song = 0;
  if (bk_audio_output_start_default(&speakers) || bk_audio_output_mixer(speakers, &mixer)) return 1;
  if (bk_audio_stream_open("song.ogg", 8, &file) || bk_mixer_play_stream(mixer, file, NULL, NULL, &song)) return 2;

  printf("Playing. Press Enter to end.\n");
  getchar();
  bk_audio_stream_free(file);
  bk_mixer_free(mixer);
  bk_audio_output_free(speakers);
  return 0;
}
```

The things most programs want next (`mixer` in Rust is the one `speakers.with_mixer(|mixer| ...)` gives you):

| To | Python | Rust | C |
|---|---|---|---|
| play at half volume | `mixer.play(jump, volume=0.5)` | `PlayOptions { volume: 0.5, ..PlayOptions::default() }` | `opt.volume = 0.5f` |
| repeat until stopped | `loops=0` | `looping: Loop::Forever` | `opt.loops = 0` |
| stop | `mixer.stop(voice)` | `mixer.stop(voice, 0)` | `bk_mixer_stop(mixer, voice, 0)` |
| pause, go on | `mixer.pause(voice)`, `mixer.resume(voice)` | `mixer.pause(voice)`, `mixer.resume(voice)` | `bk_mixer_pause(mixer, voice)`, `bk_mixer_resume(mixer, voice)` |
| change the volume while it plays | `mixer.set_volume(voice, 0.3)` | `mixer.set_volume(voice, 0.3)` | `bk_mixer_set_volume(mixer, voice, 0.3f)` |

In C, `opt` is a `BkPlayOptions` filled by `bk_play_options_default(&opt)`, given to `bk_mixer_play` in place of `NULL`.

**If you hear nothing:**

- The program ended, or `speakers` was closed or dropped, before the sound had played. Keep it for as long as you want
  sound.
- There is no sound output: opening it fails, with the reason. A game that should run anyway can open a silent one
  instead (`AudioOutput.silent()`, `AudioOutput::start_silent(48000, 2)`, `bk_audio_output_start_silent`).
- The file could not be read: the error says whether it is missing, damaged, or a format brightkiln does not read
  (such as `.m4a`; see [The formats](#the-formats)).

The rest of this page is what you can do beyond that: change sounds, make them, mix them, and play them from pads.

## A first example

Read a file, look at it, change it, write it back as WAV. Whatever the format of the file (the contents decide, not
the name), what you get is an `AudioBuffer`.

```rust
use brightkiln::audio::decode::decode_file;
use brightkiln::audio::wav::{encode_wav, WavFormat};

let mut sound = decode_file("tests/assets/audio/tone.flac").unwrap();
println!("{} Hz, {} channel(s), {:.2} s", sound.sample_rate(), sound.channels(), sound.duration_secs());

sound.normalize(0.9).unwrap(); // make the loudest sample 0.9
sound.fade_out(1000);          // the last 1000 frames fade to silence

let bytes = encode_wav(&sound, WavFormat::Pcm16).unwrap();
std::fs::write(std::env::temp_dir().join("brightkiln_doc_first.wav"), bytes).unwrap();
```

```c sound
#define BK_AUDIO 1
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkAudioBuffer *sound = NULL;
  uint32_t rate = 0;
  uint16_t channels = 0;
  size_t frames = 0;
  if (bk_audio_decode_file("jump.wav", 8, &sound)) return 1;
  bk_audio_buffer_info(sound, &rate, &channels, &frames);
  printf("%u Hz, %u channel(s), %.2f s\n", rate, channels, (double)frames / rate);

  if (bk_audio_buffer_normalize(sound, 0.9f, NULL)) return 2;  /* make the loudest sample 0.9 */
  if (bk_audio_buffer_fade_out(sound, 1000)) return 3;         /* the last 1000 frames fade to silence */
  if (bk_audio_save_wav(sound, "first.wav", 9, BK_WAV_PCM16)) return 4;
  bk_audio_buffer_free(sound);
  return 0;
}
```

```python sound
from brightkiln import audio

sound = audio.load("jump.wav")
print(f"{sound.sample_rate} Hz, {sound.channels} channel(s), {sound.duration:.2f} s")

sound.normalize(0.9)      # make the loudest sample 0.9
sound.fade_out(1000)      # the last 1000 frames fade to silence
sound.save_wav("first.wav")
```

Everything that can fail returns `Result<_, AudioError>`: an `AudioError` has a `kind` (`brightkiln::ErrorKind`:
`Decode` for a damaged or unknown file, `Unsupported` for a known format that is not supported, `Io` for a file that
cannot be read, `Limit`, `Device`, `Invalid` for arguments, `Cancelled`) and a `message`, a sentence that says what is
wrong (what it shows when printed). C calls return a negative `BK_ERR_*` code and keep the message for
`bk_last_error_message`; Python raises `audio.AudioError`, with the same `kind` (in lower case) and message.
Nothing in the audio code panics on bad input.

## Reading files

Three functions, all in `brightkiln::audio::decode` (C `bk_audio_decode_file`, `bk_audio_decode` and
`bk_audio_detect_format`; Python `audio.load`, `audio.loads` and `audio.detect_format`):

| Function | What it does |
|---|---|
| `decode_file(path)` | reads a file from disk and decodes it |
| `decode(&bytes)` | decodes a file you already have in memory |
| `detect_format(&bytes)` | says which format the bytes are: `"wav"`, `"aiff"`, `"caf"`, `"flac"`, `"ogg"`, `"mp3"`, `"mp4"` or `"matroska"`, or `None` |

```rust
use brightkiln::audio::decode::{decode, detect_format};

let bytes = std::fs::read("tests/assets/audio/tone.ogg").unwrap();
assert_eq!(detect_format(&bytes), Some("ogg"));
let sound = decode(&bytes).unwrap();
assert_eq!(sound.channels(), 1);
```

```c
#define BK_AUDIO 1
#include <string.h>
#include "brightkiln.h"

int main(void) {
  /* a file in memory: here, one just made */
  BkAudioBuffer *beep = NULL, *sound = NULL;
  uint8_t *bytes = NULL, name[16];
  size_t len = 0;
  if (bk_audio_tone(BK_WAVE_SINE, 0.5f, 440.0, 0.1, 8000, 0.5f, &beep)) return 1;
  if (bk_audio_encode_wav(beep, BK_WAV_PCM16, &bytes, &len)) return 2;

  size_t n = bk_audio_detect_format(bytes, len, name, sizeof name);
  if (n != 3 || memcmp(name, "wav", 3)) return 3;
  uint16_t channels = 0;
  if (bk_audio_decode(bytes, len, &sound) || bk_audio_buffer_info(sound, NULL, &channels, NULL)) return 4;
  bk_buffer_free(bytes, len);
  bk_audio_buffer_free(sound);
  bk_audio_buffer_free(beep);
  return channels == 1 ? 0 : 5;
}
```

```python sound
from brightkiln import audio

data = open("song.ogg", "rb").read()
assert audio.detect_format(data) == "ogg"
sound = audio.loads(data)
assert sound.channels == 2
```

Recognising a format is not the same as supporting it. A few formats are recognised so that the error can say what the
file is:

```rust
use brightkiln::audio::decode::decode_file;
use brightkiln::ErrorKind;

let error = decode_file("tests/assets/audio/tone_aac.m4a").unwrap_err();
assert_eq!(error.kind, ErrorKind::Unsupported);
assert!(error.message.contains("not supported yet"), "{error}");
```

```c
#define BK_AUDIO 1
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  const uint8_t m4a[] = "\0\0\0\x20" "ftypM4A \0\0\0\0M4A mp42isom\0\0\0\0";  /* the start of an .m4a file */
  BkAudioBuffer *sound = NULL;
  uint8_t why[256];
  if (bk_audio_decode(m4a, sizeof m4a - 1, &sound) != BK_ERR_UNSUPPORTED) return 1;
  size_t n = bk_last_error_message(why, sizeof why);
  printf("%.*s\n", (int)(n < sizeof why ? n : sizeof why), (const char *)why);
  return 0;
}
```

```python
from brightkiln import audio

m4a = b"\0\0\0\x20ftypM4A \0\0\0\0M4A mp42isom\0\0\0\0"  # the start of an .m4a file
try:
    audio.loads(m4a)
except audio.AudioError as error:
    assert error.kind == "unsupported" and "not supported yet" in str(error)
else:
    raise AssertionError("it was read")
```

**A long decode can be cancelled.** `decode_on`, `decode_file_on` and the stream's `open_on`, `from_bytes_on` and
`seek_on` take a `brightkiln::Runner` whose cancel flag another thread may set; the decoders check it between frames,
packets and blocks of samples, and the call then fails with `ErrorKind::Cancelled`. With the flag not set, the result
is the plain call's. From C these are `bk_audio_decode_ctl`, `bk_audio_decode_file_ctl`, `bk_audio_stream_open_ctl`,
`bk_audio_stream_open_memory_ctl` and `bk_audio_stream_seek_ctl` with a `BkControl`; from Python, `control=`.

```rust
use brightkiln::audio::decode::decode_file_on;
use brightkiln::Runner;
use std::sync::{atomic::{AtomicBool, Ordering}, Arc};

let stop = Arc::new(AtomicBool::new(false));
let runner = Runner::new(1).with_cancel(stop.clone());
let sound = decode_file_on("tests/assets/audio/tone.flac", &runner).unwrap();
assert!(sound.frames() > 0);
stop.store(true, Ordering::Relaxed); // as another thread would, to stop a decode under way
assert!(decode_file_on("tests/assets/audio/tone.flac", &runner).unwrap_err().is_cancelled());
```

```c sound
#define BK_AUDIO 1
#include "brightkiln.h"

int main(void) {
  BkControl *control = NULL;
  BkAudioBuffer *sound = NULL, *none = NULL;
  if (bk_control_new(&control)) return 1;
  if (bk_audio_decode_file_ctl("jump.wav", 8, control, &sound)) return 2;
  bk_control_cancel(control);  /* as another thread would, to stop a decode under way */
  if (bk_audio_decode_file_ctl("jump.wav", 8, control, &none) != BK_ERR_CANCELLED) return 3;
  bk_audio_buffer_free(sound);
  bk_control_free(control);
  return 0;
}
```

```python sound
import brightkiln as bk
from brightkiln import audio

control = bk.Control()
sound = audio.load("jump.wav", control=control)
assert sound.frames > 0
control.cancel()          # as another thread would, to stop a decode under way
try:
    audio.load("jump.wav", control=control)
except audio.Cancelled:
    pass
else:
    raise AssertionError("it was not cancelled")
```

**A damaged file** gives back what could be decoded before the damage when there is any, and an error when there is
nothing. A file that is cut short decodes up to the cut. A damaged part of an MP3 comes out silent and decoding goes on
with the next frame.

## The formats

| Format | What is read | How it is checked |
|---|---|---|
| **WAV** | PCM 8, 16, 24 and 32 bit; float 32 and 64 bit; A-law; µ-law; IMA ADPCM; Microsoft ADPCM | PCM and float exactly; ADPCM identical to ffmpeg's output |
| **AIFF, AIFF-C** | big-endian PCM 8 to 32 bit; little-endian (`sowt`); float; A-law; µ-law | exactly |
| **CAF** | linear PCM 8 to 32 bit, either byte order; float; A-law; µ-law | exactly |
| **FLAC** | everything the format allows: 1 to 8 channels, 4 to 32 bits | every sample, against an independent encoder |
| **Ogg Vorbis** | what libvorbis writes: 1 to 8 channels, all residue types, channel coupling | within 5e-7 of ffmpeg's decode, sample for sample, and against the true tones the test files were made from |
| **MP3** | MPEG-1, MPEG-2 and MPEG-2.5 Layer III, all nine sample rates (8 to 48 kHz), mono and stereo, constant and variable bit rate | within about 2e-6 of ffmpeg's decode (float rounding), sample for sample |

**Recognised and refused, with a clear message:** AAC and ALAC (`.m4a`, `.mp4`), Opus (also inside Ogg), Matroska and
WebM, WMA.

**Not read:**

- Ogg Vorbis: floor type 0 (an old scheme libvorbis never writes), FLAC, Speex or Opus inside Ogg, and chained
  streams (only the first stream is read). Channel order is checked for 2 and 6 channels.
- MP3: Layers I and II (`.mp1`, `.mp2`), and free-format streams (bit rate index 0). Frames that differ in sample rate
  or channel count from the first one are skipped.

**Written from the standard but not checked against any file**, because no encoder available here makes them: MP3
*mixed blocks* and MP3 *intensity stereo*. They are decoded as the standard says, and the MPEG-2 scalefactor schemes that
encoders other than LAME use are checked against a second formulation of the standard instead of against audio. If you
have files that use them and something sounds wrong, that is where to look.

## AudioBuffer

`AudioBuffer` is a block of audio: **interleaved 32-bit float samples** (one value per channel for each frame), a sample
rate and a channel count. Samples are nominally between -1.0 and 1.0, but nothing is clipped until you write the
buffer out. Samples that are not finite (NaN, infinity) are replaced with silence when they enter a buffer, so they can
never poison a mix.

| Make one | |
|---|---|
| `AudioBuffer::new(rate, channels)` | empty |
| `AudioBuffer::silence(rate, channels, frames)` | silent |
| `AudioBuffer::from_samples(rate, channels, Vec<f32>)` | from interleaved floats |
| `AudioBuffer::from_i16(rate, channels, &[i16])` | from 16-bit integers |

| Look at one | |
|---|---|
| `sample_rate()`, `channels()`, `frames()`, `is_empty()`, `duration_secs()` | the shape |
| `samples()`, `frame(i)`, `into_samples()`, `to_i16()` | the data |
| `peak()`, `rms()` | how loud |

| Change one | |
|---|---|
| `gain(factor)`, `gain_db(db)`, `normalize(target_peak)` | volume (`normalize` returns the gain it applied) |
| `fade_in(frames)`, `fade_out(frames)`, `remove_dc()`, `reverse()` | shaping |
| `slice(start, end)`, `trim_silence(threshold)` | cutting (they return a new buffer) |
| `append(&other)`, `AudioBuffer::concat(&[..])`, `mix_in(&other, offset, gain)` | joining and mixing |
| `to_channels(n)`, `resampled(rate)` | converting |

```rust
use brightkiln::audio::synth::{tone, Waveform};

let mut a = tone(Waveform::Sine, 440.0, 1.0, 44100, 0.5).unwrap(); // 1 second of A, half scale
a.gain_db(-6.0).unwrap();                                           // 6 dB quieter: about half again
assert!((a.peak() - 0.25).abs() < 0.01);

let stereo = a.to_channels(2).unwrap();                             // the same sound in both channels
assert_eq!((stereo.channels(), stereo.frames()), (2, 44100));

let mut mix = stereo.clone();
mix.mix_in(&stereo, 0, 1.0).unwrap();                               // add it to itself: twice as loud
assert!((mix.peak() - 2.0 * stereo.peak()).abs() < 1e-5);
```

```c
#define BK_AUDIO 1
#include <math.h>
#include "brightkiln.h"

int main(void) {
  BkAudioBuffer *a = NULL, *stereo = NULL, *mix = NULL;
  float peak = 0, twice = 0;
  if (bk_audio_tone(BK_WAVE_SINE, 0.5f, 440.0, 1.0, 44100, 0.5f, &a)) return 1;  /* 1 second of A, half scale */
  if (bk_audio_buffer_gain_db(a, -6.0f) || bk_audio_buffer_level(a, &peak, NULL)) return 2;
  if (fabsf(peak - 0.25f) >= 0.01f) return 3;                      /* 6 dB quieter: about half again */

  if (bk_audio_buffer_to_channels(a, 2, &stereo)) return 4;         /* the same sound in both channels */
  uint16_t channels = 0;
  size_t frames = 0;
  bk_audio_buffer_info(stereo, NULL, &channels, &frames);
  if (channels != 2 || frames != 44100) return 5;

  if (bk_audio_buffer_clone(stereo, &mix) || bk_audio_buffer_mix_in(mix, stereo, 0, 1.0f)) return 6;
  bk_audio_buffer_level(stereo, &peak, NULL);
  bk_audio_buffer_level(mix, &twice, NULL);                         /* added to itself: twice as loud */
  bk_audio_buffer_free(mix);
  bk_audio_buffer_free(stereo);
  bk_audio_buffer_free(a);
  return fabsf(twice - 2 * peak) < 1e-5f ? 0 : 7;
}
```

```python
from brightkiln import audio

a = audio.tone(440, 1.0, sample_rate=44100, amplitude=0.5)   # 1 second of A, half scale
a.gain_db(-6)                                                # 6 dB quieter: about half again
assert abs(a.peak() - 0.25) < 0.01

stereo = a.to_channels(2)                                    # the same sound in both channels
assert (stereo.channels, stereo.frames) == (2, 44100)

mix = stereo.copy()
mix.mix_in(stereo)                                           # add it to itself: twice as loud
assert abs(mix.peak() - 2 * stereo.peak()) < 1e-5
```

`append`, `concat` and `mix_in` need buffers with the same sample rate and channel count, and say so in the error if they
do not match. Convert first with `to_channels` and `resampled`.

## Writing WAV files

`brightkiln::audio::wav::encode_wav(&buffer, format)` gives the bytes of a WAV file. Writing them is up to you
(`std::fs::write`). C's `bk_audio_encode_wav` and `bk_audio_save_wav`, and Python's `AudioBuffer.to_wav` and
`AudioBuffer.save_wav`, give the bytes or write the file. The format is one of (C `BK_WAV_PCM16`, `BK_WAV_PCM24` and
`BK_WAV_FLOAT32`; Python `"pcm16"`, `"pcm24"` and `"float32"`):

| `WavFormat` | |
|---|---|
| `Pcm16` | 16-bit integers: the usual choice, plays everywhere (louder than full scale is clipped) |
| `Pcm24` | 24-bit integers: more headroom for further editing |
| `Float32` | 32-bit floats: exact, nothing is clipped |

```rust
use brightkiln::audio::decode::decode;
use brightkiln::audio::synth::{tone, Waveform};
use brightkiln::audio::wav::{encode_wav, WavFormat};

let original = tone(Waveform::Triangle, 330.0, 0.25, 22050, 0.8).unwrap();
let bytes = encode_wav(&original, WavFormat::Float32).unwrap();
assert_eq!(decode(&bytes).unwrap(), original); // float32 loses nothing
```

```c
#define BK_AUDIO 1
#include <string.h>
#include "brightkiln.h"

int main(void) {
  static float before[8000], after[8000];
  BkAudioBuffer *original = NULL, *read = NULL;
  uint8_t *bytes = NULL;
  size_t len = 0, n = 0, m = 0;
  if (bk_audio_tone(BK_WAVE_TRIANGLE, 0.5f, 330.0, 0.25, 22050, 0.8f, &original)) return 1;
  if (bk_audio_encode_wav(original, BK_WAV_FLOAT32, &bytes, &len) || bk_audio_decode(bytes, len, &read)) return 2;
  bk_audio_buffer_read(original, 0, before, 8000, &n);
  bk_audio_buffer_read(read, 0, after, 8000, &m);
  bk_buffer_free(bytes, len);
  bk_audio_buffer_free(read);
  bk_audio_buffer_free(original);
  return n == m && !memcmp(before, after, n * sizeof *before) ? 0 : 3;  /* float32 loses nothing */
}
```

```python
from brightkiln import audio

original = audio.tone(330, 0.25, wave="triangle", sample_rate=22050, amplitude=0.8)
data = original.to_wav("float32")
assert audio.loads(data).samples() == original.samples()   # float32 loses nothing
```

## Making sound

`brightkiln::audio::synth` makes sound from numbers. The oscillators are anti-aliased (PolyBLEP), so high notes do not fold back into audible noise.

| Function | |
|---|---|
| `tone(wave, freq, secs, rate, amplitude)` | a steady tone. `Waveform` is `Sine`, `Square`, `Triangle`, `Saw` or `Pulse(duty)` |
| `sweep(wave, from_hz, to_hz, secs, rate, amplitude, curve)` | a glide. `SweepCurve` is `Linear` or `Exponential` (an even glide in pitch) |
| `noise(kind, secs, rate, amplitude, seed)` | `NoiseKind` is `White`, `Pink` or `Brown`. The same seed gives the same noise |
| `Adsr { attack, decay, sustain, release }` `.apply(&mut buffer)` | the loudness shape of a note |
| `note_frequency("A4")`, `midi_frequency(69.0)` | note names and MIDI numbers to hertz |

```rust
use brightkiln::audio::synth::{note_frequency, noise, sweep, tone, Adsr, NoiseKind, SweepCurve, Waveform};

let a4 = note_frequency("A4").unwrap();
assert!((a4 - 440.0).abs() < 1e-9);

let mut note = tone(Waveform::Saw, note_frequency("C4").unwrap(), 0.5, 44100, 0.6).unwrap();
Adsr { attack: 0.01, decay: 0.1, sustain: 0.6, release: 0.2 }.apply(&mut note).unwrap();
assert!(note.frame(note.frames() - 1)[0].abs() < 0.01); // it dies away to nothing

let _glide = sweep(Waveform::Sine, 200.0, 2000.0, 1.0, 44100, 0.5, SweepCurve::Exponential).unwrap();
let _rain = noise(NoiseKind::Pink, 1.0, 44100, 0.3, 42).unwrap();
```

```c
#define BK_AUDIO 1
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkAudioBuffer *a = NULL, *hiss = NULL, *part = NULL;
  double hz = 0;
  if (bk_audio_note_frequency("A4", 2, &hz) || hz != 440.0 || bk_audio_midi_frequency(81) != 880.0) return 1;
  if (bk_audio_tone(BK_WAVE_SQUARE, 0.5f, hz, 0.5, 8000, 0.5f, &a)) return 2;
  if (bk_audio_noise(BK_NOISE_PINK, 0.25, 8000, 0.1f, 7, &hiss)) return 3;
  if (bk_audio_buffer_mix_in(a, hiss, 2000, 1.0f) || bk_audio_buffer_fade_out(a, 800)) return 4;
  float factor = 0, peak = 0;
  if (bk_audio_buffer_normalize(a, 0.8f, &factor) || bk_audio_buffer_level(a, &peak, NULL)) return 5;
  if (bk_audio_buffer_slice(a, 0, 1000, &part)) return 6;
  uint32_t rate = 0;
  uint16_t channels = 0;
  size_t frames = 0;
  bk_audio_buffer_info(part, &rate, &channels, &frames);
  printf("%u Hz, %u channel(s), %zu frames, peak %.2f\n", rate, channels, frames, peak);

  uint8_t *wav = NULL;
  size_t len = 0;
  char name[8];
  if (bk_audio_encode_wav(part, BK_WAV_PCM16, &wav, &len)) return 7;
  size_t name_len = bk_audio_detect_format(wav, len, (uint8_t *)name, sizeof name);
  printf("%.*s, %zu bytes\n", (int)name_len, name, len);
  bk_buffer_free(wav, len);
  bk_audio_buffer_free(part);
  bk_audio_buffer_free(hiss);
  bk_audio_buffer_free(a);
  return frames == 1000 && name_len == 3 ? 0 : 8;
}
```

```python
from brightkiln import audio

assert abs(audio.note_frequency("A4") - 440) < 1e-9

note = audio.tone(audio.note_frequency("C4"), 0.5, wave="saw", sample_rate=44100, amplitude=0.6)
note.envelope(attack=0.01, decay=0.1, sustain=0.6, release=0.2)
assert abs(note.samples()[-1]) < 0.01                      # it dies away to nothing

glide = audio.sweep(200, 2000, 1.0, amplitude=0.5, curve="exponential")
rain = audio.noise(1.0, kind="pink", amplitude=0.3, seed=42)
```

## Measuring sound

`brightkiln::audio::analysis` in Rust, `bk_audio_spectrum`, `bk_audio_goertzel` and `bk_audio_buffer_dominant_frequency` in
C, `audio.spectrum`, `audio.goertzel` and `AudioBuffer.dominant_frequency` in Python:

| Function | |
|---|---|
| `spectrum(&samples, size)` | the magnitude of each frequency, as `size / 2 + 1` values from 0 Hz up to half the sample rate. `size` is a power of two, 2 to 2^20. A full-scale sine reads about 1.0 |
| `goertzel(&samples, rate, freq_hz)` | the strength at one frequency (any frequency, not only FFT bins) |
| `dominant_frequency(&buffer)` | the frequency of the strongest component, or nothing for silence and for less than 256 frames |

`spectrum` and `goertzel` take the samples of **one channel**. A stereo buffer's samples are interleaved (left, right, left,
...), and measured as they are they give wrong frequencies, so mix the buffer down to one channel first; Python refuses a
buffer of more. `dominant_frequency` averages the channels itself, and measures up to 65536 frames from the middle of the
sound. It finds the strongest component, not the note: in the sound of an instrument that can be an overtone.

```rust
use brightkiln::audio::analysis::{dominant_frequency, goertzel, spectrum};
use brightkiln::audio::synth::{tone, Waveform};

let sound = tone(Waveform::Sine, 1000.0, 1.0, 44100, 0.8).unwrap();
let pitch = dominant_frequency(&sound).unwrap();
assert!((pitch - 1000.0).abs() < 2.0, "{pitch}");

assert!(goertzel(sound.samples(), 44100, 1000.0) > 0.7); // it is there
assert!(goertzel(sound.samples(), 44100, 3000.0) < 0.05); // and this is not
assert_eq!(spectrum(sound.samples(), 4096).unwrap().len(), 2049);
```

In C, `bk_audio_spectrum` writes as many magnitudes as there is room for and gives their full number, so a call with no room
asks for it; and `bk_audio_buffer_dominant_frequency` returns 1 for found and 0 for nothing there (failures are negative).

```c
#define BK_AUDIO 1
#include "brightkiln.h"

int main(void) {
  BkAudioBuffer *sound = NULL;
  static float samples[44100], magnitudes[2049];
  float pitch = 0, there = 0, not_there = 0;
  size_t n = 0;
  if (bk_audio_tone(BK_WAVE_SINE, 0.5f, 1000.0, 1.0, 44100, 0.8f, &sound)) return 1;
  if (bk_audio_buffer_dominant_frequency(sound, &pitch) != 1 || pitch < 998 || pitch > 1002) return 2;
  if (bk_audio_buffer_read(sound, 0, samples, 44100, &n)) return 3;
  if (bk_audio_goertzel(samples, n, 44100, 1000.0, &there) || there < 0.7f) return 4;
  if (bk_audio_goertzel(samples, n, 44100, 3000.0, &not_there) || not_there > 0.05f) return 5;
  if (bk_audio_spectrum(samples, 44100, 4096, magnitudes, 2049, &n) || n != 2049) return 6;
  bk_audio_buffer_free(sound);
  return 0;
}
```

```python
from brightkiln import audio

sound = audio.tone(1000, 1.0, sample_rate=44100, amplitude=0.8)
assert abs(sound.dominant_frequency() - 1000) < 2

assert audio.goertzel(sound, 1000) > 0.7   # it is there
assert audio.goertzel(sound, 3000) < 0.05  # and this is not

magnitudes = audio.spectrum(sound, 4096)
loudest = max(range(len(magnitudes)), key=magnitudes.__getitem__)
assert abs(loudest * sound.sample_rate / 4096 - 1000) < 11  # the steps are 10.8 Hz apart
```

## Changing the sample rate

`buffer.resampled(rate)` converts with a windowed-sinc filter that is anti-aliased when it lowers the rate (frequencies
the new rate cannot hold are removed first, not folded back as noise). The result has `round(frames * new / old)` frames.
`brightkiln::audio::resample::resample(&samples, channels, from, to)` does the same on a plain slice.

```rust
use brightkiln::audio::synth::{tone, Waveform};

let one_second = tone(Waveform::Sine, 440.0, 1.0, 44100, 0.5).unwrap();
let at_48k = one_second.resampled(48000).unwrap();
assert_eq!((at_48k.sample_rate(), at_48k.frames()), (48000, 48000));
```

```c
#define BK_AUDIO 1
#include "brightkiln.h"

int main(void) {
  BkAudioBuffer *one_second = NULL, *at_48k = NULL;
  uint32_t rate = 0;
  size_t frames = 0;
  if (bk_audio_tone(BK_WAVE_SINE, 0.5f, 440.0, 1.0, 44100, 0.5f, &one_second)) return 1;
  if (bk_audio_buffer_resample(one_second, 48000, &at_48k)) return 2;
  bk_audio_buffer_info(at_48k, &rate, NULL, &frames);
  bk_audio_buffer_free(at_48k);
  bk_audio_buffer_free(one_second);
  return rate == 48000 && frames == 48000 ? 0 : 3;
}
```

```python
from brightkiln import audio

at_48k = audio.tone(440, 1.0, sample_rate=44100).resampled(48000)
assert (at_48k.sample_rate, at_48k.frames) == (48000, 48000)
```

## The mixer

`brightkiln::audio::mixer::Mixer` plays many sounds at once into one stream. It does not touch the sound card: you ask it
for audio with `render(frames)` (or `render_into(&mut slice)`) and do what you like with the result, such as writing a WAV
file. A [sound output](#sound-output) does the same thing for each block the device wants.

| Word | Meaning |
|---|---|
| **sound** | audio you have loaded with `mixer.load(&buffer)`. It is converted once to the mixer's sample rate and to mono or stereo (more channels are mixed down), so playing it costs no conversion. You get a `SoundId` |
| **voice** | one playing instance of a sound, started with `mixer.play(sound, &options)`. You get a `VoiceId`. Play the same sound ten times and you have ten voices. When a voice ends, its id refers to nothing, and using it is harmless |
| **bus** | a channel strip with a volume and a mute. A voice plays into a bus, and a bus plays into its parent. The tree ends at the **master**, `BusId::MASTER` |

```rust
use brightkiln::audio::mixer::{Mixer, PlayOptions};
use brightkiln::audio::synth::{tone, Waveform};

let mut mixer = Mixer::new(44100, 2).unwrap(); // 44.1 kHz, stereo
let note = mixer.load(&tone(Waveform::Sine, 440.0, 0.5, 44100, 0.5).unwrap()).unwrap();

mixer.play(note, &PlayOptions { pan: -0.8, ..PlayOptions::default() }).unwrap();            // on the left
mixer.play(note, &PlayOptions { pan: 0.8, pitch: 1.5, ..PlayOptions::default() }).unwrap(); // on the right, a fifth up

let one_second = mixer.render(44100).unwrap();
assert_eq!((one_second.channels(), one_second.frames()), (2, 44100));
assert!(one_second.peak() > 0.1);
assert_eq!(mixer.voice_count(), 0); // both were shorter than a second, and have ended
```

```c
#define BK_AUDIO 1
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkAudioBuffer *beep = NULL, *out = NULL;
  BkMixer *mixer = NULL;
  uint64_t sound = 0, voice = 0;
  if (bk_audio_tone(BK_WAVE_SINE, 0.5f, 880.0, 0.1, 48000, 0.5f, &beep) || bk_mixer_new(48000, 2, &mixer)) return 1;
  BkPlayOptions opt;
  bk_play_options_default(&opt);
  opt.pan = -0.5f;
  if (bk_mixer_load(mixer, beep, &sound) || bk_mixer_play(mixer, sound, &opt, &voice)) return 2;
  if (bk_mixer_render(mixer, 4800, &out)) return 3;
  float peak = 0;
  bk_audio_buffer_level(out, &peak, NULL);
  printf("peak %.3f\n", peak);
  bk_audio_buffer_free(out);
  bk_mixer_free(mixer);
  bk_audio_buffer_free(beep);
  return 0;
}
```

```python
from brightkiln import audio

mixer = audio.Mixer(44100, 2)                            # 44.1 kHz, stereo
note = mixer.load(audio.tone(440, 0.5, sample_rate=44100))

mixer.play(note, pan=-0.8)                               # on the left
mixer.play(note, pan=0.8, pitch=1.5)                     # on the right, a fifth up

one_second = mixer.render(44100)
assert (one_second.channels, one_second.frames) == (2, 44100)
assert one_second.peak() > 0.1
assert mixer.voice_count == 0                            # both were shorter than a second, and have ended
```

### What a voice can do

`PlayOptions::default()` plays a sound once, at full volume, centred, at its own pitch, into the master. Everything else is a
field you can set:

| Option | |
|---|---|
| `volume` | linear, 0.0 to 16.0 (more counts as 16) |
| `pan` | -1.0 (left) to 1.0 (right) |
| `pitch` | playback speed, 1/16 to 16: 2.0 is an octave up and twice as fast |
| `looping` | `Loop::Off`, `Loop::Forever`, or `Loop::Times(n)` (n times in all) |
| `loop_start`, `loop_end` | loop a region of the sound instead of all of it (frames) |
| `bus` | which bus it plays into |
| `priority` | 0 to 255: who is taken when the voices run out (below) |
| `delay_frames` | start this many frames after the next block begins |
| `start_frame` | start this far into the sound |
| `fade_in_frames` | fade in over this many frames |

While a voice plays you can `set_volume`, `set_pan` and `set_pitch`, `pause` and `resume` it, and `stop(voice, fade_frames)` it
(a fade of 0 stops it at once). `is_playing` and `position` ask about it, and `take_events()` reports each voice that finished
(`MixerEvent::Finished`) or was taken (`MixerEvent::Stolen`).

```rust
use brightkiln::audio::mixer::{Loop, Mixer, MixerEvent, PlayOptions};
use brightkiln::audio::synth::{tone, Waveform};

let mut mixer = Mixer::new(44100, 2).unwrap();
let hum = mixer.load(&tone(Waveform::Triangle, 110.0, 0.1, 44100, 0.4).unwrap()).unwrap();

let options = PlayOptions { looping: Loop::Forever, fade_in_frames: 4410, ..PlayOptions::default() };
let voice = mixer.play(hum, &options).unwrap();
mixer.render(44100).unwrap(); // a whole second, ten times the length of the sound: it loops
assert!(mixer.is_playing(voice));

mixer.stop(voice, 2205); // fade out over 50 ms
mixer.render(4410).unwrap();
assert!(!mixer.is_playing(voice));
assert_eq!(mixer.take_events(), vec![MixerEvent::Finished(voice)]);
```

```c
#define BK_AUDIO 1
#include "brightkiln.h"

int main(void) {
  static float block[2 * 44100];
  BkAudioBuffer *tone = NULL;
  BkMixer *mixer = NULL;
  uint64_t hum = 0, voice = 0;
  if (bk_audio_tone(BK_WAVE_TRIANGLE, 0.5f, 110.0, 0.1, 44100, 0.4f, &tone) || bk_mixer_new(44100, 2, &mixer)) return 1;
  if (bk_mixer_load(mixer, tone, &hum)) return 2;

  BkPlayOptions opt;
  bk_play_options_default(&opt);
  opt.loops = 0;                                    /* for ever */
  opt.fade_in_frames = 4410;
  if (bk_mixer_play(mixer, hum, &opt, &voice)) return 3;
  bk_mixer_render_into(mixer, block, 2 * 44100);    /* a whole second, ten times the sound's length: it loops */
  if (bk_mixer_is_playing(mixer, voice) != 1) return 4;

  bk_mixer_stop(mixer, voice, 2205);                /* fade out over 50 ms */
  bk_mixer_render_into(mixer, block, 2 * 4410);
  if (bk_mixer_is_playing(mixer, voice) != 0) return 5;
  BkMixerEvent event;
  size_t n = 0;
  bk_mixer_take_events(mixer, &event, 1, &n);
  bk_mixer_free(mixer);
  bk_audio_buffer_free(tone);
  return n == 1 && event.kind == BK_MIXER_EVENT_FINISHED && event.voice == voice ? 0 : 6;
}
```

```python
from brightkiln import audio

mixer = audio.Mixer(44100, 2)
hum = mixer.load(audio.tone(110, 0.1, wave="triangle", sample_rate=44100, amplitude=0.4))

voice = mixer.play(hum, loops=0, fade_in=4410)           # 0: until it is stopped
mixer.render(44100)                                      # a whole second, ten times the sound's length: it loops
assert mixer.is_playing(voice)

mixer.stop(voice, fade=2205)                             # fade out over 50 ms
mixer.render(4410)
assert not mixer.is_playing(voice)
assert mixer.events() == [("finished", voice)]
```

**Pan.** A mono sound is panned with a constant-power law, so it keeps its loudness wherever it sits (3 dB down in each
side at the centre). A stereo sound is *balanced* instead: at the centre it passes unchanged, and panning left or right
turns the other side down in a straight line. On a mono mixer there is no pan, and a stereo sound is mixed down.

**Pitch** is interpolated with a cubic, and at exactly 1.0 the samples are copied untouched.

**No clicks.** Changes to a voice's volume or pan, a bus's volume or mute, and fades, pause and resume are all smoothed over
5 ms. A bus that has not played yet starts at the volume you gave it.

**When the voices run out.** A mixer plays up to 64 voices by default (`set_max_voices`, up to 1024). A new voice takes
the least important voice, the oldest of those at equal priority, and a `Stolen` event says which. If every voice is *more*
important than the new one, the new one is refused with an error.

### Buses, the master and the limiter

```rust
use brightkiln::audio::mixer::{BusId, Loop, Mixer, PlayOptions};
use brightkiln::audio::synth::{tone, Waveform};

let mut mixer = Mixer::new(44100, 2).unwrap();
let music = mixer.add_bus("music", BusId::MASTER).unwrap();
let effects = mixer.add_bus("effects", BusId::MASTER).unwrap();
mixer.set_bus_volume(music, 0.4).unwrap();

let drone = mixer.load(&tone(Waveform::Square, 55.0, 0.1, 44100, 0.9).unwrap()).unwrap();
let beep = mixer.load(&tone(Waveform::Sine, 880.0, 0.1, 44100, 0.9).unwrap()).unwrap();
mixer.play(drone, &PlayOptions { bus: music, looping: Loop::Forever, ..PlayOptions::default() }).unwrap();
mixer.play(beep, &PlayOptions { bus: effects, looping: Loop::Forever, ..PlayOptions::default() }).unwrap();

// the limiter: whatever is playing, the output never goes above 0.95. It comes back up over 100 ms
mixer.set_limiter(true, 0.95, 0.1).unwrap();
assert!(mixer.render(22050).unwrap().peak() <= 0.95);

mixer.set_bus_muted(music, true).unwrap(); // the music goes quiet (smoothly); the effects carry on
```

```c
#define BK_AUDIO 1
#include "brightkiln.h"

int main(void) {
  BkAudioBuffer *low = NULL, *high = NULL, *out = NULL;
  BkMixer *mixer = NULL;
  uint32_t music = 0, effects = 0;
  uint64_t drone = 0, beep = 0, voice = 0;
  if (bk_mixer_new(44100, 2, &mixer)) return 1;
  if (bk_mixer_add_bus(mixer, "music", 5, BK_BUS_MASTER, &music)) return 2;
  if (bk_mixer_add_bus(mixer, "effects", 7, BK_BUS_MASTER, &effects)) return 3;
  bk_mixer_set_bus_volume(mixer, music, 0.4f);

  if (bk_audio_tone(BK_WAVE_SQUARE, 0.5f, 55.0, 0.1, 44100, 0.9f, &low)) return 4;
  if (bk_audio_tone(BK_WAVE_SINE, 0.5f, 880.0, 0.1, 44100, 0.9f, &high)) return 5;
  if (bk_mixer_load(mixer, low, &drone) || bk_mixer_load(mixer, high, &beep)) return 6;
  BkPlayOptions opt;
  bk_play_options_default(&opt);
  opt.loops = 0;
  opt.bus = music;
  if (bk_mixer_play(mixer, drone, &opt, &voice)) return 7;
  opt.bus = effects;
  if (bk_mixer_play(mixer, beep, &opt, &voice)) return 8;

  /* the limiter: whatever is playing, the output never goes above 0.95. It comes back up over 100 ms */
  float peak = 0;
  if (bk_mixer_set_limiter(mixer, 1, 0.95f, 0.1) || bk_mixer_render(mixer, 22050, &out)) return 9;
  bk_audio_buffer_level(out, &peak, NULL);

  bk_mixer_set_bus_muted(mixer, music, 1);  /* the music goes quiet (smoothly); the effects carry on */
  bk_audio_buffer_free(out);
  bk_audio_buffer_free(high);
  bk_audio_buffer_free(low);
  bk_mixer_free(mixer);
  return peak <= 0.95f ? 0 : 10;
}
```

```python
from brightkiln import audio

mixer = audio.Mixer(44100, 2)
music = mixer.add_bus("music")
effects = mixer.add_bus("effects")
mixer.set_bus_volume(music, 0.4)

drone = mixer.load(audio.tone(55, 0.1, wave="square", sample_rate=44100, amplitude=0.9))
beep = mixer.load(audio.tone(880, 0.1, sample_rate=44100, amplitude=0.9))
mixer.play(drone, bus=music, loops=0)
mixer.play(beep, bus=effects, loops=0)

# the limiter: whatever is playing, the output never goes above 0.95. It comes back up over 100 ms
mixer.set_limiter(True, ceiling=0.95, release=0.1)
assert mixer.render(22050).peak() <= 0.951               # (a float32 0.95, read as a Python float)

mixer.set_bus_muted(music, True)                         # the music goes quiet (smoothly); the effects carry on
```

A bus plays into its parent, so a volume on a bus multiplies with the volumes above it. `add_bus(name, parent)` makes a bus
(names are unique, "master" is taken, and a mixer has at most 64). `bus_by_name`, `bus_name`, `bus_parent`, `bus_volume` and
`bus_muted` look them up. `set_master_volume` is the master bus's volume.

The **limiter** is off until you turn it on with `set_limiter(on, ceiling, release_seconds)`. When it is on, a peak is
brought down at once, so the output never exceeds the ceiling, and the level returns over the release time. Sound below the
ceiling is not touched at all.

### Effects

Effects go on a voice or on a bus. They are in `brightkiln::audio::effects`, and the mixer runs them.

```rust
use brightkiln::audio::effects::{Chorus, Compressor, Delay, Filter, Reverb};
use brightkiln::audio::mixer::{BusId, EffectTarget, Mixer, PlayOptions};
use brightkiln::audio::synth::{tone, Waveform};

let mut mixer = Mixer::new(48000, 2).unwrap();
let hall = mixer.add_bus("hall", BusId::MASTER).unwrap();
mixer.add_effect(EffectTarget::Bus(hall), Reverb { decay_secs: 2.5, ..Reverb::default() }).unwrap();
mixer.add_effect(EffectTarget::Bus(BusId::MASTER), Compressor::default()).unwrap();

let note = mixer.load(&tone(Waveform::Saw, 220.0, 0.3, 48000, 0.5).unwrap()).unwrap();
let voice = mixer.play(note, &PlayOptions { bus: hall, ..PlayOptions::default() }).unwrap();
let sweep = mixer.add_effect(EffectTarget::Voice(voice), Filter::low_pass(400.0)).unwrap();
mixer.add_effect(EffectTarget::Voice(voice), Delay { time_secs: 0.12, ..Delay::default() }).unwrap();

mixer.render(4800).unwrap();
mixer.set_effect(sweep, Filter::low_pass(4000.0)).unwrap(); // glides there over 20 ms: no click
mixer.render(48000).unwrap();
assert!(mixer.is_playing(voice)); // the note was 0.3 s, but its echoes are still ringing

let wide = mixer.add_effect(EffectTarget::Bus(hall), Chorus::default()).unwrap();
mixer.set_effect_bypassed(wide, true);
mixer.remove_effect(wide);
```

```c
#define BK_AUDIO 1
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkAudioBuffer *blip = NULL;
  BkMixer *m = NULL;
  if (bk_audio_tone(BK_WAVE_TRIANGLE, 0.5f, 330.0, 0.05, 8000, 0.5f, &blip) || bk_mixer_new(8000, 2, &m)) return 1;
  uint64_t sound = 0, a = 0, b = 0, fx_id = 0;
  uint32_t sfx = 0, found = 0;
  if (bk_mixer_load(m, blip, &sound) || bk_mixer_add_bus(m, "sfx", 3, BK_BUS_MASTER, &sfx)) return 2;
  if (bk_mixer_bus_by_name(m, "sfx", 3, &found) != 1 || found != sfx) return 3;

  BkEffect fx;
  bk_effect_default(BK_EFFECT_FILTER, &fx);
  fx.filter_kind = BK_FILTER_LOW_PASS;
  fx.freq_hz = 1200.0f;
  if (bk_mixer_add_effect(m, BK_TARGET_BUS, sfx, SIZE_MAX, &fx, &fx_id)) return 4;
  bk_mixer_set_bus_volume(m, sfx, 0.8f);

  BkPlayOptions opt;
  bk_play_options_default(&opt);
  opt.bus = sfx;
  if (bk_mixer_play(m, sound, &opt, &a)) return 5;
  opt.loops = 0;                                    /* for ever */
  if (bk_mixer_play(m, sound, &opt, &b)) return 6;
  bk_mixer_set_pan(m, b, 0.75f);

  static float block[2 * 800];
  bk_mixer_render_into(m, block, 2 * 800);          /* 0.1 s: voice a has ended, b loops */
  if (bk_mixer_stop(m, b, 80) != 1) return 7;
  bk_mixer_render_into(m, block, 2 * 800);

  BkMixerEvent ev[8];
  size_t n = 0, playing = 0, max = 0;
  bk_mixer_take_events(m, ev, 8, &n);
  for (size_t i = 0; i < n; i++)
    printf("voice %s: %s\n", ev[i].voice == a ? "a" : "b", ev[i].kind == BK_MIXER_EVENT_FINISHED ? "finished" : "stolen");
  bk_mixer_voices(m, &playing, &max);
  printf("%zu playing of %zu, effect still there: %d\n", playing, max, bk_mixer_set_effect_bypassed(m, fx_id, 1));
  bk_mixer_free(m);
  bk_audio_buffer_free(blip);
  return n == 2 && playing == 0 ? 0 : 8;
}
```

```python
from brightkiln import audio

mixer = audio.Mixer(48000, 2)
hall = mixer.add_bus("hall")
mixer.add_effect(audio.Reverb(decay_secs=2.5), bus=hall)
mixer.add_effect(audio.Compressor(), bus=audio.MASTER)

note = mixer.load(audio.tone(220, 0.3, wave="saw"))
voice = mixer.play(note, bus=hall)
sweep = mixer.add_effect(audio.Filter("low_pass", 400), voice=voice)
mixer.add_effect(audio.Delay(time_secs=0.12), voice=voice)

mixer.render(4800)
mixer.set_effect(sweep, audio.Filter("low_pass", 4000))  # glides there over 20 ms: no click
mixer.render(48000)
assert mixer.is_playing(voice)                           # the note was 0.3 s, but its echoes are still ringing

wide = mixer.add_effect(audio.Chorus(), bus=hall)
mixer.set_bypassed(wide)
mixer.remove_effect(wide)
```

| Effect | What it does | Settings |
|---|---|---|
| `Filter` | a second-order filter: `LowPass`, `HighPass`, `BandPass`, `Notch`, `Peak`, `LowShelf`, `HighShelf` | frequency, Q, gain (peak and shelves) |
| `Delay` | echoes, each `feedback` times the last; optional damping and ping-pong | time (up to 10 s), feedback, damping frequency |
| `Reverb` | a feedback delay network of eight lines with diffusion and a pre-delay | decay time (to -60 dB), pre-delay, damping, width |
| `Compressor` | turns loud sound down; stereo-linked, peak-sensing, soft knee | threshold, ratio, knee, attack, release, makeup gain |
| `Distortion` | a waveshaper: `SoftClip` (tanh), `HardClip`, `Foldback`, or your own `Curve` | drive, output gain |
| `Chorus` | copies of the sound under a moving delay; `Chorus::flanger()` is the flanger | rate, depth, delay, feedback, voices (1 to 4), stereo spread |

Every effect also has a `mix`, from 0.0 (dry) to 1.0 (only the effect). Each field's range is in its documentation; a
value outside it is clamped (`mixer.effect(id)` gives back what is in use), and a value that is not a number is an error.

**Where they sit.** A voice's sound goes through its effects first, then its volume, pan and fades, so a fade or a stop
with a fade takes the effects with it. When the sound itself ends, the voice keeps playing (`is_playing` stays true and
`Finished` waits) while its effects ring out over silence, until they have been quiet (below -120 dB) for longer than they
can hold sound, or for 30 seconds at most, when it fades out. Stopping a voice with no fade ends it at once. A bus's effects
work on everything that plays into it, before the bus's volume; the master's come before the limiter.

**No clicks.** Every change of setting glides over 20 ms, and a filter can even change kind while it plays. Changing a
delay time (or the reverb's pre-delay) crossfades from the old echo to the new one over 30 ms instead of gliding, which
would bend the pitch. Adding an effect to something already playing fades it in; `remove_effect` fades it out first;
`set_effect_bypassed` crossfades to the dry sound, after which the effect does no work. Brought back, it starts from
silence. `set_effect` keeps the kind of effect: a filter stays a filter.

**Block sizes.** Effects work frame by frame and their glides count frames, so a mixer with effects, even while their
settings change, gives the same sound to the last bit whether it is rendered in blocks of 1 frame or 5000.

A voice or bus has at most 16 effects (`BK_EFFECT_MAX_PER_TARGET`); `insert_effect` puts one at a position, and
`mixer.effects(target)` lists them. An effect's id refers to nothing once it is removed or its voice has ended, and using
it is harmless. Not done yet: oversampling (strong distortion of high notes aliases), sidechain inputs, and sending one
bus to another as a parallel send.

## The soundboard

`brightkiln::audio::soundboard::Soundboard` is a list of **pads**. Each pad has a sound and settings, and plays through a
mixer. The soundboard does not own the mixer: every call that needs it takes it as an argument, so one mixer can serve a
soundboard and anything else that plays sound.

| A pad setting | |
|---|---|
| `mode` | `OneShot`: plays the sound once and lets it finish. `Loop`: a press starts it looping, the next press stops it. `Hold`: loops while the pad is held, stops when released |
| `polyphony` | how many copies can play at once (1 to 32). Pressing again beyond that fades out the oldest |
| `choke_group` | pads in the same group silence each other, **the pad itself included**: a closed hi-hat cutting off an open one |
| `fade_out_ms` | how long a stopped pad's voices take to fade out (0 to 10000 ms) |
| `volume`, `pan`, `pitch_semitones` | as for a voice; 12 semitones is an octave |
| `bus` | which bus it plays into: "master", or a bus's name |
| `key` | a number your program uses for a key (the `K_` constants will do) that triggers the pad |

```rust
use brightkiln::audio::mixer::Mixer;
use brightkiln::audio::soundboard::{PadSpec, Soundboard};
use brightkiln::audio::synth::{noise, NoiseKind};

let mut mixer = Mixer::new(44100, 2).unwrap();
let mut board = Soundboard::new("drums");

let mut open = PadSpec::new("hat open");
open.choke_group = Some(1);
open.key = Some(1);
let mut closed = PadSpec::new("hat closed");
closed.choke_group = Some(1);
closed.key = Some(2);
let hiss = noise(NoiseKind::White, 2.0, 44100, 0.2, 1).unwrap();
let tick = noise(NoiseKind::White, 0.05, 44100, 0.2, 2).unwrap();
let open_pad = board.add_pad(&mut mixer, open, Some(&hiss)).unwrap();
let closed_pad = board.add_pad(&mut mixer, closed, Some(&tick)).unwrap();

board.press(&mut mixer, open_pad).unwrap();
mixer.render(4410).unwrap();
assert!(board.is_active(&mixer, open_pad));

board.press_key(&mut mixer, 2); // the key bound to the closed hat: it chokes the open one
mixer.render(4410).unwrap();
assert!(!board.is_active(&mixer, open_pad) && !board.is_active(&mixer, closed_pad));
```

```c
#define BK_AUDIO 1
#include <stdint.h>
#include <stdio.h>
#include "brightkiln.h"

int main(void) {
  BkAudioBuffer *kick = NULL;
  BkMixer *m = NULL;
  BkSoundboard *board = NULL, *copy = NULL;
  if (bk_audio_tone(BK_WAVE_SINE, 0.5f, 60.0, 0.2, 8000, 0.9f, &kick) || bk_mixer_new(8000, 2, &m)) return 1;
  if (bk_sound_board_new(m, "drums", 5, &board)) return 2;
  BkPad pad;
  bk_pad_default("kick", 4, &pad);
  pad.has_key = 1;
  pad.key = BK_K_SPACE;
  size_t index = 0, count = 0, pads[4];
  if (bk_sound_board_add_pad(board, &pad, kick, &index)) return 3;
  if (bk_sound_board_press_key(board, BK_K_SPACE, pads, 4, &count) || count != 1) return 4;
  printf("pad %zu active: %d\n", pads[0], bk_sound_board_is_active(board, pads[0]));
  bk_sound_board_stop_all(board);

  uint8_t *json = NULL;
  size_t len = 0, problems = 0;
  char buf[64];
  if (bk_sound_board_to_json(board, &json, &len)) return 5;
  if (bk_sound_board_from_json(m, (const char *)json, len, ".", 1, 0, &copy)) return 6;
  bk_sound_board_pad_count(copy, &count);
  bk_sound_board_problems(copy, (uint8_t *)buf, sizeof buf, &problems);
  printf("copy: %zu pad(s), has sound: %d, problems: %zu bytes\n", count, bk_sound_board_has_sound(copy, 0), problems);
  bk_buffer_free(json, len);
  bk_sound_board_free(copy);
  bk_sound_board_free(board);
  bk_mixer_free(m);
  bk_audio_buffer_free(kick);
  return count == 1 ? 0 : 7;
}
```

```python
from brightkiln import audio

mixer = audio.Mixer(44100, 2)
board = audio.Soundboard(mixer, "drums")

hiss = audio.noise(2.0, sample_rate=44100, amplitude=0.2, seed=1)
tick = audio.noise(0.05, sample_rate=44100, amplitude=0.2, seed=2)
open_pad = board.add_pad(audio.Pad("hat open", choke_group=1, key=1), hiss)
closed_pad = board.add_pad(audio.Pad("hat closed", choke_group=1, key=2), tick)

board.press(open_pad)
mixer.render(4410)
assert board.is_active(open_pad)

board.press_key(2)                                       # the key bound to the closed hat: it chokes the open one
mixer.render(4410)
assert not board.is_active(open_pad) and not board.is_active(closed_pad)
```

`press(&mut mixer, pad)` starts a pad (it returns the voice, or `None` if it started nothing: the pad has no sound, or it
was a loop pad that the press switched off). `release` ends a hold pad. `press_key` and `release_key` do the same for every
pad bound to a key. `stop_pad` and `stop_all` stop things, `is_active` asks. If the mixer refuses, because every voice is busy
with something more important, `press` says so as an error.

### Saving and loading layouts

A **layout** is the whole setup as data: the master volume, the buses, and the pads. It is a plain JSON text file that you
can read and edit by hand. Sounds are not stored in it: a pad names a file, relative to the layout file, and loading reads it.

```json
{
  "format": "brightkiln-soundboard",
  "version": 1,
  "name": "drum kit",
  "master_volume": 0.8,
  "buses": [
    { "name": "drums", "parent": "master", "volume": 0.9, "muted": false }
  ],
  "pads": [
    {
      "name": "kick", "file": "sounds/kick.wav", "key": 32, "mode": "one-shot",
      "volume": 1.0, "pan": 0.0, "pitch_semitones": 0.0, "polyphony": 1,
      "choke_group": null, "bus": "drums", "fade_out_ms": 0.0
    }
  ]
}
```

Fields that are missing take their usual values and unknown fields are ignored, so a file with extras still loads. A file
made by a newer version is refused, with a message that says so. Use forward slashes in file paths.

```rust
use brightkiln::audio::decode::decode_file;
use brightkiln::audio::mixer::Mixer;
use brightkiln::audio::soundboard::{BusSpec, Layout, PadSpec, Soundboard};
use brightkiln::audio::synth::{tone, Waveform};
use brightkiln::audio::wav::{encode_wav, WavFormat};

// a folder with one sound in it, and a layout that uses it
let dir = std::env::temp_dir().join("brightkiln_doc_soundboard");
std::fs::create_dir_all(&dir).unwrap();
let beep = tone(Waveform::Sine, 660.0, 0.2, 44100, 0.5).unwrap();
std::fs::write(dir.join("beep.wav"), encode_wav(&beep, WavFormat::Float32).unwrap()).unwrap();

let mut layout = Layout::new("demo");
layout.buses.push(BusSpec { name: "sfx".into(), parent: "master".into(), volume: 0.8, muted: false });
let mut pad = PadSpec::new("beep");
pad.file = "beep.wav".into();
pad.bus = "sfx".into();
layout.pads.push(pad);
layout.save(dir.join("demo.json")).unwrap();

// load it into a mixer: the buses are created, the sounds read, and a pad whose file is missing is kept without a sound
let mut mixer = Mixer::new(44100, 2).unwrap();
let (mut board, problems) = Soundboard::load(&mut mixer, dir.join("demo.json"), false).unwrap();
assert!(problems.is_empty(), "{problems:?}");
board.press(&mut mixer, 0).unwrap();
assert!(mixer.render(1000).unwrap().peak() > 0.1);

// and what you have now can be saved again, buses and all
board.save(&mixer, dir.join("copy.json")).unwrap();
assert_eq!(Layout::load(dir.join("copy.json")).unwrap(), layout);
assert!(decode_file(dir.join("beep.wav").to_str().unwrap()).is_ok());
```

```c
#define BK_AUDIO 1
#include <string.h>
#include "brightkiln.h"

int main(void) {
  BkAudioBuffer *beep = NULL, *out = NULL;
  BkMixer *mixer = NULL;
  BkSoundboard *made = NULL, *board = NULL;
  uint32_t sfx = 0;
  uint64_t voice = 0;
  /* a sound, and a layout that uses it: a board whose pad names a file */
  if (bk_audio_tone(BK_WAVE_SINE, 0.5f, 660.0, 0.2, 44100, 0.5f, &beep)) return 1;
  if (bk_audio_save_wav(beep, "beep.wav", 8, BK_WAV_FLOAT32) || bk_mixer_new(44100, 2, &mixer)) return 2;
  if (bk_mixer_add_bus(mixer, "sfx", 3, BK_BUS_MASTER, &sfx) || bk_sound_board_new(mixer, "demo", 4, &made)) return 3;
  BkPad pad;
  bk_pad_default("beep", 4, &pad);
  strcpy((char *)pad.file, "beep.wav");
  strcpy((char *)pad.bus, "sfx");
  size_t index = 0;
  if (bk_sound_board_add_pad(made, &pad, NULL, &index) || bk_sound_board_save(made, "demo.json", 9)) return 4;
  bk_sound_board_free(made);
  bk_mixer_free(mixer);

  /* load it into a mixer: the buses are created, the sounds read; a pad whose file is missing is kept without one */
  size_t problems = 0;
  float peak = 0;
  if (bk_mixer_new(44100, 2, &mixer) || bk_sound_board_load(mixer, "demo.json", 9, 0, &board)) return 5;
  bk_sound_board_problems(board, NULL, 0, &problems);
  if (problems != 0 || bk_sound_board_press(board, 0, &voice) != 1) return 6;
  if (bk_mixer_render(mixer, 1000, &out) || bk_audio_buffer_level(out, &peak, NULL)) return 7;
  bk_audio_buffer_free(out);
  bk_sound_board_free(board);
  bk_mixer_free(mixer);
  bk_audio_buffer_free(beep);
  return peak > 0.1f ? 0 : 8;
}
```

```python
from brightkiln import audio

# a sound, and a layout that uses it: a board whose pad names a file
audio.tone(660, 0.2, sample_rate=44100).save_wav("beep.wav", "float32")
mixer = audio.Mixer(44100, 2)
mixer.add_bus("sfx")
made = audio.Soundboard(mixer, "demo")
made.add_pad(audio.Pad("beep", file="beep.wav", bus="sfx"))
made.save("demo.json")

# load it into a mixer: the buses are created, the sounds read; a pad whose file is missing is kept without one
mixer = audio.Mixer(44100, 2)
board = audio.Soundboard.load(mixer, "demo.json")
assert not board.problems
board.press(0)
assert mixer.render(1000).peak() > 0.1
assert board.to_json() == made.to_json()                 # and what you have now can be saved again
```

**File paths are restricted.** Unless you pass `trusted = true`, a pad's file must be relative and stay inside the layout's
folder: no `..`, no absolute paths. That way a layout from somewhere else cannot make your program read arbitrary files.
Pass `true` for layouts you wrote yourself that point elsewhere.

**Problems do not lose the layout.** A pad whose file is missing, unreadable or not allowed is still added, without a sound,
and each such problem comes back in the list of messages beside the soundboard. `Layout::validate()` (which loading and
saving run) checks everything else: ranges, names, that buses are listed after their parents, and that pads name buses that exist.

## Sound output

`brightkiln::audio::output::AudioOutput` runs a mixer against a sound device. The device asks, on its own audio thread, for
each next block of sound, and the mixer renders it. Your program changes what plays from its own thread.

```rust,no_run
use brightkiln::audio::mixer::PlayOptions;
use brightkiln::audio::output::AudioOutput;
use brightkiln::audio::synth::{note_frequency, tone, Waveform};

let output = AudioOutput::start_default().unwrap();   // the system's default sound output
let rate = output.sample_rate();                       // the mixer runs at the device's own rate
let note = tone(Waveform::Sine, note_frequency("A4").unwrap(), 1.0, rate, 0.4).unwrap();
let sound = output.load(&note).unwrap();               // converted before the mixer is touched
output.with_mixer(|mixer| mixer.play(sound, &PlayOptions::default())).unwrap();
std::thread::sleep(std::time::Duration::from_secs(1));
println!("{:?}", output.status());
```

(That example is compiled but not run, because running it needs a sound card. `cargo run --release --example sound_demo` plays an
arpeggio and a short beat from a soundboard.)

| | |
|---|---|
| `AudioOutput::start_default()` | opens the default output: CoreAudio on **macOS**, ALSA's `default` device on **Linux** (usually routed on to PipeWire or PulseAudio), WASAPI's default endpoint on **Windows**; elsewhere it returns an error that says so |
| `AudioOutput::start_silent(rate, channels)` | no sound card: blocks are pulled from the mixer in real time and thrown away. For programs and tests without a device |
| `with_mixer(\|mixer\| ...)` | runs your change with the mixer: start a sound, stop a voice, press a pad |
| `load(&buffer)` | loads a sound, converting it *before* the mixer is locked |
| `status()` | blocks asked for, frames rendered, blocks lost to contention, blocks lost to a panic |
| `stop()` | stops the output (dropping it does the same) |

**The audio thread hardly waits.** If your thread holds the mixer when a block is due, the audio thread waits for it a quarter
of the block's own length, and never more than 2 ms. Held for longer, that block is silent (and counted in
`status().contended`) instead of the device stalling. So keep the work inside `with_mixer` short, and do slow things (decoding
a file, converting a sound) outside it: `load` does, and for a soundboard there are `Mixer::prepare_sound` with
`add_prepared_pad`, and `Soundboard::prepare` for a whole layout. From C and Python every call does this by itself. A panic in your closure does not stop the sound,
and a panic inside the mixer is caught and gives a silent block.

```rust
use brightkiln::audio::mixer::{Loop, PlayOptions};
use brightkiln::audio::output::AudioOutput;
use brightkiln::audio::synth::{tone, Waveform};

let output = AudioOutput::start_silent(44100, 2).unwrap();
let hum = output.load(&tone(Waveform::Sine, 110.0, 0.5, 44100, 0.3).unwrap()).unwrap();
let voice = output.with_mixer(|m| m.play(hum, &PlayOptions { looping: Loop::Forever, ..PlayOptions::default() })).unwrap();

std::thread::sleep(std::time::Duration::from_millis(100));
assert!(output.status().callbacks > 0, "the device has been asking for sound");
assert!(output.with_mixer(|m| m.is_playing(voice)));
output.stop();
```

```c
#define BK_AUDIO 1
#include "brightkiln.h"

int main(void) {
  BkAudioOutput *output = NULL;
  BkMixer *mixer = NULL;
  BkAudioBuffer *tone = NULL;
  uint64_t hum = 0, voice = 0;
  if (bk_audio_output_start_silent(44100, 2, &output) || bk_audio_output_mixer(output, &mixer)) return 1;
  if (bk_audio_tone(BK_WAVE_SINE, 0.5f, 110.0, 0.5, 44100, 0.3f, &tone) || bk_mixer_load(mixer, tone, &hum)) return 2;
  BkPlayOptions opt;
  bk_play_options_default(&opt);
  opt.loops = 0;                                    /* for ever */
  if (bk_mixer_play(mixer, hum, &opt, &voice)) return 3;

  BkOutputStatus status = {0};
  while (status.callbacks < 3) bk_audio_output_status(output, &status);  /* the device asks for block after block */
  int playing = bk_mixer_is_playing(mixer, voice);
  bk_audio_output_free(output);                     /* stops the sound */
  bk_mixer_free(mixer);
  bk_audio_buffer_free(tone);
  return playing == 1 ? 0 : 4;
}
```

```python
import time
from brightkiln import audio

with audio.AudioOutput.silent(44100, 2) as output:
    hum = output.mixer.load(audio.tone(110, 0.5, sample_rate=44100, amplitude=0.3))
    voice = output.mixer.play(hum, loops=0)
    time.sleep(0.1)
    assert output.status()["callbacks"] > 0              # the device has been asking for sound
    assert output.mixer.is_playing(voice)
```

The soundboard works the same way: `output.with_mixer(|mixer| board.press(mixer, pad))`. From C and Python an output's
mixer is an ordinary one (`bk_audio_output_mixer`, `AudioOutput.mixer`), and each call on it is such a change: keep them
short (play, stop, change a volume). Loading a sound converts it before the mixer is taken, as in Rust.

## Streaming

Decoding a whole file first is right for short sounds, but a five-minute song is about 100 MB of samples. A *stream* reads
the file a piece at a time instead, so memory use does not grow with the file's length. `brightkiln::audio::stream` has
two layers.

**`StreamDecoder`** reads a file in pieces of any size and seeks to any frame. It gives exactly the samples a whole decode
gives. WAV (every kind the decoder reads, ADPCM included), AIFF, AIFF-C, CAF, FLAC, Ogg Vorbis and MP3 all stream and seek;
the formats that cannot be decoded at all (AAC, ALAC, Opus, Matroska, WMA) cannot be streamed either.

```rust
use brightkiln::audio::decode::decode_file;
use brightkiln::audio::stream::StreamDecoder;

let mut stream = StreamDecoder::open("tests/assets/audio/stereo_44k.mp3").unwrap(); // only the headers are read
assert_eq!((stream.format(), stream.sample_rate(), stream.channels()), ("mp3", 44100, 2));
let mut samples = Vec::new();
while stream.read(&mut samples, 1000).unwrap() > 0 {}   // 1000 frames at a time
assert_eq!(samples, decode_file("tests/assets/audio/stereo_44k.mp3").unwrap().samples());
stream.seek(4410).unwrap();                             // to the exact frame
assert_eq!(stream.position(), 4410);
```

```c sound
#define BK_AUDIO 1
#include <string.h>
#include "brightkiln.h"

int main(void) {
  static float piece[2 * 1000], whole[2 * 1000];
  BkAudioStream *stream = NULL;
  BkAudioBuffer *all = NULL;
  uint32_t rate = 0;
  uint16_t channels = 0;
  if (bk_audio_stream_open("song.ogg", 8, &stream)) return 1;               /* only the headers are read */
  bk_audio_stream_info(stream, &rate, &channels, NULL);
  if (rate != 44100 || channels != 2 || bk_audio_decode_file("song.ogg", 8, &all)) return 2;

  size_t got = 0, at = 0, n = 0;
  while (!bk_audio_stream_read(stream, piece, 1000, &got) && got > 0) {      /* 1000 frames at a time */
    bk_audio_buffer_read(all, 2 * at, whole, 2 * got, &n);
    if (n != 2 * got || memcmp(piece, whole, n * sizeof *piece)) return 3;  /* what decoding it whole gives */
    at += got;
  }
  if (bk_audio_stream_seek(stream, 4410)) return 4;                         /* to the exact frame */
  bk_audio_buffer_free(all);
  bk_audio_stream_free(stream);
  return at > 0 ? 0 : 5;
}
```

```python sound
from array import array
from brightkiln import audio

stream = audio.AudioStream("song.ogg")                   # only the headers are read
assert (stream.format, stream.sample_rate, stream.channels) == ("ogg", 44100, 2)

samples = array("f")
while (piece := stream.read(1000)) is not None:          # 1000 frames at a time
    samples.extend(piece.samples())
assert samples == audio.load("song.ogg").samples()

stream.seek(4410)                                        # to the exact frame
assert stream.position == 4410
```

**A stream voice.** `Mixer::play_stream` plays a `StreamDecoder` as a voice that does everything a voice does: stop, pause,
volume, pan, pitch, loops (with loop points), fades, effects, buses, and `Mixer::seek` (which works on every voice). It
sounds exactly like loading the whole file and playing that, whatever the block sizes. Reading and decoding happen away
from the audio thread, which only takes finished blocks from a ring:

- `StreamReading::Thread` (the default): a reader thread the library starts keeps the ring full, and stops when the voice
  ends.
- `StreamReading::Manual`: your program calls `handle.pump()` (a few times per ring's length, for example once a frame of
  your game-style polling loop). Useful where threads are unwelcome, and for tests that must be repeatable.

`StreamOptions::buffer_seconds` (0.05 to 30, default 0.5) is how much is read ahead: more survives longer stalls, less
starts sooner and wastes less reading on a seek. Before the voice starts, the start of the stream is read, so it has sound
from its first block.

```rust
use brightkiln::audio::mixer::{Loop, Mixer, PlayOptions};
use brightkiln::audio::stream::{StreamDecoder, StreamOptions, StreamReading};

let mut mixer = Mixer::new(48_000, 2).unwrap();
let stream = StreamDecoder::open("tests/assets/audio/stereo_44k.ogg").unwrap();
let options = PlayOptions { volume: 0.8, looping: Loop::Times(2), ..PlayOptions::default() };
let manual = StreamOptions { reading: StreamReading::Manual, ..StreamOptions::default() };
let (voice, handle) = mixer.play_stream(stream, &options, &manual).unwrap();
for block in 0..20 {
    if block == 10 {
        mixer.seek(voice, 0).unwrap();  // back to the start; the voice waits until that part has been read
    }
    handle.pump();                      // with StreamReading::Thread the reader thread does this
    mixer.render(1024).unwrap();
}
let status = handle.status();
assert_eq!(status.underruns, 0);        // the ring never ran dry
assert!(status.error.is_none());
```

```c sound
#define BK_AUDIO 1
#include "brightkiln.h"

int main(void) {
  static float out[2 * 1024];
  BkMixer *mixer = NULL;
  BkAudioStream *stream = NULL;
  uint64_t voice = 0;
  if (bk_mixer_new(48000, 2, &mixer) || bk_audio_stream_open("song.ogg", 8, &stream)) return 1;
  BkPlayOptions opt;
  bk_play_options_default(&opt);
  opt.volume = 0.8f;
  opt.loops = 2;
  BkStreamOptions manual;
  bk_stream_options_default(&manual);
  manual.reading = BK_STREAM_READ_MANUAL;
  if (bk_mixer_play_stream(mixer, stream, &opt, &manual, &voice)) return 2;

  for (int block = 0; block < 20; block++) {
    if (block == 10) bk_mixer_seek(mixer, voice, 0);  /* back to the start; it waits until that part has been read */
    bk_audio_stream_pump(stream);                     /* with BK_STREAM_READ_THREAD the reader thread does this */
    bk_mixer_render_into(mixer, out, 2 * 1024);
  }
  BkStreamStatus status;
  if (bk_audio_stream_status(stream, &status)) return 3;
  bk_audio_stream_free(stream);
  bk_mixer_free(mixer);
  return status.underruns == 0 && !status.has_error ? 0 : 4;  /* the ring never ran dry */
}
```

```python sound
from brightkiln import audio

mixer = audio.Mixer(48000, 2)
stream = audio.AudioStream("song.ogg")
voice = mixer.play_stream(stream, volume=0.8, loops=2, reading="manual")
for block in range(20):
    if block == 10:
        mixer.seek(voice, 0)                             # back to the start; it waits until that has been read
    stream.pump()                                        # with reading="thread" the reader thread does this
    mixer.render(1024)
status = stream.status()
assert status["underruns"] == 0                          # the ring never ran dry
assert status["error"] is None
```

**With an output**, use `AudioOutput::play_stream` (from C and Python, `bk_mixer_play_stream` and `Mixer.play_stream` on
the output's mixer do the same): it reads the start of the stream before it takes the mixer, so what is
already playing is not interrupted. (`Mixer::prepare_stream` and `Mixer::add_prepared_stream` are the two halves, for doing
the same with a mixer of your own on another thread.)

**What can go wrong**, and what happens:

| | |
|---|---|
| The ring runs dry (the disk or the reader was too slow) | an *underrun*: the voice holds its place and is silent until there is more; the frames lost are counted in `status().underruns` |
| The file is damaged or cut short part way | it plays up to the damage, as a whole decode does, then the voice ends and `status().error` says why |
| A file with no audio at all before the damage | an error when it is first read (`play_stream` refuses it) |
| The voice ends or is stopped | the reader thread stops; `handle.is_closed()` is true |
| A seek | reading starts again from there; blocks already read are thrown away and the voice waits for the new ones (with a reader thread, a few hundredths of a second, counted in `underruns` like any wait) |
| The mixer refuses the voice after the stream was handed over (every voice is busy with something more important) | `play_stream` fails with the reason, and from C or Python the stream reports itself closed with that reason; open the file again to retry |

## From Python

`brightkiln.audio` wraps the C interface below, so it gives exactly the samples the Rust API gives (the tests compare
them bit for bit). The tutorial's [Sound and music](tutorial.md#19-sound-and-music) chapter goes through it step by
step, and `python3 demos/audio/audio_demo.py` puts it all in a small game. Every name is described in [the Python
reference](reference.md#audio).

## From C

The same in C: `bk_audio_*` for buffers, files and synthesis, `bk_audio_stream_*` for streams, `bk_mixer_*`,
`bk_sound_board_*` and `bk_audio_output_*`.
Define `BK_AUDIO` before including the header to see these declarations. [The C guide](c-api.md#audio) gives the
conventions (handles written through the last argument, `BK_ERR_HANDLE` for freed ones, 1/0 answers for lookups);
`tests/c/audio_smoke.c` is a complete program. The sections above have an example of each part; this one lists every
call. Each returns `BK_OK` or a negative `BK_ERR_*` code unless it says otherwise; output pointers marked "may be null"
can be left out.

### Buffers in C

- **Making one:** `bk_audio_buffer_new(rate, channels, frames, &buf)` is silence (channels 1 to 8, rate 1000 to 768000);
  `bk_audio_buffer_from_samples(rate, channels, samples, count, &buf)` copies `count` interleaved floats (a whole number
  of frames; values that are not numbers become 0) and `bk_audio_buffer_from_i16` the same from 16-bit integers
  (-32768 is -1.0). `bk_audio_buffer_clone(buf, &copy)` copies one.
- **Reading it:** `bk_audio_buffer_info(buf, &rate, &channels, &frames)` (any pointer may be null);
  `bk_audio_buffer_read(buf, start, out, cap, &written)` copies interleaved samples from sample `start` (at most `cap`),
  `bk_audio_buffer_read_i16` as 16-bit integers (clipped, rounded); `bk_audio_buffer_level(buf, &peak, &rms)`.
- **Editing in place:** `bk_audio_buffer_gain(buf, factor)` (0 to 1000), `bk_audio_buffer_gain_db(buf, db)`,
  `bk_audio_buffer_normalize(buf, target_peak, &factor)` (the factor used; may be null), `bk_audio_buffer_fade_in(buf,
  frames)` and `bk_audio_buffer_fade_out` (the first or last `frames`), `bk_audio_buffer_envelope(buf, attack, decay,
  sustain, release)` (seconds, sustain 0 to 1), `bk_audio_buffer_reverse`, `bk_audio_buffer_remove_dc`,
  `bk_audio_buffer_append(buf, other)` (same rate and channels; `other` may be `buf` itself) and
  `bk_audio_buffer_mix_in(buf, other, offset, gain)` (mixed in from frame `offset`; the buffer grows if need be).
- **New buffers from one:** `bk_audio_buffer_slice(buf, start, end, &part)` (frames, clamped),
  `bk_audio_buffer_trim_silence(buf, threshold, &trimmed)`, `bk_audio_buffer_to_channels(buf, channels, &converted)`
  (mono is spread or summed, more channels mixed down) and `bk_audio_buffer_resample(buf, rate, &converted)`.

### Files and synthesis in C

- **Reading:** `bk_audio_decode(data, len, &buf)` from bytes, `bk_audio_decode_file(path, path_len, &buf)` from a file
  (`BK_ERR_IO` if it cannot be read, `BK_ERR_DECODE` if it is not audio this library reads).
  `bk_audio_detect_format(data, len, name, cap)` writes the format's name (`wav`, `aiff`, `caf`, `flac`, `ogg` or `mp3`;
  not zero-terminated) and returns its length, or 0 if the bytes are none of them.
- **Writing:** `bk_audio_encode_wav(buf, format, &bytes, &len)` (release with `bk_buffer_free`) and
  `bk_audio_save_wav(buf, path, path_len, format)`, `format` one of `BK_WAV_PCM16`, `BK_WAV_PCM24`, `BK_WAV_FLOAT32`.
- **Making sound:** `bk_audio_tone` (a `BK_WAVE_*`), `bk_audio_sweep(wave, pulse_width, from_hz, to_hz, secs, rate,
  amplitude, curve, &buf)` (`BK_SWEEP_LINEAR` or `BK_SWEEP_EXPONENTIAL`) and `bk_audio_noise(kind, secs, rate, amplitude,
  seed, &buf)` (`BK_NOISE_WHITE`, `_PINK` or `_BROWN`; the same seed gives the same noise) all make mono buffers.
- **Pitches:** `bk_audio_note_frequency(name, len, &hz)` reads a note name such as `A4`, `C#3` or `Bb2`
  (`BK_ERR_INVALID` for anything else); `bk_audio_midi_frequency(note)` returns the frequency of a MIDI note number
  directly (69 is 440 Hz; fractions are cents).
- **Measuring:** `bk_audio_spectrum(samples, count, size, magnitudes, cap, &n)` and `bk_audio_goertzel(samples, count, rate,
  hz, &strength)` for one channel's samples; `bk_audio_buffer_dominant_frequency(buf, &hz)` (1 if found, 0 if not). See
  [Measuring sound](#measuring-sound).

### The mixer in C

- **Sounds:** `bk_mixer_load(m, buf, &sound)` converts a buffer to the mixer's rate and channels and gives a sound id;
  `bk_mixer_sound_frames(m, sound, &frames)` (1 if found, 0 if not) and `bk_mixer_unload(m, sound)` (stops its voices;
  1 if it was loaded, 0 if not).
- **Voices:** `bk_mixer_play(m, sound, &opt, &voice)` with a `BkPlayOptions` from `bk_play_options_default` (volume,
  pan, pitch, loops (0 for ever), priority, bus, loop points, delay, start frame, fade-in). Then, each answering 1 if
  the voice was there and 0 if not: `bk_mixer_set_volume(m, voice, v)` (it glides), `bk_mixer_set_pan`,
  `bk_mixer_set_pitch`, `bk_mixer_pause`, `bk_mixer_resume`, `bk_mixer_stop(m, voice, fade_frames)` (0: at once),
  `bk_mixer_is_playing` (playing, waiting to start or paused) and `bk_mixer_position(m, voice, &frames)`.
  `bk_mixer_stop_all(m, fade_frames)` stops every voice.
- **Voice limits and events:** `bk_mixer_set_max_voices(m, n)` (1 to 1024); `bk_mixer_voices(m, &playing, &max)`.
  When every voice is busy, a new voice takes the lowest-priority one (the oldest of those) unless every voice has
  a higher priority than it, in which case `bk_mixer_play` refuses it with `BK_ERR_INVALID`.
  `bk_mixer_take_events(m, events, cap, &count)` hands over what happened since the last call, oldest first, as
  `BkMixerEvent { kind, voice }` with `kind` `BK_MIXER_EVENT_FINISHED` or `BK_MIXER_EVENT_STOLEN`; events that do not
  fit stay for the next call.
- **Rendering:** `bk_mixer_render(m, frames, &buf)` makes a new buffer; `bk_mixer_render_into(m, out, count)` fills
  your array (`count` interleaved samples, a whole number of frames, else `BK_ERR_INVALID`).
  `bk_mixer_info(m, &rate, &channels, &frames_rendered)` (any pointer may be null).
- **Buses:** `bk_mixer_add_bus(m, name, len, parent, &bus)` (a name of 1 to 64 bytes, playing into bus `parent`;
  `BK_BUS_MASTER` is 0), `bk_mixer_bus_by_name(m, name, len, &bus)` (1 if found, 0 if not), `bk_mixer_bus_count(m,
  &count)` (buses are numbered 0 to count - 1), `bk_mixer_bus_info(m, bus, name, cap, &name_len, &parent, &volume,
  &muted)` (the name is not zero-terminated and its full length goes to `name_len`; the master is its own parent; any
  output may be null), `bk_mixer_set_bus_volume(m, bus, v)` (0 to 16), `bk_mixer_set_bus_muted(m, bus, on)`,
  `bk_mixer_set_master_volume(m, v)` (0 to 16) and `bk_mixer_set_limiter(m, on, ceiling, release_secs)` for the
  master's limiter. Play a voice into a bus with `opt.bus`.
- **Effects:** fill a `BkEffect` with `bk_effect_default(kind, &fx)` (`BK_EFFECT_FILTER`, `_DELAY`, `_REVERB`,
  `_COMPRESSOR`, `_DISTORTION` or `_CHORUS`; `bk_effect_flanger` for a flanger) and change the fields its kind uses.
  `bk_mixer_add_effect(m, target_kind, target, index, &fx, &id)` puts it on a voice (`BK_TARGET_VOICE`, `target` a voice
  id) or a bus (`BK_TARGET_BUS`, a bus number) at position `index` (0 first; `SIZE_MAX` or anything past the end is
  the end; at most `BK_EFFECT_MAX_PER_TARGET`). These answer 1 if the effect was there and 0 if not:
  `bk_mixer_set_effect(m, id, &fx)` (same kind; settings glide), `bk_mixer_remove_effect(m, id)` (it fades out first),
  `bk_mixer_set_effect_bypassed(m, id, on)`, `bk_mixer_effect_bypassed(m, id, &bypassed)` and
  `bk_mixer_get_effect(m, id, &fx, curve, cap)` (the settings as clamped; a distortion's curve points are copied to
  `curve`, at most `cap`, with the full count in `fx.curve_len` and `fx.curve` set to null).
  `bk_mixer_effects(m, target_kind, target, ids, cap, &count)` lists a target's effects in order.

### The soundboard in C

- **Making one:** `bk_sound_board_new(m, name, len, &board)` is empty, over mixer `m` (which it keeps alive).
  `bk_sound_board_load(m, path, len, trusted, &board)` builds one from a layout file: its buses are added to the mixer
  and each pad's sound file is read from next to the layout (unless `trusted` is nonzero, sound paths must stay inside
  that folder); `bk_sound_board_from_json(m, json, json_len, base_dir, base_len, trusted, &board)` does the same from
  layout text, finding files relative to `base_dir`. A pad whose file cannot be read is still added, without a sound,
  and `bk_sound_board_problems(board, buf, cap, &len)` lists those, one per line (not zero-terminated; empty for a
  board made with `bk_sound_board_new`).
- **Pads** are numbered 0 to count - 1 (`bk_sound_board_pad_count(board, &count)`). Fill a `BkPad` with
  `bk_pad_default(name, len, &pad)` (`mode` `BK_PAD_ONE_SHOT`, `_LOOP` or `_HOLD`, `bus` by name, `has_key`/`key`,
  volume, pan, pitch in semitones, polyphony, choke group (-1 none), fade-out). `bk_sound_board_add_pad(board, &pad,
  sound, &index)` loads `sound` for it (null for a pad with no sound yet); `bk_sound_board_get_pad(board, i, &pad)`,
  `bk_sound_board_set_pad(board, i, &pad)` (checked: if the settings are not valid nothing changes),
  `bk_sound_board_set_pad_sound(board, i, sound)`, `bk_sound_board_has_sound(board, i)` (1 or 0, also 0 for no such
  pad) and `bk_sound_board_remove_pad(board, i)` (its voices stop and its sound is unloaded; later pads move up).
- **Playing:** `bk_sound_board_press(board, i, &voice)` answers 1 with the voice it started (may be null), or 0 if it
  started nothing (no sound, or a loop pad this press stopped). `bk_sound_board_release(board, i)` (a hold pad stops),
  `bk_sound_board_is_active(board, i)` (1 while it sounds), `bk_sound_board_stop_pad(board, i)` (with the pad's
  fade-out) and `bk_sound_board_stop_all(board)`. `bk_sound_board_press_key(board, key, pads, cap, &count)` presses every
  pad bound to `key` and lists them; if the mixer refused one (every voice busy with something more important), the
  others are still pressed and listed, and the result is `BK_ERR_INVALID` with the first refusal as the message.
  `bk_sound_board_release_key(board, key)` releases them.
- **Saving:** `bk_sound_board_to_json(board, &bytes, &len)` (the mixer's buses and the pads; release with
  `bk_buffer_free`) and `bk_sound_board_save(board, path, len)`.

### Output and streams in C

- `bk_audio_output_start_default(&out)` opens the system's default sound output and starts it (`BK_ERR_DEVICE` if
  there is none); `bk_audio_output_start_silent(rate, channels, &out)` runs the same audio thread with no sound card
  (blocks are pulled in real time and thrown away), for tests and machines without sound. `bk_audio_output_mixer(out,
  &m)` gives the mixer it plays; `bk_audio_output_info(out, &rate, &channels)` (either may be null);
  `bk_audio_output_status(out, &st)` fills a `BkOutputStatus` (`callbacks`, `frames`, `contended`: blocks played as
  silence because a call held the mixer for too long, `panics`).
- `bk_audio_stream_info(s, &rate, &channels, &frames)` gives what the file says (`frames` -1 if it does not say; any
  pointer may be null; works in every state) and `bk_audio_stream_format(s, buf, cap, &len)` its format's name (not
  zero-terminated). The rest of streaming is in [the C guide](c-api.md#audio).

## MP3 notes

**Gapless playback.** MP3 encoders add a little silence at the start and end of the sound (the encoder's delay and
padding), and every decoder adds its own 529 samples of delay. Files made by LAME and most encoders say how much in a
Xing/Info header in the first frame, and brightkiln removes it, so the sound comes out at exactly the length that was
encoded. Without that header there is nothing to go by, and every sample of every frame is returned.

```rust
use brightkiln::audio::decode::decode_file;

// the same 0.4 second sound, encoded twice: with the header, and without it
let with_header = decode_file("tests/assets/audio/mp3/m1_44_st_xing.mp3").unwrap();
let without = decode_file("tests/assets/audio/mp3/m1_44_st_128.mp3").unwrap();
assert_eq!(with_header.frames(), 17640);   // 0.4 s at 44100 Hz, to the sample
assert_eq!(without.frames(), 17 * 1152);   // 17 whole frames
```

**Other things it copes with:** ID3v2 tags in front (one or several), junk between frames (it looks for the next real
frame), the bit reservoir, CRC-protected frames (the checksum is skipped, not checked), and files that start in the
middle of a stream (frames whose data is missing come out silent until enough has been seen).

## Limits and errors

| Limit | Value |
|---|---|
| Channels | 1 to 8 |
| Sample rate | 1,000 to 768,000 Hz |
| One buffer | 2^27 samples, all channels together (about 25 minutes of CD-quality stereo) |
| A file read from disk | 1 GiB |
| FFT size | a power of two, 2 to 2^20 |
| Voices in a mixer | 64 by default; at most 1024 |
| Buses in a mixer | 64, the master included |
| Sounds loaded in a mixer | 4096, and 2^28 samples (1 GiB) in all |
| Pitch, volume | 1/16 to 16; 0 to 16 |
| Effects | 16 per voice or bus; delay time up to 10 s; reverb decay up to 30 s; a voice's tail up to 30 s |
| Pads in a soundboard | 256; polyphony 1 to 32 per pad |
| A layout file | 1 MiB |
| A stream's read-ahead | 0.05 to 30 seconds (and, for short loops, up to 8 times as many blocks as that) |

Going over a limit is an error, never a crash. The constants (in C too) are `BK_AUDIO_MAX_CHANNELS`, `BK_AUDIO_MIN_SAMPLE_RATE`,
`BK_AUDIO_MAX_SAMPLE_RATE` and `BK_AUDIO_MAX_SAMPLES` in `brightkiln::audio`, and `BK_AUDIO_MAX_FILE_BYTES` in
`brightkiln::audio::decode`.

```rust
use brightkiln::audio::AudioBuffer;

assert!(AudioBuffer::new(500, 1).is_err());     // below 1000 Hz
assert!(AudioBuffer::new(44100, 9).is_err());   // more than 8 channels
assert!(AudioBuffer::silence(44100, 2, usize::MAX / 8).is_err()); // far too long
```

```c
#define BK_AUDIO 1
#include "brightkiln.h"

int main(void) {
  BkAudioBuffer *none = NULL;
  if (bk_audio_buffer_new(500, 1, 10, &none) >= 0) return 1;            /* below 1000 Hz */
  if (bk_audio_buffer_new(44100, 9, 10, &none) >= 0) return 2;          /* more than 8 channels */
  if (bk_audio_buffer_new(44100, 2, SIZE_MAX / 8, &none) >= 0) return 3; /* far too long */
  return none == NULL ? 0 : 4;
}
```

```python
from brightkiln import audio

for rate, channels, frames in [(500, 1, 10),             # below 1000 Hz
                               (44100, 9, 10),           # more than 8 channels
                               (44100, 2, 2**60)]:       # far too long
    try:
        audio.AudioBuffer(rate, channels, frames)
    except (audio.AudioError, ValueError):
        pass
    else:
        raise AssertionError((rate, channels, frames))
```

## How it is checked

Decoders are only worth having if they are right, so each is checked against something other than itself:

- **ffmpeg's output.** Test files made by real encoders, with ffmpeg's own decode of each stored beside it as 32-bit
  float. The decoders here must agree sample for sample: 9 Vorbis files, and 17 MP3 files covering every sample rate,
  mono, joint and independent stereo, constant and variable bit rate, short and long blocks, ID3 tags and the Xing header.
  ffmpeg is used only to *make* the test files. No ffmpeg code or library is part of brightkiln.
- **The truth.** Files made from known sine waves must decode to those sine waves, so a decoder and ffmpeg cannot both
  be wrong in the same way.
- **An independent encoder.** The FLAC decoder is checked against an encoder written separately for the tests that uses
  every mode of the format.
- **Damage.** Cut, corrupted and mutated files must never panic or give NaN. A fuzz target (`fuzz/fuzz_targets/decode_audio.rs`) feeds mutated files to every decoder.
- **Deliberate breakage.** Each decoder is broken on purpose in dozens of specific ways (a wrong sign, a table off by
  one, a window shifted), and a test has to fail on every one. A few such breaks went unnoticed at first and each led to a
  better test.

The mixer and the soundboard are checked with exact numbers, since they make sound from known input: a sound played at its own
pitch comes out as a bit-exact copy; the pan law keeps its power; a pitch change is measured with the analysis code and
compared with the ideal sine; fades, ramps and pauses are checked sample by sample; and the same mixer rendered in blocks of 1,
7, 64, 333 or 5999 frames must give identical sound. Layouts are written, read, refused when they make no sense, and loaded
from real files, and a long random sequence of calls must never break either of them. They were broken on purpose too, in more than fifty ways, and a test had to fail on each.

Effects are checked against things they did not come from:

- **Streams against whole decodes.** Every format is read as a stream in pieces of many sizes (1 frame up) and must give
  exactly the samples of decoding the whole file; seeks forwards and backwards must land on the exact frame. A stream voice
  must sound exactly like the same file loaded and played, with every option (pan, pitch, loops and loop points, seeks)
  and in any block size. Underruns, damaged and cut files, many threads pumping at once, and misuse are tested in Rust, C
  and Python; a WAV stream is also checked against the 16-bit values read by hand in C and by Python's `wave` module.
- **scipy.** `scripts/gen_filter_reference.py` designs 16 filters with scipy (its own `butter`, `iirpeak` and `iirnotch`
  where scipy has them, the cookbook's analog prototypes through `scipy.signal.bilinear` for peaks and shelves), checks
  that the routes agree where they overlap, and stores each filter's impulse and step responses (`lfilter`) and its
  magnitude at several frequencies (`freqz`). Ours must match to 1e-6 and 0.001 dB. scipy is used only to make those
  numbers; it is not needed to run the tests and is not part of brightkiln.
- **The transfer function, computed separately.** In the tests, each prototype's H(s) is written out again and evaluated
  through the bilinear map at 11 frequencies; the filter's response, measured from a 65,536-sample impulse response, must
  match in magnitude and phase to 2e-6, for every kind at four settings. Step responses settle where the prototype says
  at 0 Hz, and an alternating signal comes out at its gain at infinity.
- **Exact numbers where there are some.** A delay's echoes are exactly 1, 0.5, 0.25 ... at exactly the right frames; ping-pong
  alternates sides; a still chorus is an exact delay, and a moving one puts each click where the sine says; the damping
  matches the one-pole formula; the compressor settles on its static curve (with the knee joining both lines in value and
  slope) and its attack and release are 63% time constants; the waveshapers give their exact values, and a symmetric one
  only odd harmonics. The reverb's decay is measured by Schroeder's backward integration and must be within 5% of the time
  asked for (0.5, 2 and 8 s); its left and right are uncorrelated, its pre-delay and damping do what they say, and at 30 s
  of decay it falls 50 dB in 25 s without growing.
- **Abuse.** Every effect at the ends of every range, at 1 kHz and 768 kHz sample rates, fed loud noise and square waves,
  with every setting jumping somewhere random every few frames, must stay finite and bounded. Changes are checked for
  clicks (no spike in the second difference); bypassing ends exactly on the dry sound; removing leaves the chain; a voice's
  tail ends when it should, and a tail that would never end fades out at 30 s.
- **Deliberate breakage.** The effects were broken on purpose in 56 ways; a test fails on 55. The other one (still running an effect that
  is fully bypassed) changes no sound, only the work done. Every break that first went unnoticed led to a better test (ten did).

What is not verified: how the reverb *sounds* (only its decay, density and width are measured), and anything by ear on real
hardware.

Sound output is checked in two halves. The logic that does not depend on a platform (the audio thread's short wait for the lock, the
silent block when it is busy for longer, panic and poisoning handling, starting and stopping, the counters, the real-time pacing of the
silent device) is tested directly. The macOS glue is tested on every platform against a *fake* CoreAudio that insists on being
used correctly: the calls in the order the real one needs, the sizes of the structures, the format set before the callback, the
unit stopped before it is torn down, and everything released after any failure; and the sound that comes out of the callback is
the mixer's. The declarations are also compared with bindings generated mechanically from Apple's own headers (every structure, constant and
function signature), and the real macOS build is type-checked and linted for `aarch64-apple-darwin`. None of that can show
that it sounds right on real hardware, so it was also run on a Mac: the built-in output opened at 48 kHz, stereo, in
512-frame blocks delivered at real-time pace, with no blocks lost, and pan moved the sound the right way. Not yet checked
there: plugging headphones in while it plays, and devices running at 44.1 or 96 kHz.

On **Linux**, ALSA's library is found when an output is opened (`libasound.so.2`), so building needs no ALSA development
files and a machine without ALSA gets an error rather than a program that will not start. The tests run the real library with
ALSA's `null` device (which takes sound faster than it plays it; the output keeps to real time anyway) and its `file` device,
whose output is read back: it is exactly what the mixer renders, sample for sample, and its sine matches a true sine computed
separately. A fake ALSA covers the error paths: a device that refuses float (16-bit is used, rounded correctly), one that
refuses everything, underruns and resumes (recovered), a device that cannot recover (the thread gives up; stop still cleans
up), and stopping promptly when the device never has room. `scripts/check_alsa_decls.sh` compiles every declaration against
ALSA's own header. Not yet run: a real sound card, or PipeWire or PulseAudio behind ALSA.

On **Windows**, the default endpoint is opened in shared mode, event-driven, and fed 32-bit float at the endpoint's own rate
(mono or stereo; the system converts the rest). It is tested on every other platform against a fake WASAPI that checks the
call order, the format, the event set before starting, never writing more than there is room for, every buffer released,
every COM object released exactly once, and COM left as it was found, after every possible failure. The declarations (every
method's slot and arguments, the structures, constants and GUIDs) are compiled against the MinGW-w64 headers by
`scripts/check_wasapi_decls.sh`, and were compared with the `windows` crate's bindings (generated from Microsoft's metadata);
the Windows build is type-checked and linted for `x86_64-pc-windows-gnu`. Not yet run: Windows itself.

The **C and Python interfaces** are checked three ways. Against the Rust API: `tests/ffi_audio.rs` runs the same synthesis,
buffer editing, WAV writing, mixer (buses, effects, the limiter, looping, pitch, pan) and soundboard through the C functions
and through Rust and requires identical samples and bytes; `examples/audio_reference.rs` writes the Rust results for the
Python tests to compare with, bit for bit. Against code that is not ours: the C smoke test compares a sine with libm's and
reads the WAV header and samples by hand; the Python tests compare with Python's `math`, write and read WAV files with the
standard library's `wave` module, check the pan law against its formula, and run white noise through the mixer's low-pass and
through `scipy.signal.lfilter` with `scipy.signal.butter`'s design (within 1e-4; scipy is used only by the tests). Misuse:
null, freed, forged and wrong-kind handles, double frees, stale and made-up ids, null output pointers, every enum out of
range, unterminated pad names, one mixer driven from four threads at once (in Rust, C and Python), a handle freed on one
thread while another renders with it, per-thread error messages, random call sequences (`proptest`), and no handle leaks.

Run the audio tests with `cargo test --lib audio` (about two minutes in a debug build; the decoders are much faster in a
release build: MP3 decodes at over 100 times real time, Ogg Vorbis at about 50 to 150 times).

The test files are in `tests/assets/audio/`, with a README that says where each came from. To regenerate them (you need
ffmpeg; `pip install imageio-ffmpeg` brings one):

```sh
python3 scripts/make_audio_fixtures.py     # WAV, AIFF, CAF, FLAC, Ogg and the other formats
python3 scripts/make_mp3_fixtures.py       # the MP3 files and their ffmpeg reference decodes
```

## Where the numbers come from

Every decoder is written from the published specifications. Almost everything in them is a formula or is stored in the
file itself. MP3 is the exception: it needs two sets of numbers that have no formula, the **Huffman code tables** and the
512-value **synthesis filter window**.

Those two are generated, not typed in, by scripts that check them:

- `scripts/gen_mp3_tables.py` reads the Huffman tables out of the packed form used by
  [minimp3](https://github.com/lieff/minimp3) (released into the public domain, CC0 1.0) and writes
  `src/audio/mp3_tables.rs`. It refuses to write a table that does not have the symbol count the standard gives it, that
  has one code starting another, or whose codes do not fill the code space exactly.
- `scripts/gen_mp3_window.py` *measures* the window: it builds that same public domain decoder as a test tool, feeds it
  random input, and solves for the window that makes a textbook synthesis written here produce the same output. The result
  must be exact to float rounding, made of whole numbers over 65536, and symmetric as the standard says.

Only numbers are used from that project, never its code, and nothing from it is linked or built into brightkiln. To
regenerate either file you need `minimp3.h`, `gcc` and `numpy`:

```sh
python3 scripts/gen_mp3_tables.py path/to/minimp3.h
python3 scripts/gen_mp3_window.py path/to/minimp3.h
```

The filter reference responses in `src/audio/effects_reference.rs` are generated the same way, by
`scripts/gen_filter_reference.py` (it needs numpy and scipy, and checks its own results before writing; see "How it is
checked"). The reverb's delay lengths have no table: they are primes near times spread evenly from 31 to 79 ms, computed
for the mixer's sample rate.

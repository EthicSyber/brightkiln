# Changelog

## 0.19.0

- **Effects in the mixer** (`audio::effects`, Rust API): on any voice or bus, up to 16 each, in order.
  - Filters: low-pass, high-pass, band-pass, notch, peak, low shelf and high shelf (the cookbook responses, run as a
    trapezoidal state-variable filter so they can move while they play).
  - Delay with feedback, damping and ping-pong; a reverb (eight-line feedback delay network, diffusion, pre-delay,
    damping, width); a compressor (soft knee, peak-sensing, stereo-linked, makeup gain); distortion (soft clip, hard
    clip, foldback or your own curve); chorus and flanger.
  - Every change of setting glides over 20 ms, a filter can change kind while it plays, and delay times crossfade instead
    of bending the pitch. Inserting fades in, removing fades out, bypassing crossfades. Every effect has a wet/dry `mix`.
  - Rendering stays independent of block size, to the bit, even while effects change.
  - A voice's effects run before its volume, pan and fades; when its sound ends it rings out until quiet (at most 30 s,
    then a fade). A bus's effects run before its volume; the master's before the limiter.
  - New calls on `Mixer`: `add_effect`, `insert_effect`, `set_effect`, `effect`, `set_effect_bypassed`,
    `effect_bypassed`, `remove_effect`, `effects`, with `EffectTarget::Voice` or `EffectTarget::Bus`. The limits are in
    the C header as `BK_EFFECT_MAX_PER_TARGET`, `BK_EFFECT_MAX_DELAY_SECONDS` and `BK_EFFECT_MAX_CURVE_POINTS`.
- **Checked against scipy**: `scripts/gen_filter_reference.py` designs 16 filters with scipy (`butter`, `iirpeak`,
  `iirnotch`, and the analog prototypes through `bilinear`), cross-checks the routes, and stores impulse, step and
  magnitude responses; ours match to 1e-6 and 0.001 dB. Also checked against each filter's transfer function computed
  separately (to 2e-6 in magnitude and phase), exact echoes and chorus delays, the compressor's curve and time constants,
  the reverb's decay time (Schroeder integration, within 5%), extreme settings and random changes (always finite), and
  clicks. Broken on purpose in 56 ways: 55 caught; the other one (still running an effect that is fully bypassed) gives
  the same sound and only wastes work. Not verified: how the reverb sounds, or anything by ear on real hardware.

## 0.18.0

- **Sound output on Linux** (ALSA): `AudioOutput::start_default()` now opens ALSA's `default` device. `libasound.so.2` is
  looked up when an output is opened, so building needs no ALSA development files. Float samples (16-bit if the device
  refuses float), stereo, 48 kHz (44.1 kHz if refused); underruns and resumes recovered; the output keeps to real time even on
  devices that take sound instantly. Tested against the real libasound (`null` device, and `file` device read back: exactly
  the mixer's sound, and a true sine) and a fake for every error path. Not yet run on a real sound card.
- **Sound output on Windows** (WASAPI): the default endpoint in shared, event-driven mode, fed float at its own rate. Tested
  on every platform against a fake WASAPI that checks call order, format, buffer handling and that every COM object is
  released; type-checked and linted for `x86_64-pc-windows-gnu`. Not yet run on Windows.
- **CoreAudio checked on real hardware**: on a Mac's built-in output, 48 kHz, stereo, 512-frame blocks at real-time pace,
  no lost blocks, pan correct. Not yet checked: headphones plugged in mid-play, devices at 44.1 or 96 kHz.
- `scripts/check_alsa_decls.sh` and `scripts/check_wasapi_decls.sh` compile our declarations against ALSA's header and the
  MinGW-w64 headers (run by `test_all.sh` and CI).

## 0.17.0

- **Mixer** (`audio::mixer`): voices with volume, pan (constant-power for mono sounds, balance for stereo), pitch (cubic
  interpolation), looping (forever, a number of times, or a region), delays, fades, pause and resume, and priorities with
  voice stealing; a tree of buses ending at the master; a limiter that never lets the output past its ceiling. All changes
  are smoothed, so nothing clicks. It renders to a buffer on request, so it is exactly testable and ready for a sound-output
  backend.
- **Soundboard** (`audio::soundboard`): pads with one-shot, loop and hold modes, polyphony limits, choke groups and key
  bindings; layouts saved to and loaded from JSON files, with validation, forward-compatible reading and restricted file paths.
  A small strict JSON reader and writer is written for it (no dependencies).
- **Sound output** (`audio::output`): `AudioOutput` runs a mixer against a sound device on the device's audio thread, which only
  *tries* the mixer's lock (a busy moment costs one silent block, never a stall) and survives panics. CoreAudio on macOS,
  written from Apple's documented interface with no dependency; `start_silent` for no device. The macOS glue is tested on
  every platform against a fake CoreAudio, its declarations were compared with bindings generated from Apple's headers, and the
  macOS build is type-checked and linted from Linux when the target is installed. `examples/sound_demo.rs` plays something.
- The audio guide gains sections for all of it, with examples that `cargo test` runs.

## 0.16.1

- Documentation: a new [audio guide](docs/audio.md) whose examples `cargo test` compiles and runs; the README brought up to
  date (what the library does now, an audio section, the scripts and generated files, known limits); a README for the audio
  test files; notes in the reference and C API pages about what is not available from Python and C yet.
- The audio module's own docs now list Ogg Vorbis and MP3, and `audio::mp3` is public like `audio::vorbis`.
- Removed a stray file from the MP3 test files; the fixture script now cleans up after a failed encode.

## 0.16.0

- **MP3 decoding** (MPEG-1, 2 and 2.5 Layer III, all nine sample rates), written in this crate. Matches ffmpeg's decode to
  about 2e-6 on 17 encoder-made files; handles ID3 tags, junk between frames, the bit reservoir, CRC-protected frames and
  gapless trimming from the Xing/LAME header. Mixed blocks and intensity stereo are written from the standard but not
  checked against any file. Layers I and II and free-format streams are refused.
- The Huffman tables and synthesis window MP3 needs are generated by `scripts/gen_mp3_tables.py` and `gen_mp3_window.py`
  from the public domain (CC0) minimp3, and checked; no code from it is used.
- Project icons in `assets/icon/`.

## 0.15.0

- **Ogg Vorbis decoding** (and the Ogg container reader). Matches ffmpeg to 5e-7 on nine files and the true tones they
  were made from; floor type 0, chained streams, and Opus, FLAC or Speex in Ogg are not read.

## 0.14.0 and earlier

Built up in this order: the software 2D core (surfaces, drawing, PNG and JPEG, text); windows and events; the test and CI
foundation (golden images, property tests, FFI abuse, fuzz targets, C smoke tests, Miri, sanitizers); the GPU backend
(`wgpu`) and its Python API; the callback main loop; the full input system (194 keys, text, mouse, wheel, focus, drops);
timers; the audio foundation (buffers, synthesis, analysis, resampling; WAV, AIFF, CAF and FLAC decoding); and the
documentation (tutorial, reference, key list, C API page).

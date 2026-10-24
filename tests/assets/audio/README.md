# Audio test files

Everything here is made by the scripts in `scripts/`, from synthetic sound (sine waves, noise, clicks): no recordings, and
nothing from anyone else. Regenerating needs ffmpeg (`pip install imageio-ffmpeg` brings one).

**This folder** (`scripts/make_audio_fixtures.py`): a half-second test tone in each format the decoders read: WAV in every
sample type, AIFF, AIFF-C, CAF, FLAC (several levels and bit depths, and a 5.1 file), Ogg Vorbis (several qualities,
6 channels, 8 kHz, a click track, a long file), MP3, and a few files that must be *refused* politely (Opus, AAC, ALAC,
Matroska, WMA).

- mono files are a 440 Hz sine at half scale, 22050 Hz; stereo files are 440 Hz left and 880 Hz right at 44100 Hz (which
  catches swapped channels);
- `reference_*` files are the same sounds decoded by ffmpeg to plain PCM (or FLAC), so a decoder can be checked sample for
  sample;
- `vorbis_*` files are compared with `reference_vorbis_*.flac`, and also with the true sine they were made from.

**`mp3/`** (`scripts/make_mp3_fixtures.py`): 17 MP3 files, each with `NAME.ref.wav`, ffmpeg's decode of it as 32-bit
float. The sound is richer than a tone (chords, a noise swell, a click train that forces short blocks, and passages that
are the same or opposite in both channels), and the encoder settings cover all three MPEG versions and all nine sample
rates, mono, joint and independent stereo, constant and variable bit rate, an ID3 tag, and a Xing/LAME header.
`m1_44_st_xing` is the one with the header: its reference is trimmed the way players trim it. The others were written
without one, so their references hold every decoded sample.

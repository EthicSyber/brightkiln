#!/usr/bin/env python3
"""Generate the audio test files in tests/assets/audio/ (they are committed; run this only to regenerate them).

    python3 scripts/make_audio_fixtures.py

Needs ffmpeg: either on the PATH, or `pip install imageio-ffmpeg`, which bundles one. Every file is a half-second
test tone, so the tests can check what comes out of each decoder: the sample rate, the number of channels, the length,
the loudness and, above all, the pitch.

  mono files   a 440 Hz sine at half scale, 22050 Hz
  reference_*  the same sounds decoded by ffmpeg to plain PCM, so decoders written here can be checked sample for sample
  stereo files 440 Hz in the left channel and 880 Hz in the right, 44100 Hz (this catches swapped channels)

`tone.opus` and `tone.wma` are here to be *refused* politely: those formats are not decoded."""
import os
import shutil
import subprocess
import sys

OUT = os.path.join(os.path.dirname(os.path.abspath(__file__)), "..", "tests", "assets", "audio")


def ffmpeg():
    exe = shutil.which("ffmpeg")
    if exe:
        return exe
    try:
        import imageio_ffmpeg

        return imageio_ffmpeg.get_ffmpeg_exe()
    except ImportError:
        sys.exit("make_audio_fixtures.py: install ffmpeg, or `pip install imageio-ffmpeg`")


MONO = ["-f", "lavfi", "-i", "sine=frequency=440:sample_rate=22050:duration=0.5", "-af", "volume=4", "-ac", "1"]
SIX = ["-filter_complex", ";".join(f"sine=f={220 * (i + 1)}:r=22050:d=0.5[c{i}]" for i in range(6)) + ";" + "".join(f"[c{i}]" for i in range(6)) + "amerge=inputs=6,volume=4"]
# Vorbis test material: transients (clicks) force the encoder to switch to short blocks, a long stereo passage uses the
# big blocks, and six channels use channel coupling in the most complicated way
CLICKS = ["-f", "lavfi", "-i", "aevalsrc=0.3*sin(2*PI*330*t)+0.7*lt(mod(t\\,0.2)\\,0.002)*sin(2*PI*3000*t)|0.3*sin(2*PI*440*t)+0.7*lt(mod(t\\,0.31)\\,0.002)*sin(2*PI*2500*t):s=44100:d=1.2"]
LONG = ["-f", "lavfi", "-i", "aevalsrc=0.2*sin(2*PI*220*t+3*sin(2*PI*5*t))+0.1*sin(2*PI*660*t)+0.05*(random(1)-0.5)|0.2*sin(2*PI*277*t+2*sin(2*PI*4*t))+0.1*sin(2*PI*830*t)+0.05*(random(2)-0.5):s=44100:d=2.5"]
SIX48 = ["-filter_complex", ";".join(f"sine=f={200 * (i + 1)}:r=48000:d=0.5[c{i}]" for i in range(6)) + ";" + "".join(f"[c{i}]" for i in range(6)) + "amerge=inputs=6,volume=4"]
SWEEP8K = ["-f", "lavfi", "-i", "sine=frequency=300:sample_rate=8000:duration=1", "-af", "volume=4", "-ac", "1"]
STEREO = ["-filter_complex", "sine=f=440:r=44100:d=0.5[l];sine=f=880:r=44100:d=0.5[r];[l][r]amerge=inputs=2,volume=4"]

FILES = [
    # (file name, input arguments, encoder arguments)
    ("tone_pcm8.wav", MONO, ["-c:a", "pcm_u8"]),
    ("tone_pcm16.wav", MONO, ["-c:a", "pcm_s16le"]),
    ("tone_pcm24.wav", MONO, ["-c:a", "pcm_s24le"]),
    ("tone_f32.wav", MONO, ["-c:a", "pcm_f32le"]),
    ("tone_alaw.wav", MONO, ["-c:a", "pcm_alaw"]),
    ("tone_mulaw.wav", MONO, ["-c:a", "pcm_mulaw"]),
    ("tone_ima_adpcm.wav", MONO, ["-c:a", "adpcm_ima_wav"]),
    ("tone_ms_adpcm.wav", MONO, ["-c:a", "adpcm_ms"]),
    ("tone.aiff", MONO, ["-c:a", "pcm_s16be"]),
    ("tone.caf", MONO, ["-c:a", "pcm_s16le"]),
    ("tone.flac", MONO, ["-c:a", "flac"]),
    ("tone.ogg", MONO, ["-c:a", "libvorbis", "-q:a", "6"]),
    ("tone.mp3", MONO, ["-c:a", "libmp3lame", "-q:a", "2"]),
    ("tone_aac.m4a", MONO, ["-c:a", "aac", "-b:a", "96k"]),
    ("tone_alac.m4a", MONO, ["-c:a", "alac"]),
    ("tone.mka", MONO, ["-c:a", "flac"]),
    ("stereo_44k.wav", STEREO, ["-c:a", "pcm_s16le"]),
    ("stereo_44k.flac", STEREO, ["-c:a", "flac"]),
    ("stereo_44k.mp3", STEREO, ["-c:a", "libmp3lame", "-q:a", "2"]),
    ("stereo_44k.ogg", STEREO, ["-c:a", "libvorbis", "-q:a", "6"]),
    ("stereo_ima_adpcm.wav", STEREO, ["-c:a", "adpcm_ima_wav"]),
    ("stereo_ms_adpcm.wav", STEREO, ["-c:a", "adpcm_ms"]),
    # lossless variants: each must decode to exactly the same samples as the plain PCM file made from the same source
    ("flac_level0.flac", MONO, ["-c:a", "flac", "-compression_level", "0"]),
    ("flac_level12.flac", MONO, ["-c:a", "flac", "-compression_level", "12", "-lpc_type", "cholesky", "-lpc_passes", "3"]),
    ("flac_24bit.flac", MONO, ["-c:a", "flac", "-sample_fmt", "s32", "-bits_per_raw_sample", "24"]),
    ("five_one.flac", SIX, ["-c:a", "flac"]),
    ("five_one.wav", SIX, ["-c:a", "pcm_s16le"]),
    ("tone_aifc_sowt.aifc", MONO, ["-c:a", "pcm_s16le", "-f", "aiff"]),
    ("tone_aiff_24.aiff", MONO, ["-c:a", "pcm_s24be", "-f", "aiff"]),
    ("tone_aifc_f32.aifc", MONO, ["-c:a", "pcm_f32be", "-f", "aiff"]),
    ("tone_aifc_ulaw.aifc", MONO, ["-c:a", "pcm_mulaw", "-f", "aiff"]),
    ("tone_caf_24.caf", MONO, ["-c:a", "pcm_s24le", "-f", "caf"]),
    ("tone_caf_f32.caf", MONO, ["-c:a", "pcm_f32le", "-f", "caf"]),
    ("tone_caf_be16.caf", MONO, ["-c:a", "pcm_s16be", "-f", "caf"]),
    ("tone_caf_ulaw.caf", MONO, ["-c:a", "pcm_mulaw", "-f", "caf"]),
    ("vorbis_q-1.ogg", MONO, ["-c:a", "libvorbis", "-q:a", "-1"]),
    ("vorbis_q3.ogg", MONO, ["-c:a", "libvorbis", "-q:a", "3"]),
    ("vorbis_q10.ogg", MONO, ["-c:a", "libvorbis", "-q:a", "10"]),
    ("vorbis_clicks.ogg", CLICKS, ["-c:a", "libvorbis", "-q:a", "5"]),
    ("vorbis_long.ogg", LONG, ["-c:a", "libvorbis", "-q:a", "4"]),
    ("vorbis_6ch.ogg", SIX48, ["-c:a", "libvorbis", "-q:a", "5"]),
    ("vorbis_8k.ogg", SWEEP8K, ["-c:a", "libvorbis", "-b:a", "16k"]),
    ("tone.opus", MONO, ["-c:a", "libopus"]),
    ("tone.wma", MONO, ["-c:a", "wmav2"]),
]

REFERENCES = [
    # (reference file, the file ffmpeg decodes, encoder arguments)
    ("reference_ima_adpcm.wav", "tone_ima_adpcm.wav", ["-c:a", "pcm_s16le"]),
    ("reference_ms_adpcm.wav", "tone_ms_adpcm.wav", ["-c:a", "pcm_s16le"]),
    ("reference_stereo_ima_adpcm.wav", "stereo_ima_adpcm.wav", ["-c:a", "pcm_s16le"]),
    ("reference_stereo_ms_adpcm.wav", "stereo_ms_adpcm.wav", ["-c:a", "pcm_s16le"]),
    ("reference_vorbis_q-1.flac", "vorbis_q-1.ogg", ["-c:a", "flac", "-sample_fmt", "s32", "-bits_per_raw_sample", "24"]),
    ("reference_vorbis_q3.flac", "vorbis_q3.ogg", ["-c:a", "flac", "-sample_fmt", "s32", "-bits_per_raw_sample", "24"]),
    ("reference_vorbis_q10.flac", "vorbis_q10.ogg", ["-c:a", "flac", "-sample_fmt", "s32", "-bits_per_raw_sample", "24"]),
    ("reference_vorbis_clicks.flac", "vorbis_clicks.ogg", ["-c:a", "flac", "-sample_fmt", "s32", "-bits_per_raw_sample", "24"]),
    ("reference_vorbis_long.flac", "vorbis_long.ogg", ["-c:a", "flac", "-sample_fmt", "s32", "-bits_per_raw_sample", "24"]),
    ("reference_vorbis_6ch.flac", "vorbis_6ch.ogg", ["-c:a", "flac", "-sample_fmt", "s32", "-bits_per_raw_sample", "24"]),
    ("reference_vorbis_8k.flac", "vorbis_8k.ogg", ["-c:a", "flac", "-sample_fmt", "s32", "-bits_per_raw_sample", "24"]),
    ("reference_mp3.wav", "tone.mp3", ["-c:a", "pcm_f32le"]),
    ("reference_ogg.wav", "tone.ogg", ["-c:a", "pcm_f32le"]),
    ("reference_stereo_mp3.wav", "stereo_44k.mp3", ["-c:a", "pcm_f32le"]),
    ("reference_stereo_ogg.wav", "stereo_44k.ogg", ["-c:a", "pcm_f32le"]),
]

os.makedirs(OUT, exist_ok=True)
exe = ffmpeg()
for name, source, encoder in FILES:
    path = os.path.join(OUT, name)
    subprocess.run([exe, "-y", "-hide_banner", "-loglevel", "error", *source, *encoder, path], check=True)
    print(f"{name:26} {os.path.getsize(path):7} bytes")
for name, source_file, encoder in REFERENCES:
    path = os.path.join(OUT, name)
    subprocess.run([exe, "-y", "-hide_banner", "-loglevel", "error", "-i", os.path.join(OUT, source_file), *encoder, path], check=True)
    print(f"{name:26} {os.path.getsize(path):7} bytes (decoded from {source_file})")

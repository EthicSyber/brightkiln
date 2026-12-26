"""Sound: buffers, decoding, streaming, WAV writing, synthesis, a mixer with buses, a limiter and effects, a soundboard,
and output to the sound card. A thin layer over the C audio API (``bk_audio_*``, ``bk_mixer_*``, ``bk_sound_board_*``).

    from brightkiln import audio

    out = audio.AudioOutput.default()          # or AudioOutput.silent() where there is no sound card
    beep = audio.tone(880, 0.2)
    sound = out.mixer.load(beep)
    out.mixer.play(sound, volume=0.5, pan=-0.3)

Offline, without a device::

    mixer = audio.Mixer(48000, 2)
    voice = mixer.play(mixer.load(audio.load("hit.wav")))
    mixer.render(48000).save_wav("out.wav")

A long file plays while it is read (it is never decoded whole into memory)::

    music = out.mixer.play_stream(audio.AudioStream.open("music.ogg"), volume=0.6, loops=0)

Objects free their native handles when garbage-collected, or at once with ``close()`` (or a ``with`` block). They can
be used from any thread: each native call locks the object it works on. Errors are `AudioError`s (``BrightkilnError``s
with a ``kind``) carrying the library's own message; arguments that cannot be represented in C (a negative frame count, a huge integer) are refused
in Python first with ``TypeError``/``ValueError``.
"""
import array
import ctypes
import os
from ctypes import POINTER, Structure, c_char, c_char_p, c_double, c_float, c_int16, c_int32, c_size_t
from ctypes import c_uint8, c_uint16, c_uint32, c_uint64, c_void_p

from . import BrightkilnError, _L, _kinded
from ._control import Cancelled as _RootCancelled, _ctl
from ._paths import fsopt as _fsopt, fspath as _fspath

if not hasattr(_L, "bk_mixer_new"):  # pragma: no cover - only for a library built without the "audio" feature
    raise ImportError("this libbrightkiln was built without audio support (cargo feature \"audio\")")

_P = c_void_p
_ERR_NAMES = {
    -1: "null handle",
    -2: "internal panic",
    -4: "invalid argument",
    -5: "decode error",
    -7: "not a live handle",
    -8: "sound device error",
    -9: "file error",
    -10: "not supported",
    -11: "limit exceeded",
    -12: "cancelled",
}
WAV_FORMATS = {"pcm16": 0, "pcm24": 1, "float32": 2}
WAVEFORMS = {"sine": 0, "square": 1, "triangle": 2, "saw": 3, "pulse": 4}
NOISES = {"white": 0, "pink": 1, "brown": 2}
SWEEPS = {"linear": 0, "exponential": 1}
FILTERS = {"low_pass": 0, "high_pass": 1, "band_pass": 2, "notch": 3, "peak": 4, "low_shelf": 5, "high_shelf": 6}
SHAPES = {"soft_clip": 0, "hard_clip": 1, "foldback": 2}
PAD_MODES = {"one-shot": 0, "loop": 1, "hold": 2}
STREAM_READING = {"thread": 0, "manual": 1}
MASTER = 0
_STREAM_STATES = {0: "decoder", 1: "playing", 2: "closed"}
_EFFECT_KINDS = {"filter": 1, "delay": 2, "reverb": 3, "compressor": 4, "distortion": 5, "chorus": 6}


class _CPlay(Structure):
    _fields_ = [
        ("volume", c_float), ("pan", c_float), ("pitch", c_double), ("loops", c_uint32), ("priority", c_uint32),
        ("bus", c_uint32), ("loop_start", c_size_t), ("loop_end", c_size_t), ("delay_frames", c_size_t),
        ("start_frame", c_size_t), ("fade_in_frames", c_size_t),
    ]


class _CEvent(Structure):
    _fields_ = [("kind", c_int32), ("voice", c_uint64)]


class _CEffect(Structure):
    _fields_ = [
        ("kind", c_int32), ("mix", c_float),
        ("filter_kind", c_int32), ("freq_hz", c_float), ("q", c_float), ("gain_db", c_float),
        ("time_secs", c_float), ("feedback", c_float), ("damping_hz", c_float), ("ping_pong", c_int32),
        ("decay_secs", c_float), ("pre_delay_secs", c_float), ("damping", c_float), ("width", c_float),
        ("threshold_db", c_float), ("ratio", c_float), ("knee_db", c_float), ("attack_secs", c_float),
        ("release_secs", c_float), ("makeup_db", c_float),
        ("shape", c_int32), ("drive_db", c_float), ("output_db", c_float), ("curve", POINTER(c_float)),
        ("curve_len", c_size_t),
        ("rate_hz", c_float), ("depth_secs", c_float), ("delay_secs", c_float), ("voices", c_uint32), ("spread", c_float),
    ]


class _CPad(Structure):
    _fields_ = [
        ("name", c_char * 65), ("bus", c_char * 65), ("file", c_char * 1025), ("has_key", c_int32), ("key", c_uint32),
        ("mode", c_int32), ("volume", c_float), ("pan", c_float), ("pitch_semitones", c_float), ("polyphony", c_uint32),
        ("choke_group", c_int32), ("fade_out_ms", c_float),
    ]


class _CStatus(Structure):
    _fields_ = [("callbacks", c_uint64), ("frames", c_uint64), ("contended", c_uint64), ("panics", c_uint64)]


class _CStreamOptions(Structure):
    _fields_ = [("buffer_seconds", c_double), ("reading", c_int32)]


class _CStreamStatus(Structure):
    _fields_ = [
        ("state", c_int32), ("finished", c_int32), ("has_error", c_int32), ("buffered_frames", c_uint64),
        ("capacity_frames", c_uint64), ("underruns", c_uint64), ("frames", ctypes.c_int64), ("position", c_uint64),
    ]


_B = POINTER(_P)  # where a new handle is written
_U8P = POINTER(c_uint8)
_sig = {
    "bk_audio_buffer_new": [c_uint32, c_uint16, c_size_t, _B],
    "bk_audio_buffer_from_samples": [c_uint32, c_uint16, POINTER(c_float), c_size_t, _B],
    "bk_audio_buffer_from_i16": [c_uint32, c_uint16, POINTER(c_int16), c_size_t, _B],
    "bk_audio_buffer_free": [_P],
    "bk_audio_buffer_clone": [_P, _B],
    "bk_audio_buffer_info": [_P, POINTER(c_uint32), POINTER(c_uint16), POINTER(c_size_t)],
    "bk_audio_buffer_read": [_P, c_size_t, POINTER(c_float), c_size_t, POINTER(c_size_t)],
    "bk_audio_buffer_read_i16": [_P, c_size_t, POINTER(c_int16), c_size_t, POINTER(c_size_t)],
    "bk_audio_buffer_level": [_P, POINTER(c_float), POINTER(c_float)],
    "bk_audio_buffer_gain": [_P, c_float],
    "bk_audio_buffer_gain_db": [_P, c_float],
    "bk_audio_buffer_normalize": [_P, c_float, POINTER(c_float)],
    "bk_audio_buffer_remove_dc": [_P],
    "bk_audio_buffer_fade_in": [_P, c_size_t],
    "bk_audio_buffer_fade_out": [_P, c_size_t],
    "bk_audio_buffer_reverse": [_P],
    "bk_audio_buffer_envelope": [_P, c_double, c_double, c_float, c_double],
    "bk_audio_buffer_append": [_P, _P],
    "bk_audio_buffer_mix_in": [_P, _P, c_size_t, c_float],
    "bk_audio_buffer_slice": [_P, c_size_t, c_size_t, _B],
    "bk_audio_buffer_trim_silence": [_P, c_float, _B],
    "bk_audio_buffer_to_channels": [_P, c_uint16, _B],
    "bk_audio_buffer_resample": [_P, c_uint32, _B],
    "bk_audio_decode": [c_char_p, c_size_t, _B],
    "bk_audio_decode_file": [c_char_p, c_size_t, _B],
    "bk_audio_decode_ctl": [c_char_p, c_size_t, _P, _B],
    "bk_audio_decode_file_ctl": [c_char_p, c_size_t, _P, _B],
    "bk_audio_encode_wav": [_P, c_int32, POINTER(_U8P), POINTER(c_size_t)],
    "bk_audio_save_wav": [_P, c_char_p, c_size_t, c_int32],
    "bk_audio_tone": [c_int32, c_float, c_double, c_double, c_uint32, c_float, _B],
    "bk_audio_sweep": [c_int32, c_float, c_double, c_double, c_double, c_uint32, c_float, c_int32, _B],
    "bk_audio_noise": [c_int32, c_double, c_uint32, c_float, c_uint64, _B],
    "bk_audio_note_frequency": [c_char_p, c_size_t, POINTER(c_double)],
    "bk_audio_spectrum": [POINTER(c_float), c_size_t, c_size_t, POINTER(c_float), c_size_t, POINTER(c_size_t)],
    "bk_audio_goertzel": [POINTER(c_float), c_size_t, c_uint32, c_double, POINTER(c_float)],
    "bk_audio_buffer_dominant_frequency": [_P, POINTER(c_float)],
    "bk_mixer_new": [c_uint32, c_uint16, _B],
    "bk_mixer_free": [_P],
    "bk_mixer_info": [_P, POINTER(c_uint32), POINTER(c_uint16), POINTER(c_uint64)],
    "bk_mixer_voices": [_P, POINTER(c_size_t), POINTER(c_size_t)],
    "bk_mixer_set_max_voices": [_P, c_size_t],
    "bk_mixer_load": [_P, _P, POINTER(c_uint64)],
    "bk_mixer_unload": [_P, c_uint64],
    "bk_mixer_sound_frames": [_P, c_uint64, POINTER(c_size_t)],
    "bk_play_options_default": [POINTER(_CPlay)],
    "bk_mixer_play": [_P, c_uint64, POINTER(_CPlay), POINTER(c_uint64)],
    "bk_mixer_is_playing": [_P, c_uint64],
    "bk_mixer_position": [_P, c_uint64, POINTER(c_double)],
    "bk_mixer_stop": [_P, c_uint64, c_size_t],
    "bk_mixer_stop_all": [_P, c_size_t],
    "bk_mixer_pause": [_P, c_uint64],
    "bk_mixer_resume": [_P, c_uint64],
    "bk_mixer_set_volume": [_P, c_uint64, c_float],
    "bk_mixer_set_pan": [_P, c_uint64, c_float],
    "bk_mixer_set_pitch": [_P, c_uint64, c_double],
    "bk_mixer_take_events": [_P, POINTER(_CEvent), c_size_t, POINTER(c_size_t)],
    "bk_mixer_add_bus": [_P, c_char_p, c_size_t, c_uint32, POINTER(c_uint32)],
    "bk_mixer_bus_by_name": [_P, c_char_p, c_size_t, POINTER(c_uint32)],
    "bk_mixer_bus_count": [_P, POINTER(c_size_t)],
    "bk_mixer_bus_info": [_P, c_uint32, c_void_p, c_size_t, POINTER(c_size_t), POINTER(c_uint32), POINTER(c_float),
                          POINTER(c_int32)],
    "bk_mixer_set_bus_volume": [_P, c_uint32, c_float],
    "bk_mixer_set_bus_muted": [_P, c_uint32, c_int32],
    "bk_mixer_set_master_volume": [_P, c_float],
    "bk_mixer_set_limiter": [_P, c_int32, c_float, c_double],
    "bk_mixer_render": [_P, c_size_t, _B],
    "bk_mixer_render_into": [_P, POINTER(c_float), c_size_t],
    "bk_effect_default": [c_int32, POINTER(_CEffect)],
    "bk_effect_flanger": [POINTER(_CEffect)],
    "bk_mixer_add_effect": [_P, c_int32, c_uint64, c_size_t, POINTER(_CEffect), POINTER(c_uint64)],
    "bk_mixer_set_effect": [_P, c_uint64, POINTER(_CEffect)],
    "bk_mixer_get_effect": [_P, c_uint64, POINTER(_CEffect), POINTER(c_float), c_size_t],
    "bk_mixer_set_effect_bypassed": [_P, c_uint64, c_int32],
    "bk_mixer_effect_bypassed": [_P, c_uint64, POINTER(c_int32)],
    "bk_mixer_remove_effect": [_P, c_uint64],
    "bk_mixer_effects": [_P, c_int32, c_uint64, POINTER(c_uint64), c_size_t, POINTER(c_size_t)],
    "bk_sound_board_new": [_P, c_char_p, c_size_t, _B],
    "bk_sound_board_load": [_P, c_char_p, c_size_t, c_int32, _B],
    "bk_sound_board_from_json": [_P, c_char_p, c_size_t, c_char_p, c_size_t, c_int32, _B],
    "bk_sound_board_free": [_P],
    "bk_sound_board_problems": [_P, c_void_p, c_size_t, POINTER(c_size_t)],
    "bk_sound_board_to_json": [_P, POINTER(_U8P), POINTER(c_size_t)],
    "bk_sound_board_save": [_P, c_char_p, c_size_t],
    "bk_sound_board_pad_count": [_P, POINTER(c_size_t)],
    "bk_pad_default": [c_char_p, c_size_t, POINTER(_CPad)],
    "bk_sound_board_add_pad": [_P, POINTER(_CPad), _P, POINTER(c_size_t)],
    "bk_sound_board_get_pad": [_P, c_size_t, POINTER(_CPad)],
    "bk_sound_board_set_pad": [_P, c_size_t, POINTER(_CPad)],
    "bk_sound_board_set_pad_sound": [_P, c_size_t, _P],
    "bk_sound_board_has_sound": [_P, c_size_t],
    "bk_sound_board_remove_pad": [_P, c_size_t],
    "bk_sound_board_press": [_P, c_size_t, POINTER(c_uint64)],
    "bk_sound_board_release": [_P, c_size_t],
    "bk_sound_board_press_key": [_P, c_uint32, POINTER(c_size_t), c_size_t, POINTER(c_size_t)],
    "bk_sound_board_release_key": [_P, c_uint32],
    "bk_sound_board_stop_pad": [_P, c_size_t],
    "bk_sound_board_stop_all": [_P],
    "bk_sound_board_is_active": [_P, c_size_t],
    "bk_audio_output_start_default": [_B],
    "bk_audio_output_start_silent": [c_uint32, c_uint16, _B],
    "bk_audio_output_free": [_P],
    "bk_audio_output_info": [_P, POINTER(c_uint32), POINTER(c_uint16)],
    "bk_audio_output_status": [_P, POINTER(_CStatus)],
    "bk_audio_output_mixer": [_P, _B],
    "bk_audio_stream_open": [c_char_p, c_size_t, _B],
    "bk_audio_stream_open_memory": [c_char_p, c_size_t, _B],
    "bk_audio_stream_open_ctl": [c_char_p, c_size_t, _P, _B],
    "bk_audio_stream_open_memory_ctl": [c_char_p, c_size_t, _P, _B],
    "bk_audio_stream_free": [_P],
    "bk_audio_stream_info": [_P, POINTER(c_uint32), POINTER(c_uint16), POINTER(ctypes.c_int64)],
    "bk_audio_stream_format": [_P, c_void_p, c_size_t, POINTER(c_size_t)],
    "bk_audio_stream_read": [_P, POINTER(c_float), c_size_t, POINTER(c_size_t)],
    "bk_audio_stream_seek": [_P, c_uint64],
    "bk_audio_stream_seek_ctl": [_P, c_uint64, _P],
    "bk_audio_stream_error": [_P, c_void_p, c_size_t, POINTER(c_size_t)],
    "bk_audio_stream_status": [_P, POINTER(_CStreamStatus)],
    "bk_audio_stream_pump": [_P],
    "bk_stream_options_default": [POINTER(_CStreamOptions)],
    "bk_mixer_play_stream": [_P, _P, POINTER(_CPlay), POINTER(_CStreamOptions), POINTER(c_uint64)],
    "bk_mixer_seek": [_P, c_uint64, c_size_t],
}
for _n, _a in _sig.items():
    _f = getattr(_L, _n)
    _f.restype, _f.argtypes = c_int32, _a
_L.bk_audio_detect_format.restype = c_size_t
_L.bk_audio_detect_format.argtypes = [c_char_p, c_size_t, c_void_p, c_size_t]
_L.bk_audio_midi_frequency.restype = c_double
_L.bk_audio_midi_frequency.argtypes = [c_double]
_L.bk_audio_live_handles.restype = c_size_t
_L.bk_audio_live_handles.argtypes = []
_L.bk_buffer_free.argtypes = [_U8P, c_size_t]


def _message():
    n = _L.bk_last_error_message(None, 0)
    buf = ctypes.create_string_buffer(max(n, 1))
    _L.bk_last_error_message(buf, n)
    return buf.raw[:n].decode("utf-8", "replace")


class AudioError(BrightkilnError):
    """An audio call failed (0.36; was `BrightkilnError` itself, which this is one of): `kind` says how
    (``"decode"`` for a damaged or unknown file, ``"unsupported"`` for a known format that is not supported, ``"io"``,
    ``"limit"``, ``"device"``, ``"invalid"`` for an argument, ``"cancelled"``) and `code` is the C status."""

    code = 0
    kind = "error"


class Cancelled(AudioError, _RootCancelled):
    """A decode, stream open or seek given a `brightkiln.Control` was cancelled (an `AudioError` and a
    `brightkiln.Cancelled`)."""


def _check(code):
    """A negative code becomes an `AudioError` with the library's message (`Cancelled` for a cancelled call); 0 and 1
    (found / not found) pass."""
    if code < 0:
        raise _kinded(Cancelled if code == -12 else AudioError, code, _ERR_NAMES)
    return code


def _int(v, name, lo, hi):
    if isinstance(v, bool) or not isinstance(v, int):
        raise TypeError(f"{name} must be an integer, not {type(v).__name__}")
    if not lo <= v <= hi:
        raise ValueError(f"{name} must be from {lo} to {hi}, not {v}")
    return v


def _usize(v, name):
    return _int(v, name, 0, 2 ** (8 * ctypes.sizeof(c_size_t)) - 1)


def _u32(v, name):
    return _int(v, name, 0, 2**32 - 1)


def _u16(v, name):
    return _int(v, name, 0, 2**16 - 1)


def _u64(v, name):
    return _int(v, name, 0, 2**64 - 1)


def _num(v, name):
    if isinstance(v, bool) or not isinstance(v, (int, float)):
        raise TypeError(f"{name} must be a number, not {type(v).__name__}")
    return float(v)


def _text(s, name):
    if isinstance(s, os.PathLike):
        s = os.fspath(s)
    if not isinstance(s, str):
        raise TypeError(f"{name} must be a string, not {type(s).__name__}")
    return s.encode("utf-8")


def _choice(table, v, name):
    if v not in table:
        raise ValueError(f"{name} must be one of {', '.join(sorted(table))}, not {v!r}")
    return table[v]


def _new(fn, *args):
    h = _P()
    _check(fn(*args, ctypes.byref(h)))
    return h.value


def _take_bytes(fn, *args):
    p, n = _U8P(), c_size_t()
    _check(fn(*args, ctypes.byref(p), ctypes.byref(n)))
    try:
        return ctypes.string_at(p, n.value)
    finally:
        _L.bk_buffer_free(p, n.value)


class _Handle:
    """Owns one native handle; frees it when closed or collected."""

    _free = None
    _what = "object"

    def __init__(self, handle):
        self._h = handle

    @property
    def _handle(self):
        if self._h is None:
            raise BrightkilnError(f"this {self._what} has been closed")
        return self._h

    def close(self):
        """Free the native object now (later uses raise BrightkilnError). Closing twice is harmless."""
        h, self._h = self._h, None
        if h is not None:
            _check(type(self)._free(h))

    def __del__(self):
        try:
            self.close()
        except Exception:
            pass

    def __enter__(self):
        return self

    def __exit__(self, *exc):
        self.close()


# ----------------------------------------------------------------------------- buffers


class AudioBuffer(_Handle):
    """Interleaved 32-bit float samples with a sample rate and a channel count.

    ``AudioBuffer(sample_rate, channels=1, frames=0)`` is silence; see also `from_samples`, `load`, `loads`, `tone`.
    """

    _free = _L.bk_audio_buffer_free
    _what = "audio buffer"

    def __init__(self, sample_rate=48000, channels=1, frames=0, *, _handle=None):
        if _handle is None:
            _handle = _new(_L.bk_audio_buffer_new, _u32(sample_rate, "sample_rate"), _u16(channels, "channels"),
                           _usize(frames, "frames"))
        super().__init__(_handle)

    @classmethod
    def _adopt(cls, handle):
        return cls(_handle=handle)

    @classmethod
    def from_samples(cls, samples, sample_rate=48000, channels=1):
        """A buffer from interleaved float samples (any sequence of numbers, or an ``array('f')``)."""
        a = samples if isinstance(samples, array.array) and samples.typecode == "f" else array.array("f", samples)
        ptr = (c_float * len(a)).from_buffer(a) if len(a) else None
        return cls._adopt(_new(_L.bk_audio_buffer_from_samples, _u32(sample_rate, "sample_rate"),
                               _u16(channels, "channels"), ptr, len(a)))

    @classmethod
    def from_i16(cls, samples, sample_rate=48000, channels=1):
        """A buffer from interleaved 16-bit integer samples (-32768 is -1.0)."""
        a = samples if isinstance(samples, array.array) and samples.typecode == "h" else array.array("h", samples)
        ptr = (c_int16 * len(a)).from_buffer(a) if len(a) else None
        return cls._adopt(_new(_L.bk_audio_buffer_from_i16, _u32(sample_rate, "sample_rate"),
                               _u16(channels, "channels"), ptr, len(a)))

    def _info(self):
        r, c, f = c_uint32(), c_uint16(), c_size_t()
        _check(_L.bk_audio_buffer_info(self._handle, ctypes.byref(r), ctypes.byref(c), ctypes.byref(f)))
        return r.value, c.value, f.value

    @property
    def sample_rate(self):
        """The sample rate in Hz."""
        return self._info()[0]

    @property
    def channels(self):
        """The number of channels (1 to 8)."""
        return self._info()[1]

    @property
    def frames(self):
        """The length in frames."""
        return self._info()[2]

    @property
    def duration(self):
        """Length in seconds."""
        r, _, f = self._info()
        return f / r

    def __len__(self):
        return self.frames

    def __repr__(self):
        if self._h is None:
            return "<AudioBuffer (closed)>"
        r, c, f = self._info()
        return f"<AudioBuffer {f} frames, {c} ch, {r} Hz>"

    def samples(self):
        """All samples, interleaved, as an ``array('f')``."""
        _, c, f = self._info()
        a = array.array("f", bytes(4 * f * c))
        n = c_size_t()
        if len(a):
            _check(_L.bk_audio_buffer_read(self._handle, 0, (c_float * len(a)).from_buffer(a), len(a), ctypes.byref(n)))
        return a

    def to_i16(self):
        """All samples as 16-bit integers (``array('h')``), clipped and rounded."""
        _, c, f = self._info()
        a = array.array("h", bytes(2 * f * c))
        n = c_size_t()
        if len(a):
            _check(_L.bk_audio_buffer_read_i16(self._handle, 0, (c_int16 * len(a)).from_buffer(a), len(a),
                                               ctypes.byref(n)))
        return a

    def peak(self):
        """The largest absolute sample value."""
        p = c_float()
        _check(_L.bk_audio_buffer_level(self._handle, ctypes.byref(p), None))
        return p.value

    def rms(self):
        """The root-mean-square level."""
        r = c_float()
        _check(_L.bk_audio_buffer_level(self._handle, None, ctypes.byref(r)))
        return r.value

    def dominant_frequency(self):
        """The strongest frequency in Hz (channels averaged, over up to 65536 frames from the middle), or None for a
        buffer that is silent or shorter than 256 frames. That is the strongest component, which in the sound of an
        instrument can be an overtone rather than the note played."""
        hz = c_float()
        return hz.value if _check(_L.bk_audio_buffer_dominant_frequency(self._handle, ctypes.byref(hz))) else None

    def gain(self, factor):
        """Multiply every sample by `factor` (0 to 1000)."""
        _check(_L.bk_audio_buffer_gain(self._handle, _num(factor, "factor")))
        return self

    def gain_db(self, db):
        """Change the level by `db` decibels."""
        _check(_L.bk_audio_buffer_gain_db(self._handle, _num(db, "db")))
        return self

    def normalize(self, peak=1.0):
        """Scale so the loudest sample is `peak`; returns the factor used."""
        f = c_float()
        _check(_L.bk_audio_buffer_normalize(self._handle, _num(peak, "peak"), ctypes.byref(f)))
        return f.value

    def remove_dc(self):
        """Remove any constant offset from each channel."""
        _check(_L.bk_audio_buffer_remove_dc(self._handle))
        return self

    def fade_in(self, frames):
        """Fade the first `frames` frames in from silence."""
        _check(_L.bk_audio_buffer_fade_in(self._handle, _usize(frames, "frames")))
        return self

    def fade_out(self, frames):
        """Fade the last `frames` frames out to silence."""
        _check(_L.bk_audio_buffer_fade_out(self._handle, _usize(frames, "frames")))
        return self

    def reverse(self):
        """Reverse the buffer in time."""
        _check(_L.bk_audio_buffer_reverse(self._handle))
        return self

    def envelope(self, attack, decay, sustain, release):
        """Shape with an ADSR envelope: times in seconds, sustain level 0 to 1."""
        _check(_L.bk_audio_buffer_envelope(self._handle, _num(attack, "attack"), _num(decay, "decay"),
                                           _num(sustain, "sustain"), _num(release, "release")))
        return self

    def append(self, other):
        """Add `other` (same rate and channels) to the end of this buffer."""
        _check(_L.bk_audio_buffer_append(self._handle, _buf(other)._handle))
        return self

    def mix_in(self, other, offset=0, gain=1.0):
        """Add `other` times `gain` into this buffer from frame `offset` (growing it if need be)."""
        _check(_L.bk_audio_buffer_mix_in(self._handle, _buf(other)._handle, _usize(offset, "offset"),
                                         _num(gain, "gain")))
        return self

    def copy(self):
        """A new buffer with the same contents."""
        return AudioBuffer._adopt(_new(_L.bk_audio_buffer_clone, self._handle))

    def slice(self, start, end=None):
        """Frames `start` to `end` (clamped) as a new buffer."""
        end = self.frames if end is None else end
        return AudioBuffer._adopt(_new(_L.bk_audio_buffer_slice, self._handle, _usize(start, "start"),
                                       _usize(end, "end")))

    def trim_silence(self, threshold=0.001):
        """A new buffer without the quiet (below `threshold`) at the start and end."""
        return AudioBuffer._adopt(_new(_L.bk_audio_buffer_trim_silence, self._handle, _num(threshold, "threshold")))

    def to_channels(self, channels):
        """A new buffer with `channels` channels."""
        return AudioBuffer._adopt(_new(_L.bk_audio_buffer_to_channels, self._handle, _u16(channels, "channels")))

    def resampled(self, sample_rate):
        """A new buffer converted to `sample_rate`."""
        return AudioBuffer._adopt(_new(_L.bk_audio_buffer_resample, self._handle, _u32(sample_rate, "sample_rate")))

    def to_wav(self, format="pcm16"):
        """The buffer as WAV file bytes: ``"pcm16"``, ``"pcm24"`` or ``"float32"``."""
        return _take_bytes(_L.bk_audio_encode_wav, self._handle, _choice(WAV_FORMATS, format, "format"))

    def save_wav(self, path, format="pcm16"):
        """Write the buffer to a WAV file (``"pcm16"``, ``"pcm24"`` or ``"float32"``)."""
        p = _fspath(path)
        _check(_L.bk_audio_save_wav(self._handle, p, len(p), _choice(WAV_FORMATS, format, "format")))


def _buf(b):
    if not isinstance(b, AudioBuffer):
        raise TypeError(f"expected an AudioBuffer, not {type(b).__name__}")
    return b


def load(path, control=None):
    """Read an audio file: WAV, AIFF, CAF, FLAC, Ogg Vorbis or MP3. A `brightkiln.Control` given as ``control`` can
    cancel the decode from another thread (`Cancelled`)."""
    p = _fspath(path)
    return AudioBuffer._adopt(_new(_L.bk_audio_decode_file_ctl, p, len(p), _ctl(control)))


def loads(data, control=None):
    """Decode audio file bytes (``control`` as in `load`)."""
    data = bytes(data)
    return AudioBuffer._adopt(_new(_L.bk_audio_decode_ctl, data, len(data), _ctl(control)))


def detect_format(data):
    """``"wav"``, ``"aiff"``, ``"caf"``, ``"flac"``, ``"ogg"`` or ``"mp3"``, or None if the bytes are none of these."""
    data = bytes(data)
    buf = ctypes.create_string_buffer(16)
    n = _L.bk_audio_detect_format(data, len(data), buf, 16)
    return buf.raw[:n].decode() if n else None


def tone(freq, secs, wave="sine", sample_rate=48000, amplitude=0.5, pulse_width=0.5):
    """A mono tone. `wave` is ``"sine"``, ``"square"``, ``"triangle"``, ``"saw"`` or ``"pulse"`` (with `pulse_width`)."""
    return AudioBuffer._adopt(_new(_L.bk_audio_tone, _choice(WAVEFORMS, wave, "wave"), _num(pulse_width, "pulse_width"),
                                   _num(freq, "freq"), _num(secs, "secs"), _u32(sample_rate, "sample_rate"),
                                   _num(amplitude, "amplitude")))


def sweep(from_hz, to_hz, secs, wave="sine", sample_rate=48000, amplitude=0.5, curve="exponential", pulse_width=0.5):
    """A mono tone gliding from `from_hz` to `to_hz`; `curve` is ``"linear"`` or ``"exponential"``."""
    return AudioBuffer._adopt(_new(_L.bk_audio_sweep, _choice(WAVEFORMS, wave, "wave"), _num(pulse_width, "pulse_width"),
                                   _num(from_hz, "from_hz"), _num(to_hz, "to_hz"), _num(secs, "secs"),
                                   _u32(sample_rate, "sample_rate"), _num(amplitude, "amplitude"),
                                   _choice(SWEEPS, curve, "curve")))


def noise(secs, kind="white", sample_rate=48000, amplitude=0.5, seed=1):
    """Mono noise: ``"white"``, ``"pink"`` or ``"brown"``. The same seed gives the same noise."""
    return AudioBuffer._adopt(_new(_L.bk_audio_noise, _choice(NOISES, kind, "kind"), _num(secs, "secs"),
                                   _u32(sample_rate, "sample_rate"), _num(amplitude, "amplitude"), _u64(seed, "seed")))


def midi_frequency(note):
    """The frequency of a MIDI note number (69 is A4, 440 Hz)."""
    return _L.bk_audio_midi_frequency(_num(note, "note"))


def note_frequency(name):
    """The frequency of a note name such as ``"A4"``, ``"C#3"`` or ``"Bb2"``."""
    b = _text(name, "name")
    hz = c_double()
    _check(_L.bk_audio_note_frequency(b, len(b), ctypes.byref(hz)))
    return hz.value


def _one_channel(samples):
    """One channel's samples as a C array (or None), their count, and the rate (None for bare samples)."""
    rate = None
    if isinstance(samples, AudioBuffer):
        rate, channels, _ = samples._info()
        if channels != 1:
            raise ValueError(f"the buffer has {channels} channels: measure one, as in buffer.to_channels(1)")
        samples = samples.samples()
    a = samples if isinstance(samples, array.array) and samples.typecode == "f" else array.array("f", samples)
    return ((c_float * len(a)).from_buffer(a) if len(a) else None), len(a), rate


def spectrum(samples, size):
    """The magnitude of each frequency in the first `size` samples (zero-padded if there are fewer), as an
    ``array('f')`` of ``size // 2 + 1`` values for 0 Hz, rate / size, 2 * rate / size, ... up to half the sample rate.
    `samples` is a mono `AudioBuffer` or one channel's samples; `size` is a power of two from 2 to 2**20. A full-scale
    sine reads about 1.0."""
    size = _usize(size, "size")
    ptr, count, _ = _one_channel(samples)
    n = c_size_t()
    _check(_L.bk_audio_spectrum(ptr, count, size, None, 0, ctypes.byref(n)))
    out = array.array("f", bytes(4 * n.value))
    _check(_L.bk_audio_spectrum(ptr, count, size, (c_float * len(out)).from_buffer(out), len(out), ctypes.byref(n)))
    return out


def goertzel(samples, freq, sample_rate=None):
    """The strength at `freq` Hz (any frequency, not only those of `spectrum`); a full-scale sine there reads about 1.0.
    `samples` is a mono `AudioBuffer`, which has its own rate, or one channel's samples at `sample_rate` (default
    48000)."""
    freq = _num(freq, "freq")
    if sample_rate is not None:
        sample_rate = _u32(sample_rate, "sample_rate")
    ptr, count, rate = _one_channel(samples)
    if rate is None:
        rate = 48000 if sample_rate is None else sample_rate
    elif sample_rate not in (None, rate):
        raise ValueError(f"the buffer's sample rate is {rate}, not {sample_rate}")
    strength = c_float()
    _check(_L.bk_audio_goertzel(ptr, count, rate, freq, ctypes.byref(strength)))
    return strength.value


# ----------------------------------------------------------------------------- effects


class Effect:
    """An effect's settings. Make one with `Filter`, `Delay`, `Reverb`, `Compressor`, `Distortion`, `Chorus` or
    `Chorus.flanger`; settings start at the library's defaults and can be changed as attributes."""

    kind = None
    _fields = ()

    def __init__(self, **settings):
        c = _CEffect()
        _check(_L.bk_effect_default(_EFFECT_KINDS[self.kind], ctypes.byref(c)))
        self._from_c(c, [])
        for k, v in settings.items():
            if k not in self._fields:
                raise TypeError(f"{type(self).__name__} has no setting {k!r} (it has {', '.join(self._fields)})")
            setattr(self, k, v)

    def _from_c(self, c, curve):
        for f in self._fields:
            setattr(self, f, getattr(c, f))

    def _to_c(self):
        c = _CEffect()
        _check(_L.bk_effect_default(_EFFECT_KINDS[self.kind], ctypes.byref(c)))
        for f in self._fields:
            setattr(c, f, _num(getattr(self, f), f) if isinstance(getattr(c, f), float) else
                    _int(getattr(self, f), f, -(2**31), 2**32 - 1))
        return c, None

    def settings(self):
        """The settings as a dict."""
        return {f: getattr(self, f) for f in self._fields}

    def __eq__(self, other):
        return type(self) is type(other) and self.settings() == other.settings()

    def __repr__(self):
        return f"{type(self).__name__}({', '.join(f'{k}={v!r}' for k, v in self.settings().items())})"


class Filter(Effect):
    """A biquad filter. `kind`: ``"low_pass"``, ``"high_pass"``, ``"band_pass"``, ``"notch"``, ``"peak"``,
    ``"low_shelf"``, ``"high_shelf"``."""

    kind = "filter"
    _fields = ("filter_kind", "freq_hz", "q", "gain_db", "mix")

    def __init__(self, kind="low_pass", freq_hz=1000.0, **settings):
        super().__init__(freq_hz=freq_hz, **settings)
        self.filter_kind = kind

    def _from_c(self, c, curve):
        super()._from_c(c, curve)
        self.filter_kind = {v: k for k, v in FILTERS.items()}.get(c.filter_kind, c.filter_kind)

    def _to_c(self):
        kind, self.filter_kind = self.filter_kind, _choice(FILTERS, self.filter_kind, "kind")
        try:
            return super()._to_c()
        finally:
            self.filter_kind = kind


class Delay(Effect):
    kind = "delay"
    _fields = ("time_secs", "feedback", "damping_hz", "ping_pong", "mix")

    def _from_c(self, c, curve):
        super()._from_c(c, curve)
        self.ping_pong = bool(c.ping_pong)

    def _to_c(self):
        pp, self.ping_pong = self.ping_pong, int(bool(self.ping_pong))
        try:
            return super()._to_c()
        finally:
            self.ping_pong = pp


class Reverb(Effect):
    kind = "reverb"
    _fields = ("decay_secs", "pre_delay_secs", "damping", "width", "mix")


class Compressor(Effect):
    kind = "compressor"
    _fields = ("threshold_db", "ratio", "knee_db", "attack_secs", "release_secs", "makeup_db", "mix")


class Distortion(Effect):
    """A waveshaper. `shape` is ``"soft_clip"``, ``"hard_clip"``, ``"foldback"``, or a list of 2 to 4096 numbers: your
    own curve over the input from -1 to 1."""

    kind = "distortion"
    _fields = ("shape", "drive_db", "output_db", "mix")

    def _from_c(self, c, curve):
        super()._from_c(c, curve)
        self.shape = list(curve) if c.shape == 3 else {v: k for k, v in SHAPES.items()}[c.shape]

    def _to_c(self):
        shape = self.shape
        if isinstance(shape, str):
            self.shape = _choice(SHAPES, shape, "shape")
            keep = None
        else:
            keep = array.array("f", shape)
            self.shape = 3
        try:
            c, _ = super()._to_c()
        finally:
            self.shape = shape
        if keep is not None:
            c.curve = (c_float * len(keep)).from_buffer(keep) if len(keep) else None
            c.curve_len = len(keep)
        return c, keep


class Chorus(Effect):
    kind = "chorus"
    _fields = ("rate_hz", "depth_secs", "delay_secs", "feedback", "voices", "spread", "mix")

    @classmethod
    def flanger(cls, **settings):
        """A flanger: one copy at about 3 ms, moving slowly, with feedback."""
        c = _CEffect()
        _check(_L.bk_effect_flanger(ctypes.byref(c)))
        e = cls()
        e._from_c(c, [])
        for k, v in settings.items():
            setattr(e, k, v)
        return e


_EFFECT_CLASSES = {1: Filter, 2: Delay, 3: Reverb, 4: Compressor, 5: Distortion, 6: Chorus}


# ----------------------------------------------------------------------------- mixer


class Mixer(_Handle):
    """Plays many sounds at once into a buffer: voices, buses, a limiter and effects.

    Sounds and voices are integer ids; buses are numbers (``MASTER`` is 0). An id that no longer refers to anything is
    harmless: the methods report it as not there."""

    _free = _L.bk_mixer_free
    _what = "mixer"

    def __init__(self, sample_rate=48000, channels=2, *, _handle=None):
        if _handle is None:
            _handle = _new(_L.bk_mixer_new, _u32(sample_rate, "sample_rate"), _u16(channels, "channels"))
        super().__init__(_handle)

    def _info(self):
        r, c, f = c_uint32(), c_uint16(), c_uint64()
        _check(_L.bk_mixer_info(self._handle, ctypes.byref(r), ctypes.byref(c), ctypes.byref(f)))
        return r.value, c.value, f.value

    @property
    def sample_rate(self):
        """The sample rate in Hz."""
        return self._info()[0]

    @property
    def channels(self):
        """1 or 2."""
        return self._info()[1]

    @property
    def frames_rendered(self):
        """How many frames the mixer has rendered."""
        return self._info()[2]

    @property
    def voice_count(self):
        """How many voices are playing."""
        n = c_size_t()
        _check(_L.bk_mixer_voices(self._handle, ctypes.byref(n), None))
        return n.value

    @property
    def max_voices(self):
        """The most voices that play at once (1 to 1024; can be set)."""
        n = c_size_t()
        _check(_L.bk_mixer_voices(self._handle, None, ctypes.byref(n)))
        return n.value

    @max_voices.setter
    def max_voices(self, n):
        """The most voices that play at once (1 to 1024; can be set)."""
        _check(_L.bk_mixer_set_max_voices(self._handle, _usize(n, "max_voices")))

    def load(self, buffer):
        """Load a sound (converted once to the mixer's rate, mono or stereo); returns its id."""
        sid = c_uint64()
        _check(_L.bk_mixer_load(self._handle, _buf(buffer)._handle, ctypes.byref(sid)))
        return sid.value

    def unload(self, sound):
        """Unload a sound and stop its voices; returns whether it was loaded."""
        return bool(_check(_L.bk_mixer_unload(self._handle, _u64(sound, "sound"))))

    def sound_frames(self, sound):
        """A loaded sound's length in frames, or None."""
        n = c_size_t()
        found = _check(_L.bk_mixer_sound_frames(self._handle, _u64(sound, "sound"), ctypes.byref(n)))
        return n.value if found else None

    @staticmethod
    def _options(volume, pan, pitch, loops, bus, priority, loop_start, loop_end, delay, start, fade_in):
        o = _CPlay()
        _check(_L.bk_play_options_default(ctypes.byref(o)))
        o.volume, o.pan, o.pitch = _num(volume, "volume"), _num(pan, "pan"), _num(pitch, "pitch")
        o.loops, o.priority, o.bus = _u32(loops, "loops"), _int(priority, "priority", 0, 255), _u32(bus, "bus")
        o.loop_start = _usize(loop_start, "loop_start")
        o.loop_end = 0 if loop_end is None else _int(loop_end, "loop_end", 1, 2**63)
        o.delay_frames, o.start_frame = _usize(delay, "delay"), _usize(start, "start")
        o.fade_in_frames = _usize(fade_in, "fade_in")
        return o

    def play(self, sound, volume=1.0, pan=0.0, pitch=1.0, loops=1, bus=MASTER, priority=128, loop_start=0,
             loop_end=None, delay=0, start=0, fade_in=0):
        """Start a sound; returns the voice id. `loops`: how many times to play (0 = until stopped). `delay`, `start`,
        `fade_in`, `loop_start` and `loop_end` are in frames."""
        o = self._options(volume, pan, pitch, loops, bus, priority, loop_start, loop_end, delay, start, fade_in)
        v = c_uint64()
        _check(_L.bk_mixer_play(self._handle, _u64(sound, "sound"), ctypes.byref(o), ctypes.byref(v)))
        return v.value

    def play_stream(self, stream, volume=1.0, pan=0.0, pitch=1.0, loops=1, bus=MASTER, priority=128, loop_start=0,
                    loop_end=None, delay=0, start=0, fade_in=0, buffer=0.5, reading="thread"):
        """Play an `AudioStream` as it is read; returns the voice id (stop, pause, seek it like any voice). The options
        are those of `play`, in frames of the mixer's rate; `buffer` is how many seconds are read ahead (0.05 to 30);
        `reading` is ``"thread"`` (a reader thread) or ``"manual"`` (call ``stream.pump()`` often). The start of the stream
        is read before this returns, without holding the mixer. A stream plays once: open it again to play it again. If
        the mixer refuses the voice after accepting the options (every voice busy with something more important), this
        raises and the stream is left ``"closed"`` with the reason in `error`."""
        if not isinstance(stream, AudioStream):
            raise TypeError(f"stream must be an AudioStream, not {type(stream).__name__}")
        o = self._options(volume, pan, pitch, loops, bus, priority, loop_start, loop_end, delay, start, fade_in)
        so = _CStreamOptions()
        _check(_L.bk_stream_options_default(ctypes.byref(so)))
        so.buffer_seconds = _num(buffer, "buffer")
        so.reading = _choice(STREAM_READING, reading, "reading")
        v = c_uint64()
        _check(_L.bk_mixer_play_stream(self._handle, stream._handle, ctypes.byref(o), ctypes.byref(so), ctypes.byref(v)))
        return v.value

    def seek(self, voice, frame):
        """Move a voice to frame `frame` of its sound (a stream reads again from there); returns whether it was there.
        BrightkilnError for a frame past the end."""
        return bool(_check(_L.bk_mixer_seek(self._handle, _u64(voice, "voice"), _usize(frame, "frame"))))

    def is_playing(self, voice):
        """Whether the voice is still there (playing, waiting to start, or paused)."""
        return bool(_check(_L.bk_mixer_is_playing(self._handle, _u64(voice, "voice"))))

    def position(self, voice):
        """Where the voice is in its sound, in frames, or None if it has ended."""
        p = c_double()
        return p.value if _check(_L.bk_mixer_position(self._handle, _u64(voice, "voice"), ctypes.byref(p))) else None

    def stop(self, voice, fade=0):
        """Stop a voice, fading out over `fade` frames; returns whether it was there."""
        return bool(_check(_L.bk_mixer_stop(self._handle, _u64(voice, "voice"), _usize(fade, "fade"))))

    def stop_all(self, fade=0):
        """Stop every voice, fading out over `fade` frames."""
        _check(_L.bk_mixer_stop_all(self._handle, _usize(fade, "fade")))

    def pause(self, voice):
        """Pause a voice; returns whether it was there."""
        return bool(_check(_L.bk_mixer_pause(self._handle, _u64(voice, "voice"))))

    def resume(self, voice):
        """Resume a paused voice; returns whether it was there."""
        return bool(_check(_L.bk_mixer_resume(self._handle, _u64(voice, "voice"))))

    def set_volume(self, voice, volume):
        """Change a voice's volume (it glides); returns whether the voice was there."""
        return bool(_check(_L.bk_mixer_set_volume(self._handle, _u64(voice, "voice"), _num(volume, "volume"))))

    def set_pan(self, voice, pan):
        """Change a voice's pan; returns whether the voice was there."""
        return bool(_check(_L.bk_mixer_set_pan(self._handle, _u64(voice, "voice"), _num(pan, "pan"))))

    def set_pitch(self, voice, pitch):
        """Change a voice's pitch; returns whether the voice was there."""
        return bool(_check(_L.bk_mixer_set_pitch(self._handle, _u64(voice, "voice"), _num(pitch, "pitch"))))

    def events(self):
        """What happened to voices since the last call: a list of ``("finished" | "stolen", voice)``."""
        out, evs, n = [], (_CEvent * 64)(), c_size_t()
        while True:
            _check(_L.bk_mixer_take_events(self._handle, evs, 64, ctypes.byref(n)))
            out += [("finished" if e.kind == 1 else "stolen", e.voice) for e in evs[: n.value]]
            if n.value < 64:
                return out

    # -- buses

    def add_bus(self, name, parent=MASTER):
        """Add a bus playing into `parent`; returns its number."""
        b = _text(name, "name")
        bus = c_uint32()
        _check(_L.bk_mixer_add_bus(self._handle, b, len(b), _u32(parent, "parent"), ctypes.byref(bus)))
        return bus.value

    def bus(self, name):
        """The number of the bus called `name`, or None."""
        b = _text(name, "name")
        bus = c_uint32()
        return bus.value if _check(_L.bk_mixer_bus_by_name(self._handle, b, len(b), ctypes.byref(bus))) else None

    @property
    def bus_count(self):
        """How many buses there are, the master included."""
        n = c_size_t()
        _check(_L.bk_mixer_bus_count(self._handle, ctypes.byref(n)))
        return n.value

    def bus_info(self, bus):
        """``{"name", "parent", "volume", "muted"}`` of a bus."""
        n, parent, vol, muted = c_size_t(), c_uint32(), c_float(), c_int32()
        buf = ctypes.create_string_buffer(65)
        _check(_L.bk_mixer_bus_info(self._handle, _u32(bus, "bus"), buf, 65, ctypes.byref(n), ctypes.byref(parent),
                                    ctypes.byref(vol), ctypes.byref(muted)))
        return {"name": buf.raw[: n.value].decode(), "parent": parent.value, "volume": vol.value,
                "muted": bool(muted.value)}

    def set_bus_volume(self, bus, volume):
        """Set a bus's volume (0 to 16)."""
        _check(_L.bk_mixer_set_bus_volume(self._handle, _u32(bus, "bus"), _num(volume, "volume")))

    def set_bus_muted(self, bus, muted):
        """Mute or unmute a bus."""
        _check(_L.bk_mixer_set_bus_muted(self._handle, _u32(bus, "bus"), int(bool(muted))))

    def set_master_volume(self, volume):
        """Set the master volume (0 to 16)."""
        _check(_L.bk_mixer_set_master_volume(self._handle, _num(volume, "volume")))

    def set_limiter(self, on, ceiling=1.0, release=0.1):
        """Turn the master limiter on or off (ceiling is linear; release in seconds)."""
        _check(_L.bk_mixer_set_limiter(self._handle, int(bool(on)), _num(ceiling, "ceiling"), _num(release, "release")))

    # -- effects

    @staticmethod
    def _target(voice, bus):
        if (voice is None) == (bus is None):
            raise TypeError("give exactly one of voice= or bus=")
        return (0, _u64(voice, "voice")) if voice is not None else (1, _u32(bus, "bus"))

    def add_effect(self, effect, *, voice=None, bus=None, index=None):
        """Put an effect on a voice or a bus (at `index` among its effects; the end by default); returns its id."""
        if not isinstance(effect, Effect):
            raise TypeError("effect must be a Filter, Delay, Reverb, Compressor, Distortion or Chorus")
        kind, target = self._target(voice, bus)
        c, keep = effect._to_c()
        eid = c_uint64()
        pos = 2 ** (8 * ctypes.sizeof(c_size_t)) - 1 if index is None else _usize(index, "index")
        _check(_L.bk_mixer_add_effect(self._handle, kind, target, pos, ctypes.byref(c), ctypes.byref(eid)))
        del keep
        return eid.value

    def set_effect(self, effect_id, effect):
        """Change an effect's settings (the same kind of effect); returns whether it was there."""
        c, keep = effect._to_c()
        r = _check(_L.bk_mixer_set_effect(self._handle, _u64(effect_id, "effect_id"), ctypes.byref(c)))
        del keep
        return bool(r)

    def get_effect(self, effect_id):
        """An effect's settings (as clamped), or None if it is gone."""
        c = _CEffect()
        curve = (c_float * 4096)()
        if not _check(_L.bk_mixer_get_effect(self._handle, _u64(effect_id, "effect_id"), ctypes.byref(c), curve, 4096)):
            return None
        e = _EFFECT_CLASSES[c.kind].__new__(_EFFECT_CLASSES[c.kind])
        e._from_c(c, curve[: c.curve_len])
        return e

    def set_bypassed(self, effect_id, bypassed=True):
        """Bypass an effect or bring it back; returns whether it was there."""
        return bool(_check(_L.bk_mixer_set_effect_bypassed(self._handle, _u64(effect_id, "effect_id"),
                                                             int(bool(bypassed)))))

    def is_bypassed(self, effect_id):
        """Whether an effect is bypassed, or None if it is gone."""
        b = c_int32()
        found = _check(_L.bk_mixer_effect_bypassed(self._handle, _u64(effect_id, "effect_id"), ctypes.byref(b)))
        return bool(b.value) if found else None

    def remove_effect(self, effect_id):
        """Take an effect out (it fades out); returns whether it was there."""
        return bool(_check(_L.bk_mixer_remove_effect(self._handle, _u64(effect_id, "effect_id"))))

    def effects(self, *, voice=None, bus=None):
        """The ids of a voice's or bus's effects, in order."""
        kind, target = self._target(voice, bus)
        ids, n = (c_uint64 * 16)(), c_size_t()
        _check(_L.bk_mixer_effects(self._handle, kind, target, ids, 16, ctypes.byref(n)))
        if n.value > 16:
            ids = (c_uint64 * n.value)()
            _check(_L.bk_mixer_effects(self._handle, kind, target, ids, n.value, ctypes.byref(n)))
        return list(ids[: n.value])

    # -- rendering

    def render(self, frames):
        """The next `frames` frames, as a new AudioBuffer."""
        return AudioBuffer._adopt(_new(_L.bk_mixer_render, self._handle, _usize(frames, "frames")))

    def render_into(self, out):
        """Render into a writable ``array('f')`` (a whole number of frames)."""
        if not isinstance(out, array.array) or out.typecode != "f":
            raise TypeError("render_into needs an array('f')")
        if len(out):
            _check(_L.bk_mixer_render_into(self._handle, (c_float * len(out)).from_buffer(out), len(out)))
        return out


# ----------------------------------------------------------------------------- soundboard


class Pad:
    """A pad's settings: name, file, key (None or an int), mode (``"one-shot"``, ``"loop"``, ``"hold"``), volume, pan,
    pitch (semitones), polyphony, choke_group (None or 0..255), bus (a bus name), fade_out_ms."""

    _fields = ("name", "file", "key", "mode", "volume", "pan", "pitch", "polyphony", "choke_group", "bus",
               "fade_out_ms")

    def __init__(self, name, **settings):
        c = _CPad()
        b = _text(name, "name")
        _check(_L.bk_pad_default(b, len(b), ctypes.byref(c)))
        self._from_c(c)
        for k, v in settings.items():
            if k not in self._fields:
                raise TypeError(f"a pad has no setting {k!r} (it has {', '.join(self._fields)})")
            setattr(self, k, v)

    def _from_c(self, c):
        self.name, self.bus, self.file = c.name.decode(), c.bus.decode(), c.file.decode()
        self.key = c.key if c.has_key else None
        self.mode = {v: k for k, v in PAD_MODES.items()}[c.mode]
        self.volume, self.pan, self.pitch = c.volume, c.pan, c.pitch_semitones
        self.polyphony, self.fade_out_ms = c.polyphony, c.fade_out_ms
        self.choke_group = None if c.choke_group < 0 else c.choke_group

    def _to_c(self):
        c = _CPad()
        for field, cap in (("name", 64), ("bus", 64), ("file", 1024)):
            b = _text(getattr(self, field), field)
            if len(b) > cap or b"\0" in b:
                raise ValueError(f"the pad's {field} must be at most {cap} bytes, with no zero bytes")
            setattr(c, field, b)
        c.has_key = self.key is not None
        c.key = 0 if self.key is None else _u32(self.key, "key")
        c.mode = _choice(PAD_MODES, self.mode, "mode")
        c.volume, c.pan = _num(self.volume, "volume"), _num(self.pan, "pan")
        c.pitch_semitones = _num(self.pitch, "pitch")
        c.polyphony = _u32(self.polyphony, "polyphony")
        c.choke_group = -1 if self.choke_group is None else _int(self.choke_group, "choke_group", 0, 255)
        c.fade_out_ms = _num(self.fade_out_ms, "fade_out_ms")
        return c

    def settings(self):
        """The settings as a dict."""
        return {f: getattr(self, f) for f in self._fields}

    def __eq__(self, other):
        return isinstance(other, Pad) and self.settings() == other.settings()

    def __repr__(self):
        return f"Pad({', '.join(f'{k}={v!r}' for k, v in self.settings().items())})"


class Soundboard(_Handle):
    """Pads over a mixer: press, release, keys, choke groups, layouts that can be saved and loaded."""

    _free = _L.bk_sound_board_free
    _what = "soundboard"

    def __init__(self, mixer, name="soundboard", *, _handle=None):
        if not isinstance(mixer, Mixer):
            raise TypeError("a Soundboard needs a Mixer")
        if _handle is None:
            b = _text(name, "name")
            _handle = _new(_L.bk_sound_board_new, mixer._handle, b, len(b))
        super().__init__(_handle)
        self.mixer = mixer

    @classmethod
    def load(cls, mixer, path, trusted=False):
        """Build a soundboard from a layout file (its buses are added to `mixer`; sounds are read from next to it).
        Pads whose files could not be read are kept without a sound; see `problems`."""
        p = _fspath(path)
        return cls(mixer, _handle=_new(_L.bk_sound_board_load, mixer._handle, p, len(p), int(bool(trusted))))

    @classmethod
    def from_json(cls, mixer, text, base_dir=".", trusted=False):
        """Build a soundboard from layout JSON; sound files are found relative to `base_dir`."""
        t, d = _text(text, "text"), _fsopt(base_dir)
        return cls(mixer, _handle=_new(_L.bk_sound_board_from_json, mixer._handle, t, len(t), d, len(d),
                                       int(bool(trusted))))

    @property
    def problems(self):
        """The problems met while loading, one string each."""
        n = c_size_t()
        _check(_L.bk_sound_board_problems(self._handle, None, 0, ctypes.byref(n)))
        buf = ctypes.create_string_buffer(max(n.value, 1))
        _check(_L.bk_sound_board_problems(self._handle, buf, n.value, ctypes.byref(n)))
        text = buf.raw[: n.value].decode()
        return text.split("\n") if text else []

    def to_json(self):
        """The setup as layout JSON text."""
        return _take_bytes(_L.bk_sound_board_to_json, self._handle).decode()

    def save(self, path):
        """Save the setup as a layout file."""
        p = _fspath(path)
        _check(_L.bk_sound_board_save(self._handle, p, len(p)))

    def __len__(self):
        n = c_size_t()
        _check(_L.bk_sound_board_pad_count(self._handle, ctypes.byref(n)))
        return n.value

    def add_pad(self, pad, sound=None):
        """Add a pad (a `Pad`, or just a name for the usual settings) with an optional AudioBuffer; returns its number."""
        if isinstance(pad, str):
            pad = Pad(pad)
        c = pad._to_c()
        i = c_size_t()
        _check(_L.bk_sound_board_add_pad(self._handle, ctypes.byref(c), None if sound is None else _buf(sound)._handle,
                                        ctypes.byref(i)))
        return i.value

    def pad(self, index):
        """A pad's settings, as a `Pad`."""
        c = _CPad()
        _check(_L.bk_sound_board_get_pad(self._handle, _usize(index, "index"), ctypes.byref(c)))
        p = Pad.__new__(Pad)
        p._from_c(c)
        return p

    def set_pad(self, index, pad=None, **changes):
        """Replace a pad's settings, or change some of them: ``board.set_pad(0, volume=0.5)``."""
        pad = self.pad(index) if pad is None else pad
        for k, v in changes.items():
            if k not in Pad._fields:
                raise TypeError(f"a pad has no setting {k!r}")
            setattr(pad, k, v)
        c = pad._to_c()
        _check(_L.bk_sound_board_set_pad(self._handle, _usize(index, "index"), ctypes.byref(c)))

    def set_pad_sound(self, index, sound):
        """Give a pad a (new) sound."""
        _check(_L.bk_sound_board_set_pad_sound(self._handle, _usize(index, "index"), _buf(sound)._handle))

    def has_sound(self, index):
        """Whether a pad has a sound."""
        return bool(_check(_L.bk_sound_board_has_sound(self._handle, _usize(index, "index"))))

    def remove_pad(self, index):
        """Remove a pad (its voices stop; later pads move up by one)."""
        _check(_L.bk_sound_board_remove_pad(self._handle, _usize(index, "index")))

    def press(self, index):
        """Press a pad: the voice it started, or None."""
        v = c_uint64()
        return v.value if _check(_L.bk_sound_board_press(self._handle, _usize(index, "index"), ctypes.byref(v))) else None

    def release(self, index):
        """Release a pad (a hold pad stops)."""
        _check(_L.bk_sound_board_release(self._handle, _usize(index, "index")))

    def press_key(self, key):
        """Press every pad bound to `key`; returns their numbers."""
        pads, n = (c_size_t * 256)(), c_size_t()
        _check(_L.bk_sound_board_press_key(self._handle, _u32(key, "key"), pads, 256, ctypes.byref(n)))
        return list(pads[: n.value])

    def release_key(self, key):
        """Release every pad bound to `key`."""
        _check(_L.bk_sound_board_release_key(self._handle, _u32(key, "key")))

    def stop_pad(self, index):
        """Stop a pad (with its fade-out)."""
        _check(_L.bk_sound_board_stop_pad(self._handle, _usize(index, "index")))

    def stop_all(self):
        """Stop every pad."""
        _check(_L.bk_sound_board_stop_all(self._handle))

    def is_active(self, index):
        """Whether a pad is sounding."""
        return bool(_check(_L.bk_sound_board_is_active(self._handle, _usize(index, "index"))))


# ----------------------------------------------------------------------------- streams


class AudioStream(_Handle):
    """A sound file read a piece at a time instead of decoded whole: WAV, AIFF, CAF, FLAC, Ogg Vorbis or MP3.

    Open one with `AudioStream.open(path)` (only the headers are read) or `AudioStream.from_bytes(data)`. Until it is
    played it is a decoder: `read` and `seek`. `Mixer.play_stream` hands it to a voice; from then on it reports how the
    reading is going (`status`, `error`) and, with ``reading="manual"``, is read by `pump`."""

    _free = _L.bk_audio_stream_free
    _what = "audio stream"

    def __init__(self, path=None, *, control=None, _handle=None):
        if _handle is None:
            if path is None:
                raise TypeError("AudioStream needs a path (or use AudioStream.from_bytes)")
            p = _fspath(path)
            _handle = _new(_L.bk_audio_stream_open_ctl, p, len(p), _ctl(control))
        super().__init__(_handle)

    @classmethod
    def open(cls, path, control=None):
        """Open a file for streaming (the same as ``AudioStream(path)``). `AudioError` if it cannot be opened or is
        not audio this library streams. A `brightkiln.Control` given as ``control`` can cancel finding the first
        frame of an MP3 past junk (`Cancelled`)."""
        return cls(path, control=control)

    @classmethod
    def from_bytes(cls, data, control=None):
        """Stream from file bytes in memory (they are copied; ``control`` as in `open`)."""
        if not isinstance(data, (bytes, bytearray, memoryview)):
            raise TypeError(f"data must be bytes, not {type(data).__name__}")
        d = bytes(data)
        return cls(_handle=_new(_L.bk_audio_stream_open_memory_ctl, d, len(d), _ctl(control)))

    def _info(self):
        r, c, f = c_uint32(), c_uint16(), ctypes.c_int64()
        _check(_L.bk_audio_stream_info(self._handle, ctypes.byref(r), ctypes.byref(c), ctypes.byref(f)))
        return r.value, c.value, f.value

    @property
    def sample_rate(self):
        """The file's sample rate in Hz."""
        return self._info()[0]

    @property
    def channels(self):
        """The file's channel count."""
        return self._info()[1]

    @property
    def frames(self):
        """The file's length in frames, or None if it does not say."""
        f = self._info()[2]
        return None if f < 0 else f

    @property
    def duration(self):
        """The length in seconds, or None if not known."""
        r, _, f = self._info()
        return None if f < 0 else f / r

    @property
    def format(self):
        """``"wav"``, ``"aiff"``, ``"caf"``, ``"flac"``, ``"ogg"`` or ``"mp3"``."""
        buf, n = ctypes.create_string_buffer(16), c_size_t()
        _check(_L.bk_audio_stream_format(self._handle, buf, 16, ctypes.byref(n)))
        return buf.raw[: n.value].decode("utf-8")

    def __repr__(self):
        if self._h is None:
            return "<AudioStream closed>"
        return f"<AudioStream {self.format} {self.sample_rate} Hz, {self.channels} ch, {self.state}>"

    def read(self, frames=4096):
        """Decode up to `frames` frames (1 to 2**20) into a new `AudioBuffer`; None at the end. Only before the stream is
        played."""
        n = _int(frames, "frames", 1, 2**20)
        ch = self.channels
        arr = (c_float * (n * ch))()
        got = c_size_t()
        _check(_L.bk_audio_stream_read(self._handle, arr, n, ctypes.byref(got)))
        if got.value == 0:
            return None
        return AudioBuffer._adopt(_new(_L.bk_audio_buffer_from_samples, self.sample_rate, ch, arr, got.value * ch))

    def seek(self, frame, control=None):
        """Go to frame `frame` (at the file's rate; past the end goes to the end). Only before the stream is played; a
        playing stream is moved with `Mixer.seek`. A `brightkiln.Control` given as ``control`` can cancel walking to
        the frame (`Cancelled`; the stream is then back at frame 0)."""
        _check(_L.bk_audio_stream_seek_ctl(self._handle, _u64(frame, "frame"), _ctl(control)))

    def _status(self):
        st = _CStreamStatus()
        _check(_L.bk_audio_stream_status(self._handle, ctypes.byref(st)))
        return st

    @property
    def state(self):
        """``"decoder"`` (not played yet), ``"playing"`` or ``"closed"`` (its voice has ended)."""
        return _STREAM_STATES[self._status().state]

    @property
    def position(self):
        """Before it is played: the next frame `read` gives. Otherwise 0."""
        return self._status().position

    @property
    def error(self):
        """What ended the stream early (the file is damaged or cut short there, or reading it failed), or None."""
        n = c_size_t()
        _check(_L.bk_audio_stream_error(self._handle, None, 0, ctypes.byref(n)))
        if n.value == 0:
            return None
        buf = ctypes.create_string_buffer(n.value)
        _check(_L.bk_audio_stream_error(self._handle, buf, n.value, ctypes.byref(n)))
        return buf.raw[: n.value].decode("utf-8", "replace")

    def status(self):
        """``{"state", "finished", "error", "buffered_frames", "capacity_frames", "underruns", "frames"}``: how the
        reading is going. ``frames`` is the length at the mixer's rate once playing (None if not known); ``underruns``
        counts frames the voice waited for because nothing had been read yet."""
        st = self._status()
        return {
            "state": _STREAM_STATES[st.state], "finished": bool(st.finished), "error": self.error if st.has_error else None,
            "buffered_frames": st.buffered_frames, "capacity_frames": st.capacity_frames, "underruns": st.underruns,
            "frames": None if st.frames < 0 else st.frames,
        }

    def pump(self):
        """Read until the stream's buffer is full (needed with ``reading="manual"``; harmless with a reader thread).
        Returns whether there may be more to do later: False once everything has been read (until a seek asks for
        more) or the voice has ended. Only after the stream is played."""
        return bool(_check(_L.bk_audio_stream_pump(self._handle)))


# ----------------------------------------------------------------------------- output


class AudioOutput(_Handle):
    """A mixer playing through the sound card. Use `default()` or `silent()`; change what plays through `.mixer`.

    The audio thread waits up to 2 ms for a call on `.mixer` to end; a block kept waiting longer is silent (`status()`
    counts them). Loading sounds, pads and boards reads and converts them before taking the mixer, so it does not
    interrupt playback."""

    _free = _L.bk_audio_output_free
    _what = "audio output"

    def __init__(self, _handle):
        super().__init__(_handle)
        self.mixer = Mixer(_handle=_new(_L.bk_audio_output_mixer, _handle))

    @classmethod
    def default(cls):
        """Open the system's default output (CoreAudio, ALSA or WASAPI). BrightkilnError if there is none."""
        return cls(_new(_L.bk_audio_output_start_default))

    @classmethod
    def silent(cls, sample_rate=48000, channels=2):
        """An output with no sound card: blocks are pulled in real time and thrown away."""
        return cls(_new(_L.bk_audio_output_start_silent, _u32(sample_rate, "sample_rate"), _u16(channels, "channels")))

    @property
    def sample_rate(self):
        """The device's sample rate in Hz."""
        r = c_uint32()
        _check(_L.bk_audio_output_info(self._handle, ctypes.byref(r), None))
        return r.value

    @property
    def channels(self):
        """The device's channel count (1 or 2)."""
        c = c_uint16()
        _check(_L.bk_audio_output_info(self._handle, None, ctypes.byref(c)))
        return c.value

    def status(self):
        """``{"callbacks", "frames", "contended", "panics"}``: how the audio thread has been doing."""
        s = _CStatus()
        _check(_L.bk_audio_output_status(self._handle, ctypes.byref(s)))
        return {"callbacks": s.callbacks, "frames": s.frames, "contended": s.contended, "panics": s.panics}

    def stop(self):
        """Stop the sound (the same as `close`). The mixer stays usable for rendering by hand."""
        self.close()


def live_handles():
    """How many native audio objects are alive (for finding leaks)."""
    return _L.bk_audio_live_handles()

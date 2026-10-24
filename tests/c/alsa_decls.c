/* Checks the ALSA declarations in src/audio/alsa.rs against ALSA's own header. Each line restates one Rust declaration in
 * C (c_int = int, c_uint = unsigned, c_ulong = unsigned long, c_long = long, Pcm = snd_pcm_t *); the compiler, with
 * -Werror, rejects any that does not match the header exactly. Keep it in step with alsa.rs. */
#include <alsa/asoundlib.h>

#define SAME(f, type) _Static_assert(__builtin_types_compatible_p(__typeof__(&f), type), #f " differs from alsa.rs")
SAME(snd_pcm_open, int (*)(snd_pcm_t **, const char *, snd_pcm_stream_t, int));
SAME(snd_pcm_close, int (*)(snd_pcm_t *));
SAME(snd_pcm_set_params, int (*)(snd_pcm_t *, snd_pcm_format_t, snd_pcm_access_t, unsigned, unsigned, int, unsigned));
SAME(snd_pcm_get_params, int (*)(snd_pcm_t *, unsigned long *, unsigned long *));
SAME(snd_pcm_writei, long (*)(snd_pcm_t *, const void *, unsigned long));
SAME(snd_pcm_wait, int (*)(snd_pcm_t *, int));
SAME(snd_pcm_recover, int (*)(snd_pcm_t *, int, int));
SAME(snd_pcm_drop, int (*)(snd_pcm_t *));
SAME(snd_strerror, const char *(*)(int));

/* the enums, as alsa.rs declares them: stream and access unsigned, format signed (it has -1, UNKNOWN) */
_Static_assert(__builtin_types_compatible_p(snd_pcm_stream_t, unsigned), "stream: c_uint");
_Static_assert(__builtin_types_compatible_p(snd_pcm_access_t, unsigned), "access: c_uint");
_Static_assert(__builtin_types_compatible_p(snd_pcm_format_t, int), "format: c_int");
_Static_assert(__builtin_types_compatible_p(snd_pcm_uframes_t, unsigned long), "uframes: c_ulong");
_Static_assert(__builtin_types_compatible_p(snd_pcm_sframes_t, long), "sframes: c_long");

/* the constants */
_Static_assert(SND_PCM_STREAM_PLAYBACK == 0, "");
_Static_assert(SND_PCM_ACCESS_RW_INTERLEAVED == 3, "");
_Static_assert(SND_PCM_FORMAT_S16_LE == 2, "");
_Static_assert(SND_PCM_FORMAT_FLOAT_LE == 14, "");
_Static_assert(EAGAIN == 11, "");

/* Checks the WASAPI declarations in src/audio/wasapi.rs against the MinGW-w64 headers (an independent rendering of
 * Microsoft's). The slot of every method alsa.rs calls, the arguments of each (in the header's own types; their sizes are
 * asserted to be those of the Rust types used), the structures, the constants and the GUIDs. Compiled, not run, by
 * scripts/check_wasapi_decls.sh. Keep it in step with wasapi.rs. */
#define COBJMACROS
#include <stddef.h>
#include <windows.h>
#include <mmdeviceapi.h>
#include <audioclient.h>
#include <mmreg.h>
#include <ks.h>
#include <ksmedia.h>

#define SLOT(vtbl, m, n) _Static_assert(offsetof(vtbl, m) == (n) * sizeof(void *), #vtbl "." #m " is not in slot " #n)
#define SIG(vtbl, m, ...) \
    _Static_assert(__builtin_types_compatible_p(__typeof__(((vtbl *)0)->m), HRESULT (STDMETHODCALLTYPE *)(__VA_ARGS__)), #vtbl "." #m " has other arguments")

SLOT(IAudioClientVtbl, AddRef, 1);
SLOT(IAudioClientVtbl, Release, 2);
SLOT(IMMDeviceEnumeratorVtbl, GetDefaultAudioEndpoint, 4);
SIG(IMMDeviceEnumeratorVtbl, GetDefaultAudioEndpoint, IMMDeviceEnumerator *, EDataFlow, ERole, IMMDevice **);
SLOT(IMMDeviceVtbl, Activate, 3);
SIG(IMMDeviceVtbl, Activate, IMMDevice *, REFIID, DWORD, PROPVARIANT *, void **);
SLOT(IAudioClientVtbl, Initialize, 3);
SIG(IAudioClientVtbl, Initialize, IAudioClient *, AUDCLNT_SHAREMODE, DWORD, REFERENCE_TIME, REFERENCE_TIME,
    const WAVEFORMATEX *, LPCGUID);
SLOT(IAudioClientVtbl, GetBufferSize, 4);
SIG(IAudioClientVtbl, GetBufferSize, IAudioClient *, UINT32 *);
SLOT(IAudioClientVtbl, GetCurrentPadding, 6);
SIG(IAudioClientVtbl, GetCurrentPadding, IAudioClient *, UINT32 *);
SLOT(IAudioClientVtbl, GetMixFormat, 8);
SIG(IAudioClientVtbl, GetMixFormat, IAudioClient *, WAVEFORMATEX **);
SLOT(IAudioClientVtbl, Start, 10);
SIG(IAudioClientVtbl, Start, IAudioClient *);
SLOT(IAudioClientVtbl, Stop, 11);
SIG(IAudioClientVtbl, Stop, IAudioClient *);
SLOT(IAudioClientVtbl, SetEventHandle, 13);
SIG(IAudioClientVtbl, SetEventHandle, IAudioClient *, HANDLE);
SLOT(IAudioClientVtbl, GetService, 14);
SIG(IAudioClientVtbl, GetService, IAudioClient *, REFIID, void **);
SLOT(IAudioRenderClientVtbl, GetBuffer, 3);
SIG(IAudioRenderClientVtbl, GetBuffer, IAudioRenderClient *, UINT32, BYTE **);
SLOT(IAudioRenderClientVtbl, ReleaseBuffer, 4);
SIG(IAudioRenderClientVtbl, ReleaseBuffer, IAudioRenderClient *, UINT32, DWORD);
/* the whole tables, so wasapi.rs declares every slot up to the last */
_Static_assert(sizeof(IMMDeviceEnumeratorVtbl) == 8 * sizeof(void *), "");
_Static_assert(sizeof(IMMDeviceVtbl) == 7 * sizeof(void *), "");
_Static_assert(sizeof(IAudioClientVtbl) == 15 * sizeof(void *), "");
_Static_assert(sizeof(IAudioRenderClientVtbl) == 5 * sizeof(void *), "");

/* the header's argument types have the sizes of the Rust types wasapi.rs uses for them */
_Static_assert(sizeof(EDataFlow) == 4 && sizeof(ERole) == 4 && sizeof(AUDCLNT_SHAREMODE) == 4, "i32");
_Static_assert(sizeof(DWORD) == 4 && sizeof(UINT32) == 4 && sizeof(HRESULT) == 4, "u32 / i32");
_Static_assert(sizeof(REFERENCE_TIME) == 8, "i64");

/* the structures: byte-packed */
_Static_assert(sizeof(GUID) == 16, "");
_Static_assert(sizeof(WAVEFORMATEX) == 18 && offsetof(WAVEFORMATEX, cbSize) == 16, "");
_Static_assert(sizeof(WAVEFORMATEXTENSIBLE) == 40, "");
_Static_assert(offsetof(WAVEFORMATEXTENSIBLE, Samples) == 18, "");
_Static_assert(offsetof(WAVEFORMATEXTENSIBLE, dwChannelMask) == 20, "");
_Static_assert(offsetof(WAVEFORMATEXTENSIBLE, SubFormat) == 24, "");

/* the constants */
_Static_assert(COINIT_MULTITHREADED == 0 && CLSCTX_ALL == 0x17 && eRender == 0 && eConsole == 0, "");
_Static_assert(AUDCLNT_SHAREMODE_SHARED == 0 && AUDCLNT_BUFFERFLAGS_SILENT == 2, "");
_Static_assert(AUDCLNT_STREAMFLAGS_EVENTCALLBACK == 0x00040000, "");
_Static_assert(AUDCLNT_STREAMFLAGS_SRC_DEFAULT_QUALITY == 0x08000000, "");
_Static_assert(AUDCLNT_STREAMFLAGS_AUTOCONVERTPCM == 0x80000000, "");
_Static_assert(WAVE_FORMAT_EXTENSIBLE == 0xFFFE, "");
_Static_assert(SPEAKER_FRONT_LEFT == 1 && SPEAKER_FRONT_RIGHT == 2 && SPEAKER_FRONT_CENTER == 4, "");
_Static_assert(WAIT_OBJECT_0 == 0 && WAIT_TIMEOUT == 0x102, "");
_Static_assert(RPC_E_CHANGED_MODE == (HRESULT)0x80010106, "");

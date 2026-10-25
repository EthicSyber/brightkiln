/* Checks the XInput declarations in src/gamepad/xinput.rs against the MinGW-w64 headers. Every numeric constant
 * xinput.rs declares is compared by scripts/check_xinput_decls.sh, which includes the assertions it generates
 * (BK_RUST_CONSTS); the structures and functions are restated here (u32 = DWORD, u16 = WORD, u8 = BYTE, i16 = SHORT,
 * *mut c_void = HMODULE/FARPROC). Keep it in step with xinput.rs. */
#include <windows.h>
#include <stddef.h>
#include <xinput.h>

#define SLOTS XUSER_MAX_COUNT
#include BK_RUST_CONSTS

#define SAME(f, type) _Static_assert(__builtin_types_compatible_p(__typeof__(&f), type), #f " differs from xinput.rs")
SAME(XInputGetState, DWORD (WINAPI *)(DWORD, XINPUT_STATE *));
SAME(XInputSetState, DWORD (WINAPI *)(DWORD, XINPUT_VIBRATION *));
SAME(LoadLibraryW, HMODULE (WINAPI *)(LPCWSTR));
SAME(FreeLibrary, WINBOOL (WINAPI *)(HMODULE));
_Static_assert(sizeof(FARPROC) == sizeof(void *), "GetProcAddress gives a pointer");
_Static_assert(sizeof(DWORD) == 4 && sizeof(WINBOOL) == 4 && sizeof(WCHAR) == 2, "u32, i32, u16");

_Static_assert(sizeof(XINPUT_GAMEPAD) == 12, "XINPUT_GAMEPAD");
_Static_assert(offsetof(XINPUT_GAMEPAD, bLeftTrigger) == 2 && offsetof(XINPUT_GAMEPAD, bRightTrigger) == 3, "");
_Static_assert(offsetof(XINPUT_GAMEPAD, sThumbLX) == 4 && offsetof(XINPUT_GAMEPAD, sThumbRY) == 10, "");
_Static_assert(sizeof(XINPUT_STATE) == 16 && offsetof(XINPUT_STATE, Gamepad) == 4, "XINPUT_STATE");
_Static_assert(sizeof(XINPUT_VIBRATION) == 4 && offsetof(XINPUT_VIBRATION, wRightMotorSpeed) == 2, "XINPUT_VIBRATION");

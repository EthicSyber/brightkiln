/* Checks the Windows declarations of src/platform against the MinGW-w64 headers: the structures and functions restated
 * here (u32 = DWORD, i32 = LONG or BOOL, u16 = WORD, USHORT or WCHAR, u8 = BOOLEAN), and every numeric constant, whose
 * assertions scripts/check_platform_decls.sh generates (BK_RUST_CONSTS). Keep it in step with the Rust files. */
#define _WIN32_WINNT 0x0A00
#include <windows.h>
#include <stddef.h>
#include BK_RUST_CONSTS

#define SAME(f, type) _Static_assert(__builtin_types_compatible_p(__typeof__(&f), type), #f " differs from src/platform")
#define AT(t, f, n) _Static_assert(offsetof(t, f) == (n), #t "." #f)

/* system_tz.rs */
SAME(GetDynamicTimeZoneInformation, DWORD (WINAPI *)(PDYNAMIC_TIME_ZONE_INFORMATION));
SAME(GetTimeZoneInformationForYear,
     WINBOOL (WINAPI *)(USHORT, PDYNAMIC_TIME_ZONE_INFORMATION, LPTIME_ZONE_INFORMATION));
SAME(EnumDynamicTimeZoneInformation, DWORD (WINAPI *)(const DWORD, PDYNAMIC_TIME_ZONE_INFORMATION));
_Static_assert(sizeof(DWORD) == 4 && sizeof(LONG) == 4 && sizeof(WCHAR) == 2 && sizeof(BOOLEAN) == 1, "sizes");
_Static_assert(sizeof(SYSTEMTIME) == 16, "SYSTEMTIME");
AT(SYSTEMTIME, wMonth, 2); AT(SYSTEMTIME, wDayOfWeek, 4); AT(SYSTEMTIME, wDay, 6); AT(SYSTEMTIME, wHour, 8);
AT(SYSTEMTIME, wMilliseconds, 14);
_Static_assert(sizeof(TIME_ZONE_INFORMATION) == 172, "TIME_ZONE_INFORMATION");
AT(TIME_ZONE_INFORMATION, StandardName, 4); AT(TIME_ZONE_INFORMATION, StandardDate, 68);
AT(TIME_ZONE_INFORMATION, StandardBias, 84); AT(TIME_ZONE_INFORMATION, DaylightName, 88);
AT(TIME_ZONE_INFORMATION, DaylightDate, 152); AT(TIME_ZONE_INFORMATION, DaylightBias, 168);
_Static_assert(sizeof(DYNAMIC_TIME_ZONE_INFORMATION) == 432, "DYNAMIC_TIME_ZONE_INFORMATION");
AT(DYNAMIC_TIME_ZONE_INFORMATION, TimeZoneKeyName, 172); AT(DYNAMIC_TIME_ZONE_INFORMATION, DynamicDaylightTimeDisabled, 428);

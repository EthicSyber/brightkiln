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

/* watch/windows.rs */
SAME(CreateFileW, HANDLE (WINAPI *)(LPCWSTR, DWORD, DWORD, LPSECURITY_ATTRIBUTES, DWORD, DWORD, HANDLE));
SAME(CloseHandle, WINBOOL (WINAPI *)(HANDLE));
SAME(CreateEventW, HANDLE (WINAPI *)(LPSECURITY_ATTRIBUTES, WINBOOL, WINBOOL, LPCWSTR));
SAME(SetEvent, WINBOOL (WINAPI *)(HANDLE));
SAME(ResetEvent, WINBOOL (WINAPI *)(HANDLE));
SAME(WaitForMultipleObjects, DWORD (WINAPI *)(DWORD, const HANDLE *, WINBOOL, DWORD));
SAME(ReadDirectoryChangesW, WINBOOL (WINAPI *)(HANDLE, LPVOID, DWORD, WINBOOL, DWORD, LPDWORD, LPOVERLAPPED,
                                               LPOVERLAPPED_COMPLETION_ROUTINE));
SAME(GetOverlappedResult, WINBOOL (WINAPI *)(HANDLE, LPOVERLAPPED, LPDWORD, WINBOOL));
SAME(CancelIoEx, WINBOOL (WINAPI *)(HANDLE, LPOVERLAPPED));
_Static_assert(sizeof(OVERLAPPED) == 2 * sizeof(void *) + 8 + sizeof(void *), "OVERLAPPED");
AT(OVERLAPPED, Offset, 2 * sizeof(void *)); AT(OVERLAPPED, hEvent, 2 * sizeof(void *) + 8);
_Static_assert(INVALID_HANDLE_VALUE == (HANDLE)-1, "INVALID_HANDLE_VALUE");

/* monitor.rs */
SAME(CreateDCW, HDC (WINAPI *)(LPCWSTR, LPCWSTR, LPCWSTR, const DEVMODEW *));
SAME(DeleteDC, WINBOOL (WINAPI *)(HDC));
SAME(GetICMProfileW, WINBOOL (WINAPI *)(HDC, LPDWORD, LPWSTR));

/* drag/windows.rs */
#include <ole2.h>
#include <shlobj.h>
SAME(OleInitialize, HRESULT (WINAPI *)(LPVOID));
SAME(OleUninitialize, void (WINAPI *)(void));
SAME(DoDragDrop, HRESULT (WINAPI *)(LPDATAOBJECT, LPDROPSOURCE, DWORD, LPDWORD));
SAME(GlobalAlloc, HGLOBAL (WINAPI *)(UINT, SIZE_T));
SAME(GlobalLock, LPVOID (WINAPI *)(HGLOBAL));
SAME(GlobalUnlock, WINBOOL (WINAPI *)(HGLOBAL));
_Static_assert(sizeof(FORMATETC) == 4 * sizeof(void *), "FORMATETC");
AT(FORMATETC, ptd, sizeof(void *)); AT(FORMATETC, dwAspect, 2 * sizeof(void *)); AT(FORMATETC, lindex, 2 * sizeof(void *) + 4);
AT(FORMATETC, tymed, 2 * sizeof(void *) + 8);
_Static_assert(sizeof(STGMEDIUM) == 3 * sizeof(void *), "STGMEDIUM");
AT(STGMEDIUM, hGlobal, sizeof(void *)); AT(STGMEDIUM, pUnkForRelease, 2 * sizeof(void *));
_Static_assert(sizeof(DROPFILES) == 20, "DROPFILES");
AT(DROPFILES, fNC, 12); AT(DROPFILES, fWide, 16);
/* the tables: how many calls each has, and the place of the ones that do something */
#define SLOT(i, f, n) _Static_assert(offsetof(i##Vtbl, f) == (n) * sizeof(void *), #i "::" #f)
SLOT(IUnknown, QueryInterface, 0); SLOT(IUnknown, AddRef, 1); SLOT(IUnknown, Release, 2);
SLOT(IDataObject, GetData, 3); SLOT(IDataObject, GetDataHere, 4); SLOT(IDataObject, QueryGetData, 5);
SLOT(IDataObject, GetCanonicalFormatEtc, 6); SLOT(IDataObject, SetData, 7); SLOT(IDataObject, EnumFormatEtc, 8);
SLOT(IDataObject, DAdvise, 9); SLOT(IDataObject, DUnadvise, 10); SLOT(IDataObject, EnumDAdvise, 11);
_Static_assert(sizeof(IDataObjectVtbl) == 12 * sizeof(void *), "IDataObject");
SLOT(IEnumFORMATETC, Next, 3); SLOT(IEnumFORMATETC, Skip, 4); SLOT(IEnumFORMATETC, Reset, 5); SLOT(IEnumFORMATETC, Clone, 6);
_Static_assert(sizeof(IEnumFORMATETCVtbl) == 7 * sizeof(void *), "IEnumFORMATETC");
SLOT(IDropSource, QueryContinueDrag, 3); SLOT(IDropSource, GiveFeedback, 4);
_Static_assert(sizeof(IDropSourceVtbl) == 5 * sizeof(void *), "IDropSource");
_Static_assert(E_NOINTERFACE == (HRESULT)0x80004002 && E_POINTER == (HRESULT)0x80004003 && E_NOTIMPL == (HRESULT)0x80004001 &&
               E_OUTOFMEMORY == (HRESULT)0x8007000E && DV_E_FORMATETC == (HRESULT)0x80040064 &&
               OLE_E_ADVISENOTSUPPORTED == (HRESULT)0x80040003, "errors");
/* (enumerators, which the script cannot look for) */
_Static_assert(TYMED_HGLOBAL == 1 && DVASPECT_CONTENT == 1 && DATADIR_GET == 1, "enumerators");
_Static_assert(DRAGDROP_S_DROP == 0x00040100 && DRAGDROP_S_CANCEL == 0x00040101 &&
               DRAGDROP_S_USEDEFAULTCURSORS == 0x00040102, "a drag's answers");

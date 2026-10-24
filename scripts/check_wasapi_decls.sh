#!/usr/bin/env sh
# Compiles tests/c/wasapi_decls.c against the MinGW-w64 headers, and finds each GUID that src/audio/wasapi.rs uses in
# them: fails if a declaration drifts. Needs x86_64-w64-mingw32-gcc (apt: gcc-mingw-w64-x86-64); skips without it.
set -e
cd "$(dirname "$0")/.."
CC=x86_64-w64-mingw32-gcc
if ! command -v $CC >/dev/null; then echo "skipped: $CC not installed"; exit 0; fi
$CC -std=gnu11 -fsyntax-only -Wall -Wextra -Werror tests/c/wasapi_decls.c
INC="$(dirname "$(dirname "$(command -v $CC)")")/x86_64-w64-mingw32/include"
[ -d "$INC" ] || INC=/usr/x86_64-w64-mingw32/include
# each GUID as wasapi.rs writes it, and where Microsoft's headers define it
check_guid() { # rust-form header-form file
  grep -q "$1" src/audio/wasapi.rs || { echo "wasapi.rs does not use GUID $1"; exit 1; }
  grep -qi "$2" "$INC/$3" || { echo "$3 does not define GUID $2"; exit 1; }
}
check_guid "0xBCDE0395, 0xE52F, 0x467C, 0x8E3D_C457_9291_692E" "BCDE0395-E52F-467C-8E3D-C4579291692E" mmdeviceapi.h
check_guid "0xA95664D2, 0x9614, 0x4F35, 0xA746_DE8D_B636_17E6" "A95664D2-9614-4F35-A746-DE8DB63617E6" mmdeviceapi.h
check_guid "0x1CB9AD4C, 0xDBFA, 0x4C32, 0xB178_C2F5_68A7_03B2" "1CB9AD4C-DBFA-4c32-B178-C2F568A703B2" audioclient.h
check_guid "0xF294ACFC, 0x3146, 0x4483, 0xA7BF_ADDC_A7C2_60E2" "F294ACFC-3146-4483-A7BF-ADDCA7C260E2" audioclient.h
check_guid "0x00000003, 0x0000, 0x0010, 0x8000_00AA_0038_9B71" "00000003-0000-0010-8000-00aa00389b71" ksmedia.h
echo "WASAPI declarations match the MinGW-w64 headers"

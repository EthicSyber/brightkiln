#!/usr/bin/env sh
# On a Mac: says whether macOS is scanning each newly built program before its first run, which makes a run of the
# tests take hours instead of minutes, and where to turn that off. (test_all.sh and test_quick.sh call it first.)
#
# It builds a program no Mac has seen (16 MB of random bytes and an empty `main`) and runs it twice: the scan holds up
# only the first run. It warns when the first run takes BK_SCAN_SECONDS (default 1) longer than the second. It never
# fails a run of the tests: it always exits 0, and does nothing on other systems or without a compiler.
[ "$(uname)" = "Darwin" ] || exit 0
command -v cc >/dev/null 2>&1 && command -v perl >/dev/null 2>&1 || exit 0
bk_dir=$(mktemp -d "${TMPDIR:-/tmp}/bk_scan.XXXXXX") || exit 0
trap 'rm -rf "$bk_dir"' EXIT
trap 'exit 130' INT TERM
head -c 16777216 /dev/urandom > "$bk_dir/data" 2>/dev/null
printf '__asm__(".const\\n.globl _bk_scan_data\\n_bk_scan_data:\\n.incbin \\"%s\\"\\n.text\\n");\nextern const char bk_scan_data[];\nint main(void) { return bk_scan_data[0] == bk_scan_data[1] ? 0 : 0; }\n' \
  "$bk_dir/data" > "$bk_dir/scan.c"
cc -o "$bk_dir/scan" "$bk_dir/scan.c" >/dev/null 2>&1 || { echo "(scan check skipped: its program did not build)"; exit 0; }
perl -MTime::HiRes=time -e '
  my ($program, $most) = @ARGV;
  my @took;
  for (1, 2) {
    my $t = time;
    if (system($program) != 0) { print "(scan check skipped: its program did not run)\n"; exit 0; }
    push @took, time - $t;
  }
  printf "macOS scan check: a new program took %.2f s to run the first time, %.2f s the second\n", @took;
  exit 0 if $took[0] - $took[1] < $most;
  print <<"END";

  WARNING: macOS is scanning each newly built program before its first run. The tests build hundreds, so this run
  will be slow (408 minutes instead of 52, once). To turn the scan off for programs run from this terminal:
    1. System Settings > Privacy & Security > Developer Tools: turn on Terminal (or the terminal app you use).
       If it is not listed: sudo spctl developer-mode enable-terminal
    2. Quit the terminal app and open it again.

END
' "$bk_dir/scan" "${BK_SCAN_SECONDS:-1}"
exit 0

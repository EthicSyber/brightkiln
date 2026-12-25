#!/bin/sh
# Runs the library's headless tests and the C interface's (tests/ffi.rs) under Miri, which finds undefined behaviour, but for
# the slow ones that scripts/miri_slow.txt names. Miri takes over half a minute to start, so tests share a process: groups of
# about 25, four groups at a time. A failed test is reported and its group goes on; undefined behaviour ends its group, and
# the count at the end says how many tests did not run.
#   rustup +nightly component add miri; RUSTUP_TOOLCHAIN=nightly sh scripts/miri.sh
# BK_MIRI=cargo runs the same tests without Miri, to try the list.
cd "$(dirname "$0")/.." || exit 1
RUN="${BK_MIRI:-cargo miri}"
# Files, clocks and the environment are the real ones, and so are the platform's exp and ln (Miri adds errors of its own to
# them, which is far too much for a test that compares results near the smallest number there is).
export MIRIFLAGS="${MIRIFLAGS:--Zmiri-disable-isolation -Zmiri-no-extra-rounding-error}"
export CARGO_TERM_COLOR=never
JOBS=4
GROUPS_OF=25
T=$(mktemp -d) || exit 1
trap 'rm -rf "$T"' EXIT
names() { grep ': test$' | sed 's/: test$//' | sort; }

for what in "--lib" "--test ffi"; do
    $RUN test --no-default-features $what -- --list --format terse > "$T/out" || exit 1
    names < "$T/out" > "$T/all$(echo "$what" | tr -d ' -')"
done
grep -v '^#' scripts/miri_slow.txt | sort > "$T/slow"
# A name that no test has any more is a failure, so the list stays true.
stale=$(sort "$T/alllib" "$T/alltestffi" | comm -13 - "$T/slow")
if [ -n "$stale" ]; then echo "scripts/miri_slow.txt names tests there are not:" $stale; exit 1; fi

# Neighbours are often alike, so tests are dealt out in turn: no group gets all the long ones.
comm -23 "$T/alllib" "$T/slow" > "$T/lib"
comm -23 "$T/alltestffi" "$T/slow" > "$T/ffi"
want=$(cat "$T/lib" "$T/ffi" | wc -l | tr -d ' ')
n=$(( ($(wc -l < "$T/lib") + GROUPS_OF - 1) / GROUPS_OF ))
awk -v n="$n" -v t="$T" '{ print > (t "/group" (NR - 1) % n) }' "$T/lib"
mv "$T/ffi" "$T/group$n"
echo "$want tests in $((n + 1)) groups, $(wc -l < "$T/slow" | tr -d ' ') left out"

# Results are shown as they come, after their group's number; warnings and errors when the group has ended.
group() {
    what="--lib"
    [ "$1" = "$n" ] && what="--test ffi"
    # shellcheck disable=SC2046
    { $RUN test --no-default-features $what -- --exact --test-threads=1 $(cat "$T/group$1") 2> "$T/err$1"
      echo $? > "$T/code$1"; } | tee "$T/log$1" | sed -u "s/^/[$1] /"
    code=$(cat "$T/code$1")
    [ "$code" = 0 ] && return
    echo "$1" >> "$T/bad"
    { echo "== group $1: exit $code"; cat "$T/err$1"; } > "$T/say$1"
    cat "$T/say$1"
}
worker() {   # every JOBS-th group, from $1
    g=$1
    while [ "$g" -le "$n" ]; do
        group "$g"
        g=$((g + JOBS))
    done
}
j=0
while [ $j -lt $JOBS ]; do
    worker $j &
    j=$((j + 1))
done
wait

ok=$(cat "$T"/log* | grep -c '^test .* ok$')
failed=$(cat "$T"/log* | grep -c '^test .* FAILED$')
echo "== $want tests: $ok passed, $failed failed, $((want - ok - failed)) did not run"
cat "$T"/log* | grep '^test .* FAILED$'
[ ! -e "$T/bad" ] && [ "$ok" = "$want" ]

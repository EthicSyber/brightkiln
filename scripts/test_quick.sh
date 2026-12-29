#!/usr/bin/env bash
# The focused check of one sub-piece (see dev/checks.md): format, one clippy configuration, then what
# dev/quick.txt lists for the sub-piece (lib test filters, integration tests, doc test filters, bench rows with the FNV-1a each file
# must have, profile workloads sampled with macOS's `sample`, C tests and pytest files). Everything goes into one report to send back:
# ~/prof/quick.txt (or the folder in BK_PROF). Runs every step even after a failure; ends with QUICK OK or the
# list of what failed. Plain bash 3.2 (macOS's own).
cd "$(dirname "$0")/.." || exit 1
LIST="${BK_QUICK_LIST:-dev/quick.txt}"
PROF="${BK_PROF:-$HOME/prof}"
mkdir -p "$PROF"
OUT="$PROF/quick.txt"
: > "$OUT"
FAILED=""
log() { printf '%s\n' "$*" | tee -a "$OUT"; }
run() { # name, command...
    local name="$1"; shift
    log ""; log "== $name"
    if "$@" > "$PROF/step.txt" 2>&1; then
        log "ok"
    else
        tail -40 "$PROF/step.txt" | tee -a "$OUT"
        log "FAILED: $name"
        FAILED="$FAILED
  $name"
    fi
}

log "brightkiln focused check: $(git rev-parse --short HEAD 2>/dev/null) $(date '+%Y-%m-%d %H:%M')"
log "$(uname -sm); $(rustc --version)"
grep '^# piece' "$LIST" | sed 's/^# //' | tee -a "$OUT"
sh scripts/mac_scan_check.sh | tee -a "$OUT"

run "format" cargo fmt --check
run "clippy (no default features)" cargo clippy --all-targets --no-default-features -- -D warnings

LIBS=""; DOCS=""; TESTS=""; BENCHES=""; PROFILES=""; PYTESTS=""; CTESTS=""; DECLS=""
# "features default" (or "features gpu", ...) in the list: the lib, doc and integration tests are built with those
# features instead of none (the audio and window tests need the default ones).
FEAT="--no-default-features"; RELFEAT=""
while IFS= read -r line; do
    case "$line" in
        features\ default) FEAT=""; RELFEAT="" ;;
        features\ *) FEAT="--features ${line#features }"; RELFEAT="$FEAT" ;;
        lib\ *) LIBS="$LIBS ${line#lib }" ;;
        doc\ *) DOCS="$DOCS ${line#doc }" ;;
        test\ *) TESTS="$TESTS --test ${line#test }" ;;
        bench\ *) BENCHES="$BENCHES
${line#bench }" ;;
        profile\ *) PROFILES="$PROFILES ${line#profile }" ;;
        pytest\ *) PYTESTS="$PYTESTS python/tests/${line#pytest }" ;;
        decls\ *) DECLS="$DECLS ${line#decls }" ;;
        c\ *) CTESTS="$CTESTS
${line#c }" ;;
    esac
done < "$LIST"

# "decls platform": scripts/check_platform_decls.sh, the system declarations against this system's own headers
for f in $DECLS; do run "declarations: $f" sh "scripts/check_${f}_decls.sh"; done
for f in $LIBS; do
    # shellcheck disable=SC2086
    run "lib tests: $f" cargo test --release $FEAT --lib "$f"
done
for f in $DOCS; do
    # shellcheck disable=SC2086
    run "doc tests: $f" env RUSTDOC="$PWD/scripts/rustdoc_merged.sh" cargo test --release $FEAT --doc "$f"
done
if [ -n "$TESTS" ]; then
    # shellcheck disable=SC2086
    run "integration tests:$TESTS" cargo test --release $FEAT $TESTS
fi

if [ -n "$PYTESTS" ] || [ -n "$CTESTS" ]; then
    # shellcheck disable=SC2086
    run "release library (for pytest and C tests)" cargo build --release $RELFEAT
fi
# C tests: "c <file in tests/c> [-D defines]", built against the release library and run
echo "$CTESTS" | while read -r file defs; do
    [ -z "$file" ] && continue
    # shellcheck disable=SC2086
    if cc -Wall -Wextra -Werror $defs -Iinclude "tests/c/$file" -Ltarget/release -lbrightkiln -lm -o "$PROF/c_test" \
        > "$PROF/step.txt" 2>&1 && LD_LIBRARY_PATH=target/release DYLD_LIBRARY_PATH=target/release "$PROF/c_test" \
        >> "$PROF/step.txt" 2>&1; then
        log ""; log "== C test $file"; log "ok"
    else
        log ""; log "== C test $file"; tail -40 "$PROF/step.txt" | tee -a "$OUT"; log "FAILED: C test $file"
        echo "  C test $file" >> "$PROF/c_failed.txt"
    fi
done
if [ -s "$PROF/c_failed.txt" ]; then
    FAILED="$FAILED
$(cat "$PROF/c_failed.txt")"
fi
rm -f "$PROF/c_failed.txt" "$PROF/c_test"

if [ -n "$PYTESTS" ]; then
    # shellcheck disable=SC2086
    run "pytest:$PYTESTS" python3 -m pytest -q $PYTESTS
fi

# benches: "bench <test file> <filter>"; their output goes into the report whole
echo "$BENCHES" | while read -r file filter; do
    [ -z "$file" ] && continue
    log ""; log "== bench $file $filter"
    cargo test --release --no-default-features --features html --test "$file" -- --ignored --nocapture --test-threads 1 $filter \
        2>/dev/null | sed 's/^test [^ ]* \.\.\. //' | grep -v '^$\|^running\|^ok$\|^test result' | tee -a "$OUT"
done
# the files' FNV-1a: "fnv <row name>|<hash>"
while IFS='|' read -r row hash; do
    case "$row" in fnv\ *) ;; *) continue ;; esac
    row="${row#fnv }"
    if grep -F "$row " "$OUT" | grep -q "$hash"; then
        log "fnv ok: $row"
    else
        log "FNV DIFFERS: $row (want $hash)"
        FAILED="$FAILED
  fnv $row"
    fi
done < "$LIST"

# profiles: one thread unless the workload says otherwise; `sample` takes 6 seconds of a 12-second run
if [ -n "$PROFILES" ]; then
    if command -v sample > /dev/null; then
        # a fresh build of the workloads (4k4c: cargo once kept an older one after a tarball was applied)
        touch tests/imaging_profile.rs
        cargo test --release --no-default-features --test imaging_profile --no-run > /dev/null 2>&1
        B="$(ls -t target/release/deps/imaging_profile-* | grep -v '\.d$' | head -1)"
        for t in $PROFILES; do
            BK_PROFILE_SECS=12 "$B" "$t" --ignored --exact --nocapture > "$PROF/$t.run.txt" 2>&1 &
            pid=$!
            sleep 3
            sample "$pid" 6 -file "$PROF/$t.sample.txt" > /dev/null 2>&1
            wait "$pid"
            log ""; log "== profile $t"
            grep -v '^$\|^running\|^test result' "$PROF/$t.run.txt" | tee -a "$OUT" > /dev/null
            sed -n '/Sort by top of stack/,/^$/p' "$PROF/$t.sample.txt" | head -45 >> "$OUT"
        done
    else
        log ""; log "(profiles skipped: no sample, which is macOS's)"
    fi
fi

log ""
if [ -z "$FAILED" ]; then
    log "QUICK OK"
else
    log "FAILED:$FAILED"
fi
echo "report: $OUT"
[ -z "$FAILED" ]

#!/usr/bin/env sh
# rustdoc, with every doc test of a run built into one binary (seconds) instead of one binary each (hours): give it to
# cargo as RUSTDOC, `RUSTDOC=scripts/rustdoc_merged.sh cargo test --doc`. Each example still runs in a process of its
# own; `compile_fail` ones are still built alone. Everything but a doc test run goes to rustdoc as it is.
# rustdoc's --merge-doctests is not stable yet, so RUSTC_BOOTSTRAP is set for that one call; a rustdoc without the option
# (or BK_DOC_TESTS=single) builds them one by one, as before.
# An example that does not compile fails them all and is not named: the last lines say how to find it.
test_run=
for a in "$@"; do if [ "$a" = "--test" ]; then test_run=1; fi; done
if [ -z "$test_run" ] || [ "$BK_DOC_TESTS" = "single" ]; then exec rustdoc "$@"; fi
if ! RUSTC_BOOTSTRAP=1 rustdoc -Zunstable-options --help 2>/dev/null | grep -q -e '--merge-doctests'; then
  echo "(this rustdoc has no --merge-doctests: the doc tests are built one by one)" >&2
  exec rustdoc "$@"
fi
RUSTC_BOOTSTRAP=1 rustdoc -Zunstable-options --merge-doctests=yes "$@"
code=$?
if [ $code -ne 0 ]; then
  echo "(if the doc tests failed to merge, one does not compile: 'cargo test --doc <a part of its path>' names it)" >&2
fi
exit $code

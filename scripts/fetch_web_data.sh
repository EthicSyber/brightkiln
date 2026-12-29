#!/bin/bash
# Fetches what Web Kiln is built from and tested with, into one tarball:
#   - the WHATWG and W3C standards' pages, for reading, and their data files (encoding indexes, named characters);
#   - Unicode 17's files for international host names;
#   - the test suites: html5lib-tests and parts of web-platform-tests (test data only), and css-parsing-tests.
#
#     bash fetch_web_data.sh [output.tar.gz]        # default: ~/Downloads/brightkiln-web-data.tar.gz
#
# MANIFEST.txt in the tarball has the date, each suite's commit and every file's SHA-256. To fetch the same suites
# again, set WPT_COMMIT, HTML5LIB_COMMIT or CSS_COMMIT. Needs curl and git. Writes only the output file and a
# temporary folder, which it removes.
set -u
OUT="${1:-$HOME/Downloads/brightkiln-web-data.tar.gz}"
TMP="$(mktemp -d "${TMPDIR:-/tmp}/bk-web-data.XXXXXX")" || exit 1
trap 'rm -rf "$TMP"' EXIT
D="$TMP/web-data"
mkdir -p "$D" || exit 1
MISSING=""

# get <file> <url> [<other url>...]: the first address that answers.
get() {
  local to="$D/$1" url; shift
  mkdir -p "$(dirname "$to")"
  for url in "$@"; do
    if curl -fsSL --retry 2 --connect-timeout 20 --max-time 300 -o "$to" "$url"; then
      echo "$url  ->  ${to#"$D"/}" | tee -a "$D/SOURCES.txt"
      return 0
    fi
    rm -f "$to"
  done
  MISSING="$MISSING
  ${to#"$D"/}"
}

# suite <name> <repository> <commit or empty> <path pattern>...: those files at one commit, without the history.
suite() {
  local name="$1" repo="$2" commit="$3" src="$TMP/git-$1"; shift 3
  if git init -q "$src" && git -C "$src" remote add origin "$repo" \
     && git -C "$src" config remote.origin.promisor true \
     && git -C "$src" config remote.origin.partialclonefilter blob:none \
     && git -C "$src" config core.sparseCheckout true \
     && printf '%s\n' "$@" > "$src/.git/info/sparse-checkout" \
     && git -C "$src" fetch -q --depth 1 --filter=blob:none origin "${commit:-HEAD}" \
     && git -C "$src" checkout -q FETCH_HEAD; then
    echo "$name $repo $(git -C "$src" rev-parse HEAD) $(git -C "$src" log -1 --format=%cI)" | tee -a "$D/COMMITS.txt"
    rm -rf "$src/.git"
    mkdir -p "$D/suites" && mv "$src" "$D/suites/$name"
  else
    MISSING="$MISSING
  suites/$name"
  fi
}

echo "== standards"
get spec/html-parsing.html      https://html.spec.whatwg.org/multipage/parsing.html
get spec/html-syntax.html       https://html.spec.whatwg.org/multipage/syntax.html
get spec/encoding.html          https://encoding.spec.whatwg.org/
get spec/url.html               https://url.spec.whatwg.org/
get spec/css-syntax-3.html      https://www.w3.org/TR/css-syntax-3/
get spec/selectors-4.html       https://www.w3.org/TR/selectors-4/
get spec/uts46.html             https://www.unicode.org/reports/tr46/

echo "== data"
get data/entities.json          https://html.spec.whatwg.org/entities.json
get data/encodings.json         https://encoding.spec.whatwg.org/encodings.json
get data/indexes.json           https://encoding.spec.whatwg.org/indexes.json
get data/index-gb18030-ranges.txt https://encoding.spec.whatwg.org/index-gb18030-ranges.txt
U=https://www.unicode.org/Public
for f in IdnaMappingTable.txt IdnaTestV2.txt; do
  get "data/idna/$f" "$U/17.0.0/idna/$f" "$U/idna/17.0.0/$f"
done
for f in DerivedBidiClass.txt DerivedJoiningType.txt; do
  get "data/ucd/$f" "$U/17.0.0/ucd/extracted/$f"
done
get data/unicode-license.txt    https://www.unicode.org/license.txt

echo "== test suites (web-platform-tests takes a few minutes)"
suite html5lib-tests https://github.com/html5lib/html5lib-tests.git "${HTML5LIB_COMMIT:-}" '/*'
suite wpt https://github.com/web-platform-tests/wpt.git "${WPT_COMMIT:-}" \
  '/LICENSE.md' '/html/syntax/parsing/' '/html/syntax/serializing-html-fragments/' '/url/' \
  '/encoding/' '!/encoding/legacy-mb-*/' '/css/selectors/' '/css/css-syntax/' '/dom/nodes/*elector*' '/dom/nodes/*matches*' \
  '/dom/nodes/*closest*' '/sanitizer-api/'
suite css-parsing-tests https://github.com/SimonSapin/css-parsing-tests.git "${CSS_COMMIT:-}" '/*'

{
  echo "Fetched $(date -u +%Y-%m-%dT%H:%M:%SZ)"
  [ -f "$D/COMMITS.txt" ] && cat "$D/COMMITS.txt"
  [ -n "$MISSING" ] && echo "Missing:$MISSING"
  echo
  (cd "$D" && find . -type f ! -name MANIFEST.txt -print0 | LC_ALL=C sort -z | xargs -0 shasum -a 256)
} > "$TMP/MANIFEST.txt"
mv "$TMP/MANIFEST.txt" "$D/MANIFEST.txt"

mkdir -p "$(dirname "$OUT")"
COPYFILE_DISABLE=1 tar czf "$OUT" -C "$TMP" web-data || { echo "could not write $OUT"; exit 1; }
echo
ls -lh "$OUT"
if [ -n "$MISSING" ]; then
  echo "NOT COMPLETE, could not fetch:$MISSING"
  echo "Send the tarball and these lines anyway."
  exit 1
fi
echo "FETCH OK"

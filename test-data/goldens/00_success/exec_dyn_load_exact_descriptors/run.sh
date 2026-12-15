#!/bin/sh
set -eu

CASE_DIR=$(pwd)
REPO_ROOT=${KIO_TEST_ROOT:?}
PKG_SRC="$REPO_ROOT/test-data/poc/dyn_load_prime/workdir"
PKG_MANIFEST="$CASE_DIR/workdir/exec_dyn_load_exact_descriptors.pkg.kio"
if [ ! -d "$PKG_SRC" ]; then
  printf 'exec_dyn_load_exact_descriptors: cannot locate dyn_load_prime sources from %s\n' "$CASE_DIR" >&2
  exit 2
fi

# This exact public surface is the firing guard for the recorded host-compiler
# measurement. Internal loader modules remain ordinary implementation imports;
# exposing them through the bridge recreates thousands of unused host entries.
bridge_entries=$(
  awk '
    /^[[:space:]]*bridge[[:space:]]*\{/ { in_bridge = 1; next }
    in_bridge && /^[[:space:]]*\}/ { exit }
    in_bridge {
      line = $0
      sub(/\/\/.*/, "", line)
      gsub(/[[:space:];]/, "", line)
      if (line != "") print line
    }
  ' "$PKG_MANIFEST" | LC_ALL=C sort
)
expected_bridge_entries='testapi
testapi/arith
testapi/fmt
testapi/io
testapi/iter
testapi/main
testapi/scalar
testapi/text'
if [ "$bridge_entries" != "$expected_bridge_entries" ]; then
  printf 'exec_dyn_load_exact_descriptors: bridge surface escaped its measured exact module set:\n%s\n' \
    "$bridge_entries" >&2
  exit 2
fi

work=$(mktemp -d "${TMPDIR:?}/work.XXXXXXXX")
guestwork=$(mktemp -d "${TMPDIR:?}/guestwork.XXXXXXXX")

for f in "$PKG_SRC"/*.kio; do
  base=$(basename "$f")
  case "$base" in
    dyn_load_prime.pkg.kio) continue ;;
  esac
  cp "$f" "$work/$base"
done
cp "$REPO_ROOT/test-data/fixtures/dyn-load-prime/guest_sources.kio" "$work/guest_sources.kio"
mkdir -p "$work/testapi"
cp "$PKG_SRC"/testapi/*.kio "$work/testapi/"
cp -R "$PKG_SRC/list" "$work/list"
cp -R "$PKG_SRC/loader" "$work/loader"
cp -R "$PKG_SRC/macros" "$work/macros"

cp "$CASE_DIR/workdir/testapi/main.kio" "$work/testapi/main.kio"
cp "$CASE_DIR/workdir/exec_dyn_load_exact_descriptors.pkg.kio" "$work/exec_dyn_load_exact_descriptors.pkg.kio"
cp -R "$CASE_DIR/workdir/guest/." "$guestwork/"

( cd "$work" && "$KIO_BIN" test >/dev/null )
( cd "$guestwork" && "$KIO_BIN" build kio-prime ) >&2
( cd "$work" && "$KIO_BIN" build "$KIO_TARGET" ) >&2

"$KIO_ENCODE_PRIME" "$guestwork/out/kio-prime" > "$guestwork/named-sources.stdin"
"$KIO_RUNNER" --package-name exec_dyn_load_exact_descriptors \
      --protocol testapi-dyn-load "$work/out/$KIO_TARGET" < "$guestwork/named-sources.stdin"

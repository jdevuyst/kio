#!/bin/sh
set -eu

# The .input file deliberately omits naming. Formatting must preserve that
# choice through a package rename; explicit strings must instead stay pinned.
# Each artifact is exercised through the independent public-interface runner.
work=$(mktemp -d "${TMPDIR:?}/work.XXXXXXXX")
cp -R workdir/. "$work/"
cp omitted.input "$work/before.pkg.kio"
cd "$work"
mkdir -p src/testapi
mv testapi.input src/testapi.kio
mv testapi/io.input src/testapi/io.kio
mv testapi/main.input src/testapi/main.kio

"$KIO_BIN" test >/dev/null
"$KIO_BIN" build "$KIO_TARGET" >/dev/null
"$KIO_RUNNER" --package-name before --protocol testapi-print "out/$KIO_TARGET"
"$KIO_BIN" clean build "$KIO_TARGET" >/dev/null

"$KIO_BIN" fmt before.pkg.kio >/dev/null
if grep -q 'naming' before.pkg.kio; then
  printf 'formatting inserted an omitted naming\n' >&2
  exit 1
fi
# Write an empty naming block into each target and rename the package. An empty block keeps the
# same dynamic selection as omission, and formatting must retain it.
sed 's/pkg before;/pkg after;/' before.pkg.kio |
  awk '/    out / { sub(/"$/, "\";"); print; print "    naming {};"; next } { print }' > after.pkg.kio
rm before.pkg.kio
"$KIO_BIN" fmt after.pkg.kio >/dev/null
test "$(grep -c 'naming {}' after.pkg.kio)" -eq 8
"$KIO_BIN" fmt --check after.pkg.kio >/dev/null
"$KIO_BIN" build "$KIO_TARGET" >/dev/null
"$KIO_RUNNER" --package-name after --protocol testapi-print "out/$KIO_TARGET"
"$KIO_BIN" clean build "$KIO_TARGET" >/dev/null

# Pin the native name independently of the source package name. JS and TS
# use this setting for the native package, while their file stem stays source-derived.
case "$KIO_TARGET" in
  swift|haskell) key=module; pinned=Pinned ;;
  rust) key=crate; pinned=pinned ;;
  *) key=package; pinned=pinned ;;
esac
sed 's/pkg after;/pkg renamed;/' after.pkg.kio |
  awk -v target="$KIO_TARGET" -v key="$key" -v value="$pinned" '
    $1 == "target" { selected = ($2 == target) }
    selected && /naming \{\}/ { sub(/naming \{\}/, "naming { " key " \"" value "\" }") }
    { print }
  ' > renamed.pkg.kio
rm after.pkg.kio
"$KIO_BIN" fmt renamed.pkg.kio >/dev/null
cp renamed.pkg.kio pinned.expected
"$KIO_BIN" fmt renamed.pkg.kio >/dev/null
cmp pinned.expected renamed.pkg.kio
"$KIO_BIN" build "$KIO_TARGET" >/dev/null
case "$KIO_TARGET" in js|ts) pinned=renamed ;; esac
"$KIO_RUNNER" --package-name renamed --artifact-namespace "$pinned" \
  --protocol testapi-print "out/$KIO_TARGET"

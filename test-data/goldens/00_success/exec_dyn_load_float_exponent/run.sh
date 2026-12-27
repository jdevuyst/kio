#!/bin/sh
set -eu

CASE_DIR=$(pwd)
REPO_ROOT=${KIO_TEST_ROOT:?}
PKG_SRC="$REPO_ROOT/test-data/poc/dyn_load_prime/workdir"
if [ ! -d "$PKG_SRC" ]; then
  printf 'exec_dyn_load_float_exponent: cannot locate test-data/poc/dyn_load_prime/workdir from %s\n' "$CASE_DIR" >&2
  exit 2
fi

work=$(mktemp -d "${TMPDIR:?}/work.XXXXXXXX")

mkdir -p "$work/src/testapi"
cp "$PKG_SRC"/*.dep.kio "$work/"
cp -R "$PKG_SRC/deps" "$work/"
cp "$PKG_SRC"/src/*.kio "$work/src/"
cp -R "$PKG_SRC/src/loader" "$work/src/"
cp "$PKG_SRC"/src/testapi/*.kio "$work/src/testapi/"
cp "$REPO_ROOT/test-data/fixtures/dyn-load-prime/guest_sources.kio" "$work/src/guest_sources.kio"

cp "$CASE_DIR/workdir/src/testapi/main.kio" "$work/src/testapi/main.kio"
cp "$CASE_DIR/workdir/exec_dyn_load_float_exponent.pkg.kio" "$work/exec_dyn_load_float_exponent.pkg.kio"

# Build the guest package to its Kio' image with the impl's own compiler,
# in its own temporary directory (outside the host package root, so the
# host build discovers one package; parallel impls must not share build
# outputs either), then feed the freshly-emitted tree — every module plus
# the manifest — to the host over stdin. Nothing is baked: the case is a
# standing drift alarm between the emitter and the loader.
guestwork=$(mktemp -d "${TMPDIR:?}/guestwork.XXXXXXXX")
cp -R "$CASE_DIR/workdir/guest/." "$guestwork/"
( cd "$guestwork" && "$KIO_BIN" test && "$KIO_BIN" build kio-prime ) >&2

# Kio' artifact assembly is the subject here. This declaration is deliberately
# not passed through the compiler, whose semantic rendering can remove `e`.
guest_source="$guestwork/out/kio-prime/src/guest.kio"
test -s "$guest_source"
cat >> "$guest_source" <<'PRIME'

pub fn lexical() -> F64 { add_f64(1.5e-3[F64], 2.5E+2[F64]) }
PRIME

( cd "$work" && "$KIO_BIN" test && "$KIO_BIN" build "$KIO_TARGET" ) >&2

"$KIO_ENCODE_PRIME" "$guestwork/out/kio-prime" > "$guestwork/named-sources.stdin"
"$KIO_RUNNER" --package-name exec_dyn_load_float_exponent \
      --protocol testapi-dyn-load "$work/out/$KIO_TARGET" < "$guestwork/named-sources.stdin"

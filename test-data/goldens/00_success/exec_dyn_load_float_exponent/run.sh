#!/bin/sh
#
# Numeric values cross the emitted Prime / loader / host-literal boundary.
# A separate hand-authored Prime export preserves the loader's exponent-token
# regression even when canonical numeric emission chooses decimal notation.
#
# The host vendors the live test-data/poc/dyn_load_prime/workdir/ package
# (the single source of truth — no committed fork) alongside this case's
# own testapi/main host module and manifest, exactly as
# exec_dyn_load_integration does.
#
# Environment (set by ci/run-tests.sh): KIO_BIN, KIO_RUNNER, KIO_TARGET.
#
# POSIX sh only.

set -eu

CASE_DIR=$(pwd)
REPO_ROOT=$(CDPATH='' cd -- "$CASE_DIR" && while [ ! -d test-data ] && [ "$(pwd)" != / ]; do cd ..; done && pwd)
PKG_SRC="$REPO_ROOT/test-data/poc/dyn_load_prime/workdir"
if [ ! -d "$PKG_SRC" ]; then
  printf 'exec_dyn_load_float_exponent: cannot locate test-data/poc/dyn_load_prime/workdir from %s\n' "$CASE_DIR" >&2
  exit 2
fi

work=$(mktemp -d)
trap 'rm -rf "$work"' EXIT INT TERM HUP

for f in "$PKG_SRC"/*.kio; do
  base=$(basename "$f")
  case "$base" in
    dyn_load_prime.pkg.kio) continue ;;
  esac
  cp "$f" "$work/$base"
done
cp "$REPO_ROOT/ci/infra/dyn-load-golden/guest_sources.kio" "$work/guest_sources.kio"
mkdir -p "$work/testapi"
cp "$PKG_SRC"/testapi/*.kio "$work/testapi/"
cp -R "$PKG_SRC/list" "$work/list"
cp -R "$PKG_SRC/loader" "$work/loader"
cp -R "$PKG_SRC/macros" "$work/macros"

cp "$CASE_DIR/workdir/testapi/main.kio" "$work/testapi/main.kio"
cp "$CASE_DIR/workdir/exec_dyn_load_float_exponent.pkg.kio" "$work/exec_dyn_load_float_exponent.pkg.kio"

# Build the guest package to its Kio' image with the impl's own compiler,
# in its own temporary directory (outside the host package root, so the
# host build discovers one package; parallel impls must not share build
# outputs either), then feed the freshly-emitted tree — every module plus
# the manifest — to the host over stdin. Nothing is baked: the case is a
# standing drift alarm between the emitter and the loader.
guestwork=$(mktemp -d)
trap 'rm -rf "$work" "$guestwork"' EXIT INT TERM HUP
cp -R "$CASE_DIR/workdir/guest/." "$guestwork/"
( cd "$guestwork" && "$KIO_BIN" test && "$KIO_BIN" build kio-prime ) >&2

# Kio' artifact assembly is the subject here. This declaration is deliberately
# not passed through the compiler, whose semantic rendering can remove `e`.
cat >> "$guestwork/out/kio-prime/guest.kio" <<'PRIME'

pub fn lexical() -> F64 { add_f64(1.5e-3[F64], 2.5E+2[F64]) }
PRIME

( cd "$work" && "$KIO_BIN" test && "$KIO_BIN" build "$KIO_TARGET" ) >&2

# Keep the encoder executed by this authenticated script fixed for this run.
cp "$REPO_ROOT/ci/infra/dyn-load-golden/encode.py" "$guestwork/encode.py"
if [ "$(git hash-object --no-filters "$guestwork/encode.py")" != "eadf190f83924ef617aa1b7006ef768137e5ae81" ]; then
  printf 'unexpected named-source fixture encoder contents\n' >&2
  exit 2
fi
python3 -I "$guestwork/encode.py" "$guestwork/out/kio-prime" > "$guestwork/named-sources.stdin"
"$KIO_RUNNER" --package-name exec_dyn_load_float_exponent \
      --protocol testapi-dyn-load "$work/out/$KIO_TARGET" < "$guestwork/named-sources.stdin"

#!/bin/sh
set -eu

CASE_DIR=$(pwd)
REPO_ROOT=${KIO_TEST_ROOT:?}
PKG_SRC="$REPO_ROOT/test-data/poc/dyn_load_prime/workdir"
if [ ! -d "$PKG_SRC" ]; then
  printf 'exec_dyn_load_integration: cannot locate test-data/poc/dyn_load_prime/workdir from %s\n' "$CASE_DIR" >&2
  exit 2
fi

work=$(mktemp -d "${TMPDIR:?}/work.XXXXXXXX")

# Vendor the live dyn_load_prime package (every module + its testapi host
# surface), minus its own manifest. The package's own worked example lives
# in `testapi/main` and is replaced below by this golden's host. `cp`
# follows the shared-support-module symlinks (match / spine_macros /
# macro_util), so the vendored copy is self-contained.
for f in "$PKG_SRC"/*.kio; do
  base=$(basename "$f")
  case "$base" in
    dyn_load_prime.pkg.kio) continue ;;
  esac
  cp "$f" "$work/$base"
done
mkdir -p "$work/testapi"
cp "$PKG_SRC"/testapi/*.kio "$work/testapi/"
cp -R "$PKG_SRC/list" "$work/list"
cp -R "$PKG_SRC/loader" "$work/loader"
cp -R "$PKG_SRC/macros" "$work/macros"

# Drop in this golden's host module and manifest (the host's `testapi/main`
# replaces the package's worked-example entry; the manifest's bridge
# exposes it plus the vendored dyn_load_prime modules).
cp "$CASE_DIR/workdir/testapi/main.kio" "$work/testapi/main.kio"
cp "$CASE_DIR/workdir/integration.pkg.kio" "$work/integration.pkg.kio"

( cd "$work" && "$KIO_BIN" build "$KIO_TARGET" ) >&2

"$KIO_RUNNER" --protocol testapi-dyn-load "$work/out/$KIO_TARGET"

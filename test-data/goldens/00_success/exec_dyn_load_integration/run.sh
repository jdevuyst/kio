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

# Each golden supplies its own testapi/main. The modules under
# testapi/main/ belong to the worked example.
mkdir -p "$work/src/testapi"
cp "$PKG_SRC"/*.dep.kio "$work/"
cp -R "$PKG_SRC/deps" "$work/"
cp "$PKG_SRC"/src/*.kio "$work/src/"
cp -R "$PKG_SRC/src/loader" "$work/src/"
cp "$PKG_SRC"/src/testapi/*.kio "$work/src/testapi/"

cp "$CASE_DIR/workdir/src/testapi/main.kio" "$work/src/testapi/main.kio"
cp "$CASE_DIR/workdir/integration.pkg.kio" "$work/integration.pkg.kio"

( cd "$work" && "$KIO_BIN" test >/dev/null )
( cd "$work" && "$KIO_BIN" build "$KIO_TARGET" ) >&2

"$KIO_RUNNER" --protocol testapi-dyn-load "$work/out/$KIO_TARGET"

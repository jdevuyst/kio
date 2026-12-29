#!/bin/sh
set -eu

case_dir=$(pwd)
REPO_ROOT=${KIO_TEST_ROOT:?}
PKG_SRC="$REPO_ROOT/test-data/poc/dyn_load_prime/workdir"
test -d "$PKG_SRC"
work=$(mktemp -d "${TMPDIR:?}/work.XXXXXXXX")

mkdir -p "$work/src/testapi"
cp "$PKG_SRC"/*.dep.kio "$work/"
cp -R "$PKG_SRC/deps" "$work/"
cp "$PKG_SRC"/src/*.kio "$work/src/"
cp -R "$PKG_SRC/src/loader" "$work/src/"
cp "$PKG_SRC"/src/testapi/*.kio "$work/src/testapi/"
cp "$case_dir/workdir/src/testapi/main.kio" "$work/src/testapi/main.kio"
cp "$case_dir"/workdir/src/*.kio "$work/src/"
cp "$case_dir"/workdir/*.pkg.kio "$work/"
( cd "$work" && "$KIO_BIN" check ) >&2
( cd "$work" && "$KIO_BIN" test >/dev/null )
( cd "$work" && "$KIO_BIN" build "$KIO_TARGET" ) >&2
"$KIO_RUNNER" --package-name literal_and_boolean_aliases --protocol testapi-dyn-load "$work/out/$KIO_TARGET" < /dev/null

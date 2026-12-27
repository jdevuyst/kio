#!/bin/sh
set -eu

CASE_DIR=$(pwd)
REPO_ROOT=${KIO_TEST_ROOT:?}
PKG_SRC="$REPO_ROOT/test-data/poc/dyn_load_prime/workdir"
if [ ! -d "$PKG_SRC" ]; then
  printf 'dyn_load_export_infos_generated_constructor_private: cannot locate dyn_load_prime from %s\n' "$CASE_DIR" >&2
  exit 2
fi

work=$(mktemp -d "${TMPDIR:?}/work.XXXXXXXX")

mkdir -p "$work/src/testapi"
cp "$PKG_SRC"/*.dep.kio "$work/"
cp -R "$PKG_SRC/deps" "$work/"
cp "$PKG_SRC"/src/*.kio "$work/src/"
cp -R "$PKG_SRC/src/loader" "$work/src/"
cp "$PKG_SRC"/src/testapi/*.kio "$work/src/testapi/"

cp "$CASE_DIR/workdir/dyn_load_export_infos_generated_constructor_private.pkg.kio" "$work/"

run_probe() {
  member=$1
  sed "s/Export_infos\\.mk/Export_infos.$member/g" "$CASE_DIR/workdir/src/testapi/main.kio" > "$work/src/testapi/main.kio"
  status=0
  (cd "$work" && "$KIO_BIN" check) > "$work/$member.stdout" 2> "$work/$member.stderr" || status=$?
  cat "$work/$member.stdout"
  cat "$work/$member.stderr" >&2
  if [ "$status" -ne 14 ]; then
    printf 'dyn_load_export_infos_generated_constructor_private: %s exited %s, expected 14\n' "$member" "$status" >&2
    exit 1
  fi
}

run_probe mk
run_probe get

exit 14

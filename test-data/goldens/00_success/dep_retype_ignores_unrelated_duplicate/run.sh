#!/bin/sh
set -u

fail() {
  printf '%s\n' "$*" >&2
  exit 1
}

scratch=$(mktemp -d "${TMPDIR:?}/scratch.XXXXXXXX") || fail "cannot make scratch directory"

cp -R workdir "$scratch/consumer" || fail "cannot copy consumer fixture"
cp -R library "$scratch/library" || fail "cannot copy dependency fixture"

cd "$scratch/consumer" || fail "cannot enter consumer fixture"
"$KIO_BIN" dep fetch >fetch.out 2>fetch.err \
  || fail "retype fetch inspected an unrelated module: $(cat fetch.err)"
test -f deps/remapped/widget/store.kio || fail "dependency module was not materialized"

printf 'unrelated module ignored\n'

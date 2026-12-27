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
"$KIO_BIN" dep fetch
status=$?
if [ -e deps/orig/widget ] || [ -e deps/remapped/widget ]; then
  fail "conflicting retypes wrote dependency output before rejection"
fi
exit "$status"

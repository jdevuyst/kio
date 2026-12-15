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
  || fail "cannot materialize per-type retypes: $(cat fetch.err)"
"$KIO_BIN" check >check.out 2>check.err \
  || fail "per-type redirects produced invalid source: $(cat check.err)"

printf 'every per-type redirect preserved\n'
